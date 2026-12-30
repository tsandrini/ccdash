//! The conflicts of the state sync: a machine's copy of a file that went
//! another way than the hub's was set aside there, and waits for the owner
//! to say which one stays.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use super::{ConflictDetails, ConflictReport, ConflictState, Keep, SyncConflict, session_of};
use crate::{
    db::{
        Id, Json, Metadata, Record,
        record::{columns, insert},
    },
    hub::machines::{self, MachineRecord},
    nested, record,
};

record! {
    /// A conflict. It is open while it is neither resolved nor dismissed.
    #[derive(Debug, Clone)]
    pub struct FileConflictRecord in "sync_conflicts" [id] {
        pub id: Id<FileConflictRecord>,
        pub path: String,
        /// The one that holds the copy.
        pub machine_id: Id<MachineRecord>,
        pub size: i64,
        /// Where the copy is there, relative to the Claude config dir.
        pub copy: String,
        pub details: Option<Json<ConflictDetails>>,
        /// The copy is the version the hub had before another replaced it.
        pub former_hub: bool,
        /// What the machine was told to do and has not answered.
        pub pending: Option<Keep>,
        /// Why the last resolution failed.
        pub error: Option<String>,
        pub resolved_at: Option<i64>,
        /// How it was resolved, in a sentence.
        pub resolution: Option<String>,
        /// When the owner took it off the panel.
        pub dismissed_at: Option<i64>,
        pub created_at: i64,
        pub updated_at: i64,
        pub metadata: Metadata,
    }
}

