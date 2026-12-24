//! Attachments on the hub: the files behind the markers in prompts, and
//! those Claude looked at or showed (see `crate::attachments`; a collector
//! sends one up at `PUT /attachments/-/put/<id>`). The panel uploads one at `POST
//! /api/v1/attachments` (the body is the file, streamed to disk; its kind
//! comes from its first bytes); it is kept as a plain file under
//! `attachments.dir/<id>` (outside the database and its nightly copies)
//! with a row beside it. A collector fetches it with its machine's token
//! (`GET /attachments/-/fetch/<id>`) when a prompt naming it is delivered;
//! the panel shows or plays it through a short-lived link
//! (`/attachments/-/view/<key>`, an HMAC over the id and the expiry with a
//! key random per hub start), served so that nothing in a file can act in
//! the panel's origin. Caps per kind and a quota (`[attachments]`) and a
//! retention (the setting `attachments.keep_days`) keep the store bounded.

use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow};
use axum::{
    Extension, Json, Router,
    body::{Body, Bytes},
    extract::{Path as AxPath, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, put as put_route},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use futures_util::StreamExt;
use ring::{
    digest, hmac,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;
use tracing::{info, warn};

use super::{
    collect::Tokens,
    core::Cmd,
    http::{ApiError, App, Caller, Seen},
};
use crate::{
    attachments::{self as rows, Attachment, ID_LEN, Kind, Sent, Source},
    config::HubAttachments,
    fsx::{self, ModeExt},
    permissions::Permission,
    protocol::Who,
    settings,
    state::StoreMsg,
    store::Store,
    sync::hub::{Host, collector_auth},
    util::{now_ms, truncate},
};

/// How long a view link works.
const VIEW_MS: i64 = 6 * 3_600_000;
/// How often the retention looks.
const SWEEP_EVERY: std::time::Duration = std::time::Duration::from_secs(3600);
const DAY_MS: i64 = 86_400_000;
const MIB: u64 = 1024 * 1024;
/// Bytes read from a file per piece of a response.
const PIECE: usize = 256 * 1024;
/// Bytes of a file its kind is read from.
const HEAD: usize = 4096;
/// NOTE: `sandbox` makes whatever is served an opaque origin, so a file
/// opened on its own cannot reach the panel's storage or its token.
const CSP: &str = "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:; \
    media-src 'self'";

pub struct Attachments {
    dir: PathBuf,
    cfg: HubAttachments,
    key: hmac::Key,
}

impl Attachments {
    /// Opens `dir` (created private) and draws the view links' key.
    pub fn open(dir: &Path, cfg: HubAttachments) -> Result<Self> {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        fsx::set_mode(dir, 0o700)?;
        let mut seed = [0u8; 32];
        SystemRandom::new()
            .fill(&mut seed)
            .map_err(|_| anyhow!("no randomness for the view links"))?;
        Ok(Self {
            dir: dir.to_owned(),
            cfg,
            key: hmac::Key::new(hmac::HMAC_SHA256, &seed),
        })
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        rows::valid_id(id).then(|| self.dir.join(id))
    }

    /// The largest file of `kind` taken, in bytes.
    fn cap(&self, kind: Kind) -> u64 {
        u64::from(match kind {
            Kind::Image => self.cfg.max_image_mb,
            Kind::Audio => self.cfg.max_audio_mb,
            Kind::Video => self.cfg.max_video_mb,
            Kind::File => self.cfg.max_file_mb,
        }) * MIB
    }

    fn quota(&self) -> u64 {
        self.cfg.quota_mb.saturating_mul(MIB)
    }

    /// What the panel is told about the store's bounds.
    fn limits(&self, days: u32) -> Value {
        json!({
            "max_image_mb": self.cfg.max_image_mb,
            "max_audio_mb": self.cfg.max_audio_mb,
            "max_video_mb": self.cfg.max_video_mb,
            "max_file_mb": self.cfg.max_file_mb,
            "quota_mb": self.cfg.quota_mb,
            "retention_days": days,
        })
    }

    /// The row as the panel gets it: with its view link and its end, `days`
    /// after it was made ([`keep_days`]).
    fn shown(&self, mut a: Attachment, days: u32, now: i64) -> Attachment {
        a.expires_at = (!a.pinned && days > 0).then(|| a.created_at + i64::from(days) * DAY_MS);
        a.url = Some(format!("/attachments/-/view/{}", self.mint(&a.id, now)));
        a
    }

    fn mint(&self, id: &str, now: i64) -> String {
        let payload = format!("{}\n{id}", now + VIEW_MS);
        let tag = hmac::sign(&self.key, payload.as_bytes());
        format!("{}.{}", B64.encode(payload), B64.encode(tag.as_ref()))
    }

    /// The attachment a key names, while the key is good.
    fn verify(&self, key: &str, now: i64) -> Option<String> {
        let (payload, tag) = key.split_once('.')?;
        let payload = B64.decode(payload).ok()?;
        let tag = B64.decode(tag).ok()?;
        hmac::verify(&self.key, &payload, &tag).ok()?;
        let payload = String::from_utf8(payload).ok()?;
        let (expires, id) = payload.split_once('\n')?;
        let expires: i64 = expires.parse().ok()?;
        (expires > now && rows::valid_id(id)).then(|| id.to_owned())
    }

    /// Deletes every attachment of `session`, rows and files; how many.
    pub async fn forget_session(&self, store: &Store, session: &str) -> Result<usize> {
        let id = session.to_owned();
        let ids: Vec<String> = store
            .exec(move |conn| -> Result<Vec<String>> {
                let ids: Vec<String> = conn
                    .prepare("SELECT id FROM attachments WHERE session = ?1")?
                    .query_map([&id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                for one in &ids {
                    rows::remove(conn, one)?;
                }
                Ok(ids)
            })
            .await??;
        for id in &ids {
            self.remove_file(id);
        }
        Ok(ids.len())
    }

    fn remove_file(&self, id: &str) {
        if let Some(path) = self.path(id)
            && let Err(e) = fs::remove_file(&path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            warn!("attachments: removing {}: {e}", path.display());
        }
    }
}

/// The setting that keeps the pictures Claude looks at.
pub(crate) const PICTURES: &str = "attachments.claude_pictures";

/// How many days a file is kept (`attachments.keep_days`); 0 is for good.
fn keep_days(conn: &rusqlite::Connection) -> Result<u32> {
    let def = settings::definition("attachments.keep_days").context("no such setting")?;
    let held = settings::held(conn, def, &settings::Scope::everywhere())?;
    Ok(held.value.as_u64().unwrap_or(0) as u32)
}

/// [`keep_days`], for a handler.
async fn days_of(app: &App) -> Result<u32, ApiError> {
    let store = app.store.clone();
    let days = tokio::task::spawn_blocking(move || keep_days(&store.reader()?))
        .await
        .map_err(anyhow::Error::from)??;
    Ok(days)
}

fn new_id() -> Result<String> {
    let mut raw = [0u8; ID_LEN / 2];
    SystemRandom::new()
        .fill(&mut raw)
        .map_err(|_| anyhow!("no randomness for an attachment id"))?;
    Ok(hex(&raw))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / MIB as f64)
}

/// The store, or 404 when `[attachments] enable` is off.
fn store_of(app: &App) -> Result<&Attachments, ApiError> {
    app.attachments.as_deref().ok_or(ApiError(
        StatusCode::NOT_FOUND,
        "attachments are off on this hub ([attachments] enable)".into(),
    ))
}

fn gone() -> ApiError {
    ApiError(
        StatusCode::NOT_FOUND,
        "no such attachment: it was removed, or its time on the hub ran out".into(),
    )
}

/// Drops rows and files: what is too old, and what the quota (with
/// `incoming` more bytes) has no room for. Returns how many went.
async fn evict(store: &Store, files: &Attachments, incoming: u64, now: i64) -> Result<usize> {
    let quota = files.quota();
    let ids = store
        .exec(move |conn| {
            let days = keep_days(conn)?;
            let before = (days > 0).then(|| now - i64::from(days) * DAY_MS);
            let ids = rows::to_evict(conn, before, quota, incoming)?;
            for id in &ids {
                rows::remove(conn, id)?;
            }
            anyhow::Ok(ids)
        })
        .await??;
    for id in &ids {
        files.remove_file(id);
    }
    Ok(ids.len())
}

/// The hourly look at the retention; files with no row (a crash between
/// the two) go too.
pub fn spawn_sweep(store: Store, files: std::sync::Arc<Attachments>) {
    tokio::spawn(async move {
        loop {
            match evict(&store, &files, 0, now_ms()).await {
                Ok(0) => {}
                Ok(n) => info!("attachments: dropped {n} past their time or the quota"),
                Err(e) => warn!("attachments: retention: {e:#}"),
            }
            if let Err(e) = orphans(&store, &files).await {
                warn!("attachments: looking for stray files: {e:#}");
            }
            tokio::time::sleep(SWEEP_EVERY).await;
        }
    });
}

async fn orphans(store: &Store, files: &Attachments) -> Result<()> {
    let reader = store.clone();
    let known: std::collections::HashSet<String> =
        tokio::task::spawn_blocking(move || -> Result<_> {
            Ok(rows::list(&reader.reader()?, None)?
                .into_iter()
                .map(|a| a.id)
                .collect())
        })
        .await??;
    let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    for entry in fs::read_dir(&files.dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let id = name.strip_suffix(".part").unwrap_or(&name);
        // NOTE: an upload in progress is a young `.part` with no row yet
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t < hour_ago);
        if old && !known.contains(id) {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

#[derive(Deserialize)]
pub(crate) struct UploadQuery {
    /// The file's name on the device.
    #[serde(default)]
    name: String,
    /// The session whose composer it was attached in.
    #[serde(default)]
    session: Option<String>,
}

/// What the writer thread found: size, digest, first bytes.
struct Written {
    bytes: u64,
    sha256: String,
    head: Vec<u8>,
}

/// Writes the pieces to `tmp` off the runtime, hashing as it goes.
fn writer(tmp: PathBuf, mut rx: mpsc::Receiver<Bytes>) -> Result<Written> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)
        .with_context(|| format!("creating {}", tmp.display()))?;
    let mut ctx = digest::Context::new(&digest::SHA256);
    let mut head = Vec::with_capacity(HEAD);
    let mut bytes = 0u64;
    while let Some(piece) = rx.blocking_recv() {
        if head.len() < HEAD {
            let take = (HEAD - head.len()).min(piece.len());
            head.extend_from_slice(&piece[..take]);
        }
        ctx.update(&piece);
        file.write_all(&piece)?;
        bytes += piece.len() as u64;
    }
    file.sync_all()?;
    Ok(Written {
        bytes,
        sha256: hex(ctx.finish().as_ref()),
        head,
    })
}

/// `POST /attachments?name=&session=`: the body is the file.
pub(crate) async fn upload(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<UploadQuery>,
    body: Body,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let files = store_of(&app)?;
    // NOTE: before a byte is read: a session out of sight is none
    if let Some(key) = query.session.as_deref().filter(|s| !s.is_empty()) {
        seen.check(&app, key).await?;
    }
    let id = new_id()?;
    let staged = receive(files, body).await?;
    let session = match query.session.as_deref().filter(|s| !s.is_empty()) {
        Some(key) => app.hub.resolve(key).await?,
        None => None,
    };
    let row = Attachment {
        id,
        name: rows::safe_name(&query.name),
        workspace: session.as_ref().and_then(|s| s.workspace.clone()),
        session: session.map(|s| s.id),
        source: Source::Panel,
        caption: None,
        metadata: Default::default(),
        ..staged.row()
    };
    let kept = keep(&app, files, staged, row).await?;
    let days = days_of(&app).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "attachment": files.shown(kept, days, now_ms()) })),
    ))
}

