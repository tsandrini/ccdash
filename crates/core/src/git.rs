//! The git branch of a directory, read from `.git/HEAD` without spawning
//! git: the collector reports it with each statusline reading and agents
//! poll.

use std::path::{Path, PathBuf};

/// Characters of a detached `HEAD` shown in place of a branch.
const SHORT_HASH: usize = 8;

/// The branch checked out in the repository holding `dir`: the name for
/// `ref: refs/heads/<name>`, the first 8 characters of the hash for a
/// detached `HEAD`. Walks up from `dir` to the first `.git`, which is a
/// directory, or a file pointing at one (`gitdir: …`, worktrees and
/// submodules). None outside a repository or when `HEAD` is unreadable.
///
/// ```ignore
/// assert_eq!(git::branch(Path::new("/src/ccdash/web")).as_deref(), Some("main"));
/// ```
pub fn branch(dir: &Path) -> Option<String> {
    let head = std::fs::read_to_string(git_dir(dir)?.join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(name) = head.strip_prefix("ref:") {
        let name = name.trim();
        let name = name.strip_prefix("refs/heads/").unwrap_or(name);
        return (!name.is_empty()).then(|| name.to_owned());
    }
    (head.len() >= SHORT_HASH && head.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| head[..SHORT_HASH].to_owned())
}

/// The git directory of the repository holding `dir`.
fn git_dir(dir: &Path) -> Option<PathBuf> {
    for at in dir.ancestors() {
        let dot = at.join(".git");
        let Ok(meta) = std::fs::metadata(&dot) else {
            continue;
        };
        if meta.is_dir() {
            return Some(dot);
        }
        let text = std::fs::read_to_string(&dot).ok()?;
        let target = Path::new(text.lines().next()?.strip_prefix("gitdir:")?.trim());
        return Some(if target.is_absolute() {
            target.to_owned()
        } else {
            at.join(target)
        });
    }
    None
}

#[cfg(test)]
mod tests;
