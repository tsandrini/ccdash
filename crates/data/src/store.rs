//! SQLite history: events, statusline samples, and one row per session,
//! every row tagged with the host it came from. The hub is the only writer
//! (one thread); readers open their own read-only connections.
//!
//! Every event is kept twice: whole in `events`, which the conversation
//! reads, and without its long texts in `event_facts`, which History and
//! Analytics sum up. The second is a fraction of the first, so a year of
//! it is quick to read, and it stays when the texts are given an age
//! (`store.text_days`). Nothing is deleted by age unless the configuration
//! says so.

pub use ccdash_core::store::*;

mod exec;
mod legacy;
pub(crate) mod schema;

use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use serde::Serialize;
use serde_json::Value;
use tracing::{info, warn};

use crate::{
    TS, claims,
    db::{self, Id},
    fsx::{self, ModeExt},
    hub::{
        projects::Spot,
        workspaces::{self, WorkspaceRecord},
    },
    messages,
    model::{Activity, HostStatus, Kind, Resolved, Session, Stamped, Turn},
    paths,
    state::{CalledAgent, PREVIEW_LEN, RanOn, Restored, StoreMsg, apply_task},
    text_enum, tokens,
    util::{now_ms, truncate},
    workspace::Workspaces,
    wrap_up,
};

const INSERT_SAMPLE: &str = "
INSERT INTO samples (ts, host, session, context_pct, cost_usd, five_hour, seven_day, model,
    lines_added, lines_removed)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
";

const INSERT_PROC_SAMPLE: &str = "
INSERT INTO proc_samples (ts, host, session, cpu_pct, mem_bytes, procs)
VALUES (?1, ?2, ?3, ?4, ?5, ?6)
";

const UPSERT_SESSION: &str = "
INSERT INTO sessions (id, host, cwd, name, title, kind, started_at, ended_at, branch, launched,
    continues, model, effort, model_id, parent, workspace_id, project_id, directory, placed_by)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)
ON CONFLICT (id) DO UPDATE SET
    cwd = excluded.cwd,
    name = COALESCE(excluded.name, name),
    title = COALESCE(excluded.title, title),
    kind = excluded.kind,
    host = excluded.host,
    ended_at = excluded.ended_at,
    branch = COALESCE(excluded.branch, branch),
    launched = MAX(COALESCE(launched, 0), excluded.launched),
    continues = COALESCE(excluded.continues, continues),
    model = COALESCE(excluded.model, model),
    effort = COALESCE(excluded.effort, effort),
    model_id = COALESCE(excluded.model_id, model_id),
    parent = COALESCE(excluded.parent, parent),
    workspace_id = excluded.workspace_id,
    project_id = excluded.project_id,
    directory = excluded.directory,
    placed_by = excluded.placed_by
-- NOTE: a session is where it was opened last: the end of a copy it left behind is not its own
WHERE excluded.ended_at IS NULL OR host = excluded.host
";

const UPSERT_HOST: &str = "
INSERT INTO hosts (name, status) VALUES (?1, ?2)
ON CONFLICT (name) DO UPDATE SET status = excluded.status
";

const PRUNE_EVERY_MS: i64 = 3_600_000;

/// Work for the writer thread.
enum Job {
    Msg(String, Box<StoreMsg>),
    /// Runs on the writer connection, between batches.
    Exec(Box<dyn FnOnce(&mut Connection) + Send>),
}

#[derive(Clone)]
pub struct Store {
    tx: mpsc::Sender<Job>,
    path: PathBuf,
    keep: Keep,
    measured: Arc<Mutex<Option<Measured>>>,
}

/// The tables' sizes as last measured, and when.
type Measured = (i64, Vec<TableSize>);

/// What the history holds and what it costs, for the panel.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Kept {
    /// When the oldest thing kept was recorded; none in an empty history.
    pub since: Option<i64>,
    /// When the oldest text kept was written, where texts have gone that
    /// their numbers outlive; None while every event still has its text.
    pub texts_since: Option<i64>,
    /// `store.retention_days`: days everything is kept; 0 is for good.
    pub retention_days: u32,
    /// `store.text_days`: days the long texts are kept; 0 is as long as
    /// the rest.
    pub text_days: u32,
    /// The database with its write-ahead log, in bytes.
    pub bytes: u64,
    pub sessions: u64,
    pub events: u64,
    /// Each table with its indexes, largest first; none until measured,
    /// which reads the whole database.
    pub tables: Option<Vec<TableSize>>,
    pub measured_at: Option<i64>,
}

/// A table's share of the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct TableSize {
    pub name: String,
    /// What it is part of: `texts`, `numbers`, `knowledge`, `sync`,
    /// `harness` or `other`.
    pub part: String,
    pub bytes: u64,
}

/// What a table is part of, as [`TableSize::part`] names it.
fn part_of(table: &str) -> &'static str {
    match table {
        "events" | "session_messages" => "texts",
        "event_facts" | "samples" | "proc_samples" | "telemetry" | "limit_samples" | "sessions" => {
            "numbers"
        }
        t if t.starts_with("notes") || t == "links" => "knowledge",
        t if t.starts_with("sync_") || t.starts_with("workspace_") => "sync",
        t if t.starts_with("harness_") => "harness",
        _ => "other",
    }
}

