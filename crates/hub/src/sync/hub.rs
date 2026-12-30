//! The hub's side: the file tree under `sync.dir` and the `/sync/` routes
//! collectors call with their own tokens. Every read and write runs on the
//! store's writer thread, so a reader never sees a file between its write
//! and its row in the index (the data layer's `sync::files`).

use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, bail};
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::watch;
use tracing::warn;

use super::{
    BODY_LIMIT, CHUNK, Changes, ConflictReport, ConflictState, HistoryPage, Probe, Probed, Refused,
    Row, conflicts,
    files::{self, Written},
    fp, history, session_of, valid_path,
};
use crate::{
    fsx,
    hub::{collect::Tokens, core::Hub},
    store::Store,
    util::now_ms,
};

/// Probes one `compare` call takes at most.
const MAX_PROBES: usize = 2000;
/// Suffix of a replacement being written, renamed over the file when whole.
const PART: &str = ".ccdash-part";

/// Where the hub keeps the files.
#[derive(Debug, Clone)]
pub struct Tree {
    root: PathBuf,
}

impl Tree {
    /// Creates the directory, private to the hub's user.
    ///
    /// # Errors
    ///
    /// The directory cannot be created.
    pub fn open(root: &Path) -> Result<Self> {
        fs::create_dir_all(root).with_context(|| format!("creating {}", root.display()))?;
        fsx::set_mode(root, 0o700)?;
        Ok(Self {
            root: root.to_owned(),
        })
    }

    fn file(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }
}

/// What a write came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Put {
    Done(Row),
    /// The expected version or offset did not match; the hub's row.
    Refused(Option<Row>),
}

/// Writes `data` at `offset` of `path` for `host`, if `expect` is the
/// file's version (0 for a file the hub lacks): at the current size it
/// appends, at 0 it replaces; anything else is refused. The size change
/// counts as growth on the day of `mtime` (when the collector's copy was
/// written; a backfilled old file lands on its own day), else of `now`.
///
/// # Errors
///
/// The file or the index cannot be written, or the hub's copy is shorter
/// than its index says.
#[allow(clippy::too_many_arguments)]
pub fn put(
    conn: &Connection,
    tree: &Tree,
    host: &str,
    path: &str,
    offset: u64,
    expect: i64,
    data: &[u8],
    mtime: Option<i64>,
    now: i64,
) -> Result<Put> {
    let row = files::row_of(conn, path)?;
    if row.as_ref().map_or(0, |r| r.version) != expect {
        return Ok(Put::Refused(row));
    }
    let file = tree.file(path);
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let (size, appended) = match &row {
        Some(r) if offset == r.size && offset > 0 && data.is_empty() => {
            return Ok(Put::Done(r.clone()));
        }
        Some(r) if offset == r.size && offset > 0 => {
            let mut f = OpenOptions::new().write(true).open(&file)?;
            let len = f.metadata()?.len();
            if len < r.size {
                bail!(
                    "{path}: the hub's copy has {len} bytes, its index {}",
                    r.size
                );
            }
            // NOTE: a write that died before its index row
            f.set_len(r.size)?;
            f.seek(SeekFrom::Start(r.size))?;
            f.write_all(data)?;
            f.sync_data()?;
            (r.size + data.len() as u64, true)
        }
        _ if offset == 0 => {
            let part = PathBuf::from(format!("{}{PART}", file.display()));
            let mut f = File::create(&part)?;
            f.write_all(data)?;
            f.sync_data()?;
            fs::rename(&part, &file)?;
            (data.len() as u64, false)
        }
        _ => return Ok(Put::Refused(row)),
    };
    let written = Written {
        path,
        size,
        appended,
        host,
        mtime,
    };
    Ok(Put::Done(files::wrote(conn, written, now)?))
}