/// A file received whole and within its kind's cap, not kept yet: it goes
/// again unless [`keep`] takes it.
struct Staged {
    tmp: PathBuf,
    kind: Kind,
    mime: &'static str,
    written: Written,
    taken: bool,
}

impl Staged {
    /// The row of the file alone, for the caller to say the rest.
    fn row(&self) -> Attachment {
        Attachment {
            id: String::new(),
            name: String::new(),
            kind: self.kind,
            mime: self.mime.to_owned(),
            bytes: self.written.bytes,
            sha256: self.written.sha256.clone(),
            session: None,
            workspace: None,
            created_at: now_ms(),
            fetched_at: None,
            pinned: false,
            source: Source::Panel,
            caption: None,
            metadata: Default::default(),
            expires_at: None,
            url: None,
        }
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.taken {
            let _ = fs::remove_file(&self.tmp);
        }
    }
}

/// Streams `body` to a file beside the kept ones and looks at what it is.
async fn receive(files: &Attachments, body: Body) -> Result<Staged, ApiError> {
    // NOTE: a name of its own: what a crash left under the id would be in the way
    let tmp = files.dir.join(format!("{}.part", new_id()?));
    let limit = u64::from(files.cfg.max_mb()) * MIB;

    let (tx, rx) = mpsc::channel::<Bytes>(8);
    let write = tokio::task::spawn_blocking({
        let tmp = tmp.clone();
        move || writer(tmp, rx)
    });
    let mut stream = body.into_data_stream();
    let mut taken = 0u64;
    let mut failed: Option<ApiError> = None;
    while let Some(piece) = stream.next().await {
        let piece = match piece {
            Ok(piece) => piece,
            Err(e) => {
                failed = Some(ApiError(
                    StatusCode::BAD_REQUEST,
                    format!("the upload broke off: {e}"),
                ));
                break;
            }
        };
        taken += piece.len() as u64;
        if taken > limit {
            failed = Some(ApiError(
                StatusCode::PAYLOAD_TOO_LARGE,
                format!(
                    "the file is over {} MB, the most this hub takes ([attachments] max_*_mb)",
                    files.cfg.max_mb()
                ),
            ));
            break;
        }
        if tx.send(piece).await.is_err() {
            break;
        }
    }
    drop(tx);
    let written = write.await.map_err(anyhow::Error::from)?;
    let discard = |e: ApiError| {
        let _ = fs::remove_file(&tmp);
        e
    };
    if let Some(e) = failed {
        return Err(discard(e));
    }
    let written = written.map_err(|e| discard(e.into()))?;
    let (kind, mime) = rows::sniff(&written.head);
    let staged = Staged {
        tmp,
        kind,
        mime,
        written,
        taken: false,
    };
    let bytes = staged.written.bytes;
    if bytes == 0 {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "the file is empty".into(),
        ));
    }
    if bytes > files.cap(kind) {
        return Err(ApiError(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!(
                "the {} is {}; this hub takes up to {} MB of that kind ([attachments] max_{}_mb)",
                kind.as_str(),
                mb(bytes),
                files.cap(kind) / MIB,
                kind.as_str()
            ),
        ));
    }
    let quota = files.quota();
    if quota > 0 && bytes > quota {
        return Err(ApiError(
            StatusCode::INSUFFICIENT_STORAGE,
            format!(
                "the file is larger than the whole store ([attachments] quota_mb = {})",
                files.cfg.quota_mb
            ),
        ));
    }
    Ok(staged)
}

