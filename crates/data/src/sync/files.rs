//! The index of the files of Claude Code's the hub keeps copies of, and
//! what they take. The files themselves are the hub crate's (its `Tree`):
//! a row says what is whole on the disk.
//!
//! Every write has a version, counted over all files: the machines ask for
//! what came after the last one they have ([`changes`]), so one is never
//! given twice, whatever is deleted.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use super::{Changes, Row, StatGroup, StatSession, StatSize, SyncStats, dir_name, session_of};
use crate::{
    db::Id,
    hub::machines::{self, MachineRecord},
    nested, record,
};

record! {
    /// A file, told by its path; a [`Row`] is what travels of it.
    #[derive(Debug, Clone)]
    pub struct FileRecord in "sync_files" [id] {
        pub id: Id<FileRecord>,
        /// Relative to the Claude config dir.
        pub path: String,
        pub size: i64,
        /// Of its last write.
        pub version: i64,
        /// The version of its last write that was no append.
        pub base: i64,
        /// The one that wrote last.
        pub machine_id: Id<MachineRecord>,
        /// The session its path names. No reference: a file outlives the
        /// session's row.
        pub session_uuid: Option<String>,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

record! {
    /// The last version given to a file.
    #[derive(Debug, Clone)]
    pub struct CounterRecord in "sync_counter" [id] {
        /// Always 1.
        pub id: Id<CounterRecord>,
        pub version: i64,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

record! {
    /// What a directory's files grew by on a day.
    #[derive(Debug, Clone)]
    pub struct GrowthRecord in "sync_growth" [id] {
        pub id: Id<GrowthRecord>,
        /// The hub's local date.
        pub day: String,
        /// `projects/<dir>`, else a top-level directory.
        pub directory: String,
        /// Less than none where they shrank.
        pub bytes: i64,
        /// The files that were new.
        pub files: i64,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

/// Rows one page of [`changes`] holds at most.
pub const MAX_ROWS: usize = 2000;

const ROW: &str = "SELECT f.path, f.size, f.version, f.base, m.name, f.updated_at
    FROM sync_files f JOIN machines m ON m.id = f.machine_id";

fn read_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        path: r.get(0)?,
        size: r.get::<_, i64>(1)?.try_into().unwrap_or(0),
        version: r.get(2)?,
        base: r.get(3)?,
        host: r.get(4)?,
        at: r.get(5)?,
    })
}

/// The row of `path`; none where the hub has no such file.
///
/// # Errors
///
/// The database's own.
pub fn row_of(conn: &Connection, path: &str) -> Result<Option<Row>> {
    Ok(conn
        .prepare_cached(&format!("{ROW} WHERE f.path = ?1"))?
        .query_row([path], read_row)
        .optional()?)
}

/// A write that is whole on the disk.
#[derive(Debug, Clone, Copy)]
pub struct Written<'a> {
    pub path: &'a str,
    /// Of the file as it is now.
    pub size: u64,
    /// It went onto the end of what was there.
    pub appended: bool,
    pub host: &'a str,
    /// When the machine's copy was written (ms): the day its growth counts
    /// on. A backfilled old file lands on its own day.
    pub mtime: Option<i64>,
}

/// Notes a write: the file's row under a new version, and its growth.
///
/// # Errors
///
/// The database's own.
pub fn wrote(conn: &Connection, write: Written<'_>, now: i64) -> Result<Row> {
    let tx = nested::begin(conn)?;
    let before = row_of(&tx, write.path)?;
    let version: i64 = tx
        .prepare_cached(
            "INSERT INTO sync_counter (id, version, created_at, updated_at) VALUES (1, 1, ?1, ?1)
                ON CONFLICT (id) DO UPDATE SET version = version + 1, updated_at = excluded.updated_at
                RETURNING version",
        )?
        .query_row([now], |r| r.get(0))?;
    let row = Row {
        path: write.path.to_owned(),
        size: write.size,
        version,
        base: match &before {
            Some(before) if write.appended => before.base,
            _ => version,
        },
        host: write.host.to_owned(),
        at: now,
    };
    let size = i64::try_from(row.size)?;
    tx.prepare_cached(
        "INSERT INTO sync_files (path, size, version, base, machine_id, session_uuid, created_at, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
            ON CONFLICT (path) DO UPDATE SET size = excluded.size, version = excluded.version,
                base = excluded.base, machine_id = excluded.machine_id, updated_at = excluded.updated_at",
    )?
    .execute(params![
        row.path,
        size,
        row.version,
        row.base,
        machines::reserve(&tx, write.host, now)?,
        session_of(write.path),
        now
    ])?;
    let grown = match &before {
        Some(before) => size - i64::try_from(before.size)?,
        None => size,
    };
    if grown != 0 || before.is_none() {
        tx.prepare_cached(
            "INSERT INTO sync_growth (day, directory, bytes, files, created_at, updated_at)
                VALUES (date(?1 / 1000, 'unixepoch', 'localtime'), ?2, ?3, ?4, ?5, ?5)
                ON CONFLICT (day, directory) DO UPDATE SET bytes = bytes + excluded.bytes,
                    files = files + excluded.files, updated_at = excluded.updated_at",
        )?
        .execute(params![
            write.mtime.unwrap_or(now),
            directory_of(write.path),
            grown,
            i64::from(before.is_none()),
            now
        ])?;
    }
    tx.commit()?;
    Ok(row)
}

/// What a path's growth is counted under: `projects/<dir>` for sessions,
/// else its top-level directory.
fn directory_of(path: &str) -> &str {
    let mut cut = path.match_indices('/').map(|(i, _)| i);
    let first = cut.next().unwrap_or(path.len());
    if &path[..first] == "projects" {
        &path[..cut.next().unwrap_or(path.len())]
    } else {
        &path[..first]
    }
}

/// Rows written after `since`, oldest first.
///
/// # Errors
///
/// The database's own.
pub fn changes(conn: &Connection, since: i64, limit: usize) -> Result<Changes> {
    let limit = limit.clamp(1, MAX_ROWS);
    let mut rows = conn
        .prepare_cached(&format!(
            "{ROW} WHERE f.version > ?1 ORDER BY f.version LIMIT ?2"
        ))?
        .query_map(params![since, limit as i64 + 1], read_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let more = rows.len() > limit;
    rows.truncate(limit);
    Ok(Changes { rows, more })
}

/// The paths of the files of `session`.
///
/// # Errors
///
/// The database's own.
pub fn of_session(conn: &Connection, session: &str) -> Result<Vec<String>> {
    Ok(conn
        .prepare_cached("SELECT path FROM sync_files WHERE session_uuid = ?1")?
        .query_map([session], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Deletes the rows of the files of `session`.
///
/// # Errors
///
/// The database's own.
pub fn forget(conn: &Connection, session: &str) -> Result<()> {
    conn.execute("DELETE FROM sync_files WHERE session_uuid = ?1", [session])?;
    Ok(())
}

/// Whether the hub holds the main transcript of `session`.
///
/// # Errors
///
/// The database's own.
pub fn holds_transcript(conn: &Connection, session: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT 1 FROM sync_files
                WHERE session_uuid = ?1 AND path LIKE 'projects/%/' || ?1 || '.jsonl'",
        )?
        .exists([session])?)
}

/// How many files the hub holds, and their bytes.
///
/// # Errors
///
/// The database's own.
pub fn totals(conn: &Connection) -> Result<(u64, u64)> {
    Ok(conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(size), 0) FROM sync_files",
        [],
        |r| {
            Ok((
                r.get::<_, i64>(0)?.try_into().unwrap_or(0),
                r.get::<_, i64>(1)?.try_into().unwrap_or(0),
            ))
        },
    )?)
}

/// Sizes by kind, project and session, and growth, for the panel;
/// `labels` names project directories (`projects/<dir>` → `ws/project`),
/// and a directory it lacks is named after the workspace it lies in
/// (`workspaces`: a workspace's `dir_name` and its name).
///
/// # Errors
///
/// The database's own.
pub fn stats(
    conn: &Connection,
    labels: &HashMap<String, String>,
    workspaces: &[(String, String)],
) -> Result<SyncStats> {
    let label_of = |key: &str| -> String {
        if let Some(label) = labels.get(key) {
            return label.clone();
        }
        let dir = key.trim_start_matches("projects/");
        workspaces
            .iter()
            .filter(|(prefix, _)| dir.starts_with(prefix.as_str()))
            .max_by_key(|(prefix, _)| prefix.len())
            .map_or_else(
                || dir.trim_start_matches('-').to_owned(),
                |(prefix, ws)| match dir[prefix.len()..].strip_prefix('-') {
                    Some(rest) if !rest.is_empty() => format!("{ws}/{rest}"),
                    _ => ws.clone(),
                },
            )
    };
    let mut kinds: BTreeMap<String, StatGroup> = BTreeMap::new();
    let mut projects: BTreeMap<String, (StatGroup, HashSet<String>)> = BTreeMap::new();
    let mut total = StatSize::default();
    {
        let mut stmt = conn.prepare("SELECT path, size, session_uuid FROM sync_files")?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let path: String = r.get(0)?;
            let size: u64 = r.get::<_, i64>(1)?.try_into().unwrap_or(0);
            let session: Option<String> = r.get(2)?;
            total.files += 1;
            total.bytes += size;
            let kind = path.split('/').next().unwrap_or_default().to_owned();
            let k = kinds.entry(kind.clone()).or_insert_with(|| StatGroup {
                key: kind.clone(),
                label: kind.clone(),
                ..StatGroup::default()
            });
            k.size.files += 1;
            k.size.bytes += size;
            if kind == "projects" {
                let key = directory_of(&path).to_owned();
                let (g, sessions) = projects.entry(key.clone()).or_insert_with(|| {
                    let label = label_of(&key);
                    (
                        StatGroup {
                            key,
                            label,
                            ..StatGroup::default()
                        },
                        HashSet::new(),
                    )
                });
                g.size.files += 1;
                g.size.bytes += size;
                if let Some(s) = session {
                    sessions.insert(s);
                }
            }
        }
    }
    let mut growth = conn.prepare(
        "SELECT directory,
            SUM(CASE WHEN day > date('now', 'localtime', '-1 day') THEN bytes ELSE 0 END),
            SUM(CASE WHEN day > date('now', 'localtime', '-7 days') THEN bytes ELSE 0 END),
            SUM(CASE WHEN day > date('now', 'localtime', '-30 days') THEN bytes ELSE 0 END)
        FROM sync_growth GROUP BY directory",
    )?;
    let mut rows = growth.query([])?;
    while let Some(r) = rows.next()? {
        let directory: String = r.get(0)?;
        let (day, week, month): (i64, i64, i64) = (r.get(1)?, r.get(2)?, r.get(3)?);
        let kind = directory.split('/').next().unwrap_or_default();
        if let Some(k) = kinds.get_mut(kind) {
            k.day += day;
            k.week += week;
            k.month += month;
        }
        if let Some((g, _)) = projects.get_mut(&directory) {
            g.day += day;
            g.week += week;
            g.month += month;
        }
    }
    // NOTE: a project's subdirectories have directories of their own
    let mut merged: BTreeMap<String, (StatGroup, HashSet<String>)> = BTreeMap::new();
    for (g, sessions) in projects.into_values() {
        match merged.get_mut(&g.label) {
            Some((m, all)) => {
                m.size.files += g.size.files;
                m.size.bytes += g.size.bytes;
                m.day += g.day;
                m.week += g.week;
                m.month += g.month;
                all.extend(sessions);
            }
            None => {
                merged.insert(g.label.clone(), (g, sessions));
            }
        }
    }
    let mut projects: Vec<StatGroup> = merged
        .into_values()
        .map(|(mut g, sessions)| {
            g.sessions = sessions.len() as u64;
            g
        })
        .collect();
    projects.sort_by_key(|g| std::cmp::Reverse(g.size.bytes));
    let mut kinds: Vec<StatGroup> = kinds.into_values().collect();
    kinds.sort_by_key(|g| std::cmp::Reverse(g.size.bytes));
    let sessions = conn
        .prepare(
            "SELECT f.session_uuid, SUM(f.size), COUNT(*), MAX(f.updated_at),
                COALESCE(s.title, s.name), s.cwd, s.host
            FROM sync_files f LEFT JOIN sessions_named s ON s.uuid = f.session_uuid
            WHERE f.session_uuid IS NOT NULL
            GROUP BY f.session_uuid ORDER BY 2 DESC LIMIT 25",
        )?
        .query_map([], |r| {
            let cwd: Option<String> = r.get(5)?;
            Ok(StatSession {
                session: r.get(0)?,
                size: StatSize {
                    bytes: r.get::<_, i64>(1)?.try_into().unwrap_or(0),
                    files: r.get::<_, i64>(2)?.try_into().unwrap_or(0),
                },
                last_write: r.get(3)?,
                title: r.get(4)?,
                label: cwd.map(|c| label_of(&format!("projects/{}", dir_name(&c)))),
                host: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let days = conn
        .prepare(
            "SELECT day, SUM(bytes) FROM sync_growth
            WHERE day > date('now', 'localtime', '-30 days') GROUP BY day ORDER BY day",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let since: Option<String> =
        conn.query_row("SELECT MIN(day) FROM sync_growth", [], |r| r.get(0))?;
    let history = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(length(CAST(line AS BLOB))), 0) FROM sync_history",
        [],
        |r| {
            Ok(StatSize {
                files: r.get::<_, i64>(0)?.try_into().unwrap_or(0),
                bytes: r.get::<_, i64>(1)?.try_into().unwrap_or(0),
            })
        },
    )?;
    Ok(SyncStats {
        total,
        kinds,
        projects,
        sessions,
        days,
        since,
        history,
    })
}

#[cfg(test)]
mod tests;
