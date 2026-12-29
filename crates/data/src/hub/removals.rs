//! Removals and renames of project directories that wait for a machine: a
//! project removed "everywhere", or renamed, while a machine that has its
//! directory is offline is deleted or moved there when it comes back.

use anyhow::Result;
use rusqlite::{Connection, params};

use super::{
    machines::{self, MachineRecord},
    projects::{self, ProjectRecord},
    workspaces::WorkspaceRecord,
};
use crate::{
    db::{Id, record::insert},
    record,
};

record! {
    #[derive(Debug, Clone)]
    pub struct RemovalRecord in "project_removals" [id] {
        pub id: Id<RemovalRecord>,
        pub project_id: Id<ProjectRecord>,
        pub machine_id: Id<MachineRecord>,
        pub force: bool,
        pub created_at: i64,
        /// When it was last tried, or asked for.
        pub updated_at: i64,
        /// Why the last try failed.
        pub error: Option<String>,
    }
}

record! {
    #[derive(Debug, Clone)]
    pub struct RenameRecord in "project_renames" [id] {
        pub id: Id<RenameRecord>,
        pub project_id: Id<ProjectRecord>,
        pub machine_id: Id<MachineRecord>,
        /// What the directory is called there, and what it is to be called.
        pub old: String,
        pub new: String,
        pub created_at: i64,
        pub updated_at: i64,
        pub error: Option<String>,
    }
}