/// Makes room for a received file, writes its row and puts it in its place.
async fn keep(
    app: &App,
    files: &Attachments,
    mut staged: Staged,
    row: Attachment,
) -> Result<Attachment, ApiError> {
    let path = files.path(&row.id).context("a kept file's id is valid")?;
    let quota = files.quota();
    evict(&app.store, files, row.bytes, now_ms()).await?;
    let (kept, total) = app
        .store
        .exec(move |conn| {
            rows::insert(conn, &row)?;
            anyhow::Ok((row, rows::total_bytes(conn)?))
        })
        .await??;
    let undo = || async {
        let id = kept.id.clone();
        let _ = app.store.exec(move |conn| rows::remove(conn, &id)).await;
    };
    if quota > 0 && total > quota {
        // NOTE: everything else is pinned, so nothing could make room
        undo().await;
        return Err(ApiError(
            StatusCode::INSUFFICIENT_STORAGE,
            format!(
                "the store is full of pinned attachments ({} of {} MB): remove or unpin some in Files",
                mb(total - kept.bytes),
                files.cfg.quota_mb
            ),
        ));
    }
    if let Err(e) = fs::rename(&staged.tmp, &path) {
        undo().await;
        return Err(anyhow!("placing {}: {e}", path.display()).into());
    }
    staged.taken = true;
    info!(
        "attachments: {} ({}, {}, {}) kept as {}",
        kept.name,
        kept.mime,
        mb(kept.bytes),
        kept.source.as_str(),
        kept.id
    );
    Ok(kept)
}

