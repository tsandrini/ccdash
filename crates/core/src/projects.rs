//! A project's directory on a machine: made, looked at, and deleted for
//! the panel (Projects › New project, a project's Remove).
//!
//! A project is a directory directly under a workspace. Making one is
//! `mkdir` and `git init`, nothing more: ccdash never commits. Deleting
//! one is refused while a session works in it, and, unless the owner saw
//! what goes with it and said so (`force`), while it holds work that exists
//! nowhere else: uncommitted files, commits on no remote, stashes, or
//! worktrees outside it.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde::{Deserialize, Serialize};

use crate::TS;

/// What the hub asks a machine to do with a project's directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ProjectOp {
    /// `mkdir` and `git init`.
    Create,
    /// What it holds and what would be lost with it.
    Inspect,
    /// Delete it; `force` also when work would be lost with it.
    Delete { force: bool },
    /// Move it to the name `to` in the same workspace, its worktrees
    /// repaired.
    Rename { to: String },
}

/// A machine's answer to a project ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectReply {
    /// What the directory holds (`Inspect`).
    Facts(ProjectFacts),
    /// What was done, in words (`Create`, `Delete`).
    Done(String),
}

/// A project's directory on one machine, as `Inspect` finds it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ProjectFacts {
    pub exists: bool,
    /// It is a git repository.
    pub git: bool,
    #[ts(type = "number")]
    pub bytes: u64,
    #[ts(type = "number")]
    pub files: u64,
    /// Changed and untracked files.
    pub dirty: u32,
    /// Commits no remote has (every commit, without a remote).
    pub unpushed: u32,
    pub stashes: u32,
    pub remotes: u32,
    pub branch: Option<String>,
    /// Worktrees of the repository that live outside its directory: they
    /// break with it.
    pub outside_worktrees: Vec<String>,
    /// Live sessions working in it.
    pub sessions: u32,
}

impl ProjectFacts {
    /// What would be lost with the directory, in words; none when nothing.
    pub fn at_stake(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.dirty > 0 {
            out.push(format!("{} uncommitted file(s)", self.dirty));
        }
        if self.unpushed > 0 {
            out.push(format!("{} commit(s) on no remote", self.unpushed));
        }
        if self.stashes > 0 {
            out.push(format!("{} stash(es)", self.stashes));
        }
        if !self.outside_worktrees.is_empty() {
            out.push(format!(
                "{} worktree(s) outside it",
                self.outside_worktrees.len()
            ));
        }
        out
    }
}

/// Whether `name` can be a project's directory: one plain name.
pub fn valid_name(name: &str) -> bool {
    (1..=100).contains(&name.len())
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The project `name`'s directory under the workspace directory `root`.
///
/// # Errors
///
/// A name that is no plain directory name.
pub fn dir_of(root: &Path, name: &str) -> Result<PathBuf, String> {
    if !valid_name(name) {
        return Err(format!(
            "{name:?} is no project name: letters, digits, '.', '_' and '-', not starting with '.' or '-'"
        ));
    }
    Ok(root.join(name))
}

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Makes the project's directory and a git repository in it.
///
/// # Errors
///
/// The workspace has no directory here, the directory exists, or
/// `mkdir`/`git init` failed.
pub fn create(root: &Path, name: &str) -> Result<String, String> {
    let dir = dir_of(root, name)?;
    if !root.is_dir() {
        return Err(format!(
            "the workspace has no directory here ({})",
            root.display()
        ));
    }
    fs::create_dir(&dir).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => format!("{} exists already", dir.display()),
        _ => format!("making {}: {e}", dir.display()),
    })?;
    if git(&dir, &["init", "--quiet"]).is_none() {
        let _ = fs::remove_dir(&dir);
        return Err(format!("git init failed in {}", dir.display()));
    }
    Ok(format!(
        "{} made, with an empty git repository",
        dir.display()
    ))
}

/// Whether `cwd` lies in `dir`.
fn within(cwd: &str, dir: &Path) -> bool {
    Path::new(cwd).starts_with(dir)
}

