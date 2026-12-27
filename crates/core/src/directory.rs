//! A workspace's directory on a machine: looked at and made for the panel
//! (New workspace), and a project's looked at (New project). Nothing here
//! deletes or moves one: a workspace that is renamed, archived or deleted
//! keeps its directory on every machine.

use std::{
    fs, io,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::{TS, projects};

/// The most directories one look names.
pub const MAX_DIRECTORIES: usize = 500;

/// How long a repository's first commit is looked for: the way there leads
/// through its whole history.
const FIRST_WAIT: Duration = Duration::from_secs(2);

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

/// What tells whether two machines' repositories are the same one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct RepoFacts {
    /// The addresses of its remotes, `origin`'s first, as [`address`] has
    /// them: without who signs in there.
    pub remotes: Vec<String>,
    /// Its first commit, where it has no remote to go by and that is found
    /// in time.
    pub first: Option<String>,
    /// It has no commit yet.
    pub empty: bool,
}

impl RepoFacts {
    /// Whether this and `other` are copies of one repository; none where
    /// that cannot be told.
    pub fn same(&self, other: &Self) -> Option<bool> {
        if !self.remotes.is_empty() && !other.remotes.is_empty() {
            let shared = |a: &String| other.remotes.iter().any(|b| a.eq_ignore_ascii_case(b));
            return Some(self.remotes.iter().any(shared));
        }
        Some(self.first.as_ref()? == other.first.as_ref()?)
    }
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
    /// Of a git repository; none from a collector before protocol 39.
    #[serde(default)]
    pub repo: Option<RepoFacts>,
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
    let git = path.join(".git").exists();
    Ok(DirectoryFacts {
        exists: true,
        other: false,
        repo: git.then(|| repo_at(path)),
        git,
        directories,
        more,
        unfit,
        real: led_to(path),
    })
}

/// What tells the repository at `path` from another.
fn repo_at(path: &Path) -> RepoFacts {
    let urls = projects::git(path, &["config", "--get-regexp", r"^remote\..*\.url$"]);
    let mut remotes: Vec<(bool, String)> = urls
        .iter()
        .flat_map(|all| all.lines())
        .filter_map(|line| line.split_once(' '))
        .filter_map(|(key, url)| Some((key != "remote.origin.url", address(url)?)))
        .collect();
    remotes.sort();
    remotes.dedup();
    let empty = projects::git(path, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_none();
    RepoFacts {
        first: (remotes.is_empty() && !empty)
            .then(|| first_commit(path))
            .flatten(),
        remotes: remotes.into_iter().map(|(_, address)| address).collect(),
        empty,
    }
}

/// A remote's address as two machines' compare: `host/path`, whichever way
/// it is reached. Who signs in, a password in it included, is left out.
/// None for a path on the machine itself, which is another place on the
/// next one.
///
/// # Examples
///
/// ```
/// # use ccdash_core::directory::address;
/// for url in [
///     "git@github.com:me/shop.git",
///     "https://me:secret@GitHub.com/me/shop",
///     "ssh://git@github.com:22/me/shop.git/",
/// ] {
///     assert_eq!(address(url).as_deref(), Some("github.com/me/shop"));
/// }
/// assert_eq!(address("/srv/git/shop.git"), None);
/// assert_eq!(address(r"C:\git\shop"), None);
/// ```
pub fn address(url: &str) -> Option<String> {
    let url = url.trim();
    let (host, path) = match url.split_once("://") {
        Some(("file", _)) => return None,
        Some((_, rest)) => rest.split_once('/')?,
        // NOTE: `host:path`; a drive's letter is no host
        None => match url.split_once(':') {
            Some((host, path)) if host.len() > 1 && !host.contains(['/', '\\']) => (host, path),
            _ => return None,
        },
    };
    let host = host.rsplit('@').next()?;
    let host = host.split_once(':').map_or(host, |(host, _)| host);
    let path = path.trim_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    (!host.is_empty() && !path.is_empty()).then(|| format!("{}/{path}", host.to_lowercase()))
}

/// The first commit of the repository at `path`, the oldest of several;
/// none when it is not found within [`FIRST_WAIT`].
fn first_commit(path: &Path) -> Option<String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-list", "--max-parents=0", "HEAD"])
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let until = Instant::now() + FIRST_WAIT;
    // NOTE: a line per root: nothing that would fill the pipe
    while child.try_wait().ok()?.is_none() {
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let said = child.wait_with_output().ok()?;
    let roots = String::from_utf8_lossy(&said.stdout).into_owned();
    roots.lines().last().map(str::to_owned)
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