/// What a machine may say of a file beyond the columns.
const METADATA_KEYS: [&str; 4] = ["width", "height", "tool", "path"];
const CAPTION_MAX: usize = 500;
const PATH_MAX: usize = 1024;

/// The metadata a machine sent that is kept: the known keys, numbers and
/// short texts.
fn known_metadata(sent: serde_json::Map<String, Value>) -> serde_json::Map<String, Value> {
    sent.into_iter()
        .filter(|(key, _)| METADATA_KEYS.contains(&key.as_str()))
        .filter_map(|(key, value)| match value {
            Value::Number(n) => Some((key, Value::Number(n))),
            Value::String(s) => Some((key, truncate(&s, PATH_MAX).into())),
            _ => None,
        })
        .collect()
}

/// The session a machine's file is from.
struct From {
    session: String,
    workspace: Option<String>,
    project: Option<String>,
}

/// The session a machine's file is from: one it has now, or one of its
/// that ended while the file waited. A private chat that ended keeps none.
async fn sender(app: &App, host: &str, who: &Who) -> Result<From, ApiError> {
    let unknown = || {
        ApiError(
            StatusCode::NOT_FOUND,
            "the hub knows no such session of this machine".into(),
        )
    };
    if let Some(session) = app.hub.session_of(host, who).await? {
        return Ok(From {
            session: session.id,
            workspace: session.workspace,
            project: session.project,
        });
    }
    let id = who.session.clone().ok_or_else(unknown)?;
    if app.hub.is_private_chat(&id) {
        return Err(ApiError(
            StatusCode::GONE,
            "the private chat ended: nothing of it is kept".into(),
        ));
    }
    let (store, host) = (app.store.clone(), host.to_owned());
    tokio::task::spawn_blocking(move || -> Result<_> {
        Ok(store
            .reader()?
            .query_row(
                "SELECT id, NULLIF(workspace, ''), NULLIF(place, '') FROM sessions
                    WHERE id = ?1 AND host = ?2",
                [&id, &host],
                |r| {
                    Ok(From {
                        session: r.get(0)?,
                        workspace: r.get(1)?,
                        project: r.get(2)?,
                    })
                },
            )
            .optional()?)
    })
    .await
    .map_err(anyhow::Error::from)??
    .ok_or_else(unknown)
}