/// Up to `CHUNK` bytes of `path` from `from`, stopping at the indexed
/// size, with the row they belong to.
///
/// # Errors
///
/// The file cannot be read or is shorter than its index.
pub fn read(
    conn: &Connection,
    tree: &Tree,
    path: &str,
    from: u64,
) -> Result<Option<(Row, Vec<u8>)>> {
    let Some(row) = files::row_of(conn, path)? else {
        return Ok(None);
    };
    let len = row.size.saturating_sub(from).min(CHUNK as u64);
    let mut data = Vec::with_capacity(len as usize);
    if len > 0 {
        let mut f = File::open(tree.file(path))?;
        f.seek(SeekFrom::Start(from))?;
        f.take(len).read_to_end(&mut data)?;
        if data.len() as u64 != len {
            bail!("{path}: the hub's copy is shorter than its index");
        }
    }
    Ok(Some((row, data)))
}

/// The hub's row and fingerprint for each probe, at the smaller size.
///
/// # Errors
///
/// The index or a file cannot be read.
pub fn compare(conn: &Connection, tree: &Tree, probes: &[Probe]) -> Result<Vec<Probed>> {
    probes
        .iter()
        .map(|p| {
            let row = files::row_of(conn, &p.path)?;
            let fp = match &row {
                Some(r) => Some(fp(
                    &mut File::open(tree.file(&p.path))?,
                    r.size.min(p.size),
                )?),
                None => None,
            };
            Ok(Probed {
                path: p.path.clone(),
                row,
                fp,
            })
        })
        .collect()
}

/// The hub's copy of Claude Code's state: what the `/sync/` routes share.
#[derive(Clone)]
pub struct Mirror {
    pub store: Store,
    pub tree: Arc<Tree>,
    /// Counts accepted writes (files and history); every collector link
    /// forwards it as `SyncChanged`.
    pub changed: watch::Sender<u64>,
    /// Who holds a session (`Hub::holder`), so a machine where it is open
    /// second cannot write its files.
    hub: Hub,
}

impl Mirror {
    /// Deletes what reached the hub of the private chat `session`: its
    /// files with their rows, and its prompt history lines. Returns how
    /// many of each went.
    ///
    /// # Errors
    ///
    /// The database cannot be written.
    pub async fn forget_session(&self, session: &str) -> Result<(usize, usize)> {
        let (tree, id) = (self.tree.clone(), session.to_owned());
        self.store
            .exec(move |conn| -> Result<(usize, usize)> {
                let paths = files::of_session(conn, &id)?;
                for path in &paths {
                    let file = tree.file(path);
                    if let Err(e) = fs::remove_file(&file)
                        && e.kind() != std::io::ErrorKind::NotFound
                    {
                        warn!("forgetting {}: {e}", file.display());
                    }
                }
                let tx = conn.unchecked_transaction()?;
                files::forget(&tx, &id)?;
                let lines = history::forget(&tx, &id)?;
                tx.commit()?;
                Ok((paths.len(), lines))
            })
            .await?
    }
}

impl Mirror {
    /// Opens the tree.
    ///
    /// # Errors
    ///
    /// The directory cannot be created.
    pub fn open(store: Store, root: &Path, hub: Hub) -> Result<Self> {
        Ok(Self {
            store,
            tree: Arc::new(Tree::open(root)?),
            changed: watch::channel(0).0,
            hub,
        })
    }

    fn bump(&self) {
        self.changed.send_modify(|seq| *seq += 1);
    }
}

/// The host a collector token names, on every `/sync/` request.
#[derive(Clone)]
pub(crate) struct Host(pub(crate) String);

/// The `/sync/` routes, each behind a collector token.
pub fn routes<S>(sync: Mirror, tokens: Tokens) -> Router<S>
where
    S: Clone + Send + std::marker::Sync + 'static,
{
    Router::new()
        .route("/changes", get(changes_route))
        .route("/compare", post(compare_route))
        .route("/file", get(get_file).put(put_file))
        .route("/history", get(history_route).post(add_history_route))
        .route("/conflicts", post(conflict_route))
        .route("/conflicts/state", post(conflict_state_route))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
        .layer(middleware::from_fn_with_state(tokens, collector_auth))
        .with_state(sync)
}

pub(crate) async fn collector_auth(
    State(tokens): State<Tokens>,
    mut request: Request,
    next: Next,
) -> Response {
    let given = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_owned);
    let Some(host) = given.and_then(|t| tokens.host_of(&t)) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    request.extensions_mut().insert(Host(host));
    next.run(request).await
}

