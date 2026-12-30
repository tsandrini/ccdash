//! The conflicts of the workspace sync: a file two machines changed, on
//! which a merge stopped on one of them. It is open until that machine no
//! longer reports it, or the owner resolves or dismisses it.

use anyhow::Result;
use rusqlite::{Connection, Params, params};

use super::{ConflictReport, Side, WorkspaceConflict, setup::worktrees_of};
use crate::{
    db::{
        Id, Metadata, Record,
        record::{columns, insert},
    },
    hub::machines::{self, MachineRecord},
    nested, record,
};

record! {
    /// A conflict of a unit's file.
    #[derive(Debug, Clone)]
    pub struct ConflictRecord in "workspace_conflicts" [id] {
        pub id: Id<ConflictRecord>,
        /// The unit's path.
        pub unit: String,
        /// The one on which the merge stopped.
        pub machine_id: Id<MachineRecord>,
        /// Of the file, in the unit.
        pub path: String,
        /// `text`, whose markers are in the file, or `binary`.
        pub kind: String,
        /// The commits of the two versions.
        pub ours: String,
        pub theirs: String,
        pub other_machine_id: Option<Id<MachineRecord>>,
        /// What the machine was told to do and has not answered.
        pub pending: Option<Side>,
        /// Why the last resolution failed.
        pub error: Option<String>,
        pub resolved_at: Option<i64>,
        /// How it was resolved, in a sentence.
        pub resolution: Option<String>,
        /// When the merge stopped, as the machine said.
        pub created_at: i64,
        pub updated_at: i64,
        pub metadata: Metadata,
    }
}

/// The conflicts that `rest` picks (`c`).
fn conflicts(conn: &Connection, rest: &str, params: impl Params) -> Result<Vec<WorkspaceConflict>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT m.name, COALESCE(o.name, ''), {} FROM workspace_conflicts c
            JOIN machines m ON m.id = c.machine_id
            LEFT JOIN machines o ON o.id = c.other_machine_id {rest}",
        columns::<ConflictRecord>("c")
    ))?;
    let rows = stmt.query_map(params, |r| {
        let c = ConflictRecord::read_at(r, 2)?;
        Ok(WorkspaceConflict {
            id: c.id.get(),
            unit: c.unit,
            host: r.get(0)?,
            path: c.path,
            kind: c.kind,
            ours: c.ours,
            theirs: c.theirs,
            other_host: r.get(1)?,
            at: c.created_at,
            pending: c.pending,
            error: c.error,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Follows what `host` reports as open conflicts in `unit`: new ones get
/// a row, ones no longer reported are resolved (the markers went).
///
/// # Errors
///
/// The database's own.
pub fn follow(
    conn: &Connection,
    host: &str,
    unit: &str,
    reported: &[ConflictReport],
    now: i64,
) -> Result<()> {
    let tx = nested::begin(conn)?;
    let machine = machines::reserve(&tx, host, now)?;
    let open: Vec<(i64, String)> = tx
        .prepare_cached(
            "SELECT id, path FROM workspace_conflicts
                WHERE machine_id = ?1 AND unit = ?2 AND resolved_at IS NULL",
        )?
        .query_map(params![machine, unit], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, path) in &open {
        if !reported.iter().any(|c| &c.path == path) {
            tx.execute(
                "UPDATE workspace_conflicts SET resolved_at = ?2, updated_at = ?2, pending = NULL,
                        resolution = COALESCE(resolution, pending, 'fixed in the tree')
                    WHERE id = ?1",
                params![id, now],
            )?;
        }
    }
    for c in reported {
        if open.iter().any(|(_, path)| path == &c.path) {
            continue;
        }
        let conflict = ConflictRecord {
            id: Id::NEW,
            unit: unit.to_owned(),
            machine_id: machine,
            path: c.path.clone(),
            kind: c.kind.clone(),
            ours: c.ours.clone(),
            theirs: c.theirs.clone(),
            other_machine_id: machines::reserve_any(&tx, &c.other_host, now)?,
            pending: None,
            error: None,
            resolved_at: None,
            resolution: None,
            created_at: c.at,
            updated_at: now,
            metadata: Metadata::default(),
        };
        insert(&tx, &conflict)?;
    }
    tx.commit()?;
    Ok(())
}

/// The open conflicts, newest first.
///
/// # Errors
///
/// The database's own.
pub fn open(conn: &Connection) -> Result<Vec<WorkspaceConflict>> {
    conflicts(
        conn,
        "WHERE c.resolved_at IS NULL ORDER BY c.created_at DESC, c.id DESC LIMIT 500",
        [],
    )
}

/// One open conflict.
///
/// # Errors
///
/// The database's own.
pub fn one(conn: &Connection, id: i64) -> Result<Option<WorkspaceConflict>> {
    let found = conflicts(conn, "WHERE c.id = ?1 AND c.resolved_at IS NULL", [id])?;
    Ok(found.into_iter().next())
}

/// Marks a resolution as on its way to the host.
///
/// # Errors
///
/// The database's own; inside, why not.
pub fn request(
    conn: &Connection,
    id: i64,
    side: Side,
    now: i64,
) -> Result<Result<WorkspaceConflict, String>> {
    let Some(c) = one(conn, id)? else {
        return Ok(Err(format!("no open conflict {id}")));
    };
    if c.pending.is_some() {
        return Ok(Err("a resolution is already on its way".into()));
    }
    conn.execute(
        "UPDATE workspace_conflicts SET pending = ?2, error = NULL, updated_at = ?3 WHERE id = ?1",
        params![id, side, now],
    )?;
    Ok(Ok(c))
}

/// What the host made of a resolution.
///
/// # Errors
///
/// The database's own.
pub fn resolved(
    conn: &Connection,
    host: &str,
    id: i64,
    error: Option<&str>,
    now: i64,
) -> Result<()> {
    let machine = machines::id_of(conn, host)?;
    match error {
        Some(e) => conn.execute(
            "UPDATE workspace_conflicts SET pending = NULL, error = ?3, updated_at = ?4
                WHERE id = ?1 AND machine_id = ?2",
            params![id, machine, e, now],
        )?,
        None => conn.execute(
            "UPDATE workspace_conflicts SET resolved_at = ?3, updated_at = ?3,
                    resolution = CASE pending WHEN 'mine' THEN 'kept this host''s version'
                        WHEN 'theirs' THEN 'took the other version' ELSE resolution END,
                    pending = NULL, error = NULL
                WHERE id = ?1 AND machine_id = ?2",
            params![id, machine, now],
        )?,
    };
    Ok(())
}

/// Resolves the open conflicts of `unit` and of its worktrees' units, which
/// are gone: `why`.
///
/// # Errors
///
/// The database's own.
pub(super) fn settle(conn: &Connection, unit: &str, why: &str, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE workspace_conflicts SET resolved_at = ?3, updated_at = ?3, pending = NULL,
                resolution = COALESCE(resolution, ?4)
            WHERE (unit = ?1 OR substr(unit, 1, length(?2)) = ?2) AND resolved_at IS NULL",
        params![unit, worktrees_of(unit), now, why],
    )?;
    Ok(())
}

/// Hides a conflict (the markers stay for the owner to fix in the tree).
///
/// # Errors
///
/// The database's own.
pub fn dismiss(conn: &Connection, id: i64, now: i64) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE workspace_conflicts SET resolved_at = ?2, updated_at = ?2, pending = NULL,
                resolution = 'dismissed'
            WHERE id = ?1 AND resolved_at IS NULL",
        params![id, now],
    )? > 0)
}

#[cfg(test)]
mod tests;