/// `PUT /attachments/-/put/<id>`, behind the collectors' tokens: a file
/// Claude looked at or showed, from the machine of its session. Sent again
/// it is the one kept. A file shown is said in the session's chat.
pub(crate) async fn put(
    State(app): State<App>,
    Extension(Host(host)): Extension<Host>,
    AxPath(id): AxPath<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let files = store_of(&app)?;
    let refuse = |why: &str| ApiError(StatusCode::UNPROCESSABLE_ENTITY, why.to_owned());
    if !rows::valid_id(&id) {
        return Err(refuse("not an attachment's id"));
    }
    let sent: Sent = headers
        .get(rows::SENT_HEADER)
        .and_then(|v| B64.decode(v.as_bytes()).ok())
        .and_then(|v| serde_json::from_slice::<Sent>(&v).ok())
        .ok_or_else(|| refuse("what the file is was not said (x-ccdash-file)"))?;
    let source = sent.source;
    if source == Source::Panel {
        return Err(refuse("a machine sends what Claude saw or showed"));
    }
    let From {
        session,
        workspace,
        project,
    } = sender(&app, &host, &sent.who).await?;
    if source == Source::Seen {
        let scope = settings::Scope::of_session(workspace.as_deref(), project.as_deref());
        let store = app.store.clone();
        let on = tokio::task::spawn_blocking(move || -> Result<bool> {
            let def = settings::definition(PICTURES).context("no such setting")?;
            Ok(settings::held(&store.reader()?, def, &scope)?.value == json!(true))
        })
        .await
        .map_err(anyhow::Error::from)??;
        if !on {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                format!("the pictures Claude looks at are not kept here ({PICTURES})"),
            ));
        }
    }
    if let Ok(old) = row(&app, &id).await {
        // NOTE: an upload whose answer was lost is sent again
        if old.session.as_deref() == Some(session.as_str()) && old.source == source {
            return Ok((
                StatusCode::OK,
                Json(json!({ "id": id, "bytes": old.bytes })),
            ));
        }
        return Err(ApiError(
            StatusCode::CONFLICT,
            "another file has that id".into(),
        ));
    }
    let staged = receive(files, body).await?;
    if source == Source::Seen && staged.kind != Kind::Image {
        return Err(refuse("only pictures are kept without being shown"));
    }
    let row = Attachment {
        id,
        name: rows::safe_name(&sent.name),
        session: Some(session.clone()),
        workspace,
        source,
        caption: sent
            .caption
            .map(|c| truncate(c.trim(), CAPTION_MAX))
            .filter(|c| !c.is_empty()),
        metadata: known_metadata(sent.metadata),
        ..staged.row()
    };
    let kept = keep(&app, files, staged, row).await?;
    // NOTE: a private chat may have ended while the file came in
    if app.hub.is_private_chat(&session) && app.hub.chat(&session).await?.is_none() {
        files.forget_session(&app.store, &session).await?;
        return Err(ApiError(
            StatusCode::GONE,
            "the private chat ended: nothing of it is kept".into(),
        ));
    }
    if source == Source::Shown {
        app.hub
            .send(Cmd::ChatEvent {
                host,
                event: StoreMsg::Event {
                    ts: kept.created_at,
                    session,
                    kind: "shown",
                    data: json!({
                        "file": kept.id,
                        "name": kept.name,
                        "caption": kept.caption,
                    }),
                },
            })
            .await?;
    }
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": kept.id, "bytes": kept.bytes, "kind": kept.kind })),
    ))
}

#[derive(Deserialize)]
pub(crate) struct ListQuery {
    #[serde(default)]
    session: Option<String>,
    /// Only files from these, as `panel,shown`; every one without it.
    #[serde(default)]
    source: Option<String>,
}

/// `GET /attachments[?session=][&source=]`: the rows, how many are left out
/// by their source, the bytes kept and the bounds.
// TODO: the whole list, unlike every other: it is paged with the Files area's redesign,
// ccdash--files-a-dedicated-redesign-the-list-paged-on-the-hub-like-every-othe
pub(crate) async fn list(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let files = store_of(&app)?;
    let session = match query.session.filter(|s| !s.is_empty()) {
        Some(key) => {
            let live = seen.named(&key, app.hub.resolve(&key).await?);
            Some(live.map_or(key, |s| s.id))
        }
        None => None,
    };
    let sources: Option<Vec<Source>> = query
        .source
        .filter(|s| !s.is_empty())
        .map(|s| s.split(',').map(Source::parse).collect::<Option<_>>())
        .map(|all| {
            all.ok_or_else(|| {
                ApiError(
                    StatusCode::BAD_REQUEST,
                    "source is a list of panel, shown and seen".into(),
                )
            })
        })
        .transpose()?;
    let store = app.store.clone();
    let live = app.hub.snapshot().await?.sessions;
    let sessions = seen.may(Permission::SessionsRead);
    let (all, others, total, days) = tokio::task::spawn_blocking(move || -> Result<_> {
        let conn = store.reader()?;
        // NOTE: what was attached in a private project stays out of sight with it
        let hidden = seen.hidden_sessions(&conn, &live)?;
        let in_sight = |a: &Attachment| {
            a.session.as_ref().is_none_or(|s| !hidden.contains(s)) && placed(&seen, a)
        };
        let mut all = rows::list(&conn, session.as_deref())?;
        all.retain(in_sight);
        let every = all.len();
        if let Some(sources) = &sources {
            all.retain(|a| sources.contains(&a.source));
        }
        let others = every - all.len();
        let total = if seen.limited() {
            // NOTE: the bytes kept, too, are those of what a limited token sees
            let every = rows::list(&conn, None)?;
            every.iter().filter(|a| in_sight(a)).map(|a| a.bytes).sum()
        } else {
            rows::total_bytes(&conn)?
        };
        Ok((all, others, total, keep_days(&conn)?))
    })
    .await
    .map_err(anyhow::Error::from)??;
    let now = now_ms();
    let shown: Vec<Attachment> = all
        .into_iter()
        .map(|a| told(files.shown(a, days, now), sessions))
        .collect();
    Ok(Json(json!({
        "attachments": shown,
        "others": others,
        "total_bytes": total,
        "limits": files.limits(days),
    })))
}

