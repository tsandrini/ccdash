//! Whether a directory can be deleted whole, asked before anything of it
//! goes: git deletes what it can, forgets the worktree all the same, and
//! leaves the rest behind. Unix only: Windows says of no directory
//! beforehand whether it can be deleted.

use std::{
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, PermissionsExt},
    },
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};

/// Why a directory below a worktree cannot be deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// It belongs to this user, who may not change it (root's files from
    /// a container, mostly).
    Owner(u32),
    /// Another file system is mounted there.
    Mount,
}

/// A directory that has to stay, and why.
pub type Stays = (PathBuf, Why);

/// Looks through `dir` for directories whose content this user cannot
/// delete, and returns them. With none, the user's own directories that
/// are closed to writing (a module cache, a copy out of the Nix store) are
/// opened, so that nothing of `dir` stands in the way.
///
/// # Errors
///
/// A directory of the user's own that cannot be opened.
pub fn prepare(dir: &Path) -> Result<Vec<Stays>> {
    // SAFETY: geteuid(2) takes nothing and cannot fail
    prepare_as(dir, unsafe { libc::geteuid() })
}

fn prepare_as(dir: &Path, me: u32) -> Result<Vec<Stays>> {
    loop {
        let found = survey(dir, me)?;
        if !found.stays.is_empty() || found.closed.is_empty() {
            return Ok(found.stays);
        }
        // NOTE: what a closed one holds is seen in the next round
        for closed in found.closed {
            let mode = std::fs::symlink_metadata(&closed)?.permissions().mode();
            std::fs::set_permissions(&closed, PermissionsExt::from_mode(mode | 0o700))
                .with_context(|| format!("opening {}", closed.display()))?;
        }
    }
}

#[derive(Default)]
struct Survey {
    stays: Vec<Stays>,
    /// The user's own directories without all of their own permissions.
    closed: Vec<PathBuf>,
}

fn survey(dir: &Path, me: u32) -> Result<Survey> {
    let device = std::fs::symlink_metadata(dir)?.dev();
    let mut found = Survey::default();
    let mut todo = vec![dir.to_owned()];
    while let Some(at) = todo.pop() {
        let Ok(meta) = std::fs::symlink_metadata(&at) else {
            continue;
        };
        if meta.dev() != device {
            found.stays.push((at, Why::Mount));
            continue;
        }
        let mine = me == 0 || meta.uid() == me;
        if mine && me != 0 && meta.mode() & 0o700 != 0o700 {
            found.closed.push(at.clone());
        }
        let Ok(entries) = std::fs::read_dir(&at) else {
            if !mine {
                found.stays.push((at, Why::Owner(meta.uid())));
            }
            continue;
        };
        let (mut empty, mut others) = (true, false);
        for entry in entries.flatten() {
            empty = false;
            // NOTE: of a link this is the link itself, which is never followed
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                todo.push(entry.path());
            }
            others |= !mine && entry.metadata().is_ok_and(|m| m.uid() != me);
        }
        // NOTE: an empty one goes by the permissions of the directory it is in
        let sticky = meta.mode() & 0o1000 != 0 && others;
        if !mine && !empty && (sticky || !writable(&at)) {
            found.stays.push((at, Why::Owner(meta.uid())));
        }
    }
    found.stays.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(found)
}

fn writable(dir: &Path) -> bool {
    let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `path` is a string that ends in NUL and outlives the call
    unsafe { libc::access(path.as_ptr(), libc::W_OK | libc::X_OK) == 0 }
}

/// `stays` in words, by their paths below `dir`: the first few and how
/// many more.
pub fn in_words(dir: &Path, stays: &[Stays]) -> String {
    const NAMED: usize = 3;
    let mut said: Vec<String> = stays
        .iter()
        .take(NAMED)
        .map(|(path, why)| {
            let path = path.strip_prefix(dir).unwrap_or(path).display();
            match why {
                Why::Owner(0) => format!("`{path}` belongs to root"),
                Why::Owner(uid) => format!("`{path}` belongs to user {uid}"),
                Why::Mount => format!("something is mounted at `{path}`"),
            }
        })
        .collect();
    if stays.len() > NAMED {
        said.push(format!("{} more", stays.len() - NAMED));
    }
    said.join(", ")
}

#[cfg(test)]
mod tests;
