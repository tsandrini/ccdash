//! A copy of a database that is in use.

use std::{
    fs::{self, OpenOptions},
    path::Path,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, backup::Backup};

use crate::fsx::{self, ModeExt};

/// Copies the database open as `source` to `dest` through SQLite's backup
/// API, page by page as it is. `dest` is replaced only by a copy that
/// passed `PRAGMA integrity_check`, and is its owner's alone.
///
/// # Errors
///
/// The copy could not be written (a full disk) or did not pass the check;
/// `dest` is as it was.
pub fn copy(source: &Connection, dest: &Path) -> Result<()> {
    let partial = dest.with_extension("db.partial");
    let _ = fs::remove_file(&partial);
    let copied = into(source, &partial).and_then(|()| {
        fs::rename(&partial, dest).with_context(|| format!("moving into {}", dest.display()))
    });
    if copied.is_err() {
        let _ = fs::remove_file(&partial);
    }
    copied
}

fn into(source: &Connection, partial: &Path) -> Result<()> {
    // NOTE: private before it holds anything
    OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(partial)
        .with_context(|| format!("creating {}", partial.display()))?;
    fsx::set_mode(partial, 0o600)?;
    let mut copy =
        Connection::open(partial).with_context(|| format!("opening {}", partial.display()))?;
    Backup::new(source, &mut copy)?.run_to_completion(256, Duration::from_millis(20), None)?;
    // NOTE: a WAL copy grows -wal/-shm files that the rename leaves behind
    copy.pragma_update(None, "journal_mode", "DELETE")?;
    drop(copy);
    let check = Connection::open_with_flags(partial, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let verdict: String = check.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if verdict != "ok" {
        bail!("integrity check of the copy failed: {verdict}");
    }
    Ok(())
}
