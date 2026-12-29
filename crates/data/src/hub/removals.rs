//! Removals and renames of project directories that wait for a machine: a
//! project removed "everywhere", or renamed, while a machine that has its
//! directory is offline is deleted or moved there when it comes back.

use anyhow::Result;
use rusqlite::{Connection, params};

use crate::{
    db::record::{save, select},
    record,
};

record! {
    #[derive(Debug, Clone)]
    pub struct RemovalRecord in "project_removals" [workspace, project, host] {
        pub workspace: String,
        pub project: String,
        pub host: String,
        pub force: bool,
        pub at: i64,
        /// Why the last try failed.
        pub error: Option<String>,
    }
}

record! {
    #[derive(Debug, Clone)]
    pub struct RenameRecord in "project_renames" [workspace, old, host] {
        pub workspace: String,
        pub old: String,
        pub new: String,
        pub host: String,
        pub at: i64,
        pub error: Option<String>,
    }
}

record! {
    /// A project's former name.
    #[derive(Debug, Clone)]
    pub struct AliasRecord in "project_aliases" [workspace, old] {
        pub workspace: String,
        pub old: String,
        pub new: String,
        pub at: i64,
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
    let removal = RemovalRecord {
        workspace: workspace.to_owned(),
        project: project.to_owned(),
        host: host.to_owned(),
        force,
        at: now,
        error: None,
    };
    save(conn, &removal)?;
    Ok(())
}

/// The removals waiting for `host`.
pub fn of_host(conn: &Connection, host: &str) -> Result<Vec<Removal>> {
    let waiting = select::<RemovalRecord>(conn, "WHERE host = ?1 ORDER BY at", [host])?;
    Ok(waiting
        .into_iter()
        .map(|r| Removal {
            workspace: r.workspace,
            project: r.project,
            force: r.force,
        })
        .collect())
}

/// The machines a project's removal still waits for, with why the last
/// try failed.
pub fn of_project(
    conn: &Connection,
    workspace: &str,
    project: &str,
) -> Result<Vec<(String, Option<String>)>> {
    let waiting = select::<RemovalRecord>(
        conn,
        "WHERE workspace = ?1 AND project = ?2 ORDER BY host",
        [workspace, project],
    )?;
    Ok(waiting.into_iter().map(|r| (r.host, r.error)).collect())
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
    let key = params![removal.workspace, removal.project, host];
    match error {
        None => {
            conn.execute(
                "DELETE FROM project_removals WHERE workspace = ?1 AND project = ?2 AND host = ?3",
                key,
            )?;
        }
        Some(why) => {
            conn.execute(
                "UPDATE project_removals SET error = ?4, at = ?5
                    WHERE workspace = ?1 AND project = ?2 AND host = ?3",
                params![removal.workspace, removal.project, host, why, now],
            )?;
        }
    }
    Ok(of_project(conn, &removal.workspace, &removal.project)?.is_empty())
}

/// Forgets a project's waiting removals (it was made again).
pub fn cancel(conn: &Connection, workspace: &str, project: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM project_removals WHERE workspace = ?1 AND project = ?2",
        params![workspace, project],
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

/// Notes that `host` still has to move the project's directory.
pub fn add_rename(conn: &Connection, rename: &Rename, host: &str, now: i64) -> Result<()> {
    let rename = RenameRecord {
        workspace: rename.workspace.clone(),
        old: rename.from.clone(),
        new: rename.to.clone(),
        host: host.to_owned(),
        at: now,
        error: None,
    };
    save(conn, &rename)?;
    Ok(())
}

/// The renames waiting for `host`.
pub fn renames_of_host(conn: &Connection, host: &str) -> Result<Vec<Rename>> {
    let waiting = select::<RenameRecord>(conn, "WHERE host = ?1 ORDER BY at", [host])?;
    Ok(waiting
        .into_iter()
        .map(|r| Rename {
            workspace: r.workspace,
            from: r.old,
            to: r.new,
        })
        .collect())
}

/// The machines a rename still waits for, with why the last try failed.
pub fn renames_of(
    conn: &Connection,
    workspace: &str,
    from: &str,
) -> Result<Vec<(String, Option<String>)>> {
    let waiting = select::<RenameRecord>(
        conn,
        "WHERE workspace = ?1 AND old = ?2 ORDER BY host",
        [workspace, from],
    )?;
    Ok(waiting.into_iter().map(|r| (r.host, r.error)).collect())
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
    match error {
        None => conn.execute(
            "DELETE FROM project_renames WHERE workspace = ?1 AND old = ?2 AND host = ?3",
            params![rename.workspace, rename.from, host],
        )?,
        Some(why) => conn.execute(
            "UPDATE project_renames SET error = ?4, at = ?5
                WHERE workspace = ?1 AND old = ?2 AND host = ?3",
            params![rename.workspace, rename.from, host, why, now],
        )?,
    };
    Ok(renames_of(conn, &rename.workspace, &rename.from)?.is_empty())
}

/// Moves everything the hub keeps under the project `from` to `to`: its
/// row of the registry, its notes, its settings, the sessions placed in
/// it, waiting removals and requests; and
/// notes the old name as an alias, for what is placed by an old directory
/// (past sessions' transcripts). Returns how many notes moved.
pub fn relabel(
    conn: &Connection,
    workspace: &str,
    from: &str,
    to: &str,
    now: i64,
) -> Result<usize> {
    let tx = conn.unchecked_transaction()?;
    let notes = tx.execute(
        "UPDATE notes SET project = ?3 WHERE workspace = ?1 AND project = ?2",
        params![workspace, from, to],
    )?;
    tx.execute(
        "UPDATE settings SET scope_id = ?2 WHERE scope = 'project' AND scope_id = ?1",
        params![format!("{workspace}/{from}"), format!("{workspace}/{to}")],
    )?;
    tx.execute(
        "UPDATE sessions SET project = ?3 WHERE workspace = ?1 AND project = ?2",
        params![workspace, from, to],
    )?;
    tx.execute(
        "UPDATE sessions SET place = ?3 WHERE workspace = ?1 AND place = ?2",
        params![workspace, from, to],
    )?;
    tx.execute(
        "UPDATE project_removals SET project = ?3 WHERE workspace = ?1 AND project = ?2",
        params![workspace, from, to],
    )?;
    crate::hub::projects::rename(&tx, workspace, from, to)?;
    // NOTE: an alias of an alias follows the newest name
    tx.execute(
        "UPDATE project_aliases SET new = ?3 WHERE workspace = ?1 AND new = ?2",
        params![workspace, from, to],
    )?;
    tx.execute(
        "DELETE FROM project_aliases WHERE workspace = ?1 AND old = ?2",
        params![workspace, to],
    )?;
    let alias = AliasRecord {
        workspace: workspace.to_owned(),
        old: from.to_owned(),
        new: to.to_owned(),
        at: now,
    };
    save(&tx, &alias)?;
    tx.commit()?;
    Ok(notes)
}

#[cfg(test)]
mod tests;
