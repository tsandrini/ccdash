//! A workspace's directory on a machine: looked at and made for the panel
//! (New workspace). Nothing here deletes or moves one: a workspace that is
//! renamed, archived or deleted keeps its directory on every machine.

use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::{TS, projects};

/// The most directories one look names.
pub const MAX_DIRECTORIES: usize = 500;

/// What the hub asks a machine to do with a directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectoryOp {
    /// What is there.
    Look,
    /// Make it, with the directories above it that are missing.
    Make,
}

/// A directory directly under the one looked at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Below {
    pub name: String,
    /// It is a git repository, a linked worktree included.
    pub git: bool,
}

/// What a machine has at a path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct DirectoryFacts {
    /// A directory is there.
    pub exists: bool,
    /// Something is there that is no directory.
    pub other: bool,
    /// It is a git repository itself.
    pub git: bool,
    /// The directories directly under it that can be projects, by name.
    pub directories: Vec<Below>,
    /// More were left out ([`MAX_DIRECTORIES`]).
    pub more: bool,
    /// Directories that can be no project for their names (a space in one),
    /// hidden ones not counted.
    #[serde(default)]
    pub unfit: u32,
    /// Where the path leads, when a part of it is a symbolic link.
    #[serde(default)]
    pub real: Option<String>,
}

/// What is at `path`; nothing there is an answer, not an error.
///
/// # Errors
///
/// It cannot be read.
pub fn look(path: &Path) -> Result<DirectoryFacts, String> {
    let said = |e: io::Error| format!("{}: {e}", path.display());
    let meta = match fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(DirectoryFacts::default()),
        Err(e) => return Err(said(e)),
    };
    if !meta.is_dir() {
        return Ok(DirectoryFacts {
            other: true,
            ..DirectoryFacts::default()
        });
    }
    let mut unfit = 0;
    let mut directories: Vec<Below> = Vec::new();
    for entry in fs::read_dir(path).map_err(said)?.flatten() {
        let (dir, name) = (entry.path(), entry.file_name());
        let name = name.to_string_lossy();
        if name.starts_with('.') || !dir.is_dir() {
            continue;
        }
        if projects::valid_name(&name) {
            directories.push(Below {
                git: dir.join(".git").exists(),
                name: name.into_owned(),
            });
        } else {
            unfit += 1;
        }
    }
    directories.sort_by(|a, b| a.name.cmp(&b.name));
    let more = directories.len() > MAX_DIRECTORIES;
    directories.truncate(MAX_DIRECTORIES);
    Ok(DirectoryFacts {
        exists: true,
        other: false,
        git: path.join(".git").exists(),
        directories,
        more,
        unfit,
        real: led_to(path),
    })
}

/// Where `path` leads; none when that is `path` itself.
fn led_to(path: &Path) -> Option<String> {
    // NOTE: Windows gives every path back in its long form (`\\?\C:\…`), link or not
    if cfg!(windows) {
        return None;
    }
    let real = fs::canonicalize(path).ok()?;
    let same = real.components().eq(path.components());
    (!same).then(|| real.to_string_lossy().into_owned())
}

/// Makes the directory `path`; what was made, in words.
///
/// # Errors
///
/// Something is there already, or `mkdir` failed.
pub fn make(path: &Path) -> Result<String, String> {
    if fs::symlink_metadata(path).is_ok() {
        return Err(format!("{} exists already", path.display()));
    }
    fs::create_dir_all(path).map_err(|e| format!("making {}: {e}", path.display()))?;
    Ok(format!("{} made", path.display()))
}

#[cfg(test)]
mod tests;