/// What the project's directory holds; `live` are the working
/// directories of the sessions running on this machine.
pub fn inspect(root: &Path, name: &str, live: &[String]) -> Result<ProjectFacts, String> {
    let dir = dir_of(root, name)?;
    let Ok(meta) = fs::symlink_metadata(&dir) else {
        return Ok(ProjectFacts::default());
    };
    if !meta.is_dir() {
        return Err(format!("{} is no directory", dir.display()));
    }
    let mut facts = ProjectFacts {
        exists: true,
        sessions: u32::try_from(live.iter().filter(|c| within(c, &dir)).count())
            .unwrap_or(u32::MAX),
        ..ProjectFacts::default()
    };
    let (bytes, files) = size(&dir);
    facts.bytes = bytes;
    facts.files = files;
    facts.git = dir.join(".git").exists();
    if !facts.git {
        return Ok(facts);
    }
    let count = |text: Option<String>| -> u32 {
        u32::try_from(text.map_or(0, |t| t.lines().filter(|l| !l.trim().is_empty()).count()))
            .unwrap_or(u32::MAX)
    };
    facts.dirty = count(git(
        &dir,
        &["status", "--porcelain", "--untracked-files=normal"],
    ));
    facts.stashes = count(git(&dir, &["stash", "list"]));
    facts.remotes = count(git(&dir, &["remote"]));
    facts.unpushed = git(
        &dir,
        &["rev-list", "--count", "--all", "--not", "--remotes"],
    )
    .and_then(|n| n.trim().parse().ok())
    .unwrap_or(0);
    facts.branch = git(&dir, &["symbolic-ref", "--short", "-q", "HEAD"])
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty());
    let real = real_path(&dir);
    facts.outside_worktrees = linked_worktrees(&dir)
        .into_iter()
        .filter(|(_, at)| !at.starts_with(&real))
        .map(|(raw, _)| raw)
        .collect();
    Ok(facts)
}

/// `path` resolved on disk (links, Windows' short names), as itself when
/// it cannot be.
fn real_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

/// The worktrees git lists after the repository's own (always the first):
/// each as git wrote it and resolved on disk. Git writes `C:/…` on
/// Windows where the directory may be known as `C:\…\RUNNER~1\…`, so
/// only the resolved paths are compared.
fn linked_worktrees(dir: &Path) -> Vec<(String, PathBuf)> {
    let list = git(dir, &["worktree", "list", "--porcelain"]).unwrap_or_default();
    listed_worktrees(&list)
        .into_iter()
        .map(|raw| (raw.to_owned(), real_path(Path::new(raw))))
        .collect()
}

/// The worktree paths of `git worktree list --porcelain`, the repository's
/// own (the first) left out.
fn listed_worktrees(list: &str) -> Vec<&str> {
    list.lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .skip(1)
        .collect()
}

/// Bytes and files under `dir`, links not followed.
fn size(dir: &Path) -> (u64, u64) {
    let (mut bytes, mut files) = (0, 0);
    let mut stack = vec![dir.to_owned()];
    while let Some(at) = stack.pop() {
        let Ok(entries) = fs::read_dir(&at) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                bytes += meta.len();
                files += 1;
            }
        }
    }
    (bytes, files)
}

/// Deletes the project's directory: never while a session works in it,
/// and only with `force` when work would be lost with it.
///
/// # Errors
///
/// Why not, in words for the panel.
pub fn delete(root: &Path, name: &str, live: &[String], force: bool) -> Result<String, String> {
    let dir = dir_of(root, name)?;
    let facts = inspect(root, name, live)?;
    if !facts.exists {
        return Ok(format!("{} was not here", dir.display()));
    }
    if facts.sessions > 0 {
        return Err(format!(
            "{} session(s) work in {}: stop them first",
            facts.sessions,
            dir.display()
        ));
    }
    let stake = facts.at_stake();
    if !force && !stake.is_empty() {
        return Err(format!(
            "{} holds {}: confirm that it may go",
            dir.display(),
            stake.join(", ")
        ));
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("deleting {}: {e}", dir.display()))?;
    Ok(format!("{} deleted", dir.display()))
}

