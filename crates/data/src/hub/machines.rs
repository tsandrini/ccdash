//! The machines the hub knows, as rows: what is on one refers to its row.
//! Everywhere else a machine goes by its name, which never changes.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use tracing::warn;

use super::workspaces;
use crate::{
    db::{
        Id, Json, Metadata,
        record::{insert, select},
    },
    harness,
    model::HostStatus,
    record,
    workspace::setup,
};

record! {
    /// A machine, or only the name of one.
    #[derive(Debug, Clone)]
    pub struct MachineRecord in "machines" [id] {
        pub id: Id<MachineRecord>,
        pub name: String,
        /// What the hub last knew of it ([`HostStatus`]).
        pub status: Option<Json<Value>>,
        /// When it first reported its worktrees.
        pub worktrees_since: Option<i64>,
        pub created_at: i64,
        pub updated_at: i64,
        /// Since when it is none of the hub's: it was forgotten, or never
        /// reported.
        pub removed_at: Option<i64>,
        pub metadata: Metadata,
    }
}

/// The row that holds the machine `name`, a forgotten one's too.
pub fn id_of(conn: &Connection, name: &str) -> Result<Option<Id<MachineRecord>>> {
    Ok(conn
        .prepare_cached("SELECT id FROM machines WHERE name = ?1")?
        .query_row([name], |r| r.get(0))
        .optional()?)
}

/// [`id_of`], for a write about the machine: a name that has no row gets
/// one, which is no machine until it reports ([`save`]).
pub fn reserve(conn: &Connection, name: &str, now: i64) -> Result<Id<MachineRecord>> {
    if let Some(id) = id_of(conn, name)? {
        return Ok(id);
    }
    let held = MachineRecord {
        id: Id::NEW,
        name: name.to_owned(),
        status: None,
        worktrees_since: None,
        created_at: now,
        updated_at: now,
        removed_at: Some(now),
        metadata: Metadata::default(),
    };
    Ok(insert(conn, &held)?)
}

/// [`reserve`] for a machine that may be none: an empty name.
pub fn reserve_any(conn: &Connection, name: &str, now: i64) -> Result<Option<Id<MachineRecord>>> {
    match name {
        "" => Ok(None),
        name => reserve(conn, name, now).map(Some),
    }
}

/// Keeps what the hub knows of a machine, a forgotten one that is back
/// too.
pub fn save(conn: &Connection, name: &str, status: &HostStatus, now: i64) -> Result<()> {
    let id = reserve(conn, name, now)?;
    conn.prepare_cached(
        "UPDATE machines SET status = ?2, removed_at = NULL, updated_at = ?3 WHERE id = ?1",
    )?
    .execute(params![id, Json(status), now])?;
    Ok(())
}

/// The hub's machines as last saved, by name.
pub fn all(conn: &Connection) -> Result<Vec<HostStatus>> {
    let rows = select::<MachineRecord>(
        conn,
        "WHERE removed_at IS NULL AND status IS NOT NULL ORDER BY name",
        [],
    )?;
    // NOTE: one an older ccdash wrote may not read any more: it is known again once it reports
    let read = |m: MachineRecord| match serde_json::from_value(m.status?.0) {
        Ok(status) => Some(status),
        Err(e) => {
            warn!("stored machine {}: {e}", m.name);
            None
        }
    };
    Ok(rows.into_iter().filter_map(read).collect())
}

/// Forgets a machine: what is on it, and what the hub knew of it. Its row
/// stays for what happened there. Runs in the caller's transaction.
pub fn forget(conn: &Connection, name: &str, now: i64) -> Result<()> {
    let Some(id) = id_of(conn, name)? else {
        return Ok(());
    };
    conn.execute(
        "UPDATE machines SET status = NULL, removed_at = ?2, updated_at = ?2 WHERE id = ?1",
        params![id, now],
    )?;
    workspaces::displace(conn, id, now)?;
    harness::machines::forget(conn, id)?;
    harness::found::forget(conn, id)?;
    setup::forget_seen(conn, id)
}

#[cfg(test)]
mod tests;
