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
mod tests {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn
    }

    fn seen(name: &str, files: u32, ahead: u32, sessions: &[&str]) -> Seen {
        Seen {
            path: format!("/w/app/.claude/worktrees/{name}"),
            workspace: "w".into(),
            project: Some("app".into()),
            name: name.into(),
            branch: Some(name.into()),
            files,
            ahead,
            made_by: None,
            made_at: None,
            sessions: sessions.iter().map(|s| (*s).to_owned()).collect(),
            travels: false,
        }
    }

    type Row = (String, i64, bool, Option<i64>, u32, u32, u32, String);

    fn rows(conn: &Connection) -> Vec<Row> {
        conn.prepare(
            "SELECT name, first_at, known_start, gone_at, peak_files, peak_ahead, last_files,
                    sessions FROM worktree_log ORDER BY rowid",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    #[test]
    fn a_life_is_followed_from_the_first_report_to_the_last() {
        let conn = db();
        // what is there at a machine's first report was made before
        record(&conn, "navi", 1_000, &[seen("old", 2, 0, &[])]).unwrap();
        // a new one, worked in, committed, merged, removed
        record(
            &conn,
            "navi",
            2_000,
            &[seen("old", 2, 0, &[]), seen("fix", 0, 0, &["s1"])],
        )
        .unwrap();
        record(
            &conn,
            "navi",
            3_000,
            &[seen("old", 2, 0, &[]), seen("fix", 5, 0, &["s1"])],
        )
        .unwrap();
        record(
            &conn,
            "navi",
            4_000,
            &[seen("old", 2, 0, &[]), seen("fix", 0, 1, &["s2"])],
        )
        .unwrap();
        record(
            &conn,
            "navi",
            5_000,
            &[seen("old", 2, 0, &[]), seen("fix", 0, 0, &[])],
        )
        .unwrap();
        record(&conn, "navi", 6_000, &[seen("old", 2, 0, &[])]).unwrap();
        assert_eq!(
            rows(&conn),
            [
                ("old".into(), 1_000, false, None, 2, 0, 2, "[]".into()),
                (
                    "fix".into(),
                    2_000,
                    true,
                    Some(6_000),
                    5,
                    1,
                    0,
                    r#"["s1","s2"]"#.into()
                ),
            ]
        );
    }

    #[test]
    fn a_report_that_changes_nothing_writes_nothing() {
        let conn = db();
        record(&conn, "navi", 1_000, &[seen("fix", 3, 0, &["s1"])]).unwrap();
        let before = conn.total_changes();
        record(&conn, "navi", 2_000, &[seen("fix", 3, 0, &["s1"])]).unwrap();
        // a session that is no longer seen in it stays on its row
        record(&conn, "navi", 3_000, &[seen("fix", 3, 0, &[])]).unwrap();
        assert_eq!(conn.total_changes(), before);
    }

    #[test]
    fn one_missing_for_a_moment_is_the_same_one_and_machines_are_apart() {
        let conn = db();
        // a machine with none at its first report: what comes later is new
        record(&conn, "navi", 0, &[]).unwrap();
        record(&conn, "navi", 100, &[seen("by-hand", 0, 0, &[])]).unwrap();
        record(&conn, "navi", 200, &[]).unwrap();
        assert!(rows(&conn)[0].2, "made after the log began");
        conn.execute("DELETE FROM worktree_log", []).unwrap();
        let made = Seen {
            made_by: Some("s9".into()),
            made_at: Some(500),
            ..seen("fix", 1, 0, &[])
        };
        record(&conn, "navi", 1_000, std::slice::from_ref(&made)).unwrap();
        // a scan that found nothing, then the worktree again
        record(&conn, "navi", 2_000, &[]).unwrap();
        record(&conn, "navi", 3_000, std::slice::from_ref(&made)).unwrap();
        // the same path on another machine is that machine's own
        record(&conn, "flat", 3_500, std::slice::from_ref(&made)).unwrap();
        let all = rows(&conn);
        assert_eq!(all.len(), 2, "{all:?}");
        // made when its maker said, by the session that made it
        assert_eq!(
            all[0],
            ("fix".into(), 500, true, None, 1, 0, 1, r#"["s9"]"#.into())
        );
        // gone for longer than a moment, a worktree of that name is a new one
        record(&conn, "navi", 4_000, &[]).unwrap();
        record(
            &conn,
            "navi",
            4_000 + SAME_WITHIN_MS + 1,
            &[seen("fix", 0, 0, &[])],
        )
        .unwrap();
        assert_eq!(rows(&conn).len(), 3);
    }
}
