//! The files in the sessions' chats as the hub keeps them: a row per file.
//! What they are and how they travel is the shared crate's, given on here.

pub use ccdash_core::attachments::*;

use anyhow::Result;
use rusqlite::{Connection, Params, params};

use crate::{
    db::{
        Id, Json, Metadata, Record,
        record::{self, columns},
    },
    hub::workspaces::{self, WorkspaceRecord},
    record,
    sessions::{self, SessionRecord},
};

record! {
    #[derive(Debug, Clone)]
    pub struct AttachmentRecord in "attachments" [id] {
        pub id: Id<AttachmentRecord>,
        /// What everything else calls it by, its file on the disk too
        /// ([`Attachment::id`]).
        pub key: String,
        pub name: String,
        pub kind: Kind,
        pub mime: String,
        pub bytes: i64,
        pub sha256: String,
        pub session_id: Option<Id<SessionRecord>>,
        pub workspace_id: Option<Id<WorkspaceRecord>>,
        pub source: Source,
        pub caption: Option<String>,
        pub fetched_at: Option<i64>,
        pub pinned: bool,
        pub created_at: i64,
        pub updated_at: i64,
        pub metadata: Metadata,
    }
}

/// The attachments that `rest` picks (`a`, its session `s`).
fn attachments(conn: &Connection, rest: &str, params: impl Params) -> Result<Vec<Attachment>> {
    let sql = format!(
        "SELECT s.uuid, w.identifier, {} FROM attachments a
            LEFT JOIN sessions s ON s.id = a.session_id
            LEFT JOIN workspaces w ON w.id = a.workspace_id
            {rest}",
        columns::<AttachmentRecord>("a")
    );
    Ok(conn
        .prepare_cached(&sql)?
        .query_map(params, |r| {
            let a = AttachmentRecord::read_at(r, 2)?;
            Ok(Attachment {
                id: a.key,
                name: a.name,
                kind: a.kind,
                mime: a.mime,
                bytes: a.bytes.max(0) as u64,
                sha256: a.sha256,
                session: r.get(0)?,
                workspace: r.get(1)?,
                created_at: a.created_at,
                fetched_at: a.fetched_at,
                pinned: a.pinned,
                source: a.source,
                caption: a.caption,
                metadata: a.metadata.0,
                expires_at: None,
                url: None,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn insert(conn: &Connection, a: &Attachment) -> Result<()> {
    let a = a.clone();
    let kept = AttachmentRecord {
        id: Id::NEW,
        key: a.id,
        name: a.name,
        kind: a.kind,
        mime: a.mime,
        bytes: a.bytes as i64,
        sha256: a.sha256,
        session_id: sessions::reserve_any(conn, a.session.as_deref(), a.created_at)?,
        workspace_id: match &a.workspace {
            Some(name) => workspaces::id_of(conn, name)?,
            None => None,
        },
        source: a.source,
        caption: a.caption,
        fetched_at: a.fetched_at,
        pinned: a.pinned,
        created_at: a.created_at,
        updated_at: a.created_at,
        metadata: Json(a.metadata),
    };
    record::insert(conn, &kept)?;
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<Attachment>> {
    Ok(attachments(conn, "WHERE a.key = ?1", [id])?.pop())
}

/// Every attachment, newest first; `session` narrows to one session's.
pub fn list(conn: &Connection, session: Option<&str>) -> Result<Vec<Attachment>> {
    attachments(
        conn,
        "WHERE (?1 IS NULL OR s.uuid = ?1) ORDER BY a.created_at DESC, a.id",
        [session],
    )
}

/// The bytes kept, all attachments together.
pub fn total_bytes(conn: &Connection) -> Result<u64> {
    let total: i64 =
        conn.query_row("SELECT COALESCE(SUM(bytes), 0) FROM attachments", [], |r| {
            r.get(0)
        })?;
    Ok(total.max(0) as u64)
}

pub fn set_pinned(conn: &Connection, id: &str, pinned: bool, now: i64) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE attachments SET pinned = ?2, updated_at = ?3 WHERE key = ?1",
        params![id, pinned, now],
    )? > 0)
}

pub fn mark_fetched(conn: &Connection, id: &str, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE attachments SET fetched_at = ?2, updated_at = ?2 WHERE key = ?1",
        params![id, now],
    )?;
    Ok(())
}

pub fn remove(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn.execute("DELETE FROM attachments WHERE key = ?1", [id])? > 0)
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
        "SELECT key, bytes, created_at FROM attachments WHERE pinned = 0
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
