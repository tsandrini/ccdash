//! Removals and renames of project directories that wait for a machine: a
//! project removed "everywhere", or renamed, while a machine that has its
//! directory is offline is deleted or moved there when it comes back.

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
CREATE TABLE IF NOT EXISTS project_renames (
    workspace TEXT NOT NULL,
    old TEXT NOT NULL,
    new TEXT NOT NULL,
    host TEXT NOT NULL,
    at INTEGER NOT NULL,
    error TEXT,
    PRIMARY KEY (workspace, old, host)
);
CREATE TABLE IF NOT EXISTS project_aliases (
    workspace TEXT NOT NULL,
    old TEXT NOT NULL,
    new TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (workspace, old)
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

/// One directory still to move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    pub workspace: String,
    pub from: String,
    pub to: String,
}

/// Notes that `host` still has to move the project's directory.
pub fn add_rename(conn: &Connection, rename: &Rename, host: &str, now: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO project_renames (workspace, old, new, host, at) VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT (workspace, old, host) DO UPDATE SET new = ?3, at = ?5, error = NULL",
        params![rename.workspace, rename.from, rename.to, host, now],
    )?;
    Ok(())
}

/// The renames waiting for `host`.
pub fn renames_of_host(conn: &Connection, host: &str) -> Result<Vec<Rename>> {
    let mut stmt = conn.prepare_cached(
        "SELECT workspace, old, new FROM project_renames WHERE host = ?1 ORDER BY at",
    )?;
    let rows = stmt
        .query_map([host], |r| {
            Ok(Rename {
                workspace: r.get(0)?,
                from: r.get(1)?,
                to: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The machines a rename still waits for, with why the last try failed.
pub fn renames_of(
    conn: &Connection,
    workspace: &str,
    from: &str,
) -> Result<Vec<(String, Option<String>)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT host, error FROM project_renames WHERE workspace = ?1 AND old = ?2 ORDER BY host",
    )?;
    let rows = stmt
        .query_map(params![workspace, from], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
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
/// notes, its settings, the sessions placed in it, waiting removals; and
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
    // NOTE: an alias of an alias follows the newest name
    tx.execute(
        "UPDATE project_aliases SET new = ?3 WHERE workspace = ?1 AND new = ?2",
        params![workspace, from, to],
    )?;
    tx.execute(
        "DELETE FROM project_aliases WHERE workspace = ?1 AND old = ?2",
        params![workspace, to],
    )?;
    tx.execute(
        "INSERT INTO project_aliases (workspace, old, new, at) VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT (workspace, old) DO UPDATE SET new = ?3, at = ?4",
        params![workspace, from, to, now],
    )?;
    tx.commit()?;
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rename_moves_what_the_hub_keeps() {
        let conn = crate::store::memory();
        conn.execute_batch(
            "INSERT INTO notes (workspace, slug, kind, project, title, created_at, updated_at, body)
                VALUES ('w', 'n', 'memory', 'old', 'N', 1, 1, 'x');
            INSERT INTO settings (scope, scope_id, key, value, updated_at)
                VALUES ('project', 'w/old', 'private.project', 'true', 1);
            INSERT INTO sessions (id, host, cwd, kind, started_at, workspace, place)
                VALUES ('s', 'navi', '/w/old', 'interactive', 1, 'w', 'old');",
        )
        .unwrap();
        assert_eq!(relabel(&conn, "w", "old", "mid", 2).unwrap(), 1);
        relabel(&conn, "w", "mid", "new", 3).unwrap();
        let one = |sql: &str| -> String { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(one("SELECT project FROM notes"), "new");
        assert_eq!(one("SELECT scope_id FROM settings"), "w/new");
        assert_eq!(one("SELECT place FROM sessions"), "new");
        assert_eq!(
            one("SELECT group_concat(old || '>' || new) FROM project_aliases ORDER BY old"),
            "old>new,mid>new"
        );
        // NOTE: renamed back, the name is no alias any more
        relabel(&conn, "w", "new", "old", 4).unwrap();
        assert_eq!(
            one("SELECT group_concat(old || '>' || new) FROM project_aliases ORDER BY old"),
            "mid>old,new>old"
        );
    }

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
        let moving = Rename {
            workspace: "w".into(),
            from: "old".into(),
            to: "new".into(),
        };
        add_rename(&conn, &moving, "flat", 5).unwrap();
        assert_eq!(
            renames_of_host(&conn, "flat").unwrap(),
            std::slice::from_ref(&moving)
        );
        assert!(renamed(&conn, &moving, "flat", None, 6).unwrap());
        add(&conn, "w", "q", "flat", false, 5).unwrap();
        cancel(&conn, "w", "q").unwrap();
        assert!(of_host(&conn, "flat").unwrap().is_empty());
    }
}