/// When the oldest thing History and Analytics show was recorded: the
/// first event, or the first worktree or limit reading where those were
/// logged earlier.
pub fn oldest(conn: &Connection) -> Result<Option<i64>> {
    Ok(conn.query_row(
        "SELECT min(at) FROM (SELECT min(ts) AS at FROM event_facts
            UNION ALL SELECT min(first_at) FROM worktree_log
            UNION ALL SELECT min(ts) FROM samples
            UNION ALL SELECT min(ts) FROM limit_samples)",
        [],
        |r| r.get(0),
    )?)
}

/// Every table's size with its indexes, largest first. Reads the whole
/// database.
fn table_sizes(conn: &Connection) -> Result<Vec<TableSize>> {
    let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
    let mut stmt = conn.prepare(
        "SELECT coalesce(m.tbl_name, s.name), sum(s.pgsize)
            FROM dbstat s LEFT JOIN sqlite_master m ON m.name = s.name
            GROUP BY 1",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (table, bytes) = row?;
        // NOTE: a full-text index keeps its pages in tables named after it
        let table = match table.split_once("_fts") {
            Some((base, _)) => format!("{base}_fts"),
            None => table,
        };
        *sizes.entry(table).or_default() += u64::try_from(bytes).unwrap_or(0);
    }
    let mut tables: Vec<TableSize> = sizes
        .into_iter()
        .map(|(name, bytes)| TableSize {
            part: part_of(&name).to_owned(),
            name,
            bytes,
        })
        .collect();
    tables.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    Ok(tables)
}

impl Store {
    /// Opens (creating if needed) the database and starts the writer thread.
    pub fn open(path: &Path, keep: Keep) -> Result<Self> {
        let conn = open_writer(path)?;
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("store".into())
            .spawn(move || writer(conn, rx, keep))?;
        Ok(Self {
            tx,
            path: path.to_owned(),
            keep,
            measured: Arc::default(),
        })
    }

    /// What the history holds and what it costs. With `measure` every
    /// table's size is read anew, which takes a while on a large database;
    /// without it the last measurement is handed over, if there was one.
    pub fn kept(&self, measure: bool) -> Result<Kept> {
        let conn = self.reader()?;
        if measure {
            let tables = table_sizes(&conn)?;
            *self.measured.lock().expect("measured") = Some((now_ms(), tables));
        }
        let measured = self.measured.lock().expect("measured").clone();
        let size = |suffix: &str| {
            fs::metadata(format!("{}{suffix}", self.path.display())).map_or(0, |m| m.len())
        };
        let count = |table: &str| -> Result<u64> {
            let n: i64 =
                conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?;
            Ok(u64::try_from(n).unwrap_or(0))
        };
        // NOTE: an event has its text unless the texts were given an age: a day's slack
        let texts_since: Option<i64> = conn
            .query_row(
                "SELECT e.at FROM (SELECT min(ts) AS at FROM events) e,
                    (SELECT min(ts) AS at FROM event_facts) f
                WHERE e.at IS NULL OR e.at > f.at + 86400000",
                [],
                |r| r.get::<_, Option<i64>>(0),
            )
            .optional()?
            .flatten();
        Ok(Kept {
            since: oldest(&conn)?,
            texts_since,
            retention_days: self.keep.days,
            text_days: self.keep.text_days,
            bytes: size("") + size("-wal"),
            sessions: count("sessions")?,
            events: count("event_facts")?,
            measured_at: measured.as_ref().map(|(at, _)| *at),
            tables: measured.map(|(_, tables)| tables),
        })
    }

    /// Before when nothing is kept any more at `now`; none when all is.
    pub(crate) fn cutoff(&self, now: i64) -> Option<i64> {
        self.keep.cutoff(now)
    }

    /// Queues `msg`, which came from `host`.
    pub fn send(&self, host: &str, msg: StoreMsg) {
        let _ = self.tx.send(Job::Msg(host.to_owned(), Box::new(msg)));
    }

    pub fn reader(&self) -> Result<Connection> {
        let conn = Connection::open_with_flags(
            &self.path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(Duration::from_secs(2))?;
        db::opened(&conn);
        Ok(conn)
    }
}

/// What is left of the write-ahead log's file between bursts of writes.
const WAL_KEPT_BYTES: i64 = 64 << 20;

/// Opens the database for writing with the settings every writer needs:
/// WAL, full syncs (consumer flash has no power-loss protection), 8 KiB
/// pages and incremental vacuum for the retention churn. Page size and
/// vacuum mode only take effect on a database created here.
pub fn open_writer(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
        if dir == paths::state_dir() {
            fsx::set_mode(dir, 0o700)?;
        }
    }
    make_private(path)?;
    let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
    conn.pragma_update(None, "page_size", 8192)?;
    conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "FULL")?;
    // NOTE: a large clean-up grows the write-ahead log; it is cut back to this once it is reused
    conn.pragma_update(None, "journal_size_limit", WAL_KEPT_BYTES)?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.busy_timeout(Duration::from_secs(5))?;
    db::opened(&conn);
    schema::bring_up(&conn, path)?;
    catch_up(&conn)?;
    Ok(conn)
}

