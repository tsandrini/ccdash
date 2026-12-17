//! Owner-only file modes. Unix applies them; on Windows `set_mode` gives an
//! owner-only mode (no group or other bits) a DACL that lets only the user
//! in, and a file created with a mode takes the DACL of its directory,
//! which `set_mode` made owner-only (the state, runtime and edit dirs).
//! Also a directory's time, which Windows sets through a handle of its own
//! kind, `Scratch`, the directory of one test, and `assert_tests_apart`,
//! the guard of where a crate's tests stand.

use std::{fs::OpenOptions, io, path::Path, time::SystemTime};

/// `OpenOptions::mode` on Unix; nothing elsewhere.
pub trait ModeExt {
    fn mode(&mut self, mode: u32) -> &mut Self;
}

impl ModeExt for OpenOptions {
    #[cfg(unix)]
    fn mode(&mut self, mode: u32) -> &mut Self {
        std::os::unix::fs::OpenOptionsExt::mode(self, mode)
    }

    #[cfg(not(unix))]
    fn mode(&mut self, _mode: u32) -> &mut Self {
        self
    }
}

/// Sets the permission bits of `path` on Unix; on Windows an owner-only
/// mode becomes an owner-only DACL, any other leaves the DACL alone.
///
/// # Errors
///
/// `chmod` (or setting the DACL) failed.
pub fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(windows)]
    {
        if mode & 0o077 == 0 {
            crate::win::owner_only(path)?;
        }
        Ok(())
    }
}

/// Sets the modification time of the directory `dir`.
///
/// # Errors
///
/// The directory cannot be opened, or its time cannot be set.
pub fn set_dir_modified(dir: &Path, time: SystemTime) -> io::Result<()> {
    #[cfg(unix)]
    let opened = std::fs::File::open(dir);
    // NOTE: Windows opens a directory only with backup semantics
    #[cfg(windows)]
    let opened = {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES,
        };
        OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir)
    };
    opened?.set_modified(time)
}

/// A test's own directory, `<name>-<pid>` under the system's temporary
/// one: empty at the start, and removed when the value goes, so also when
/// the test fails. Reads as its path.
#[cfg(any(test, feature = "testing"))]
pub struct Scratch(std::path::PathBuf);

#[cfg(any(test, feature = "testing"))]
impl Scratch {
    /// # Panics
    ///
    /// The directory cannot be made.
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

#[cfg(any(test, feature = "testing"))]
impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

#[cfg(any(test, feature = "testing"))]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The guard of where a crate's tests stand, for a test of the crate to
/// call with its `src` directory. A test module is a file of its own
/// (`#[cfg(test)] mod tests;`, the body in `<module>/tests.rs`): a file
/// with code that changes has cargo build every crate above its own
/// again, so a test edited beside code costs that whole chain, and in a
/// file of its own the crate's test binary alone
/// (`docs/development.md`, "Where a change lands in a file").
///
/// A module the `testing` feature compiles too
/// (`#[cfg(any(test, feature = "testing"))]`) passes: the crates above
/// build it, wherever it stands.
///
/// # Panics
///
/// A Rust file under `src` holds a module with a body behind
/// `#[cfg(test)]` (or `#[cfg(all(test, …))]`): the message names each
/// place and says why. Also when `src` cannot be read.
#[cfg(any(test, feature = "testing"))]
pub fn assert_tests_apart(src: &Path) {
    let mut found = Vec::new();
    let mut dirs = vec![src.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "rs") {
                continue;
            }
            let file = path.strip_prefix(src).unwrap_or(&path).display();
            let mut gated = false;
            for (n, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
                let line = line.trim_start();
                let module = line
                    .split_once("mod ")
                    .is_some_and(|(vis, _)| vis.is_empty() || vis.starts_with("pub"));
                if gated && module && line.ends_with('{') {
                    found.push(format!("{file}:{}", n + 1));
                }
                // NOTE: more attributes and comments may stand between the gate and its module
                gated = line.starts_with("#[cfg(test)]")
                    || line.starts_with("#[cfg(all(test")
                    || (gated && (line.starts_with("#[") || line.starts_with("//")));
            }
        }
    }
    found.sort();
    assert!(
        found.is_empty(),
        "a test module with a body stands in a file with code: {}. A test edited there has cargo \
        build every crate above this one again, which takes seconds; with the tests in a file of \
        their own it builds this crate's test binary alone. Leave `#[cfg(test)] mod tests;` and \
        move the body to `<module>/tests.rs` (docs/development.md, \"Where a change lands in a \
        file\")",
        found.join(", ")
    );
}

#[cfg(test)]
mod tests;