/// The conflicts that `rest` picks (`c`), without their sessions' titles.
fn conflicts(
    conn: &Connection,
    rest: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<SyncConflict>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT m.name, {} FROM sync_conflicts c JOIN machines m ON m.id = c.machine_id {rest}",
        columns::<FileConflictRecord>("c")
    ))?;
    let rows = stmt.query_map(params, |r| {
        let c = FileConflictRecord::read_at(r, 1)?;
        Ok(SyncConflict {
            id: c.id.get(),
            session: session_of(&c.path).map(str::to_owned),
            title: None,
            path: c.path,
            host: r.get(0)?,
            size: c.size.try_into().unwrap_or(0),
            copy: c.copy,
            at: c.created_at,
            details: c.details.map(|d| d.0),
            former_hub: c.former_hub,
            pending: c.pending,
            error: c.error,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Records a conflict a machine set aside.
///
/// # Errors
///
/// The database's own.
pub fn add(conn: &Connection, host: &str, c: &ConflictReport, now: i64) -> Result<i64> {
    let conflict = FileConflictRecord {
        id: Id::NEW,
        path: c.path.clone(),
        machine_id: machines::reserve(conn, host, now)?,
        size: i64::try_from(c.size)?,
        copy: c.copy.clone(),
        details: c.details.clone().map(Json),
        former_hub: c.former_hub,
        pending: None,
        error: None,
        resolved_at: None,
        resolution: None,
        dismissed_at: None,
        created_at: now,
        updated_at: now,
        metadata: Metadata::default(),
    };
    Ok(insert(conn, &conflict)?.get())
}

/// The open conflicts, newest first, with their sessions' titles.
///
/// # Errors
///
/// The database's own.
pub fn open(conn: &Connection) -> Result<Vec<SyncConflict>> {
    let mut open = conflicts(
        conn,
        "WHERE c.dismissed_at IS NULL AND c.resolved_at IS NULL
            ORDER BY c.created_at DESC, c.id DESC LIMIT 200",
        [],
    )?;
    let mut title =
        conn.prepare_cached("SELECT COALESCE(title, name) FROM sessions WHERE uuid = ?1")?;
    for c in &mut open {
        if let Some(session) = &c.session {
            c.title = title
                .query_row([session], |r| r.get(0))
                .optional()?
                .flatten();
        }
    }
    Ok(open)
}

/// Follows what `host` holds under `ccdash-conflicts/`: open conflicts
/// whose copy is gone are resolved, the others get the copy's details, and
/// a copy the hub has no record of gets one.
///
/// # Errors
///
/// The database's own.
pub fn follow(conn: &Connection, host: &str, state: &ConflictState, now: i64) -> Result<()> {
    let tx = nested::begin(conn)?;
    let machine = machines::reserve(&tx, host, now)?;
    let open: Vec<(i64, String)> = tx
        .prepare_cached(
            "SELECT id, copy FROM sync_conflicts
                WHERE machine_id = ?1 AND dismissed_at IS NULL AND resolved_at IS NULL",
        )?
        .query_map([machine], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, copy) in &open {
        match state.copies.iter().find(|c| &c.copy == copy) {
            Some(c) => tx.execute(
                "UPDATE sync_conflicts SET size = ?2, details = ?3, former_hub = ?4, updated_at = ?5
                    WHERE id = ?1 AND (size, details, former_hub) IS NOT (?2, ?3, ?4)",
                params![
                    id,
                    i64::try_from(c.size)?,
                    c.details.as_ref().map(Json),
                    c.former_hub,
                    now
                ],
            )?,
            None => tx.execute(
                "UPDATE sync_conflicts SET resolved_at = ?2, pending = NULL, updated_at = ?2,
                        resolution = COALESCE(resolution, 'the copy was deleted')
                    WHERE id = ?1",
                params![id, now],
            )?,
        };
    }
    for c in &state.copies {
        let known = tx
            .prepare_cached("SELECT 1 FROM sync_conflicts WHERE machine_id = ?1 AND copy = ?2")?
            .exists(params![machine, c.copy])?;
        if !known {
            add(&tx, host, c, now)?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Marks a resolution as sent; the conflict with its host, or why not.
///
/// # Errors
///
/// The database's own.
pub fn request(
    conn: &Connection,
    id: i64,
    keep: Keep,
    now: i64,
) -> Result<Result<SyncConflict, String>> {
    let found = conflicts(
        conn,
        "WHERE c.id = ?1 AND c.dismissed_at IS NULL AND c.resolved_at IS NULL",
        [id],
    )?;
    let Some(c) = found.into_iter().next() else {
        return Ok(Err(format!("no open conflict {id}")));
    };
    if c.pending.is_some() {
        return Ok(Err("a resolution is already on its way".into()));
    }
    conn.execute(
        "UPDATE sync_conflicts SET pending = ?2, error = NULL, updated_at = ?3 WHERE id = ?1",
        params![id, keep, now],
    )?;
    Ok(Ok(c))
}

/// What `host` made of a resolution: with `error`, it stays open and says
/// why; keeping the hub's version resolves it, using the copy leaves it
/// open with the replaced version as the copy, now at `copy`.
///
/// # Errors
///
/// The database's own.
pub fn resolved(
    conn: &Connection,
    host: &str,
    id: i64,
    error: Option<&str>,
    copy: Option<&str>,
    now: i64,
) -> Result<()> {
    let machine = machines::id_of(conn, host)?;
    match error {
        Some(e) => conn.execute(
            "UPDATE sync_conflicts SET pending = NULL, error = ?3, updated_at = ?4
                WHERE id = ?1 AND machine_id = ?2",
            params![id, machine, e, now],
        )?,
        None => conn.execute(
            "UPDATE sync_conflicts SET
                    copy = COALESCE(?4, copy),
                    resolved_at = CASE pending WHEN 'hub' THEN ?3 ELSE resolved_at END,
                    resolution = CASE pending WHEN 'hub' THEN 'kept the hub''s version'
                        ELSE resolution END,
                    former_hub = CASE pending WHEN 'copy' THEN 1 ELSE former_hub END,
                    pending = NULL, error = NULL, updated_at = ?3
                WHERE id = ?1 AND machine_id = ?2",
            params![id, machine, now, copy],
        )?,
    };
    Ok(())
}

/// Hides a conflict from the panel (the copy stays on its machine); false
/// when there is no such one open.
///
/// # Errors
///
/// The database's own.
pub fn dismiss(conn: &Connection, id: i64, now: i64) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE sync_conflicts SET dismissed_at = ?2, updated_at = ?2
            WHERE id = ?1 AND dismissed_at IS NULL AND resolved_at IS NULL",
        params![id, now],
    )? > 0)
}

#[cfg(test)]
mod tests;
