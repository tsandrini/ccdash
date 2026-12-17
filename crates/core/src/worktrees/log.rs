//! The worktrees over time: a row for every life of a worktree on a
//! machine, from when it was made (or first reported) to when a report no
//! longer listed it, with the most work it held and the sessions seen in
//! it. The machines report what they have now ([`super::Worktree`]); this
//! is what the hub remembers of it, for Analytics.
//!
//! A row is written when something about a worktree changes, not at every
//! report: reports come every half minute while a session works.

use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS worktree_log (
    host TEXT NOT NULL,
    path TEXT NOT NULL,
    workspace TEXT NOT NULL,
    project TEXT,
    name TEXT NOT NULL,
    branch TEXT,
    first_at INTEGER NOT NULL,
    known_start INTEGER NOT NULL,
    last_at INTEGER NOT NULL,
    gone_at INTEGER,
    made_by TEXT,
    travels INTEGER NOT NULL DEFAULT 0,
    peak_files INTEGER NOT NULL DEFAULT 0,
    peak_ahead INTEGER NOT NULL DEFAULT 0,
    last_files INTEGER NOT NULL DEFAULT 0,
    last_ahead INTEGER NOT NULL DEFAULT 0,
    sessions TEXT NOT NULL DEFAULT '[]'
);
CREATE INDEX IF NOT EXISTS worktree_log_first ON worktree_log (first_at);
CREATE INDEX IF NOT EXISTS worktree_log_host_path ON worktree_log (host, path, gone_at);
CREATE TABLE IF NOT EXISTS worktree_log_hosts (
    host TEXT PRIMARY KEY,
    since INTEGER NOT NULL
);
";

/// A worktree that is listed again this soon after it went missing from a
/// report is the same one (a scan that failed, a machine that restarted),
/// not a new one.
const SAME_WITHIN_MS: i64 = 10 * 60_000;

/// A worktree as a machine's report shows it, with what the hub adds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub path: String,
    pub workspace: String,
    pub project: Option<String>,
    pub name: String,
    pub branch: Option<String>,
    /// Files with uncommitted changes and files git does not track yet.
    pub files: u32,
    /// Commits the base checkout lacks.
    pub ahead: u32,
    pub made_by: Option<String>,
    pub made_at: Option<i64>,
    /// The sessions seen working in it now.
    pub sessions: Vec<String>,
    /// It travels between the machines.
    pub travels: bool,
}

/// An open row as stored.
struct Open {
    rowid: i64,
    branch: Option<String>,
    travels: bool,
    peak_files: u32,
    peak_ahead: u32,
    last_files: u32,
    last_ahead: u32,
    sessions: BTreeSet<String>,
}

/// Takes a machine's report at `ts` into the log: new worktrees start a
/// row, the ones no longer listed end theirs, and a listed one's row
/// follows what changed about it.
pub fn record(conn: &Connection, host: &str, ts: i64, seen: &[Seen]) -> Result<()> {
    // NOTE: what a machine has at its first report was made before the log began
    let first_report = conn.execute(
        "INSERT OR IGNORE INTO worktree_log_hosts (host, since) VALUES (?1, ?2)",
        params![host, ts],
    )? == 1;
    let mut open: HashMap<String, Open> = HashMap::new();
    {
        let mut stmt = conn.prepare_cached(
            "SELECT rowid, path, branch, travels, peak_files, peak_ahead, last_files, last_ahead,
                    sessions
                FROM worktree_log WHERE host = ?1 AND gone_at IS NULL",
        )?;
        let rows = stmt.query_map([host], |r| {
            Ok((
                r.get::<_, String>(1)?,
                Open {
                    rowid: r.get(0)?,
                    branch: r.get(2)?,
                    travels: r.get(3)?,
                    peak_files: r.get(4)?,
                    peak_ahead: r.get(5)?,
                    last_files: r.get(6)?,
                    last_ahead: r.get(7)?,
                    sessions: serde_json::from_str(&r.get::<_, String>(8)?).unwrap_or_default(),
                },
            ))
        })?;
        for row in rows {
            let (path, row) = row?;
            open.insert(path, row);
        }
    }

    for w in seen {
        let Some(row) = open.remove(&w.path) else {
            start(conn, host, ts, w, first_report)?;
            continue;
        };
        let mut sessions = row.sessions.clone();
        sessions.extend(w.sessions.iter().cloned());
        let peak_files = row.peak_files.max(w.files);
        let peak_ahead = row.peak_ahead.max(w.ahead);
        let same = row.branch == w.branch
            && row.travels == w.travels
            && row.peak_files == peak_files
            && row.peak_ahead == peak_ahead
            && row.last_files == w.files
            && row.last_ahead == w.ahead
            && row.sessions == sessions;
        if same {
            continue;
        }
        conn.execute(
            "UPDATE worktree_log SET branch = ?2, travels = ?3, peak_files = ?4, peak_ahead = ?5,
                    last_files = ?6, last_ahead = ?7, sessions = ?8, last_at = ?9
                WHERE rowid = ?1",
            params![
                row.rowid,
                w.branch,
                w.travels,
                peak_files,
                peak_ahead,
                w.files,
                w.ahead,
                serde_json::to_string(&sessions)?,
                ts
            ],
        )?;
    }
    for row in open.into_values() {
        conn.execute(
            "UPDATE worktree_log SET gone_at = ?2 WHERE rowid = ?1",
            params![row.rowid, ts],
        )?;
    }
    Ok(())
}

/// A row for a worktree that had none open: a new one, or the one that
/// went missing a moment ago.
fn start(conn: &Connection, host: &str, ts: i64, w: &Seen, first_report: bool) -> Result<()> {
    let back: Option<i64> = conn
        .query_row(
            "SELECT rowid FROM worktree_log
                WHERE host = ?1 AND path = ?2 AND gone_at >= ?3 ORDER BY gone_at DESC LIMIT 1",
            params![host, w.path, ts - SAME_WITHIN_MS],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(rowid) = back {
        conn.execute(
            "UPDATE worktree_log SET gone_at = NULL, last_at = ?2 WHERE rowid = ?1",
            params![rowid, ts],
        )?;
        return Ok(());
    }
    let sessions: BTreeSet<&String> = w.sessions.iter().chain(&w.made_by).collect();
    conn.execute(
        "INSERT INTO worktree_log (host, path, workspace, project, name, branch, first_at,
                known_start, last_at, made_by, travels, peak_files, peak_ahead, last_files,
                last_ahead, sessions)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?12, ?13, ?14)",
        params![
            host,
            w.path,
            w.workspace,
            w.project,
            w.name,
            w.branch,
            w.made_at.unwrap_or(ts).min(ts),
            w.made_at.is_some() || !first_report,
            ts,
            w.made_by,
            w.travels,
            w.files,
            w.ahead,
            serde_json::to_string(&sessions)?,
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
