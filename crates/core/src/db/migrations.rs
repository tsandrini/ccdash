//! A database's schema as numbered files of SQL. `user_version` holds the
//! number of the last one that ran; what is newer runs when the database
//! is opened, each file in a transaction of its own.
//!
//! The first file is the baseline, the whole schema at its number, written
//! with `IF NOT EXISTS`: a database from before the files has those tables
//! already. A file that has landed is never edited, only followed by
//! another ([`guard::landed`](super::guard::landed)).

use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use tracing::info;

/// One file of a `migrations` directory.
#[derive(Debug, Clone, Copy)]
pub struct Migration {
    /// Its name without `.sql`: the number, then what it does
    /// (`0009-project-ids`).
    pub file: &'static str,
    pub sql: &'static str,
}

impl Migration {
    /// The version a database is at once it ran.
    pub fn number(&self) -> i64 {
        self.file
            .split('-')
            .next()
            .and_then(|n| n.parse().ok())
            .expect("a migration's file starts with its number")
    }
}

/// The files `$dir/<file>.sql` of the crate as [`Migration`]s, built into
/// the binary. In their order.
///
/// ```ignore
/// const MIGRATIONS: &[Migration] = migrations!("migrations": "0008-baseline", "0009-ids");
/// ```
#[macro_export]
macro_rules! migrations {
    ($dir:literal: $($file:literal),+ $(,)?) => {
        &[$($crate::db::Migration {
            file: $file,
            sql: include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/", $dir, "/", $file, ".sql")),
        }),+]
    };
}

/// The version the database is at: 0 for a new one.
pub fn version(conn: &Connection) -> Result<i64> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

/// Whether the database holds nothing at all.
pub fn is_empty(conn: &Connection) -> Result<bool> {
    Ok(
        conn.query_row("SELECT NOT EXISTS (SELECT 1 FROM sqlite_master)", [], |r| {
            r.get(0)
        })?,
    )
}

/// Makes the tables of a database that holds nothing, at once, from
/// `schema`: what `all` add up to, written out. False for one that holds
/// something, which is left as it is.
///
/// # Errors
///
/// The SQL failed; nothing is made then.
pub fn create(conn: &Connection, schema: &str, all: &[Migration]) -> Result<bool> {
    if !is_empty(conn)? {
        return Ok(false);
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    // NOTE: read once more, as in `apply`
    if !is_empty(&tx)? {
        return Ok(false);
    }
    tx.execute_batch(schema).map_err(|e| told(e, schema))?;
    tx.pragma_update(
        None,
        "user_version",
        all.last().map_or(0, Migration::number),
    )?;
    tx.commit()?;
    Ok(true)
}

/// What of `all` has not run on the database yet.
///
/// # Errors
///
/// The database is ahead of `all`: a newer ccdash has changed it, and what
/// this one would write there may be wrong.
pub fn pending<'a>(conn: &Connection, all: &'a [Migration]) -> Result<&'a [Migration]> {
    let at = version(conn)?;
    let newest = all.last().map_or(0, Migration::number);
    if at > newest {
        bail!(
            "the database is at version {at} and this ccdash knows it up to {newest}: a newer \
            ccdash has changed it. Start that one, or put the copy from before the change back"
        );
    }
    Ok(&all[all.partition_point(|m| m.number() <= at)..])
}

/// Runs what of `all` is pending and returns how many ran. One that fails
/// changes nothing, and none after it runs.
///
/// Foreign keys are not enforced while a file runs, or rebuilding a table
/// would delete what refers to it; they are checked at its end.
///
/// # Errors
///
/// As [`pending`]; a file's SQL failed, or left a reference to nothing.
pub fn run(conn: &Connection, all: &[Migration]) -> Result<usize> {
    let pending = pending(conn, all)?;
    if pending.is_empty() {
        return Ok(0);
    }
    let enforced: bool = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
    conn.pragma_update(None, "foreign_keys", false)?;
    let ran = pending.iter().try_fold(0, |ran, migration| {
        apply(conn, migration)
            .with_context(|| format!("migration {}", migration.file))
            .map(|did| ran + usize::from(did))
    });
    conn.pragma_update(None, "foreign_keys", enforced)?;
    ran
}