/// What every opening sees to, whatever the version: rows an import or an
/// older hub left without what is worked out here.
fn catch_up(conn: &Connection) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let read = crate::harness::fill_applies(&tx)?;
    if read > 0 {
        info!("store: {read} versions of the harness read for when Claude Code has them");
    }
    // NOTE: a draft that stays behind is no reason not to open
    match crate::harness::merging::catch_up_all(&tx, now_ms()) {
        Ok(0) => {}
        Ok(brought) => {
            info!("store: {brought} drafts of the harness merged with what is published")
        }
        Err(e) => warn!("store: the drafts of the harness are not merged: {e:#}"),
    }
    tx.commit()?;
    Ok(())
}

/// An in-memory store with every table as an open one has it: a private
/// chat's, and tests' of the queries over it.
pub fn memory_store() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    db::opened(&conn);
    schema::new(&conn)?;
    Ok(conn)
}

#[cfg(any(test, feature = "testing"))]
pub fn memory() -> Connection {
    memory_store().expect("an in-memory store")
}

/// Puts the stored `session` in `project` of `workspace`, which is held by
/// its name where there is none.
#[cfg(any(test, feature = "testing"))]
pub fn put_in(conn: &Connection, session: &str, workspace: &str, project: Option<&str>) {
    let workspace = workspaces::reserve(conn, workspace, 0).expect("a workspace");
    let place = Place::of(conn, workspace, project, false).expect("a place");
    place.write(conn, session).expect("the session's row");
}

fn writer(mut conn: Connection, rx: mpsc::Receiver<Job>, keep: Keep) {
    let mut last_prune = 0;
    // Rows past their age are left for another pass.
    let mut more = false;
    loop {
        // NOTE: with a pass owed, the wait for work is short: an idle hub finishes the clean-up too
        let first = if more {
            match rx.recv_timeout(Duration::from_millis(PRUNE_AGAIN_MS.unsigned_abs())) {
                Ok(job) => Some(job),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(job) => Some(job),
                Err(_) => break,
            }
        };
        let mut batch: Vec<(String, StoreMsg)> = Vec::new();
        for job in first.into_iter().chain(rx.try_iter()) {
            match job {
                Job::Msg(host, msg) => batch.push((host, *msg)),
                Job::Exec(f) => {
                    if let Err(e) = write_batch(&mut conn, &batch) {
                        warn!("store: {e:#}");
                    }
                    batch.clear();
                    f(&mut conn);
                }
            }
        }
        if let Err(e) = write_batch(&mut conn, &batch) {
            warn!("store: {e:#}");
        }
        let now = now_ms();
        let due = if more { PRUNE_AGAIN_MS } else { PRUNE_EVERY_MS };
        if now - last_prune >= due {
            last_prune = now;
            more = prune(&conn, keep, now).unwrap_or_else(|e| {
                warn!("store prune: {e:#}");
                false
            });
        }
    }
}

pub fn write_batch(conn: &mut Connection, batch: &[(String, StoreMsg)]) -> Result<()> {
    if batch.is_empty() {
        return Ok(());
    }
    let tx = conn.transaction()?;
    write_in(&tx, batch)?;
    tx.commit()?;
    Ok(())
}