struct SyncError(StatusCode, String);

impl From<anyhow::Error> for SyncError {
    fn from(e: anyhow::Error) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
    }
}

impl IntoResponse for SyncError {
    fn into_response(self) -> Response {
        if self.0.is_server_error() {
            warn!("sync {}: {}", self.0, self.1);
        }
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn checked(path: &str) -> Result<(), SyncError> {
    if valid_path(path) {
        Ok(())
    } else {
        Err(SyncError(
            StatusCode::BAD_REQUEST,
            format!("bad path {path:?}"),
        ))
    }
}

#[derive(Deserialize)]
struct Since {
    since: i64,
    limit: Option<usize>,
}

async fn changes_route(
    State(sync): State<Mirror>,
    Query(q): Query<Since>,
) -> Result<Json<Changes>, SyncError> {
    let page = sync
        .store
        .exec(move |conn| files::changes(conn, q.since, q.limit.unwrap_or(files::MAX_ROWS)))
        .await??;
    Ok(Json(page))
}

async fn compare_route(
    State(sync): State<Mirror>,
    Json(probes): Json<Vec<Probe>>,
) -> Result<Json<Vec<Probed>>, SyncError> {
    if probes.len() > MAX_PROBES {
        return Err(SyncError(
            StatusCode::BAD_REQUEST,
            format!("at most {MAX_PROBES} probes per call"),
        ));
    }
    for p in &probes {
        checked(&p.path)?;
    }
    let tree = sync.tree.clone();
    Ok(Json(
        sync.store
            .exec(move |conn| compare(conn, &tree, &probes))
            .await??,
    ))
}

#[derive(Deserialize)]
struct FileQuery {
    path: String,
    #[serde(default)]
    from: u64,
    #[serde(default)]
    offset: u64,
    #[serde(default)]
    expect: i64,
    /// When the collector's copy was last written (ms), for the growth.
    #[serde(default)]
    mtime: Option<i64>,
}

/// The row of a file, as response headers.
fn row_headers(row: &Row) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("x-sync-size", row.size.to_string()),
        ("x-sync-version", row.version.to_string()),
        ("x-sync-base", row.base.to_string()),
        ("x-sync-at", row.at.to_string()),
    ] {
        if let Ok(value) = HeaderValue::from_str(&value) {
            headers.insert(name, value);
        }
    }
    if let Ok(host) = HeaderValue::from_str(&row.host) {
        headers.insert("x-sync-host", host);
    }
    headers
}

async fn get_file(
    State(sync): State<Mirror>,
    Query(q): Query<FileQuery>,
) -> Result<Response, SyncError> {
    checked(&q.path)?;
    let tree = sync.tree.clone();
    let path = q.path.clone();
    match sync
        .store
        .exec(move |conn| read(conn, &tree, &path, q.from))
        .await??
    {
        Some((row, data)) => Ok((row_headers(&row), data).into_response()),
        None => Err(SyncError(StatusCode::NOT_FOUND, format!("no {}", q.path))),
    }
}

async fn put_file(
    State(sync): State<Mirror>,
    Extension(Host(host)): Extension<Host>,
    Query(q): Query<FileQuery>,
    body: Bytes,
) -> Result<Response, SyncError> {
    checked(&q.path)?;
    // NOTE: a private chat's files never land here, whatever a machine sends
    if session_of(&q.path).is_some_and(|s| sync.hub.is_private_chat(s)) {
        let refused = Refused {
            row: None,
            held_by: None,
        };
        return Ok((StatusCode::CONFLICT, Json(refused)).into_response());
    }
    // NOTE: a session open on a second machine writes even when its prompts
    // are blocked (queue and cost lines); the holder's copy must win
    if let Some(session) = session_of(&q.path)
        && let Some(holder) = sync.hub.holder(&host, session).await?
    {
        let (store, path) = (sync.store.clone(), q.path.clone());
        let row = store.exec(move |conn| files::row_of(conn, &path)).await??;
        let refused = Refused {
            row,
            held_by: Some(holder),
        };
        return Ok((StatusCode::CONFLICT, Json(refused)).into_response());
    }
    let tree = sync.tree.clone();
    let done = sync
        .store
        .exec(move |conn| {
            put(
                conn,
                &tree,
                &host,
                &q.path,
                q.offset,
                q.expect,
                &body,
                q.mtime,
                now_ms(),
            )
        })
        .await??;
    Ok(match done {
        Put::Done(row) => {
            sync.bump();
            Json(row).into_response()
        }
        Put::Refused(row) => {
            (StatusCode::CONFLICT, Json(Refused { row, held_by: None })).into_response()
        }
    })
}