record! {
    /// A project's former name.
    #[derive(Debug, Clone)]
    pub struct AliasRecord in "project_aliases" [id] {
        pub id: Id<AliasRecord>,
        pub workspace_id: Id<WorkspaceRecord>,
        pub name: String,
        /// The project that was called so.
        pub project_id: Id<ProjectRecord>,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

/// One directory still to delete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removal {
    pub workspace: String,
    pub project: String,
    pub force: bool,
}

/// Notes that `host` still has to delete the project's directory.
pub fn add(
    conn: &Connection,
    workspace: &str,
    project: &str,
    host: &str,
    force: bool,
    now: i64,
) -> Result<()> {
    let project_id = projects::held_by(conn, workspace, project)?;
    let machine_id = machines::reserve(conn, host, now)?;
    conn.execute(
        "DELETE FROM project_removals WHERE project_id = ?1 AND machine_id = ?2",
        params![project_id, machine_id],
    )?;
    let removal = RemovalRecord {
        id: Id::NEW,
        project_id,
        machine_id,
        force,
        created_at: now,
        updated_at: now,
        error: None,
    };
    insert(conn, &removal)?;
    Ok(())
}

/// The removals waiting for `host`.
pub fn of_host(conn: &Connection, host: &str) -> Result<Vec<Removal>> {
    Ok(conn
        .prepare_cached(
            "SELECT w.identifier, p.name, r.force FROM project_removals r
                JOIN projects p ON p.id = r.project_id JOIN workspaces w ON w.id = p.workspace_id
                WHERE r.machine_id = ?1 ORDER BY r.updated_at",
        )?
        .query_map([machines::id_of(conn, host)?], |r| {
            Ok(Removal {
                workspace: r.get(0)?,
                project: r.get(1)?,
                force: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The machines a project's removal still waits for, with why the last
/// try failed.
pub fn of_project(
    conn: &Connection,
    workspace: &str,
    project: &str,
) -> Result<Vec<(String, Option<String>)>> {
    let of = projects::id_of(conn, workspace, project)?;
    Ok(conn
        .prepare_cached(
            "SELECT m.name, r.error FROM project_removals r JOIN machines m ON m.id = r.machine_id
                WHERE r.project_id = ?1 ORDER BY m.name",
        )?
        .query_map([of], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Records what `host` answered: done takes the row away, a refusal is
/// kept with why. Returns whether the project waits for no machine now.
pub fn answered(
    conn: &Connection,
    removal: &Removal,
    host: &str,
    error: Option<String>,
    now: i64,
) -> Result<bool> {
    let of = projects::id_of(conn, &removal.workspace, &removal.project)?;
    let on = machines::id_of(conn, host)?;
    match error {
        None => conn.execute(
            "DELETE FROM project_removals WHERE project_id = ?1 AND machine_id = ?2",
            params![of, on],
        )?,
        Some(why) => conn.execute(
            "UPDATE project_removals SET error = ?3, updated_at = ?4
                WHERE project_id = ?1 AND machine_id = ?2",
            params![of, on, why, now],
        )?,
    };
    Ok(of_project(conn, &removal.workspace, &removal.project)?.is_empty())
}

/// Forgets a project's waiting removals (it was made again).
pub fn cancel(conn: &Connection, workspace: &str, project: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM project_removals WHERE project_id = ?1",
        [projects::id_of(conn, workspace, project)?],
    )?;
    Ok(())
}

/// One directory still to move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    pub workspace: String,
    pub from: String,
    pub to: String,
}

/// Notes that `host` still has to move the project's directory; the project
/// is called `rename.to` by now.
pub fn add_rename(conn: &Connection, rename: &Rename, host: &str, now: i64) -> Result<()> {
    let project_id = projects::held_by(conn, &rename.workspace, &rename.to)?;
    let machine_id = machines::reserve(conn, host, now)?;
    conn.execute(
        "DELETE FROM project_renames WHERE project_id = ?1 AND old = ?2 AND machine_id = ?3",
        params![project_id, rename.from, machine_id],
    )?;
    let rename = RenameRecord {
        id: Id::NEW,
        project_id,
        machine_id,
        old: rename.from.clone(),
        new: rename.to.clone(),
        created_at: now,
        updated_at: now,
        error: None,
    };
    insert(conn, &rename)?;
    Ok(())
}

/// The renames waiting for `host`.
pub fn renames_of_host(conn: &Connection, host: &str) -> Result<Vec<Rename>> {
    Ok(conn
        .prepare_cached(
            "SELECT w.identifier, r.old, r.new FROM project_renames r
                JOIN projects p ON p.id = r.project_id JOIN workspaces w ON w.id = p.workspace_id
                WHERE r.machine_id = ?1 ORDER BY r.updated_at",
        )?
        .query_map([machines::id_of(conn, host)?], |r| {
            Ok(Rename {
                workspace: r.get(0)?,
                from: r.get(1)?,
                to: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The machines a rename still waits for, with why the last try failed.
pub fn renames_of(
    conn: &Connection,
    workspace: &str,
    from: &str,
) -> Result<Vec<(String, Option<String>)>> {
    Ok(conn
        .prepare_cached(
            "SELECT m.name, r.error FROM project_renames r JOIN machines m ON m.id = r.machine_id
                JOIN projects p ON p.id = r.project_id JOIN workspaces w ON w.id = p.workspace_id
                WHERE w.identifier = ?1 AND r.old = ?2 ORDER BY m.name",
        )?
        .query_map([workspace, from], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Records what `host` answered to a rename: done takes the row away, a
/// refusal is kept with why. Returns whether the rename waits for no
/// machine now.
pub fn renamed(
    conn: &Connection,
    rename: &Rename,
    host: &str,
    error: Option<String>,
    now: i64,
) -> Result<bool> {
    const OF: &str = "machine_id = ?3 AND old = ?2 AND project_id IN (SELECT p.id FROM projects p
        JOIN workspaces w ON w.id = p.workspace_id WHERE w.identifier = ?1)";
    let on = machines::id_of(conn, host)?;
    match error {
        None => conn.execute(
            &format!("DELETE FROM project_renames WHERE {OF}"),
            params![rename.workspace, rename.from, on],
        )?,
        Some(why) => conn.execute(
            &format!("UPDATE project_renames SET error = ?4, updated_at = ?5 WHERE {OF}"),
            params![rename.workspace, rename.from, on, why, now],
        )?,
    };
    Ok(renames_of(conn, &rename.workspace, &rename.from)?.is_empty())
}

/// Calls the project `from` `to`. What the hub keeps of it is the
/// project's, whatever it is called; the old name is noted as one it had,
/// for what is placed by an old directory (past sessions' transcripts, a
/// machine that has not moved it yet). Returns how many notes it has.
pub fn relabel(
    conn: &Connection,
    workspace: &str,
    from: &str,
    to: &str,
    now: i64,
) -> Result<usize> {
    let tx = conn.unchecked_transaction()?;
    let project_id = projects::rename(&tx, workspace, from, to, now)?;
    let workspace_id: Id<WorkspaceRecord> = tx.query_row(
        "SELECT workspace_id FROM projects WHERE id = ?1",
        [project_id],
        |r| r.get(0),
    )?;
    tx.execute(
        "DELETE FROM project_aliases WHERE workspace_id = ?1 AND name IN (?2, ?3)",
        params![workspace_id, from, to],
    )?;
    let alias = AliasRecord {
        id: Id::NEW,
        workspace_id,
        name: from.to_owned(),
        project_id,
        created_at: now,
        updated_at: now,
    };
    insert(&tx, &alias)?;
    let notes: i64 = tx.query_row(
        "SELECT count(*) FROM notes WHERE project_id = ?1",
        [project_id],
        |r| r.get(0),
    )?;
    tx.commit()?;
    Ok(usize::try_from(notes)?)
}

#[cfg(test)]
mod tests;
