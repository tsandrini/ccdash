//! `ccdash backup`: a consistent copy of the hub database through SQLite's
//! backup API (page-identical copies dedupe well in restic), checked with
//! `PRAGMA integrity_check` before it replaces the previous copy. And
//! `ccdash migrate`: such a copy brought to this version's schema.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags};

use crate::{db, store};

/// Copies `source` to `dest`, failing before `dest` is touched when the copy
/// does not pass the integrity check.
pub fn backup(source: &Path, dest: &Path) -> Result<()> {
    let src = Connection::open_with_flags(
        source,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("opening {}", source.display()))?;
    db::copy(&src, dest)
}

/// What a rehearsal did.
#[derive(Debug, PartialEq, Eq)]
pub struct Rehearsed {
    /// The version of the schema the database had, and the one it has.
    pub from: i64,
    pub to: i64,
    /// How long the hub's start would take over it.
    pub took: Duration,
}

/// Copies `source` to `dest` and opens the copy as the hub opens its own
/// database, which brings it to this version's schema.
///
/// # Errors
///
/// Both are one file, the copy failed ([`backup`]), or a migration did: the
/// copy is then left as the migrations before it made it.
pub fn rehearse(source: &Path, dest: &Path) -> Result<Rehearsed> {
    let same = source
        .canonicalize()
        .is_ok_and(|a| dest.canonicalize().is_ok_and(|b| a == b));
    if same {
        bail!("{} is the database itself, not a copy", dest.display());
    }
    // NOTE: a log left beside an older copy would be read into the new one
    for side in ["-wal", "-shm"] {
        let mut path = dest.as_os_str().to_owned();
        path.push(side);
        let _ = fs::remove_file(PathBuf::from(path));
    }
    backup(source, dest)?;
    let version = |conn: &Connection| db::migrations::version(conn);
    let from = version(&Connection::open(dest)?)?;
    let started = Instant::now();
    let conn = store::open_writer(dest)?;
    Ok(Rehearsed {
        from,
        to: version(&conn)?,
        took: started.elapsed(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsx::Scratch;

    #[test]
    fn a_rehearsal_leaves_the_database_alone() {
        let dir = Scratch::new("ccdash-rehearse");
        let (src, dest) = (dir.join("hub.db"), dir.join("copy.db"));
        let newest = db::migrations::version(&store::open_writer(&src).unwrap()).unwrap();
        let read = |path: &Path| fs::read(path).unwrap();
        let before = read(&src);
        let done = rehearse(&src, &dest).unwrap();
        assert_eq!((done.from, done.to), (newest, newest));
        assert_eq!(read(&src), before);
        rehearse(&src, &dest).unwrap();

        let said = rehearse(&src, &dir.join("./hub.db")).unwrap_err();
        assert!(said.to_string().contains("not a copy"), "{said}");
        let ahead = Connection::open(&src).unwrap();
        ahead
            .pragma_update(None, "user_version", newest + 1)
            .unwrap();
        drop(ahead);
        let said = rehearse(&src, &dest).unwrap_err();
        assert!(said.to_string().contains("newer ccdash"), "{said}");
    }

    #[test]
    fn copies_and_checks() {
        let dir = std::env::temp_dir().join(format!("ccdash-backup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("hub.db");
        store::open_writer(&src)
            .unwrap()
            .execute(
                "INSERT INTO sessions (id, host, cwd, kind, started_at) VALUES ('s', 'h', '/', 'interactive', 1)",
                [],
            )
            .unwrap();
        let dest = dir.join("copy.db");
        backup(&src, &dest).unwrap();
        let mut left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("copy"))
            .collect();
        left.sort();
        assert_eq!(left, ["copy.db"], "no side files of the partial copy");
        let n: i64 = Connection::open(&dest)
            .unwrap()
            .query_row("SELECT count(*) FROM sessions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        assert!(!dir.join("copy.db.partial").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