/// `row` as a token is told of it: which session it was attached in
/// only when the token reads `sessions`.
fn told(mut row: Attachment, sessions: bool) -> Attachment {
    if !sessions {
        row.session = None;
        // NOTE: a path names the project it is in
        row.metadata.remove("path");
    }
    row
}

/// Whether a token limited to some workspaces sees `row` by where it was
/// attached: in a session of a workspace in its sight. One attached
/// nowhere (the start sheet's) is in no workspace, so out of its sight.
fn placed(seen: &Seen, row: &Attachment) -> bool {
    !seen.limited()
        || row
            .workspace
            .as_deref()
            .is_some_and(|ws| seen.sight.sees_workspace(ws))
}

/// The row `id`, whoever asks: for a view link (its key is the
/// credential) and a collector's fetch.
async fn row(app: &App, id: &str) -> Result<Attachment, ApiError> {
    if !rows::valid_id(id) {
        return Err(gone());
    }
    let (store, id) = (app.store.clone(), id.to_owned());
    tokio::task::spawn_blocking(move || rows::get(&store.reader()?, &id))
        .await
        .map_err(anyhow::Error::from)??
        .ok_or_else(gone)
}

/// The row `id` for a caller that sees it; gone otherwise, as one that
/// is none: attached in a session out of sight, or for a token limited to
/// some workspaces in none of its own.
async fn row_of(app: &App, seen: &Seen, id: &str) -> Result<Attachment, ApiError> {
    let row = row(app, id).await?;
    if let Some(session) = &row.session {
        match seen.check(app, session).await {
            Err(ApiError(StatusCode::NOT_FOUND, _)) => return Err(gone()),
            other => other?,
        }
    }
    if !placed(seen, &row) {
        return Err(gone());
    }
    Ok(row)
}

/// `GET /attachments/<id>`: one row, with a fresh view link.
pub(crate) async fn one(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    seen: Seen,
    AxPath(id): AxPath<String>,
) -> Result<Json<Value>, ApiError> {
    let files = store_of(&app)?;
    let days = days_of(&app).await?;
    let row = files.shown(row_of(&app, &seen, &id).await?, days, now_ms());
    Ok(Json(json!({
        "attachment": told(row, caller.holds(Permission::SessionsRead)),
    })))
}

#[derive(Deserialize)]
pub(crate) struct Patch {
    pinned: bool,
}

/// `PATCH /attachments/<id>`: pin it, or let the retention have it again.
/// The answer's view link is for who may read attachments, too.
pub(crate) async fn patch(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    seen: Seen,
    AxPath(id): AxPath<String>,
    Json(body): Json<Patch>,
) -> Result<Json<Value>, ApiError> {
    let files = store_of(&app)?;
    row_of(&app, &seen, &id).await?;
    let key = id.clone();
    app.store
        .exec(move |conn| rows::set_pinned(conn, &key, body.pinned))
        .await??;
    let days = days_of(&app).await?;
    let mut row = files.shown(row_of(&app, &seen, &id).await?, days, now_ms());
    if !caller.holds(Permission::AttachmentsRead) {
        row.url = None;
    }
    Ok(Json(json!({
        "attachment": told(row, caller.holds(Permission::SessionsRead)),
    })))
}

/// `DELETE /attachments/<id>`: the row and the file.
pub(crate) async fn remove(
    State(app): State<App>,
    seen: Seen,
    AxPath(id): AxPath<String>,
) -> Result<Json<Value>, ApiError> {
    let files = store_of(&app)?;
    row_of(&app, &seen, &id).await?;
    let key = id.clone();
    app.store
        .exec(move |conn| rows::remove(conn, &key))
        .await??;
    files.remove_file(&id);
    Ok(Json(json!({ "removed": id })))
}

#[derive(Deserialize)]
pub(crate) struct TranscribeBody {
    /// The machine whose `[transcribe] command` does it.
    host: String,
    /// The recording stays on the hub afterwards (default: it goes, the
    /// words were what was wanted).
    #[serde(default)]
    keep: bool,
}

/// How long the panel waits for a machine to put a recording into words.
const TRANSCRIBE_WAIT: std::time::Duration = std::time::Duration::from_secs(600);

