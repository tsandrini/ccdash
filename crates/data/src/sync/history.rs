//! The prompt history of every machine as one: Claude Code's
//! `history.jsonl`, a row a line. The machines ask for what came after the
//! last id they have ([`page`]), so an id is never given twice.

use anyhow::Result;
use rusqlite::{Connection, params};

use super::{HistoryPage, line_digest};
use crate::{
    db::Id,
    hub::machines::{self, MachineRecord},
    nested, record,
};

record! {
    /// A line of the prompt history.
    #[derive(Debug, Clone)]
    pub struct HistoryRecord in "sync_history" [id] {
        pub id: Id<HistoryRecord>,
        /// The one that sent it first.
        pub machine_id: Id<MachineRecord>,
        /// Of the line ([`line_digest`]): one two machines have is kept once.
        pub digest: Vec<u8>,
        pub line: String,
        pub at: i64,
    }
}

/// Bytes one page holds at most (one line may exceed it).
const PAGE_BYTES: usize = 4 << 20;

/// Adds lines of `host`; returns how many were new.
///
/// # Errors
///
/// The database's own.
pub fn add(conn: &Connection, host: &str, lines: &[String], now: i64) -> Result<usize> {
    let tx = nested::begin(conn)?;
    let machine = machines::reserve(&tx, host, now)?;
    let mut added = 0;
    for line in lines {
        added += tx
            .prepare_cached(
                "INSERT INTO sync_history (machine_id, digest, line, at) VALUES (?1, ?2, ?3, ?4)
                    ON CONFLICT (digest) DO NOTHING",
            )?
            .execute(params![machine, line_digest(line), line, now])?;
    }
    tx.commit()?;
    Ok(added)
}

/// The lines after `since`, oldest first.
///
/// # Errors
///
/// The database's own.
pub fn page(conn: &Connection, since: i64, limit: usize) -> Result<HistoryPage> {
    let limit = limit.clamp(1, 10_000);
    let mut stmt = conn
        .prepare_cached("SELECT id, line FROM sync_history WHERE id > ?1 ORDER BY id LIMIT ?2")?;
    let mut rows = stmt.query(params![since, limit as i64 + 1])?;
    let (mut lines, mut bytes, mut more) = (Vec::new(), 0, false);
    while let Some(r) = rows.next()? {
        if lines.len() == limit || (bytes >= PAGE_BYTES && !lines.is_empty()) {
            more = true;
            break;
        }
        let line: String = r.get(1)?;
        bytes += line.len();
        lines.push((r.get(0)?, line));
    }
    Ok(HistoryPage { lines, more })
}

/// Deletes the lines of `session`; how many.
///
/// # Errors
///
/// The database's own.
pub fn forget(conn: &Connection, session: &str) -> Result<usize> {
    Ok(conn.execute(
        "DELETE FROM sync_history WHERE json_valid(line)
            AND json_extract(line, '$.sessionId') = ?1",
        [session],
    )?)
}

#[cfg(test)]
mod tests;
