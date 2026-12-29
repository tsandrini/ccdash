//! The files in the sessions' chats as the hub keeps them: a row per file.
//! What they are and how they travel is the shared crate's, given on here.

pub use ccdash_core::attachments::*;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::hub::workspaces;

const COLUMNS: &str = "id, name, kind, mime, bytes, sha256, session, \
    (SELECT w.identifier FROM workspaces w WHERE w.id = workspace_id), created_at, fetched_at, \
    pinned, source, caption, metadata";

fn from_row(r: &Row) -> rusqlite::Result<Attachment> {
    Ok(Attachment {
        id: r.get(0)?,
        name: r.get(1)?,
        kind: Kind::parse(&r.get::<_, String>(2)?),
        mime: r.get(3)?,
        bytes: r.get::<_, i64>(4)?.max(0) as u64,
        sha256: r.get(5)?,
        session: r.get(6)?,
        workspace: r.get(7)?,
        created_at: r.get(8)?,
        fetched_at: r.get(9)?,
        pinned: r.get::<_, i64>(10)? != 0,
        // NOTE: a source from a newer hub reads as the owner's, which is dropped last
        source: Source::parse(&r.get::<_, String>(11)?).unwrap_or(Source::Panel),
        caption: r.get(12)?,
        metadata: serde_json::from_str(&r.get::<_, String>(13)?).unwrap_or_default(),
        expires_at: None,
        url: None,
    })
}

pub fn insert(conn: &Connection, a: &Attachment) -> Result<()> {
    let workspace = match &a.workspace {
        Some(name) => workspaces::id_of(conn, name)?,
        None => None,
    };
    conn.execute(
        "INSERT INTO attachments (id, name, kind, mime, bytes, sha256, session, workspace_id,
            created_at, fetched_at, pinned, source, caption, metadata)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            a.id,
            a.name,
            a.kind.as_str(),
            a.mime,
            a.bytes as i64,
            a.sha256,
            a.session,
            workspace,
            a.created_at,
            a.fetched_at,
            a.pinned,
            a.source.as_str(),
            a.caption,
            serde_json::to_string(&a.metadata)?
        ],
    )?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<Attachment>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM attachments WHERE id = ?1"),
            [id],
            from_row,
        )
        .optional()?)
}

/// Every attachment, newest first; `session` narrows to one session's.
pub fn list(conn: &Connection, session: Option<&str>) -> Result<Vec<Attachment>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM attachments WHERE (?1 IS NULL OR session = ?1)
            ORDER BY created_at DESC, id"
    ))?;
    let rows = stmt.query_map([session], from_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The bytes kept, all attachments together.
pub fn total_bytes(conn: &Connection) -> Result<u64> {
    let total: i64 =
        conn.query_row("SELECT COALESCE(SUM(bytes), 0) FROM attachments", [], |r| {
            r.get(0)
        })?;
    Ok(total.max(0) as u64)
}

pub fn set_pinned(conn: &Connection, id: &str, pinned: bool) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE attachments SET pinned = ?2 WHERE id = ?1",
        params![id, pinned],
    )? > 0)
}

pub fn mark_fetched(conn: &Connection, id: &str, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE attachments SET fetched_at = ?2 WHERE id = ?1",
        params![id, now],
    )?;
    Ok(())
}

pub fn remove(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn.execute("DELETE FROM attachments WHERE id = ?1", [id])? > 0)
}

/// The ids to drop: unpinned ones made before `before` (None keeps them
/// whatever their age), and as many more unpinned ones as it takes for the
/// rest plus `incoming` bytes to fit `quota` (0: no quota). What Claude
/// only looked at goes first, then the oldest.
pub fn to_evict(
    conn: &Connection,
    before: Option<i64>,
    quota: u64,
    incoming: u64,
) -> Result<Vec<String>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, bytes, created_at FROM attachments WHERE pinned = 0
            ORDER BY source <> 'seen', created_at, id",
    )?;
    let unpinned: Vec<(String, u64, i64)> = stmt
        .query_map([], |r| {
            Ok((r.get(0)?, r.get::<_, i64>(1)?.max(0) as u64, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut total = total_bytes(conn)?.saturating_add(incoming);
    // NOTE: by age first, or a young one would go for room an old one is about to leave
    let (old, young): (Vec<_>, Vec<_>) = unpinned
        .into_iter()
        .partition(|(_, _, created)| before.is_some_and(|t| *created < t));
    let mut out = Vec::new();
    for (id, bytes, _) in old {
        total = total.saturating_sub(bytes);
        out.push(id);
    }
    for (id, bytes, _) in young {
        if quota == 0 || total <= quota {
            break;
        }
        total = total.saturating_sub(bytes);
        out.push(id);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