/// Writes `batch` in the transaction `tx`.
pub(crate) fn write_in(tx: &Transaction<'_>, batch: &[(String, StoreMsg)]) -> Result<()> {
    for (host, msg) in batch {
        match msg {
            StoreMsg::Event {
                ts,
                session,
                kind,
                data,
            } => {
                tx.execute(
                    "INSERT INTO events (ts, host, session, kind, data) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![ts, host, session, kind, data.to_string()],
                )?;
            }
            StoreMsg::Sample {
                ts,
                session,
                model,
                context_pct,
                cost_usd,
                lines_added,
                lines_removed,
                five_hour,
                seven_day,
            } => {
                tx.execute(
                    INSERT_SAMPLE,
                    params![
                        ts,
                        host,
                        session,
                        context_pct,
                        cost_usd,
                        five_hour,
                        seven_day,
                        model,
                        lines_added.map(|n| n as i64),
                        lines_removed.map(|n| n as i64),
                    ],
                )?;
            }
            StoreMsg::ProcSample {
                ts,
                session,
                cpu_pct,
                mem_bytes,
                procs,
            } => {
                tx.execute(
                    INSERT_PROC_SAMPLE,
                    params![ts, host, session, cpu_pct, *mem_bytes as i64, procs],
                )?;
            }
            StoreMsg::Limit { ts, limit } => {
                tx.execute(
                    "INSERT INTO limit_samples (ts, label, used_pct, resets_at) VALUES (?1, ?2, ?3, ?4)",
                    params![ts, limit.label, limit.used_pct, limit.resets_at],
                )?;
            }
            StoreMsg::Telemetry {
                ts,
                session,
                name,
                data,
            } => {
                tx.execute(
                    "INSERT INTO telemetry (ts, host, session, name, data) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![ts, host, session, name, data.to_string()],
                )?;
            }
            StoreMsg::Session {
                id,
                cwd,
                name,
                title,
                kind,
                started_at,
                ended_at,
                branch,
                launched,
                workspace,
                project,
                pinned,
                continues,
                parent,
                model,
                model_id,
                effort,
            } => {
                let place = Place::to_store(tx, id, workspace.as_deref(), project, *pinned)?;
                tx.execute(
                    UPSERT_SESSION,
                    params![
                        id,
                        host,
                        cwd,
                        name,
                        title,
                        kind_name(*kind),
                        started_at,
                        ended_at,
                        branch,
                        launched,
                        continues,
                        model,
                        effort,
                        model_id,
                        parent,
                        place.workspace,
                        place.spot.project,
                        place.spot.directory,
                        place.by,
                    ],
                )?;
            }
            StoreMsg::Adopted { session } => {
                tx.prepare_cached("UPDATE sessions SET parent = NULL WHERE id = ?1")?
                    .execute([session])?;
            }
            StoreMsg::Placed {
                session,
                project,
                pinned,
            } => {
                if let Some(Place {
                    workspace: Some(workspace),
                    ..
                }) = Place::stored(tx, session)?
                {
                    let place = Place::of(tx, workspace, project.as_deref(), *pinned)?;
                    place.write(tx, session)?;
                }
            }
            StoreMsg::Claim { session, claim } => claims::save(tx, session, claim.as_ref())?,
            StoreMsg::Host(status) => {
                tx.execute(UPSERT_HOST, params![host, serde_json::to_string(status)?])?;
            }
            StoreMsg::ForgetHost => {
                tx.execute("DELETE FROM hosts WHERE name = ?1", [host])?;
                crate::harness::found::forget(tx, host)?;
                crate::harness::machines::forget(tx, host)?;
                crate::hub::workspaces::forget_host(tx, host, crate::util::now_ms())?;
            }
            StoreMsg::Draft { key, text, at } => crate::drafts::put(tx, key, text, *at)?,
            StoreMsg::DraftRemove { key } => crate::drafts::remove(tx, key)?,
            StoreMsg::Worktrees { ts, seen } => {
                crate::worktrees::log::record(tx, host, *ts, seen)?;
            }
        }
    }
    Ok(())
}

/// The most rows one pass takes out of a table: an age that is set for
/// the first time may have months to drop, and the writer has events to
/// store meanwhile.
const PRUNE_ROWS: usize = 50_000;
/// How soon the next pass follows one that left rows behind.
const PRUNE_AGAIN_MS: i64 = 5_000;

/// Deletes the rows of `table` older than `cutoff`, `PRUNE_ROWS` at most.
fn drop_before(conn: &Connection, table: &str, cutoff: i64) -> Result<usize> {
    Ok(conn.execute(
        &format!(
            "DELETE FROM {table} WHERE rowid IN
                (SELECT rowid FROM {table} WHERE ts < ?1 ORDER BY ts LIMIT {PRUNE_ROWS})"
        ),
        [cutoff],
    )?)
}

/// Drops what is older than `keep` allows; with no age set, only what
/// ends by itself (lapsed claims, revoked tokens).
///
/// Returns whether rows that should go are left for the next pass.
fn prune(conn: &Connection, keep: Keep, now: i64) -> Result<bool> {
    claims::prune(conn, now)?;
    tokens::prune(conn, now)?;
    let mut dropped = 0;
    let mut more = false;
    if let Some(cutoff) = keep.text_cutoff(now) {
        let events = drop_before(conn, "events", cutoff)?;
        more |= events == PRUNE_ROWS;
        dropped += events;
        messages::prune(conn, cutoff)?;
    }
    if let Some(cutoff) = keep.cutoff(now) {
        for table in [
            "event_facts",
            "samples",
            "proc_samples",
            "telemetry",
            "limit_samples",
        ] {
            let rows = drop_before(conn, table, cutoff)?;
            more |= rows == PRUNE_ROWS;
            dropped += rows;
        }
        // NOTE: a session goes with the last of its numbers, not before
        if !more {
            dropped += conn.execute(
                "DELETE FROM sessions WHERE started_at < ?1
                    AND (ended_at < ?1
                        OR (ended_at IS NULL AND id NOT IN (SELECT session FROM event_facts)))",
                [cutoff],
            )?;
            conn.execute("DELETE FROM worktree_log WHERE gone_at < ?1", [cutoff])?;
        }
    }
    if dropped > 0 {
        info!("store: {dropped} rows past their age dropped");
    }
    // NOTE: at every pass: pages emptied by anything else, or left by an older hub, go too
    more |= give_back(conn)?;
    Ok(more)
}

/// The most pages one pass hands back (160 MiB of 8 KiB pages): moving
/// them is a write like any other, and the writer has events to store.
const GIVE_BACK_PAGES: u32 = 20_000;