async fn history_route(
    State(sync): State<Mirror>,
    Query(q): Query<Since>,
) -> Result<Json<HistoryPage>, SyncError> {
    let page = sync
        .store
        .exec(move |conn| history::page(conn, q.since, q.limit.unwrap_or(5000)))
        .await??;
    Ok(Json(page))
}

#[derive(Deserialize)]
struct Lines {
    lines: Vec<String>,
}

async fn add_history_route(
    State(sync): State<Mirror>,
    Extension(Host(host)): Extension<Host>,
    Json(body): Json<Lines>,
) -> Result<Json<serde_json::Value>, SyncError> {
    // NOTE: nor do its prompt history lines
    let lines: Vec<String> = body
        .lines
        .into_iter()
        .filter(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .is_none_or(|entry| {
                    entry["sessionId"]
                        .as_str()
                        .is_none_or(|s| !sync.hub.is_private_chat(s))
                })
        })
        .collect();
    let added = sync
        .store
        .exec(move |conn| history::add(conn, &host, &lines, now_ms()))
        .await??;
    if added > 0 {
        sync.bump();
    }
    Ok(Json(json!({ "added": added })))
}

async fn conflict_route(
    State(sync): State<Mirror>,
    Extension(Host(host)): Extension<Host>,
    Json(report): Json<ConflictReport>,
) -> Result<Json<serde_json::Value>, SyncError> {
    checked(&report.path)?;
    checked(&report.copy)?;
    let id = sync
        .store
        .exec(move |conn| conflicts::add(conn, &host, &report, now_ms()))
        .await??;
    Ok(Json(json!({ "id": id })))
}