/// `POST /attachments/<id>/transcribe`: what is said in a recording, by
/// `host`; the panel's dictation.
pub(crate) async fn transcribe(
    State(app): State<App>,
    seen: Seen,
    AxPath(id): AxPath<String>,
    Json(body): Json<TranscribeBody>,
) -> Result<Json<Value>, ApiError> {
    let files = store_of(&app)?;
    let row = row_of(&app, &seen, &id).await?;
    if !matches!(row.kind, Kind::Audio | Kind::Video) {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{} is not a recording", row.name),
        ));
    }
    let (reply, rx) = tokio::sync::oneshot::channel();
    app.hub
        .send(crate::hub::core::Cmd::Transcribe {
            host: body.host.clone(),
            attachment: id.clone(),
            reply,
        })
        .await?;
    let heard = tokio::time::timeout(TRANSCRIBE_WAIT, rx)
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::GATEWAY_TIMEOUT,
                format!("{} did not answer in time", body.host),
            )
        })?
        .context("hub stopped")?;
    // NOTE: whatever came of it, a dictation's recording is not kept
    if !body.keep {
        let key = id.clone();
        if let Err(e) = app.store.exec(move |conn| rows::remove(conn, &key)).await {
            warn!("attachments: dropping the recording {id}: {e:#}");
        }
        files.remove_file(&id);
    }
    let text = heard.map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "text": text })))
}

/// `first-last` of a `Range: bytes=…` header within `len` bytes; None
/// for no header or one this does not serve (several ranges).
fn range_of(headers: &HeaderMap, len: u64) -> Option<(u64, u64)> {
    let spec = headers
        .get(header::RANGE)?
        .to_str()
        .ok()?
        .strip_prefix("bytes=")?;
    if spec.contains(',') || len == 0 {
        return None;
    }
    let (first, last) = spec.split_once('-')?;
    let (first, last) = match (first.trim(), last.trim()) {
        ("", suffix) => (len.saturating_sub(suffix.parse::<u64>().ok()?), len - 1),
        (first, "") => (first.parse().ok()?, len - 1),
        (first, last) => (first.parse().ok()?, last.parse::<u64>().ok()?.min(len - 1)),
    };
    (first <= last && first < len).then_some((first, last))
}

/// The file's bytes `first..=last` as a streamed body, read off the runtime.
fn stream(path: PathBuf, first: u64, last: u64) -> Body {
    let (tx, rx) = mpsc::channel::<std::io::Result<Bytes>>(4);
    tokio::task::spawn_blocking(move || {
        let mut left = last + 1 - first;
        let opened = fs::File::open(&path).and_then(|mut f| {
            f.seek(SeekFrom::Start(first))?;
            Ok(f)
        });
        let mut file = match opened {
            Ok(file) => file,
            Err(e) => {
                let _ = tx.blocking_send(Err(e));
                return;
            }
        };
        while left > 0 {
            let mut piece = vec![0u8; PIECE.min(left as usize)];
            match file.read(&mut piece) {
                Ok(0) => break,
                Ok(n) => {
                    piece.truncate(n);
                    left -= n as u64;
                    if tx.blocking_send(Ok(Bytes::from(piece))).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.blocking_send(Err(e));
                    break;
                }
            }
        }
    });
    Body::from_stream(ReceiverStream::new(rx))
}