/// Hands pages that deletions emptied back to the file system,
/// `GIVE_BACK_PAGES` at most.
///
/// Returns whether emptied pages are left for the next pass to hand back.
fn give_back(conn: &Connection) -> Result<bool> {
    let free = |conn: &Connection| -> Result<i64> {
        Ok(conn.pragma_query_value(None, "freelist_count", |r| r.get(0))?)
    };
    let before = free(conn)?;
    if before == 0 {
        return Ok(false);
    }
    {
        // NOTE: the pragma frees a page per row it returns: it has to be read to its end
        let mut stmt = conn.prepare(&format!("PRAGMA incremental_vacuum({GIVE_BACK_PAGES})"))?;
        let mut rows = stmt.query([])?;
        while rows.next()?.is_some() {}
    }
    let left = free(conn)?;
    // NOTE: a database made without incremental vacuum hands nothing back: no use in coming again
    Ok(left > 0 && left < before)
}

/// The database holds prompts and replies: owner-only. SQLite gives the
/// `-wal`/`-shm` files it creates the database file's mode.
pub(crate) fn make_private(path: &Path) -> Result<()> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("creating {}", path.display()))?;
    for suffix in ["", "-wal", "-shm"] {
        let file = PathBuf::from(format!("{}{suffix}", path.display()));
        if file.exists() {
            fsx::set_mode(&file, 0o600)?;
        }
    }
    Ok(())
}

text_enum! {
    /// What decided where in its workspace a session counts.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum PlacedBy {
        /// The directory it started in.
        Directory = "directory",
        /// Someone: the launch, a claim, the panel. The directory no
        /// longer counts then.
        Pinned = "pinned",
    }
}

/// Where a session counts, as its row has it. Outside every workspace all
/// of it is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Place {
    workspace: Option<Id<WorkspaceRecord>>,
    spot: Spot,
    by: Option<PlacedBy>,
}

impl Place {
    /// Where the row of `session` has it; none without a row.
    fn stored(conn: &Connection, session: &str) -> Result<Option<Self>> {
        Ok(conn
            .prepare_cached(
                "SELECT workspace_id, project_id, directory, placed_by FROM sessions WHERE id = ?1",
            )?
            .query_row([session], |r| {
                Ok(Self {
                    workspace: r.get(0)?,
                    spot: Spot {
                        project: r.get(1)?,
                        directory: r.get(2)?,
                    },
                    by: r.get(3)?,
                })
            })
            .optional()?)
    }

    /// In `workspace`, in what `name` stands for there.
    fn of(
        conn: &Connection,
        workspace: Id<WorkspaceRecord>,
        name: Option<&str>,
        pinned: bool,
    ) -> Result<Self> {
        Ok(Self {
            workspace: Some(workspace),
            spot: Spot::of(conn, workspace, name)?,
            by: Some(match pinned {
                true => PlacedBy::Pinned,
                false => PlacedBy::Directory,
            }),
        })
    }

    /// What is kept of `session` when it says it is in `workspace` and
    /// `project`: a stored workspace stays, and so does what the session
    /// counts under there, unless a project was given to it.
    fn to_store(
        conn: &Connection,
        session: &str,
        workspace: Option<&str>,
        project: &Option<String>,
        pinned: bool,
    ) -> Result<Self> {
        let stored = Self::stored(conn, session)?.unwrap_or_default();
        let workspace = match (stored.workspace, workspace) {
            (Some(_), _) if !pinned => return Ok(stored),
            (Some(is), _) => Some(is),
            // NOTE: an identifier no row holds is a workspace deleted this moment
            (None, Some(said)) => workspaces::id_of(conn, said)?,
            (None, None) => None,
        };
        match workspace {
            Some(workspace) => Self::of(conn, workspace, project.as_deref(), pinned),
            None => Ok(Self::default()),
        }
    }

    fn write(&self, conn: &Connection, session: &str) -> Result<()> {
        conn.prepare_cached(
            "UPDATE sessions SET workspace_id = ?2, project_id = ?3, directory = ?4, placed_by = ?5
                WHERE id = ?1",
        )?
        .execute(params![
            session,
            self.workspace,
            self.spot.project,
            self.spot.directory,
            self.by
        ])?;
        Ok(())
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Interactive => "interactive",
        Kind::Background => "background",
    }
}

/// The background sessions of `host` that never ended: the jobs a hub
/// restart must not lose while they sleep.
/// Every host the hub has kept, as last saved.
pub fn hosts(conn: &Connection) -> Result<Vec<HostStatus>> {
    let mut stmt = conn.prepare("SELECT name, status FROM hosts ORDER BY name")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (name, json) = row?;
        match serde_json::from_str::<HostStatus>(&json) {
            Ok(status) => out.push(status),
            Err(e) => warn!("stored host {name}: {e}"),
        }
    }
    Ok(out)
}

pub fn open_background(conn: &Connection, host: &str) -> Result<HashSet<String>> {
    conn.prepare_cached(
        "SELECT id FROM sessions WHERE host = ?1 AND kind = 'background' AND ended_at IS NULL",
    )?
    .query_map(params![host], |r| r.get(0))?
    .collect::<rusqlite::Result<_>>()
    .map_err(Into::into)
}