async fn conflict_state_route(
    State(sync): State<Mirror>,
    Extension(Host(host)): Extension<Host>,
    Json(state): Json<ConflictState>,
) -> Result<Json<serde_json::Value>, SyncError> {
    for c in &state.copies {
        checked(&c.path)?;
        checked(&c.copy)?;
    }
    sync.store
        .exec(move |conn| conflicts::follow(conn, &host, &state, now_ms()))
        .await??;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    fn setup(name: &str) -> (PathBuf, Connection, Tree) {
        let dir = std::env::temp_dir().join(format!("ccdash-sync-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let conn = crate::store::open_writer(&dir.join("db")).unwrap();
        let tree = Tree::open(&dir.join("claude")).unwrap();
        (dir, conn, tree)
    }

    fn done(p: Put) -> Row {
        match p {
            Put::Done(row) => row,
            Put::Refused(row) => panic!("refused, hub has {row:?}"),
        }
    }

    #[test]
    fn appends_replaces_and_refusals() {
        let (dir, conn, tree) = setup("put");
        let path = "projects/-w/1ee78b00-59c7-4bf5-b462-ef39161f7d8d.jsonl";
        let a = done(put(&conn, &tree, "navi", path, 0, 0, b"one\n", None, 1).unwrap());
        assert_eq!((a.size, a.version, a.base), (4, 1, 1));
        // a second creator lost the race
        assert_eq!(
            put(&conn, &tree, "flat", path, 0, 0, b"x\n", None, 2).unwrap(),
            Put::Refused(Some(a.clone()))
        );
        let b = done(put(&conn, &tree, "navi", path, 4, 1, b"two\n", None, 3).unwrap());
        assert_eq!((b.size, b.version, b.base), (8, 2, 1));
        // an append that missed one
        assert!(matches!(
            put(&conn, &tree, "flat", path, 4, 1, b"three\n", None, 4).unwrap(),
            Put::Refused(Some(r)) if r.version == 2
        ));
        // a torn write is cut back before the next append
        OpenOptions::new()
            .append(true)
            .open(tree.file(path))
            .unwrap()
            .write_all(b"garbage")
            .unwrap();
        let c = done(put(&conn, &tree, "flat", path, 8, 2, b"three\n", None, 5).unwrap());
        assert_eq!(fs::read(tree.file(path)).unwrap(), b"one\ntwo\nthree\n");
        assert_eq!((c.base, c.host.as_str()), (1, "flat"));
        // replacing moves the base
        let d = done(put(&conn, &tree, "flat", path, 0, c.version, b"new\n", None, 6).unwrap());
        assert_eq!((d.size, d.base), (4, d.version));
        assert_eq!(fs::read(tree.file(path)).unwrap(), b"new\n");
        let (row, data) = read(&conn, &tree, path, 1).unwrap().unwrap();
        assert_eq!((row, data.as_slice()), (d.clone(), &b"ew\n"[..]));
        let page = files::changes(&conn, 0, 10).unwrap();
        assert_eq!(page.rows, vec![d]);
        assert!(files::changes(&conn, 4, 10).unwrap().rows.is_empty());
        let session: Option<String> = conn
            .query_row("SELECT session_uuid FROM sync_files", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            session.as_deref(),
            Some("1ee78b00-59c7-4bf5-b462-ef39161f7d8d")
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_forgotten_session_leaves_no_file_and_no_prompt() {
        let dir = crate::fsx::Scratch::new("ccdash-sync-forget");
        let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
        let hub = Hub::spawn(
            "hub".into(),
            "http://hub".into(),
            Default::default(),
            store.clone(),
            None,
            0,
            None,
            BTreeMap::new(),
            false,
        );
        let mirror = Mirror::open(store.clone(), &dir.join("sync"), hub).unwrap();
        let (gone, kept) = (
            "1ee78b00-59c7-4bf5-b462-ef39161f7d8d",
            "2ee78b00-59c7-4bf5-b462-ef39161f7d8d",
        );
        let path = |id: &str| format!("projects/-w/{id}.jsonl");
        let tree = mirror.tree.clone();
        store
            .exec(move |conn| {
                for id in [gone, kept] {
                    done(put(conn, &tree, "navi", &path(id), 0, 0, b"x\n", None, 1).unwrap());
                }
                let lines = [gone, kept].map(|id| format!("{{\"sessionId\":\"{id}\"}}"));
                history::add(conn, "navi", &lines, 1).unwrap();
                assert!(files::holds_transcript(conn, gone).unwrap());
            })
            .await
            .unwrap();
        assert_eq!(mirror.forget_session(gone).await.unwrap(), (1, 1));
        assert_eq!(mirror.forget_session(gone).await.unwrap(), (0, 0));
        assert!(!mirror.tree.file(&path(gone)).exists());
        assert!(mirror.tree.file(&path(kept)).exists());
        let conn = store.reader().unwrap();
        assert!(!files::holds_transcript(&conn, gone).unwrap());
        assert!(files::holds_transcript(&conn, kept).unwrap());
        assert_eq!(history::page(&conn, 0, 10).unwrap().lines.len(), 1);
    }

    #[test]
    fn compare_answers_at_the_smaller_size() {
        let (dir, conn, tree) = setup("compare");
        done(put(&conn, &tree, "navi", "plans/p.md", 0, 0, b"abcdef", None, 1).unwrap());
        let local = dir.join("local");
        fs::write(&local, b"abc").unwrap();
        let probes = vec![
            Probe {
                path: "plans/p.md".into(),
                size: 3,
                fp: crate::sync::fp_of(&local, 3).unwrap(),
            },
            Probe {
                path: "plans/missing.md".into(),
                size: 1,
                fp: String::new(),
            },
        ];
        let out = compare(&conn, &tree, &probes).unwrap();
        assert_eq!(out[0].fp.as_deref(), Some(probes[0].fp.as_str()));
        assert_eq!(out[0].row.as_ref().map(|r| r.size), Some(6));
        assert!(out[1].row.is_none() && out[1].fp.is_none());
        let _ = fs::remove_dir_all(dir);
    }
}