/// The file as a response: a range when asked for one, shown in place
/// only when it is a picture, a recording or a PDF, a download otherwise.
fn serve(files: &Attachments, row: &Attachment, headers: &HeaderMap) -> Response {
    let Some(path) = files.path(&row.id).filter(|p| p.is_file()) else {
        return gone().into_response();
    };
    let inline = matches!(row.kind, Kind::Image | Kind::Audio | Kind::Video)
        || row.mime == "application/pdf";
    let disposition = format!(
        "{}; filename=\"{}\"",
        if inline { "inline" } else { "attachment" },
        row.name
            .chars()
            .map(|c| if c.is_ascii() && c != '"' { c } else { '_' })
            .collect::<String>()
    );
    let (status, first, last) = match range_of(headers, row.bytes) {
        Some((first, last)) => (StatusCode::PARTIAL_CONTENT, first, last),
        None => (StatusCode::OK, 0, row.bytes.saturating_sub(1)),
    };
    let mut out = Response::new(stream(path, first, last));
    *out.status_mut() = status;
    let h = out.headers_mut();
    let set = |h: &mut HeaderMap, name, value: &str| {
        if let Ok(value) = HeaderValue::from_str(value) {
            h.insert(name, value);
        }
    };
    set(h, header::CONTENT_TYPE, &row.mime);
    set(h, header::CONTENT_LENGTH, &(last + 1 - first).to_string());
    set(h, header::CONTENT_DISPOSITION, &disposition);
    set(h, header::ACCEPT_RANGES, "bytes");
    set(h, header::CACHE_CONTROL, "private, max-age=3600");
    set(h, header::CONTENT_SECURITY_POLICY, CSP);
    set(h, header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(h, header::REFERRER_POLICY, "no-referrer");
    if status == StatusCode::PARTIAL_CONTENT {
        set(
            h,
            header::CONTENT_RANGE,
            &format!("bytes {first}-{last}/{}", row.bytes),
        );
    }
    out
}

/// `GET /attachments/-/view/<key>`: the file through a view link.
pub(crate) async fn view(
    State(app): State<App>,
    AxPath(key): AxPath<String>,
    headers: HeaderMap,
) -> Response {
    let Ok(files) = store_of(&app) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(id) = files.verify(&key, now_ms()) else {
        return (
            StatusCode::NOT_FOUND,
            "this link has expired; open the attachment in ccdash again",
        )
            .into_response();
    };
    match row(&app, &id).await {
        Ok(row) => serve(files, &row, &headers),
        Err(e) => e.into_response(),
    }
}

/// `GET /attachments/-/fetch/<id>`, behind the collectors' tokens: the
/// file for a session on that machine, its name and kind in headers.
pub(crate) async fn fetch(
    State(app): State<App>,
    Extension(Host(host)): Extension<Host>,
    AxPath(id): AxPath<String>,
    headers: HeaderMap,
) -> Response {
    let Ok(files) = store_of(&app) else {
        return gone().into_response();
    };
    let row = match row(&app, &id).await {
        Ok(row) => row,
        Err(e) => return e.into_response(),
    };
    let key = id.clone();
    if let Err(e) = app
        .store
        .exec(move |conn| rows::mark_fetched(conn, &key, now_ms()))
        .await
    {
        warn!("attachments: noting the fetch of {id}: {e:#}");
    }
    info!("attachments: {id} ({}) fetched by {host}", row.name);
    let mut out = serve(files, &row, &headers);
    let h = out.headers_mut();
    if let Ok(name) = HeaderValue::from_str(&B64.encode(&row.name)) {
        h.insert("x-ccdash-name", name);
    }
    h.insert("x-ccdash-kind", HeaderValue::from_static(row.kind.as_str()));
    out
}

/// The routes outside `/api/v1`: view links (the key is the credential),
/// what the collectors fetch and what they send up.
pub fn routes(tokens: Tokens) -> Router<App> {
    Router::new()
        .route("/attachments/-/fetch/{id}", get(fetch))
        .route("/attachments/-/put/{id}", put_route(put))
        .layer(middleware::from_fn_with_state(tokens, collector_auth))
        .route("/attachments/-/view/{key}", get(view))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(cfg: HubAttachments) -> (Attachments, PathBuf) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ccdash-att-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        (Attachments::open(&dir, cfg).unwrap(), dir)
    }

    #[test]
    fn view_links_name_one_attachment_for_a_while() {
        let (files, dir) = store(HubAttachments::default());
        let id = "0123456789abcdef01234567";
        let key = files.mint(id, 1000);
        assert_eq!(files.verify(&key, 1000).as_deref(), Some(id));
        assert_eq!(files.verify(&key, 1000 + VIEW_MS), None);
        let (payload, tag) = key.split_once('.').unwrap();
        let other = B64.encode(format!("{}\n{}", 1000 + VIEW_MS, "f".repeat(ID_LEN)));
        assert_eq!(files.verify(&format!("{other}.{tag}"), 1000), None);
        assert_eq!(files.verify(payload, 1000), None);
        let (again, dir2) = store(HubAttachments::default());
        assert_eq!(again.verify(&key, 1000), None);
        assert_eq!(files.path("../../etc/passwd"), None);
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(dir2);
    }

    #[test]
    fn ranges_are_single_and_inside_the_file() {
        let h = |v: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::RANGE, HeaderValue::from_str(v).unwrap());
            h
        };
        assert_eq!(range_of(&HeaderMap::new(), 100), None);
        assert_eq!(range_of(&h("bytes=0-"), 100), Some((0, 99)));
        assert_eq!(range_of(&h("bytes=10-19"), 100), Some((10, 19)));
        assert_eq!(range_of(&h("bytes=90-500"), 100), Some((90, 99)));
        assert_eq!(range_of(&h("bytes=-10"), 100), Some((90, 99)));
        assert_eq!(range_of(&h("bytes=100-"), 100), None);
        assert_eq!(range_of(&h("bytes=5-2"), 100), None);
        assert_eq!(range_of(&h("bytes=0-1,5-6"), 100), None);
        assert_eq!(range_of(&h("items=0-1"), 100), None);
        assert_eq!(range_of(&h("bytes=0-"), 0), None);
    }

    #[test]
    fn caps_follow_the_kind_and_the_writer_hashes() {
        let (files, dir) = store(HubAttachments {
            max_image_mb: 1,
            max_video_mb: 9,
            ..HubAttachments::default()
        });
        assert_eq!(files.cap(Kind::Image), MIB);
        assert_eq!(files.cap(Kind::Video), 9 * MIB);
        assert_eq!(files.cfg.max_mb(), 50);

        let (tx, rx) = mpsc::channel(4);
        tx.blocking_send(Bytes::from_static(b"\xff\xd8\xff"))
            .unwrap();
        tx.blocking_send(Bytes::from_static(b"rest")).unwrap();
        drop(tx);
        let tmp = dir.join("x.part");
        let written = writer(tmp.clone(), rx).unwrap();
        assert_eq!(written.bytes, 7);
        assert_eq!(written.head, b"\xff\xd8\xffrest");
        assert_eq!(
            written.sha256,
            hex(digest::digest(&digest::SHA256, b"\xff\xd8\xffrest").as_ref())
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&tmp).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        // NOTE: an id is drawn fresh, so a second upload never lands on the first
        let (_tx, rx) = mpsc::channel(1);
        assert!(writer(tmp, rx).is_err());
        let _ = fs::remove_dir_all(dir);
    }
}