/// What the store kept of `session`, for the copy of it `host` holds.
///
/// Its texts, title, tasks and marks are the session's wherever it ran.
/// When it last did something and the waiting state it was left in are
/// read from what `host` wrote of it: a session resumed on another
/// machine goes on there, and this copy stays where it was.
///
/// # Errors
///
/// The database cannot be read.
pub fn restored(conn: &Connection, host: &str, session: &str) -> Result<Restored> {
    let conn = conn.unchecked_transaction()?;
    let last_text = |kind: &str| -> Result<Option<Stamped>> {
        let row = conn
            .prepare_cached(
                "SELECT ts, data FROM events WHERE session = ?1 AND kind = ?2 ORDER BY ts DESC LIMIT 1",
            )?
            .query_row(params![session, kind], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .optional()?;
        Ok(row.and_then(|(at, data)| {
            let data: Value = serde_json::from_str(&data).ok()?;
            Some(Stamped {
                at,
                text: truncate(data.get("text")?.as_str()?, PREVIEW_LEN),
            })
        }))
    };
    let (title, started_at, branch, launched, pinned, place, continues, ran_on, on, parent) = conn
        .query_row(
            "SELECT title, started_at, branch, COALESCE(launched, 0),
                    COALESCE(placed_by = 'pinned', 0), continues, model, effort, workspace, project,
                    model_id, host, parent
                FROM sessions_named WHERE id = ?1",
            [session],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, bool>(3)?,
                    r.get::<_, bool>(4)?,
                    r.get::<_, Option<String>>(8)?
                        .map(|ws| Ok::<_, rusqlite::Error>((ws, r.get::<_, Option<String>>(9)?)))
                        .transpose()?,
                    r.get::<_, Option<String>>(5)?,
                    RanOn {
                        model: r.get(6)?,
                        model_id: r.get(10)?,
                        effort: r.get(7)?,
                    },
                    r.get::<_, Option<String>>(11)?,
                    r.get::<_, Option<String>>(12)?,
                ))
            },
        )
        .optional()?
        .unwrap_or_default();
    let hooked = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM events WHERE session = ?1 AND kind != 'activity')",
        [session],
        |r| r.get(0),
    )?;
    let mut tasks = Vec::new();
    let mut called = Vec::new();
    for row in conn
        .prepare_cached(
            "SELECT ts, kind, data FROM events WHERE session = ?1
                AND kind IN ('task', 'agent_start', 'agent_told', 'subagent', 'end')
                ORDER BY ts, rowid",
        )?
        .query_map([session], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
    {
        let (ts, kind, data) = row?;
        let Ok(data) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        if kind == "task" {
            apply_task(&mut tasks, &data);
        } else {
            apply_call(&mut called, ts, &kind, &data);
        }
    }
    for agent in called.iter_mut().filter(|c| !c.ended) {
        agent.tools = conn
            .prepare_cached(
                "SELECT COUNT(*) FROM events
                    WHERE session = ?1 AND json_extract(data, '$.agent') = ?2 AND ts >= ?3
                        AND kind IN ('agent_start', 'agent_told', 'agent_tool')
                        AND kind = 'agent_tool'",
            )?
            .query_row(params![session, agent.id, agent.started_at], |r| r.get(0))?;
    }
    let now = now_ms();
    let restored = Restored {
        host: on,
        prompt: last_text("prompt")?,
        reply: last_text("reply")?,
        title,
        started_at,
        hooked,
        turn: last_turn(&conn, session)?,
        tasks,
        inbox: messages::previews(&messages::pending(&conn, session)?, PREVIEW_LEN),
        claim: claims::load(&conn, session, now)?,
        branch,
        launched,
        resolved: last_resolved(&conn, session)?,
        place,
        pinned,
        continues,
        continued_as: continued_as(&conn, session)?,
        parent,
        ran_on,
        last_event_at: last_own_event(&conn, host, session)?,
        waiting: waiting_since(&conn, host, session)?,
        called,
    };
    conn.finish()?;
    Ok(restored)
}

/// What an event says of the subagents a session had.
fn apply_call(called: &mut Vec<CalledAgent>, ts: i64, kind: &str, data: &Value) {
    if kind == "end" {
        called.iter_mut().for_each(|c| c.ended = true);
        return;
    }
    let owned = |key: &str| data[key].as_str().map(str::to_owned);
    let Some(id) = owned("agent") else { return };
    let i = called.iter().position(|c| c.id == id);
    match kind {
        "agent_start" => {
            let before = i.map(|i| called.remove(i)).unwrap_or_default();
            called.push(CalledAgent {
                id,
                agent_type: owned("agent_type").unwrap_or(before.agent_type),
                description: owned("description").or(before.description),
                by: owned("by").or(before.by),
                started_at: ts,
                ended: false,
                ..CalledAgent::default()
            });
        }
        "agent_told" if data["first"] == true => {
            if let Some(agent) = i.map(|i| &mut called[i]) {
                agent.description = owned("description").or(agent.description.take());
                agent.by = owned("by");
            }
        }
        "subagent" => {
            if let Some(i) = i {
                called[i].ended = true;
            }
        }
        _ => {}
    }
}

