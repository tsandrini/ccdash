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

use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::oneshot;
use tracing::{info, warn};
use ts_rs::TS;

use crate::{
    agent_message, claims,
    fsx::{self, ModeExt},
    knowledge, messages,
    model::{Activity, HostStatus, Kind, Resolved, Session, Stamped, Turn},
    paths, push,
    state::{PREVIEW_LEN, RanOn, Restored, StoreMsg, apply_task},
    task_notification, tokens,
    util::{now_ms, truncate},
    workspace::Workspaces,
    wrap_up,
};

/// An event's payload without the keys that hold long text (a prompt's
/// and a reply's words, a tool's output and command line), as SQL over
/// the column `$data`: what `event_facts` keeps. What counts (kinds,
/// tools, durations, outcomes) stays.
macro_rules! slim {
    ($data:literal) => {
        concat!(
            "CASE WHEN json_valid(",
            $data,
            ") THEN json_remove(",
            $data,
            ", '$.text', '$.output', '$.command', '$.description', '$.message', ",
            "'$.error', '$.reason') ELSE '{}' END"
        )
    };
}

/// Copies into `event_facts` every event: the history from before the
/// table existed.
fn fill_facts(conn: &Connection) -> Result<usize> {
    let copied = conn.execute(
        concat!(
            "INSERT INTO event_facts (ts, host, session, kind, data, event)
                SELECT ts, host, session, kind, ",
            slim!("data"),
            ", rowid FROM events ORDER BY rowid"
        ),
        [],
    )?;
    Ok(copied)
}