/// Moves the project's directory to `to`, never while a session works in
/// it; git's links to its worktrees (inside it, and elsewhere) are
/// repaired after the move.
///
/// # Errors
///
/// Why not, in words for the panel.
pub fn rename(root: &Path, name: &str, to: &str, live: &[String]) -> Result<String, String> {
    let (from, dest) = (dir_of(root, name)?, dir_of(root, to)?);
    let facts = inspect(root, name, live)?;
    if !facts.exists {
        // NOTE: a rename queued for a machine without it, or done already, is no failure
        return Ok(if dest.is_dir() {
            format!("{} is there already", dest.display())
        } else {
            format!("{} was not here", from.display())
        });
    }
    if facts.sessions > 0 {
        return Err(format!(
            "{} session(s) work in {}: stop them first",
            facts.sessions,
            from.display()
        ));
    }
    if fs::symlink_metadata(&dest).is_ok() {
        return Err(format!("{} exists already", dest.display()));
    }
    // NOTE: where git keeps the worktrees now; those inside move with the directory
    // NOTE: git gets its own paths back, never Windows' `\\?\` resolved form
    let linked: Vec<PathBuf> = if facts.git {
        let real = real_path(&from);
        linked_worktrees(&from)
            .into_iter()
            .map(|(raw, at)| {
                at.strip_prefix(&real)
                    .map_or_else(|_| PathBuf::from(&raw), |rest| dest.join(rest))
            })
            .collect()
    } else {
        Vec::new()
    };
    fs::rename(&from, &dest)
        .map_err(|e| format!("moving {} to {}: {e}", from.display(), dest.display()))?;
    if facts.git {
        let mut args: Vec<String> = vec!["worktree".into(), "repair".into()];
        args.extend(linked.iter().map(|p| p.display().to_string()));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        if git(&dest, &args).is_none() {
            return Ok(format!(
                "{} moved to {}; git worktree repair failed there: run it by hand",
                from.display(),
                dest.display()
            ));
        }
    }
    Ok(format!("{} moved to {}", from.display(), dest.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ccdash-projects-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_repositorys_own_checkout_is_never_a_linked_worktree() {
        // NOTE: as git for Windows writes it, whatever the directory is called here
        let list = "worktree C:/Users/runneradmin/AppData/Local/Temp/p\nHEAD abc\nbranch refs/heads/main\n\n\
            worktree C:/Users/runneradmin/AppData/Local/Temp/p/.claude/worktrees/fix\nHEAD abc\n";
        assert_eq!(
            listed_worktrees(list),
            ["C:/Users/runneradmin/AppData/Local/Temp/p/.claude/worktrees/fix"]
        );
        assert!(listed_worktrees("").is_empty());
    }

    #[test]
    fn names_are_one_plain_directory() {
        for good in ["blog", "my-site", "a.b_c", "x1"] {
            assert!(valid_name(good), "{good}");
        }
        for bad in [
            "",
            ".",
            "..",
            ".hidden",
            "-x",
            "a/b",
            "a b",
            "ä",
            &"x".repeat(101),
        ] {
            assert!(!valid_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn made_once_as_an_empty_repository() {
        let root = root("create");
        create(&root, "test-private").unwrap();
        assert!(root.join("test-private/.git").is_dir());
        assert!(
            create(&root, "test-private")
                .unwrap_err()
                .contains("exists already")
        );
        assert!(create(&root, "../escape").is_err());
        assert!(
            create(&root.join("nope"), "x")
                .unwrap_err()
                .contains("no directory")
        );
        let facts = inspect(&root, "test-private", &[]).unwrap();
        assert!(facts.exists && facts.git);
        assert_eq!((facts.dirty, facts.unpushed, facts.stashes), (0, 0, 0));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn renaming_moves_the_directory_and_repairs_its_worktrees() {
        let root = root("rename");
        create(&root, "old").unwrap();
        let old = root.join("old");
        let ok = |args: &[&str]| assert!(git(&old, args).is_some(), "git {args:?}");
        ok(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "--allow-empty",
            "-qm",
            "x",
        ]);
        ok(&["worktree", "add", "-q", ".claude/worktrees/fix"]);
        let outside = root.join("elsewhere-wt");
        ok(&["worktree", "add", "-q", outside.to_str().unwrap()]);
        assert!(
            rename(
                &root,
                "old",
                "new",
                &[root.join("old/x").display().to_string()]
            )
            .is_err()
        );
        assert!(
            rename(&root, "missing", "new", &[])
                .unwrap()
                .contains("was not here")
        );
        let done = rename(&root, "old", "new", &[]).unwrap();
        assert!(done.contains("moved") && !done.contains("failed"), "{done}");
        let new = root.join("new");
        assert!(!old.exists() && new.join(".git").is_dir());
        let list = git(&new, &["worktree", "list", "--porcelain"]).unwrap();
        assert!(list.contains("new/.claude/worktrees/fix"), "{list}");
        assert!(!list.contains("prunable"), "every link repaired: {list}");
        assert!(git(&new.join(".claude/worktrees/fix"), &["status"]).is_some());
        assert!(
            git(&outside, &["status"]).is_some(),
            "the outside worktree finds its repository"
        );
        assert!(
            rename(&root, "old", "new", &[])
                .unwrap()
                .contains("there already")
        );
        create(&root, "taken").unwrap();
        assert!(
            rename(&root, "new", "taken", &[])
                .unwrap_err()
                .contains("exists already")
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn deleting_guards_work_and_sessions() {
        let root = root("delete");
        create(&root, "p").unwrap();
        let dir = root.join("p");
        fs::write(dir.join("notes.txt"), "work").unwrap();
        let facts = inspect(&root, "p", &[]).unwrap();
        assert_eq!(facts.dirty, 1);
        assert_eq!(facts.at_stake(), ["1 uncommitted file(s)"]);
        let refused = delete(&root, "p", &[], false).unwrap_err();
        assert!(refused.contains("uncommitted"), "{refused}");
        let live = [dir.join("sub").display().to_string()];
        let busy = delete(&root, "p", &live, true).unwrap_err();
        assert!(busy.contains("session"), "{busy}");
        assert!(dir.exists());
        delete(&root, "p", &[], true).unwrap();
        assert!(!dir.exists());
        assert!(
            delete(&root, "p", &[], false)
                .unwrap()
                .contains("was not here")
        );
        // NOTE: a clean repository goes without force
        create(&root, "clean").unwrap();
        delete(&root, "clean", &[], false).unwrap();
        assert!(!root.join("clean").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
