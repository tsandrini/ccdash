//! Removals of project directories that wait for a machine: a project
//! removed "everywhere" while a machine that has its directory is offline
//! is deleted there when that machine comes back.

use anyhow::Result;
use rusqlite::{Connection, params};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS project_removals (
    workspace TEXT NOT NULL,
    project TEXT NOT NULL,
    host TEXT NOT NULL,
    force INTEGER NOT NULL,
    at INTEGER NOT NULL,
    error TEXT,
    PRIMARY KEY (workspace, project, host)
);
";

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
    conn.execute(
        "INSERT INTO project_removals (workspace, project, host, force, at) VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT (workspace, project, host) DO UPDATE SET force = ?4, at = ?5, error = NULL",
        params![workspace, project, host, force, now],
    )?;
    Ok(())
}

/// The removals waiting for `host`.
pub fn of_host(conn: &Connection, host: &str) -> Result<Vec<Removal>> {
    let mut stmt = conn.prepare_cached(
        "SELECT workspace, project, force FROM project_removals WHERE host = ?1 ORDER BY at",
    )?;
    let rows = stmt
        .query_map([host], |r| {
            Ok(Removal {
                workspace: r.get(0)?,
                project: r.get(1)?,
                force: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The machines a project's removal still waits for, with why the last
/// try failed.
pub fn of_project(
    conn: &Connection,
    workspace: &str,
    project: &str,
) -> Result<Vec<(String, Option<String>)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT host, error FROM project_removals WHERE workspace = ?1 AND project = ?2 ORDER BY host",
    )?;
    let rows = stmt
        .query_map(params![workspace, project], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removal_waits_for_each_machine() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        add(&conn, "w", "p", "flat", true, 1).unwrap();
        add(&conn, "w", "p", "krup", false, 1).unwrap();
        let flat = of_host(&conn, "flat").unwrap();
        assert_eq!(
            flat,
            [Removal {
                workspace: "w".into(),
                project: "p".into(),
                force: true
            }]
        );
        let krup = of_host(&conn, "krup").unwrap().remove(0);
        assert!(
            !answered(
                &conn,
                &krup,
                "krup",
                Some("1 uncommitted file(s)".into()),
                2
            )
            .unwrap()
        );
        assert_eq!(
            of_project(&conn, "w", "p").unwrap(),
            [
                ("flat".into(), None),
                ("krup".into(), Some("1 uncommitted file(s)".into()))
            ]
        );
        assert!(!answered(&conn, &flat[0], "flat", None, 3).unwrap());
        assert!(answered(&conn, &krup, "krup", None, 4).unwrap());
        add(&conn, "w", "q", "flat", false, 5).unwrap();
        cancel(&conn, "w", "q").unwrap();
        assert!(of_host(&conn, "flat").unwrap().is_empty());
    }
}