/// The history's tables. `event_facts` is kept in step with `events` by
/// triggers, so every way a row gets there (the writer, an import, a
/// rewrite of stored data) is covered by the database itself.
pub(crate) const SCHEMA: &str = concat!(
    "
CREATE TABLE IF NOT EXISTS events (
    ts INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT NOT NULL,
    kind TEXT NOT NULL,
    data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS events_session_ts ON events (session, ts);
CREATE INDEX IF NOT EXISTS events_ts ON events (ts);
CREATE TABLE IF NOT EXISTS samples (
    ts INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT NOT NULL,
    context_pct REAL,
    cost_usd REAL,
    five_hour REAL,
    seven_day REAL,
    model TEXT,
    lines_added INTEGER,
    lines_removed INTEGER
);
CREATE INDEX IF NOT EXISTS samples_ts ON samples (ts);
CREATE TABLE IF NOT EXISTS proc_samples (
    ts INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT NOT NULL,
    cpu_pct REAL NOT NULL,
    mem_bytes INTEGER NOT NULL,
    procs INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS proc_samples_ts ON proc_samples (ts);
CREATE INDEX IF NOT EXISTS proc_samples_session_ts ON proc_samples (session, ts);
CREATE TABLE IF NOT EXISTS telemetry (
    ts INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT NOT NULL,
    name TEXT NOT NULL,
    data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS telemetry_ts ON telemetry (ts);
CREATE TABLE IF NOT EXISTS limit_samples (
    ts INTEGER NOT NULL,
    label TEXT NOT NULL,
    used_pct REAL NOT NULL,
    resets_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS limit_samples_ts ON limit_samples (ts);
CREATE TABLE IF NOT EXISTS hosts (
    name TEXT PRIMARY KEY,
    status TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS sessions (
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL,
    cwd TEXT NOT NULL,
    name TEXT,
    title TEXT,
    kind TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    ended_at INTEGER,
    branch TEXT,
    launched INTEGER,
    cwd_key TEXT,
    workspace TEXT,
    place TEXT
);
",
    "
CREATE TABLE IF NOT EXISTS event_facts (
    ts INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT NOT NULL,
    kind TEXT NOT NULL,
    data TEXT NOT NULL,
    event INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS event_facts_session_ts ON event_facts (session, ts);
CREATE INDEX IF NOT EXISTS event_facts_ts ON event_facts (ts);
CREATE TRIGGER IF NOT EXISTS event_facts_insert AFTER INSERT ON events BEGIN
    INSERT INTO event_facts (ts, host, session, kind, data, event)
        VALUES (new.ts, new.host, new.session, new.kind, ",
    slim!("new.data"),
    ", new.rowid);
END;
CREATE TRIGGER IF NOT EXISTS event_facts_update AFTER UPDATE OF kind, data ON events BEGIN
    UPDATE event_facts SET kind = new.kind, data = ",
    slim!("new.data"),
    "
        WHERE session = old.session AND ts = old.ts AND event = old.rowid;
END;
"
);

const INSERT_SAMPLE: &str = "
INSERT INTO samples (ts, host, session, context_pct, cost_usd, five_hour, seven_day, model,
    lines_added, lines_removed)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
";

const INSERT_PROC_SAMPLE: &str = "
INSERT INTO proc_samples (ts, host, session, cpu_pct, mem_bytes, procs)
VALUES (?1, ?2, ?3, ?4, ?5, ?6)
";

/// Columns added after the first release, appended in this order.
const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("samples", "model", "TEXT"),
    ("samples", "lines_added", "INTEGER"),
    ("samples", "lines_removed", "INTEGER"),
    ("claims", "issue", "TEXT"),
    ("push_subscriptions", "token_id", "INTEGER"),
    ("sessions", "branch", "TEXT"),
    ("sessions", "launched", "INTEGER"),
    ("sessions", "project", "TEXT"),
    ("sessions", "cwd_key", "TEXT"),
    ("push_subscriptions", "categories", "TEXT"),
    ("sessions", "continues", "TEXT"),
    ("sessions", "model", "TEXT"),
    ("sessions", "effort", "TEXT"),
    ("sessions", "workspace", "TEXT"),
    ("sessions", "place", "TEXT"),
    ("ui_tokens", "show_private", "INTEGER"),
    ("ui_tokens", "reveal_until", "INTEGER"),
    ("ui_tokens", "kind", "TEXT NOT NULL DEFAULT 'device'"),
    ("ui_tokens", "preset", "TEXT DEFAULT 'owner'"),
    ("ui_tokens", "permissions", "TEXT"),
    ("ui_tokens", "workspaces", "TEXT"),
];

const UPSERT_SESSION: &str = "
INSERT INTO sessions (id, host, cwd, name, title, kind, started_at, ended_at, branch, launched,
    project, continues, model, effort, cwd_key, workspace, place)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
ON CONFLICT (id) DO UPDATE SET
    cwd = excluded.cwd,
    cwd_key = excluded.cwd_key,
    name = COALESCE(excluded.name, name),
    title = COALESCE(excluded.title, title),
    kind = excluded.kind,
    ended_at = excluded.ended_at,
    branch = COALESCE(excluded.branch, branch),
    launched = MAX(COALESCE(launched, 0), excluded.launched),
    project = excluded.project,
    continues = COALESCE(excluded.continues, continues),
    model = COALESCE(excluded.model, model),
    effort = COALESCE(excluded.effort, effort),
    workspace = COALESCE(excluded.workspace, workspace),
    place = excluded.place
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
    /// What it is part of: `texts`, `numbers`, `knowledge`, `sync` or
    /// `other`.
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
        _ => "other",
    }
}

/// When the oldest thing History and Analytics show was recorded: the
/// first event, or the first worktree where those were logged earlier.
pub fn oldest(conn: &Connection) -> Result<Option<i64>> {
    Ok(conn.query_row(
        "SELECT min(at) FROM (SELECT min(ts) AS at FROM event_facts
            UNION ALL SELECT min(first_at) FROM worktree_log)",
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

/// How long the history is kept: nothing goes by age unless one is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keep {
    /// Days everything is kept (`store.retention_days`); 0 keeps it for good.
    pub days: u32,
    /// Days the long texts are kept (`store.text_days`): prompts, replies
    /// and tool output go after them, their numbers stay. 0 keeps the
    /// texts as long as the rest.
    pub text_days: u32,
}

impl Keep {
    const DAY_MS: i64 = 86_400_000;

    /// Before when everything goes, at `now`; none when nothing does.
    fn cutoff(self, now: i64) -> Option<i64> {
        (self.days > 0).then(|| now - i64::from(self.days) * Self::DAY_MS)
    }

    /// Before when the texts go, at `now`: the shorter of the two ages.
    fn text_cutoff(self, now: i64) -> Option<i64> {
        let days = match (self.days, self.text_days) {
            (0, 0) => return None,
            (0, days) | (days, 0) => days,
            (all, texts) => all.min(texts),
        };
        Some(now - i64::from(days) * Self::DAY_MS)
    }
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

    /// Queues `msg`, which came from `host`.
    pub fn send(&self, host: &str, msg: StoreMsg) {
        let _ = self.tx.send(Job::Msg(host.to_owned(), Box::new(msg)));
    }

    /// Runs `f` on the writer connection (the one place that writes) and
    /// hands back its result; queued messages ahead of it land first.
    pub async fn exec<R, F>(&self, f: F) -> Result<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut Connection) -> R + Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        let job = Job::Exec(Box::new(move |conn| {
            let _ = tx.send(f(conn));
        }));
        self.tx.send(job).ok().context("store stopped")?;
        rx.await.context("store stopped")
    }

    pub fn reader(&self) -> Result<Connection> {
        let conn = Connection::open_with_flags(
            &self.path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(Duration::from_secs(2))?;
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
    create(&conn)?;
    Ok(conn)
}

/// Creates what is missing of the store's tables and brings the stored
/// data up to date.
fn create(conn: &Connection) -> Result<()> {
    conn.execute_batch(SCHEMA)?;
    conn.execute_batch(knowledge::SCHEMA)?;
    conn.execute_batch(push::SCHEMA)?;
    conn.execute_batch(tokens::SCHEMA)?;
    conn.execute_batch(crate::settings::SCHEMA)?;
    conn.execute_batch(messages::SCHEMA)?;
    conn.execute_batch(claims::SCHEMA)?;
    conn.execute_batch(crate::drafts::SCHEMA)?;
    conn.execute_batch(crate::attachments::SCHEMA)?;
    conn.execute_batch(crate::sync::hub::SCHEMA)?;
    conn.execute_batch(crate::workspace::hub::SCHEMA)?;
    conn.execute_batch(crate::worktrees::log::SCHEMA)?;
    conn.execute_batch(crate::hub::removals::SCHEMA)?;
    migrate(conn)?;
    rewrite(conn)
}

/// An in-memory store with every table as an open one has it (the columns
/// added since the first release too): a private chat's, and tests' of the
/// queries over it.
pub(crate) fn memory_store() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    create(&conn)?;
    Ok(conn)
}

#[cfg(test)]
pub(crate) fn memory() -> Connection {
    memory_store().expect("an in-memory store")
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

pub(crate) fn write_batch(conn: &mut Connection, batch: &[(String, StoreMsg)]) -> Result<()> {
    if batch.is_empty() {
        return Ok(());
    }
    let tx = conn.transaction()?;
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
                project,
                workspace,
                place,
                continues,
                model,
                effort,
            } => {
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
                        project,
                        continues,
                        model,
                        effort,
                        crate::workspace::path_key(cwd),
                        workspace,
                        place
                    ],
                )?;
            }
            StoreMsg::Claim { session, claim } => claims::save(&tx, session, claim.as_ref())?,
            StoreMsg::Host(status) => {
                tx.execute(UPSERT_HOST, params![host, serde_json::to_string(status)?])?;
            }
            StoreMsg::ForgetHost => {
                tx.execute("DELETE FROM hosts WHERE name = ?1", [host])?;
            }
            StoreMsg::Draft { key, text, at } => crate::drafts::put(&tx, key, text, *at)?,
            StoreMsg::DraftRemove { key } => crate::drafts::remove(&tx, key)?,
            StoreMsg::Worktrees { ts, seen } => {
                crate::worktrees::log::record(&tx, host, *ts, seen)?;
            }
        }
    }
    tx.commit()?;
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

fn migrate(conn: &Connection) -> Result<()> {
    for (table, column, kind) in ADDED_COLUMNS
        .iter()
        .chain(crate::sync::hub::ADDED_COLUMNS)
        .chain(crate::workspace::hub::ADDED_COLUMNS)
    {
        let exists: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            [table, column],
            |r| r.get(0),
        )?;
        if !exists {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
        }
    }
    Ok(())
}

