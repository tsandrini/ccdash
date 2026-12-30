//! The hub's database as the files of `migrations/` make it; `schema.sql`
//! beside them is the result. A table's row is a record in the module that
//! has its SQL, and the tests here hold the two together. How a table is
//! changed: `docs/database.md`.

use std::path::Path;

use anyhow::Result;
use rusqlite::Connection;

use super::legacy;
use crate::{
    db::{self, Migration},
    migrations,
};

pub(crate) const MIGRATIONS: &[Migration] = migrations!(
    "migrations": "0008-baseline",
    "0009-workspace-and-project-ids",
    "0010-machine-ids",
    "0011-session-ids",
    "0012-events-with-a-type",
    "0013-notes-keep-their-versions",
    "0014-numbers-by-id",
    "0015-who-did-it",
    "0016-the-syncs-by-id",
    "0017-the-last-old-tables",
    "0018-notes-are-found-by-their-slug",
);

/// The whole schema as it was when the migrations became files.
pub(crate) const BASELINE: Migration = MIGRATIONS[0];

/// What the files add up to.
const SCHEMA: &str = include_str!("../../schema.sql");

/// Brings the database at `path` up to date, one in use copied first. A
/// new one is made at once.
///
/// # Errors
///
/// As [`db::bring_up`].
pub(super) fn bring_up(conn: &Connection, path: &Path) -> Result<()> {
    if db::migrations::create(conn, SCHEMA, MIGRATIONS)? {
        return Ok(());
    }
    db::bring_up(conn, path, MIGRATIONS, legacy::upgrade)
}

/// Makes the tables of a new database in memory.
///
/// # Errors
///
/// The database refuses them.
pub(super) fn new(conn: &Connection) -> Result<()> {
    db::migrations::create(conn, SCHEMA, MIGRATIONS)?;
    Ok(())
}

#[cfg(test)]
mod tests;