/// Runs one file; false when another process just did.
fn apply(conn: &Connection, migration: &Migration) -> Result<bool> {
    let started = Instant::now();
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    // NOTE: read once more: two processes may open the database at once
    if version(&tx)? >= migration.number() {
        return Ok(false);
    }
    tx.execute_batch(migration.sql)
        .map_err(|e| told(e, migration.sql))?;
    let dangling: Vec<(String, String)> = tx
        .prepare("SELECT \"table\", parent FROM pragma_foreign_key_check")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if let Some((table, parent)) = dangling.first() {
        bail!(
            "{} rows refer to nothing, the first one of {table} to {parent}",
            dangling.len()
        );
    }
    tx.pragma_update(None, "user_version", migration.number())?;
    tx.commit()?;
    info!(
        "database: migration {} ran in {} ms",
        migration.file,
        started.elapsed().as_millis()
    );
    Ok(true)
}

/// `e` of running `file`, with the line it is in: SQLite's own words bring
/// all the rest of the file along.
fn told(e: rusqlite::Error, file: &str) -> anyhow::Error {
    let rusqlite::Error::SqlInputError {
        msg, sql, offset, ..
    } = &e
    else {
        return e.into();
    };
    let at = file.len().saturating_sub(sql.len()) + usize::try_from(*offset).unwrap_or(0);
    let line = file.bytes().take(at).filter(|b| *b == b'\n').count() + 1;
    anyhow!("line {line}: {msg}")
}

/// Brings the database at `path`, open as `conn`, up to `all`. One that
/// has been in use is copied first ([`keep_copy`]); `before` runs between
/// the copy and the files.
///
/// # Errors
///
/// As [`run`]; the copy could not be made, and nothing ran then.
pub fn bring_up(
    conn: &Connection,
    path: &Path,
    all: &[Migration],
    before: impl FnOnce(&Connection) -> Result<()>,
) -> Result<()> {
    let from = version(conn)?;
    let copied = if from > 0 && !pending(conn, all)?.is_empty() {
        Some(keep_copy(conn, path, from)?)
    } else {
        None
    };
    before(conn)?;
    run(conn, all).with_context(|| match &copied {
        // NOTE: each file is a transaction of its own: those before the one that failed stay
        Some(copy) => format!(
            "{} is {}; its copy from before is {}",
            path.display(),
            match version(conn) {
                Ok(at) if at == from => "as it was".to_owned(),
                Ok(at) => format!("at version {at} now, it was at {from}"),
                Err(_) => "not to be read".to_owned(),
            },
            copy.display()
        ),
        None => format!("opening {}", path.display()),
    })?;
    if let Some(copy) = copied {
        drop_older_copies(path, &copy);
    }
    Ok(())
}

/// Copies the database to `<name>.v<version>.db` beside it, for its owner
/// alone: what goes back in its place to start the ccdash from before.
fn keep_copy(conn: &Connection, path: &Path, version: i64) -> Result<PathBuf> {
    let copy = path.with_extension(format!("v{version}.db"));
    if is_current(&copy, path) {
        return Ok(copy);
    }
    super::copy(conn, &copy)
        .with_context(|| format!("copying {} before it is changed", path.display()))?;
    info!(
        "database: copied to {} before its migrations",
        copy.display()
    );
    Ok(copy)
}

/// Whether `copy` was made after the last change to the database at `path`.
/// A hub whose migration fails is started again and again, and would write
/// the whole copy each time.
fn is_current(copy: &Path, path: &Path) -> bool {
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    let logged = fs::metadata(log).is_ok_and(|log| log.len() > 0);
    let changed = |file: &Path| fs::metadata(file).and_then(|m| m.modified());
    match (changed(copy), changed(path)) {
        (Ok(made), Ok(database)) => copy.is_file() && !logged && database < made,
        _ => false,
    }
}

/// Removes the copies earlier migrations left: one is enough to go back.
fn drop_older_copies(path: &Path, newest: &Path) {
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem().and_then(|s| s.to_str())) else {
        return;
    };
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let number = name.to_str().and_then(|n| {
            n.strip_prefix(stem)?
                .strip_prefix(".v")?
                .strip_suffix(".db")
        });
        if number.is_some_and(|n| n.parse::<i64>().is_ok()) && entry.path() != newest {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests;