/// Rewrites of stored data, each run once: `user_version` counts the done.
fn rewrite(conn: &Connection) -> Result<()> {
    let done: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if done < 1 {
        let tx = conn.unchecked_transaction()?;
        // Task notifications came in as prompts before they had a kind.
        tx.execute(
            "UPDATE events SET kind = ?1 WHERE kind = 'prompt'
                AND ltrim(json_extract(data, '$.text'), char(9, 10, 13, 32)) LIKE '<task-notification>%'",
            [task_notification::KIND],
        )?;
        tx.pragma_update(None, "user_version", 1)?;
        tx.commit()?;
    }
    if done < 2 {
        let tx = conn.unchecked_transaction()?;
        // Subagents' messages came in as prompts too.
        tx.execute(
            "UPDATE events SET kind = ?1 WHERE kind = 'prompt'
                AND ltrim(json_extract(data, '$.text'), char(9, 10, 13, 32)) LIKE '<agent-message from=%'",
            [agent_message::KIND],
        )?;
        name_agent_messages(&tx)?;
        // And Claude's text kept a notification that arrived while it wrote.
        let glued: Vec<(i64, String)> = tx
            .prepare(
                "SELECT rowid, data FROM events WHERE kind IN ('message', 'reply')
                    AND data LIKE '%</task-notification>%'",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (rowid, data) in glued {
            let Ok(mut data) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            let text = data["text"].as_str().unwrap_or_default();
            let own = task_notification::strip_trailing(text);
            if own.len() < text.len() {
                data["text"] = own.into();
                tx.execute(
                    "UPDATE events SET data = ?1 WHERE rowid = ?2",
                    params![data.to_string(), rowid],
                )?;
            }
        }
        tx.pragma_update(None, "user_version", 2)?;
        tx.commit()?;
    }
    if done < 4 {
        let tx = conn.unchecked_transaction()?;
        // Keys once lowered ASCII letters only; all are filled in again below.
        tx.execute(
            "UPDATE sessions SET cwd_key = NULL WHERE cwd_key IS NOT NULL",
            [],
        )?;
        tx.pragma_update(None, "user_version", 4)?;
        tx.commit()?;
    }
    if done < 5 {
        let tx = conn.unchecked_transaction()?;
        // The numbers of every event, apart from its texts.
        tx.execute("DELETE FROM event_facts", [])?;
        let copied = fill_facts(&tx)?;
        if copied > 0 {
            info!("store: the numbers of {copied} events copied apart from their texts");
        }
        tx.pragma_update(None, "user_version", 5)?;
        tx.commit()?;
    }
    // NOTE: at every open (an import or an older hub writes none), in one transaction
    let tx = conn.unchecked_transaction()?;
    fill_cwd_keys(&tx)?;
    tx.commit()?;
    Ok(())
}