/// The kinds of event the hub writes by itself or for the owner (a state
/// it derived, an end it found, a mark or an answer from the panel): not
/// the session's own doing, so never when it "last did something".
const HUB_KINDS: &str =
    "'activity', 'end', 'resolved', 'answered', 'interrupted', 'continues', 'moved'";

/// When the session itself last did something on `host` that the store
/// kept: its newest event written by one of its own hooks, none without
/// one. Read from `event_facts`, which outlives the texts.
fn last_own_event(conn: &Connection, host: &str, session: &str) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT max(ts) FROM event_facts
                WHERE session = ?1 AND host = ?2 AND kind NOT IN ({HUB_KINDS})"
        ))?
        .query_row([session, host], |r| r.get(0))?)
}

/// The waiting state the transitions stored for `host`'s copy end in, and
/// its hand-over.
///
/// The state is the last transition's (`YourTurn` or `Parked`). The
/// hand-over is the first of the transitions into a waiting state since
/// the session last did anything else: a turn's end, whatever followed
/// (the parking an hour on, what a hub that came back wrote on finding
/// the session again, as hubs did until 2026-12-19).
///
/// # Returns
///
/// None when the last transition is to another state (it works, it
/// ended), or when the store has none.
fn waiting_since(conn: &Connection, host: &str, session: &str) -> Result<Option<(Activity, i64)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT ts, json_extract(data, '$.to') FROM event_facts
            WHERE session = ?1 AND host = ?2 AND kind = 'activity' ORDER BY ts DESC, event DESC",
    )?;
    let mut rows = stmt.query([session, host])?;
    let mut found = None;
    while let Some(row) = rows.next()? {
        let (ts, to): (i64, Option<String>) = (row.get(0)?, row.get(1)?);
        let to = match to.as_deref() {
            Some("your_turn") => Activity::YourTurn,
            Some("parked") => Activity::Parked,
            _ => break,
        };
        found = Some((found.map_or(to, |(last, _)| last), ts));
    }
    Ok(found)
}

/// What the store keeps of a session to name it beside another: its title
/// (its name without one) and what it last ran on. None when the store
/// never had the session.
pub fn brief(conn: &Connection, session: &str) -> Result<Option<(Option<String>, RanOn)>> {
    Ok(conn
        .prepare_cached(
            "SELECT COALESCE(NULLIF(title, ''), name), model, effort, model_id
                FROM sessions WHERE id = ?1",
        )?
        .query_row([session], |r| {
            Ok((
                r.get(0)?,
                RanOn {
                    model: r.get(1)?,
                    model_id: r.get(3)?,
                    effort: r.get(2)?,
                },
            ))
        })
        .optional()?)
}

/// The newest session that continues `session` as a copy; none for one
/// that went on by itself after its copy began.
pub fn continued_as(conn: &Connection, session: &str) -> Result<Option<String>> {
    Ok(conn
        .prepare_cached(
            "SELECT id FROM sessions s WHERE continues = ?1
                AND NOT EXISTS (SELECT 1 FROM event_facts f WHERE f.session = ?1
                    AND f.kind = 'prompt' AND f.ts > s.started_at)
                ORDER BY started_at DESC, id LIMIT 1",
        )?
        .query_row([session], |r| r.get(0))
        .optional()?)
}

/// The resolved mark the session still carries, as the reducer would
/// have it from the events: none once the owner took it back, typed on
/// or the session ended, or once its wrap-up turn ended (the hub went
/// down while closing it).
fn last_resolved(conn: &Connection, session: &str) -> Result<Option<Resolved>> {
    let Some((at, mark)) = conn
        .prepare_cached(
            "SELECT ts, data FROM events WHERE session = ?1 AND kind = 'resolved'
                ORDER BY ts DESC, rowid DESC LIMIT 1",
        )?
        .query_row([session], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })
        .optional()?
    else {
        return Ok(None);
    };
    let data = |raw: &str| serde_json::from_str::<Value>(raw).unwrap_or_default();
    if data(&mark)["keep"].as_bool() == Some(true) {
        return Ok(None);
    }
    let mut wrapping_up = false;
    let mut stmt = conn.prepare_cached(
        "SELECT kind, data FROM events WHERE session = ?1 AND ts >= ?2
            AND kind IN ('prompt', 'reply', 'error', 'end') ORDER BY ts, rowid",
    )?;
    let rows = stmt.query_map(params![session, at], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (kind, raw) = row?;
        let event = data(&raw);
        match kind.as_str() {
            "prompt"
                if event["via"] == "ccdash"
                    && event["text"].as_str().is_some_and(wrap_up::asked) =>
            {
                wrapping_up = true;
            }
            "reply" if !wrapping_up => {}
            _ => return Ok(None),
        }
    }
    Ok(Some(Resolved { at, wrapping_up }))
}

