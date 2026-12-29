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
);

/// The whole schema as it was when the migrations became files.
pub(crate) const BASELINE: Migration = MIGRATIONS[0];

/// Brings the database at `path` up to date, one in use copied first.
///
/// # Errors
///
/// As [`db::bring_up`].
pub(super) fn bring_up(conn: &Connection, path: &Path) -> Result<()> {
    db::bring_up(conn, path, MIGRATIONS, legacy::upgrade)
}

/// Makes the tables of a new database.
pub(super) fn new(conn: &Connection) -> Result<()> {
    db::migrations::run(conn, MIGRATIONS)?;
    Ok(())
}

#[cfg(test)]
mod tests;