/// Gives sessions without a `cwd_key` theirs ([`crate::workspace::path_key`]).
/// Run it in a transaction: outside one each session is a commit of its own.
pub fn fill_cwd_keys(conn: &Connection) -> Result<()> {
    let cwds: Vec<(String, String)> = conn
        .prepare("SELECT id, cwd FROM sessions WHERE cwd_key IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut update = conn.prepare("UPDATE sessions SET cwd_key = ?1 WHERE id = ?2")?;
    for (id, cwd) in cwds {
        update.execute(params![crate::workspace::path_key(&cwd), id])?;
    }
    Ok(())
}

/// Names the subagent messages recorded before the hub named them on
/// arrival: by a task notification carrying the sender's id, else (a
/// report) by the one subagent stop recorded within 50 ms after it.
fn name_agent_messages(tx: &rusqlite::Transaction) -> Result<()> {
    let unnamed: Vec<(i64, i64, String, String)> = tx
        .prepare(
            "SELECT rowid, ts, session, data FROM events
                WHERE kind = 'agent_message' AND json_extract(data, '$.name') IS NULL",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (rowid, ts, session, data) in unnamed {
        let Ok(mut data) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        let text = data["text"].as_str().unwrap_or_default();
        let Some(message) = agent_message::parse(text, None, None) else {
            continue;
        };
        let noted: Option<String> = tx
            .query_row(
                "SELECT json_extract(data, '$.text') FROM events
                    WHERE session = ?1 AND kind = 'task_notification'
                        AND instr(data, '<task-id>' || ?2 || '</task-id>') > 0 LIMIT 1",
                params![session, message.from],
                |r| r.get(0),
            )
            .optional()?;
        let mut found = noted
            .as_deref()
            .and_then(task_notification::parse)
            .filter(|n| n.source == "agent")
            .and_then(|n| n.name)
            .map(|name| (name, None));
        if found.is_none() && message.hand_back {
            let stops: Vec<(Option<String>, Option<String>)> = tx
                .prepare_cached(
                    "SELECT json_extract(data, '$.description'), json_extract(data, '$.agent_type')
                        FROM events WHERE session = ?1 AND kind = 'subagent'
                            AND ts BETWEEN ?2 AND ?2 + 50",
                )?
                .query_map(params![session, ts], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            if let [(Some(name), agent_type)] = stops.as_slice() {
                found = Some((name.clone(), agent_type.clone()));
            }
        }
        if let Some((name, agent_type)) = found {
            data["name"] = name.into();
            if agent_type.is_some() {
                data["agent_type"] = agent_type.into();
            }
            tx.execute(
                "UPDATE events SET data = ?1 WHERE rowid = ?2",
                params![data.to_string(), rowid],
            )?;
        }
    }
    Ok(())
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

pub fn restored(conn: &Connection, session: &str) -> Result<Restored> {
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
    let (title, started_at, branch, launched, project, continues, ran_on) = conn
        .query_row(
            "SELECT title, started_at, branch, COALESCE(launched, 0), project, continues,
                    model, effort
                FROM sessions WHERE id = ?1",
            [session],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, bool>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    RanOn {
                        model: r.get(6)?,
                        effort: r.get(7)?,
                    },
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
    for data in conn
        .prepare_cached(
            "SELECT data FROM events WHERE session = ?1 AND kind = 'task' ORDER BY ts, rowid",
        )?
        .query_map([session], |r| r.get::<_, String>(0))?
    {
        if let Ok(delta) = serde_json::from_str::<Value>(&data?) {
            apply_task(&mut tasks, &delta);
        }
    }
    let now = now_ms();
    let restored = Restored {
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
        project,
        continues,
        continued_as: continued_as(&conn, session)?,
        ran_on,
    };
    conn.finish()?;
    Ok(restored)
}

/// What the store keeps of a session to name it beside another: its title
/// (its name without one) and what it last ran on. None when the store
/// never had the session.
pub fn brief(conn: &Connection, session: &str) -> Result<Option<(Option<String>, RanOn)>> {
    Ok(conn
        .prepare_cached(
            "SELECT COALESCE(NULLIF(title, ''), name), model, effort FROM sessions WHERE id = ?1",
        )?
        .query_row([session], |r| {
            Ok((
                r.get(0)?,
                RanOn {
                    model: r.get(1)?,
                    effort: r.get(2)?,
                },
            ))
        })
        .optional()?)
}

/// The newest session that continues `session` as a copy.
pub fn continued_as(conn: &Connection, session: &str) -> Result<Option<String>> {
    Ok(conn
        .prepare_cached(
            "SELECT id FROM sessions WHERE continues = ?1 ORDER BY started_at DESC, id LIMIT 1",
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

/// Places the sessions stored before their workspace and project were
/// (`workspace`, `place`): the pinned project, else the directory's. A
/// session outside every workspace gets an empty workspace, so it is read
/// once. Returns how many rows were placed.
pub fn place_sessions(
    conn: &Connection,
    workspaces: &crate::workspace::Workspaces,
) -> Result<usize> {
    let rows: Vec<(String, String, Option<String>)> = conn
        .prepare("SELECT id, cwd, project FROM sessions WHERE workspace IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let tx = conn.unchecked_transaction()?;
    for (id, cwd, pinned) in &rows {
        let (workspace, place) = match workspaces.locate(cwd) {
            Some((ws, dir)) => (ws, pinned.clone().or(dir)),
            None => (String::new(), None),
        };
        tx.execute(
            "UPDATE sessions SET workspace = ?2, place = ?3 WHERE id = ?1",
            params![id, workspace, place],
        )?;
    }
    tx.commit()?;
    Ok(rows.len())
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
    let (ended_at, last_event_at): (Option<i64>, Option<i64>) = conn.query_row(
        "SELECT (SELECT ended_at FROM sessions WHERE id = ?1),
                (SELECT max(ts) FROM events WHERE session = ?1)",
        [&id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let saved = restored(conn, &id)?;
    let last = last_event_at.unwrap_or(started_at).max(started_at);
    let (workspace, project) = match workspaces.locate(&cwd) {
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
    session.project_pinned = saved.project.is_some();
    session.project = saved.project.clone().or(project);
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
    session.model = saved.ran_on.model;
    session.effort = saved.ran_on.effort;
    session.started_at = started_at;
    session.last_event_at = last;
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
mod tests {
    use super::*;
    use crate::model::TaskStatus;
    use serde_json::json;

    #[test]
    fn a_resolved_mark_survives_a_restart_until_its_wrap_up_ends() {
        let dir = std::env::temp_dir().join(format!("ccdash-resolved-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let conn = open_writer(&dir.join("t.db")).unwrap();
        let add = |ts: i64, session: &str, kind: &str, data: Value| {
            conn.execute(
                "INSERT INTO events VALUES (?1, 'h', ?2, ?3, ?4)",
                params![ts, session, kind, data.to_string()],
            )
            .unwrap();
        };
        let mark = json!({ "keep": false });
        let wrap = json!({ "text": wrap_up::PROMPT, "via": "ccdash" });
        let reply = json!({ "text": "done" });
        for s in ["asked", "wrapping", "wrapped", "typed", "kept", "ended"] {
            add(1, s, "resolved", mark.clone());
        }
        add(2, "wrapping", "reply", reply.clone());
        add(3, "wrapping", "prompt", wrap.clone());
        add(2, "wrapped", "prompt", wrap);
        add(3, "wrapped", "reply", reply);
        add(2, "typed", "prompt", json!({ "text": "one more" }));
        add(2, "kept", "resolved", json!({ "keep": true }));
        add(2, "ended", "end", json!({ "reason": "other" }));
        let at = |s: &str| last_resolved(&conn, s).unwrap();
        assert_eq!(
            at("asked"),
            Some(Resolved {
                at: 1,
                wrapping_up: false
            })
        );
        assert_eq!(
            at("wrapping"),
            Some(Resolved {
                at: 1,
                wrapping_up: true
            })
        );
        for s in ["wrapped", "typed", "kept", "ended", "never"] {
            assert_eq!(at(s), None, "{s}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn notifications_and_subagent_messages_stored_as_prompts_get_their_kind_once() {
        let dir = std::env::temp_dir().join(format!("ccdash-rewrite-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("t.db");
        let conn = open_writer(&path).unwrap();
        for text in [
            "\n<task-notification>\n<summary>x</summary>",
            "fix <task-notification> parsing",
            "<agent-message from=\"a1\">\nW1 request\n</agent-message>",
            "<agent-message from=\"a2\">\n[Subagent hand-back] The report follows:\n  done\n</agent-message>",
        ] {
            conn.execute(
                "INSERT INTO events VALUES (1, 'h', 's', 'prompt', ?1)",
                [json!({ "text": text }).to_string()],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO events VALUES (1, 'h', 's', 'subagent', ?1)",
            [json!({ "description": "Map it", "agent_type": "Explore" }).to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO events VALUES (1, 'h', 's', 'task_notification', ?1)",
            [json!({ "text": "<task-notification>\n<task-id>a1</task-id>\n<summary>Agent \"Port W1\" finished</summary>\n</task-notification>" }).to_string()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO events VALUES (2, 'h', 's', 'reply', ?1)",
            [
                json!({ "text": "Running.\n\n<task-notification>\n</task-notification>" })
                    .to_string(),
            ],
        )
        .unwrap();
        conn.execute(
            r"INSERT INTO sessions (id, host, cwd, kind, started_at) VALUES ('w', 'h', 'C:\Users\U\w', 'interactive', 0)",
            [],
        )
        .unwrap();
        conn.pragma_update(None, "user_version", 0).unwrap();
        drop(conn);

        let conn = open_writer(&path).unwrap();
        let key: String = conn
            .query_row("SELECT cwd_key FROM sessions WHERE id = 'w'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(key, "c:/users/u/w");
        let kinds: Vec<String> = conn
            .prepare("SELECT kind FROM events ORDER BY rowid")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            kinds,
            [
                task_notification::KIND,
                "prompt",
                agent_message::KIND,
                agent_message::KIND,
                "subagent",
                task_notification::KIND,
                "reply"
            ]
        );
        let names: Vec<(Option<String>, Option<String>)> = conn
            .prepare(
                "SELECT json_extract(data, '$.name'), json_extract(data, '$.agent_type') FROM events
                    WHERE kind = 'agent_message' ORDER BY rowid",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            names,
            [
                (Some("Port W1".into()), None),
                (Some("Map it".into()), Some("Explore".into()))
            ]
        );
        let reply: String = conn
            .query_row(
                "SELECT json_extract(data, '$.text') FROM events WHERE kind = 'reply'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(reply, "Running.");
        let done: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(done, 5);
        // the numbers followed every rewrite, and hold no text
        let facts: Vec<(String, String)> = conn
            .prepare("SELECT kind, data FROM event_facts ORDER BY event")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let fact_kinds: Vec<&str> = facts.iter().map(|(kind, _)| kind.as_str()).collect();
        assert_eq!(fact_kinds, kinds);
        assert!(
            facts.iter().all(|(_, data)| !data.contains("text")),
            "{facts:?}"
        );
        assert!(facts[4].1.contains("Explore"), "{facts:?}");
        drop(conn);

        // opened again: nothing is copied twice
        let conn = open_writer(&path).unwrap();
        let rows: i64 = conn
            .query_row("SELECT count(*) FROM event_facts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 7);
        drop(conn);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_event_is_kept_whole_and_without_its_texts() {
        let conn = memory();
        let output = "x".repeat(5000);
        conn.execute(
            "INSERT INTO events VALUES (10, 'h', 's', 'tool', ?1)",
            [
                json!({ "name": "Bash", "summary": "cargo test", "ms": 1200, "ok": false,
                "command": "cargo test --all", "output": output })
                .to_string(),
            ],
        )
        .unwrap();
        // NOTE: what is no JSON must not stop the event from being stored
        conn.execute(
            "INSERT INTO events VALUES (11, 'h', 's', 'prompt', 'not json')",
            [],
        )
        .unwrap();
        let facts: Vec<(i64, String, String)> = conn
            .prepare("SELECT ts, kind, data FROM event_facts ORDER BY ts")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(facts.len(), 2);
        let tool: Value = serde_json::from_str(&facts[0].2).unwrap();
        assert_eq!(
            tool,
            json!({ "name": "Bash", "summary": "cargo test", "ms": 1200, "ok": false })
        );
        assert_eq!((facts[1].1.as_str(), facts[1].2.as_str()), ("prompt", "{}"));
        let whole: String = conn
            .query_row("SELECT data FROM events WHERE ts = 10", [], |r| r.get(0))
            .unwrap();
        assert!(whole.len() > 5000);
    }

    #[test]
    fn a_first_large_clean_up_goes_in_passes() {
        let conn = memory();
        let now = 1_000 * 86_400_000;
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..=PRUNE_ROWS {
            tx.execute(
                "INSERT INTO samples (ts, host, session, cost_usd) VALUES (?1, 'h', 's', 1.0)",
                [i64::try_from(i).unwrap()],
            )
            .unwrap();
        }
        tx.execute(
            "INSERT INTO sessions (id, host, cwd, kind, started_at, ended_at)
                VALUES ('s', 'h', '/w', 'interactive', 0, 1)",
            [],
        )
        .unwrap();
        tx.commit().unwrap();
        let keep = Keep {
            days: 30,
            text_days: 0,
        };
        let left = |conn: &Connection| -> (i64, i64) {
            (
                conn.query_row("SELECT count(*) FROM samples", [], |r| r.get(0))
                    .unwrap(),
                conn.query_row("SELECT count(*) FROM sessions", [], |r| r.get(0))
                    .unwrap(),
            )
        };
        // the oldest first; the session waits for the last of its numbers
        assert!(prune(&conn, keep, now).unwrap(), "more is left");
        assert_eq!(left(&conn), (1, 1));
        assert!(!prune(&conn, keep, now).unwrap());
        assert_eq!(left(&conn), (0, 0));
    }

    #[test]
    fn what_is_dropped_makes_the_file_smaller() {
        let dir = std::env::temp_dir().join(format!("ccdash-shrink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("t.db");
        let conn = open_writer(&path).unwrap();
        let now = 1_000 * 86_400_000;
        let text = json!({ "text": "x".repeat(4000) }).to_string();
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..2000 {
            tx.execute(
                "INSERT INTO events VALUES (?1, 'h', 's', 'reply', ?2)",
                params![i, text],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        let pages = |conn: &Connection| -> i64 {
            conn.pragma_query_value(None, "page_count", |r| r.get(0))
                .unwrap()
        };
        let full = pages(&conn);
        let keep = Keep {
            days: 0,
            text_days: 30,
        };
        while prune(&conn, keep, now).unwrap() {}
        let free: i64 = conn
            .pragma_query_value(None, "freelist_count", |r| r.get(0))
            .unwrap();
        assert_eq!(free, 0, "every emptied page went back");
        assert!(
            pages(&conn) < full / 4,
            "{} of {full} pages left",
            pages(&conn)
        );
        drop(conn);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nothing_goes_by_age_unless_an_age_is_set() {
        const DAY: i64 = 86_400_000;
        let now = 1_000 * DAY;
        let filled = || {
            let conn = memory();
            for (ts, session) in [
                (now - 400 * DAY, "old"),
                (now - 40 * DAY, "mid"),
                (now - DAY, "new"),
            ] {
                conn.execute(
                    "INSERT INTO events VALUES (?1, 'h', ?2, 'reply', '{\"text\":\"words\"}')",
                    params![ts, session],
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO samples (ts, host, session, cost_usd) VALUES (?1, 'h', ?2, 1.0)",
                    params![ts, session],
                )
                .unwrap();
                conn.execute(
                    "INSERT INTO sessions (id, host, cwd, kind, started_at, ended_at)
                        VALUES (?1, 'h', '/w', 'interactive', ?2, ?2)",
                    params![session, ts],
                )
                .unwrap();
            }
            conn
        };
        let counts = |conn: &Connection| {
            ["events", "event_facts", "samples", "sessions"].map(|table| {
                conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                    r.get::<_, i64>(0)
                })
                .unwrap()
            })
        };

        let conn = filled();
        prune(&conn, Keep::default(), now).unwrap();
        assert_eq!(counts(&conn), [3, 3, 3, 3], "the default keeps everything");

        // the texts get an age: the words go, the numbers and the sessions stay
        let conn = filled();
        prune(
            &conn,
            Keep {
                days: 0,
                text_days: 30,
            },
            now,
        )
        .unwrap();
        assert_eq!(counts(&conn), [1, 3, 3, 3]);

        // everything gets one, the texts a shorter one
        let conn = filled();
        prune(
            &conn,
            Keep {
                days: 365,
                text_days: 30,
            },
            now,
        )
        .unwrap();
        assert_eq!(counts(&conn), [1, 2, 2, 2]);

        // an age for everything alone covers the texts too
        let conn = filled();
        prune(
            &conn,
            Keep {
                days: 30,
                text_days: 0,
            },
            now,
        )
        .unwrap();
        assert_eq!(counts(&conn), [1, 1, 1, 1]);
        let conn = filled();
        prune(
            &conn,
            Keep {
                days: 30,
                text_days: 365,
            },
            now,
        )
        .unwrap();
        assert_eq!(counts(&conn), [1, 1, 1, 1], "texts never outlive the rest");
    }

    #[test]
    fn writes_and_restores() {
        let dir = std::env::temp_dir().join(format!("ccdash-store-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
        let t = now_ms();
        store.send(
            "testhost",
            StoreMsg::Session {
                id: "s1".into(),
                cwd: "/w".into(),
                name: None,
                title: Some("Fix it".into()),
                kind: Kind::Interactive,
                started_at: t,
                ended_at: None,
                branch: Some("main".into()),
                launched: true,
                project: Some("q".into()),
                workspace: Some("w".into()),
                place: Some("q".into()),
                continues: Some("s0".into()),
                model: Some("Opus 5.5".into()),
                effort: None,
            },
        );
        store.send(
            "testhost",
            StoreMsg::Session {
                id: "s1".into(),
                cwd: "/w/p".into(),
                name: None,
                title: None,
                kind: Kind::Background,
                started_at: t,
                ended_at: Some(t + 9),
                branch: None,
                launched: false,
                project: Some("q".into()),
                workspace: Some("w".into()),
                place: Some("q".into()),
                continues: None,
                model: None,
                effort: Some("xhigh".into()),
            },
        );
        for (dt, kind, data) in [
            (1, "prompt", json!({ "text": "first" })),
            (2, "reply", json!({ "text": "done" })),
            (3, "prompt", json!({ "text": "second" })),
            (
                4,
                "tool",
                json!({ "name": "Edit", "summary": "a.rs", "ok": true }),
            ),
            (
                5,
                "task",
                json!({ "id": "1", "subject": "Ship", "status": "pending" }),
            ),
            (
                6,
                "task",
                json!({ "id": "2", "subject": "Test", "status": "pending" }),
            ),
            (
                7,
                "task",
                json!({ "id": "1", "subject": "Ship", "status": "completed" }),
            ),
            (
                8,
                "task",
                json!({ "id": "2", "subject": "Test", "status": "deleted" }),
            ),
        ] {
            store.send(
                "testhost",
                StoreMsg::Event {
                    ts: t + dt,
                    session: "s1".into(),
                    kind,
                    data,
                },
            );
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.join("t.db")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let reader = store.reader().unwrap();
        let page_size: i64 = reader
            .pragma_query_value(None, "page_size", |r| r.get(0))
            .unwrap();
        assert_eq!(page_size, 8192);
        let host: String = {
            let mut host = String::new();
            for _ in 0..100 {
                if let Ok(h) =
                    reader.query_row("SELECT host FROM sessions WHERE id = 's1'", [], |r| {
                        r.get(0)
                    })
                {
                    host = h;
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            host
        };
        assert_eq!(host, "testhost");
        let mut saved = Restored::default();
        for _ in 0..100 {
            saved = restored(&reader, "s1").unwrap();
            if saved.title.is_some()
                && saved.tasks.len() == 1
                && saved.tasks[0].status == TaskStatus::Completed
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            saved.prompt,
            Some(Stamped {
                at: t + 3,
                text: "second".into()
            })
        );
        assert_eq!(saved.reply.as_ref().unwrap().text, "done");
        assert_eq!(saved.title.as_deref(), Some("Fix it"));
        assert!(saved.hooked);
        let turn = saved.turn.unwrap();
        assert_eq!(
            (turn.started_at, turn.tools, turn.ended_at),
            (t + 3, 1, None)
        );
        assert_eq!(turn.files, ["a.rs"]);
        assert_eq!(saved.tasks[0].subject, "Ship");
        assert_eq!(saved.branch.as_deref(), Some("main"));
        assert!(saved.launched);
        assert_eq!(saved.project.as_deref(), Some("q"));
        assert_eq!(
            saved.continues.as_deref(),
            Some("s0"),
            "a later row without the link leaves it"
        );
        assert_eq!(saved.continued_as, None);
        assert_eq!(
            saved.ran_on,
            RanOn {
                model: Some("Opus 5.5".into()),
                effort: Some("xhigh".into()),
            },
            "each as last known"
        );
        assert_eq!(
            brief(&reader, "s1").unwrap(),
            Some((Some("Fix it".into()), saved.ran_on.clone()))
        );
        assert_eq!(brief(&reader, "s0").unwrap(), None);
        assert_eq!(continued_as(&reader, "s0").unwrap().as_deref(), Some("s1"));

        let workspaces = Workspaces::new(&["/w".into()], "/home");
        let ended = ended_session(&reader, "s", &workspaces).unwrap().unwrap();
        assert_eq!(ended.activity, Activity::Gone);
        assert_eq!(
            (ended.kind, ended.activity_since),
            (Kind::Background, t + 9)
        );
        assert_eq!(ended.title.as_deref(), Some("Fix it"));
        assert_eq!(
            ended.project.as_deref(),
            Some("q"),
            "the pinned project, not the directory's"
        );
        assert!(ended.project_pinned);
        assert_eq!(ended.prompt.unwrap().text, "second");
        assert!(ended.launched);
        assert_eq!(ended.continues.as_deref(), Some("s0"));
        assert_eq!(
            (ended.model.as_deref(), ended.effort.as_deref()),
            (Some("Opus 5.5"), Some("xhigh"))
        );
        assert!(ended_session(&reader, "x", &workspaces).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
