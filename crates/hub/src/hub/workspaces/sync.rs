//! A workspace's directory in the workspace sync, whose units are paths
//! below each machine's root and know nothing of workspaces: leaving a
//! deleted workspace's units out, and letting a new one's in again.

use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;

use crate::{
    TS,
    workspace::{
        setup::{forget_unit, load_config, save_config, units},
        units::worktree_of,
    },
};

/// What the workspace sync carries of a workspace.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Carried {
    /// Repositories and directories, worktrees left out.
    units: u32,
    /// How large they are on the machines, in bytes.
    #[ts(type = "number")]
    bytes: u64,
}

/// Whether `unit` is `prefix` or lies below it.
fn under(unit: &str, prefix: &str) -> bool {
    unit.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The globs that leave the directory `prefix` and what is in it out.
fn globs(prefix: &str) -> [String; 2] {
    [prefix.to_owned(), format!("{prefix}/*")]
}

/// What the sync carries below any of `prefixes`.
pub(super) fn carried(conn: &Connection, prefixes: &[String]) -> Result<Carried> {
    let mut out = Carried::default();
    let below = |unit: &str| prefixes.iter().any(|prefix| under(unit, prefix));
    for unit in units(conn)?.iter().filter(|u| below(&u.unit)) {
        if worktree_of(&unit.unit).is_none() {
            out.units += 1;
            out.bytes += unit.size;
        }
    }
    Ok(out)
}

/// Leaves everything below `prefix` out of the sync from now on, whatever
/// a machine finds there, and forgets what the hub knew of it. Returns the
/// units whose repositories the hub can delete.
pub(super) fn leave_out(conn: &Connection, prefix: &str, now: i64) -> Result<Vec<String>> {
    let (mut config, _) = load_config(conn)?;
    config.units.retain(|unit, _| !under(unit, prefix));
    config.bundles.retain(|bundle, _| !under(bundle, prefix));
    for glob in globs(prefix) {
        if !config.exclude.contains(&glob) {
            config.exclude.push(glob);
        }
    }
    save_config(conn, &config, now)?;
    let gone: Vec<String> = units(conn)?
        .into_iter()
        .map(|u| u.unit)
        .filter(|unit| under(unit, prefix) && worktree_of(unit).is_none())
        .collect();
    for unit in &gone {
        forget_unit(conn, unit, now)?;
    }
    Ok(gone)
}

/// Lets what is below `prefix` travel again, as far as [`leave_out`] kept
/// it back; whether it did.
pub(super) fn let_in(conn: &Connection, prefix: &str, now: i64) -> Result<bool> {
    let (mut config, _) = load_config(conn)?;
    let before = config.exclude.len();
    let globs = globs(prefix);
    config.exclude.retain(|glob| !globs.contains(glob));
    if config.exclude.len() == before {
        return Ok(false);
    }
    save_config(conn, &config, now)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{
        UnitKind, UnitOverride,
        setup::{Standing, put_unit},
    };

    #[test]
    fn a_deleted_workspace_travels_no_more_until_it_is_made_again() {
        let conn = crate::store::memory();
        for unit in ["a", "a/app", "a/app/.claude/worktrees/x", "ab/app", "b/app"] {
            put_unit(&conn, unit, UnitKind::Git, Standing::Included, Some(10), 1).unwrap();
        }
        let (mut config, _) = load_config(&conn).unwrap();
        let forced = UnitOverride {
            include: Some(true),
            ..UnitOverride::default()
        };
        config.units.insert("a/app".into(), forced);
        save_config(&conn, &config, 1).unwrap();
        assert_eq!(
            carried(&conn, &["a".to_owned()]).unwrap(),
            Carried {
                units: 2,
                bytes: 20
            }
        );

        assert_eq!(leave_out(&conn, "a", 2).unwrap(), ["a", "a/app"]);
        let (config, _) = load_config(&conn).unwrap();
        for out in ["a", "a/app", "a/new", "a/app/.claude/worktrees/x"] {
            assert!(!config.selects(out), "{out}");
        }
        for still in ["ab/app", "b/app"] {
            assert!(config.selects(still), "{still}");
        }
        let left: Vec<String> = units(&conn).unwrap().into_iter().map(|u| u.unit).collect();
        assert_eq!(left, ["ab/app", "b/app"]);

        assert!(let_in(&conn, "a", 3).unwrap());
        assert!(!let_in(&conn, "a", 3).unwrap());
        assert!(load_config(&conn).unwrap().0.selects("a/app"));
    }
}