/// Places the past sessions that stand in no workspace, each by whose its
/// directory was when it began: at the hub's start, and when `workspaces`
/// has more directories. Returns how many found their place.
pub fn place_sessions(conn: &Connection, workspaces: &Workspaces) -> Result<usize> {
    let rows: Vec<(String, String, String, i64)> = conn
        .prepare("SELECT id, host, cwd, started_at FROM sessions WHERE workspace_id IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let tx = conn.unchecked_transaction()?;
    let mut placed = 0;
    for (id, host, cwd, started_at) in &rows {
        if let Some((workspace, directory)) = workspaces.locate_at(host, cwd, *started_at)
            && let Some(workspace) = workspaces::id_of(&tx, &workspace)?
        {
            Place::of(&tx, workspace, directory.as_deref(), false)?.write(&tx, id)?;
            placed += 1;
        }
    }
    tx.commit()?;
    Ok(placed)
}

/// A session the live state no longer holds, rebuilt from its row (by id
/// or unique id prefix): ended, with its last prompt, reply and turn.
pub fn ended_session(
    conn: &Connection,
    key: &str,
    workspaces: &Workspaces,
) -> Result<Option<Session>> {
    type Row = (
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        i64,
    );
    const SELECT: &str = "SELECT id, host, cwd, name, title, kind, started_at FROM sessions";
    let row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<Row> {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
        ))
    };
    let exact = conn
        .prepare_cached(&format!("{SELECT} WHERE id = ?1"))?
        .query_row([key], row)
        .optional()?;
    let found = match exact {
        Some(found) => found,
        None => {
            let rows: Vec<Row> = conn
                .prepare_cached(&format!(
                    "{SELECT} WHERE substr(id, 1, length(?1)) = ?1 LIMIT 2"
                ))?
                .query_map([key], row)?
                .collect::<rusqlite::Result<_>>()?;
            match <[Row; 1]>::try_from(rows) {
                Ok([one]) => one,
                Err(_) => return Ok(None),
            }
        }
    };
    let (id, host, cwd, name, title, kind, started_at) = found;
    let (ended_at, last_stored): (Option<i64>, Option<i64>) = conn.query_row(
        "SELECT (SELECT ended_at FROM sessions WHERE id = ?1),
                (SELECT max(ts) FROM events WHERE session = ?1)",
        [&id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let saved = restored(conn, &host, &id)?;
    let last = last_stored.unwrap_or(started_at).max(started_at);
    let (workspace, project) = match saved
        .place
        .clone()
        .or_else(|| workspaces.locate_at(&host, &cwd, started_at))
    {
        Some((ws, project)) => (Some(ws), project),
        None => (None, None),
    };
    let mut session = Session::stub(&host, &id, &cwd);
    session.kind = if kind == "background" {
        Kind::Background
    } else {
        Kind::Interactive
    };
    session.workspace = workspace;
    session.project_pinned = saved.pinned;
    session.project = project;
    session.name = name;
    session.title = title.or(saved.title);
    session.activity = Activity::Gone;
    session.activity_since = ended_at.unwrap_or(last);
    session.hooked = saved.hooked;
    session.prompt = saved.prompt;
    session.reply = saved.reply;
    session.turn = saved.turn;
    session.tasks = saved.tasks;
    session.branch = saved.branch;
    session.launched = saved.launched;
    session.continues = saved.continues;
    session.continued_as = saved.continued_as;
    session.parent = saved.parent;
    session.model = saved.ran_on.model;
    session.model_id = saved.ran_on.model_id;
    session.effort = saved.ran_on.effort;
    session.started_at = started_at;
    session.last_event_at = saved.last_event_at.unwrap_or(last);
    Ok(Some(session))
}

/// Rebuilds the progress of a session's last turn from its events.
fn last_turn(conn: &Connection, session: &str) -> Result<Option<Turn>> {
    let started_at: Option<i64> = conn.query_row(
        "SELECT max(ts) FROM events
            WHERE session = ?1 AND kind IN ('prompt', 'task_notification', 'agent_message')",
        [session],
        |r| r.get(0),
    )?;
    let Some(started_at) = started_at else {
        return Ok(None);
    };
    let mut turn = Turn {
        started_at,
        ..Turn::default()
    };
    let mut stmt = conn.prepare_cached(
        "SELECT ts, kind, data FROM events
            WHERE session = ?1 AND ts >= ?2 AND kind IN ('tool', 'subagent', 'reply', 'error')
            ORDER BY ts, rowid",
    )?;
    let rows = stmt.query_map(params![session, started_at], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
        ))
    })?;
    for row in rows {
        let (ts, kind, data) = row?;
        let data: Value = serde_json::from_str(&data).unwrap_or_default();
        match kind.as_str() {
            "tool" => turn.note_tool(
                data["name"].as_str().unwrap_or_default(),
                data["summary"].as_str().unwrap_or_default(),
                data["ok"].as_bool().unwrap_or(true),
            ),
            "subagent" => {
                let tools = data["tools"].as_u64().unwrap_or(0);
                turn.subagent_tools += u32::try_from(tools).unwrap_or(u32::MAX);
            }
            _ => turn.ended_at = Some(ts),
        }
    }
    Ok(Some(turn))
}

#[cfg(test)]
mod tests;
