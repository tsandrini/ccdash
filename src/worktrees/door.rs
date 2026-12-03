//! Making and removing the worktrees of sessions: one way in for a
//! session (the plugin's tools), a person (`ccdash worktree`) and a
//! script. A worktree is made at `<repository>/.claude/worktrees/<task>`
//! on the branch `<task>`, gets the ignored files a checkout needs to
//! run, and remembers which session made it. One with work that exists
//! nowhere else is never removed unless told to discard it.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use super::{DIR, parse_list, parse_status};
use crate::util::now_ms;

/// The file in a worktree's git directory that says who made it.
const MARKER: &str = "ccdash.json";
/// The file of a repository that names the ignored files a worktree
/// gets, in gitignore syntax (Claude Code reads the same file).
const INCLUDE_FILE: &str = ".worktreeinclude";
/// What is copied without such a file: local environment files, and the
/// hook configuration a Nix devshell generates.
const INCLUDE_DEFAULT: [&str; 4] = [".env", ".env.*", ".envrc.local", ".pre-commit-config.yaml"];
/// Ignored files copied at most, and the largest one taken.
const INCLUDE_MAX_FILES: usize = 200;
const INCLUDE_MAX_BYTES: u64 = 8 * 1024 * 1024;
/// The longest task name.
const TASK_MAX: usize = 64;
/// How long git may take to check a tree out.
const GIT_TIMEOUT: Duration = Duration::from_secs(300);

/// Who made a worktree, kept in its git directory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Made {
    /// The Claude Code session that asked for it, when one did.
    #[serde(default)]
    pub session: Option<String>,
    /// When, in milliseconds.
    #[serde(default)]
    pub at: i64,
}

/// A worktree `create` made, or found already there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    pub path: PathBuf,
    pub branch: String,
    /// It was there before this call.
    pub existed: bool,
    /// What was done to make it runnable, one line each.
    pub setup: Vec<String>,
}

/// Why `name` cannot name a task, if it cannot: it becomes a directory
/// and a branch.
pub fn task_problem(name: &str) -> Option<String> {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    if name.is_empty() || name.len() > TASK_MAX {
        return Some(format!("a task name has 1 to {TASK_MAX} characters"));
    }
    if !name.chars().all(ok) {
        return Some("a task name has only letters, digits, `-`, `_` and `.`".into());
    }
    if name.starts_with(['.', '-']) || name.ends_with('.') || name.contains("..") {
        return Some(
            "a task name starts with a letter or digit and has no `..` or trailing `.`".into(),
        );
    }
    None
}

/// Runs git in `dir` and gives its output; its own words when it fails.
async fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let run = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(GIT_TIMEOUT, run)
        .await
        .with_context(|| format!("git {} took too long", args.join(" ")))?
        .context("git did not start")?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let said = said
            .lines()
            .map(|l| {
                l.trim_start_matches("fatal: ")
                    .trim_start_matches("error: ")
            })
            .find(|l| !l.trim().is_empty())
            .unwrap_or("it failed without a word")
            .to_owned();
        bail!("git {}: {said}", args.first().copied().unwrap_or_default());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
}

/// The base checkout `repo` must be: a directory whose `.git` is one too.
fn base_checkout(repo: &Path) -> Result<()> {
    let dot = repo.join(".git");
    if dot.is_dir() {
        return Ok(());
    }
    if dot.is_file() {
        bail!(
            "{} is itself a worktree: name the repository it belongs to",
            repo.display()
        );
    }
    bail!("{} is not a git repository", repo.display());
}

/// Whether two paths are the same place, as the file system has them: a
/// link, or git's own spelling of a path, is the place it leads to, and
/// one that is gone is told by the directory that held it.
pub(super) fn same_place(a: &Path, b: &Path) -> bool {
    use crate::workspace::units::real;
    real(a) == real(b)
}

/// The worktree of `task` in the repository at `repo`: made on a branch
/// of that name (a new one from `base`, else from the base checkout's
/// `HEAD`; an existing one is checked out as it is), set up to run, and
/// marked with the `session` that asked. One that is there already comes
/// back untouched.
///
/// # Errors
///
/// A name that cannot be a task, a `repo` that is not a base checkout, a
/// directory in the way that is not this repository's worktree, an
/// unknown `base`, or git's own refusal (the branch is checked out
/// elsewhere).
pub async fn create(
    repo: &Path,
    task: &str,
    base: Option<&str>,
    session: Option<&str>,
) -> Result<Created> {
    if let Some(problem) = task_problem(task) {
        bail!("{problem} (got `{task}`)");
    }
    base_checkout(repo)?;
    let path = repo.join(DIR).join(task);
    let listed = parse_list(&git(repo, &["worktree", "list", "--porcelain"]).await?);
    if let Some(found) = listed
        .iter()
        .skip(1)
        .find(|w| same_place(Path::new(&w.path), &path))
    {
        return Ok(Created {
            path,
            branch: found.branch.clone().unwrap_or_else(|| task.to_owned()),
            existed: true,
            setup: Vec::new(),
        });
    }
    if path.exists() {
        bail!(
            "{} exists and is not a worktree of this repository",
            path.display()
        );
    }
    let target = path.to_string_lossy().into_owned();
    let has_branch = git(
        repo,
        &["rev-parse", "-q", "--verify", &format!("refs/heads/{task}")],
    )
    .await
    .is_ok();
    if has_branch {
        if base.is_some() {
            bail!("the branch `{task}` exists already: it is checked out as it is, without a base");
        }
        git(repo, &["worktree", "add", &target, task]).await?;
    } else {
        let from = base.unwrap_or("HEAD");
        git(
            repo,
            &["rev-parse", "-q", "--verify", &format!("{from}^{{commit}}")],
        )
        .await
        .map_err(|_| anyhow::anyhow!("`{from}` names no commit in this repository"))?;
        git(repo, &["worktree", "add", "-b", task, &target, from]).await?;
    }
    mark(&path, session).await;
    let setup = set_up(repo, &path).await;
    Ok(Created {
        path,
        branch: task.to_owned(),
        existed: false,
        setup,
    })
}

/// Makes the new worktree at `path` of the repository at `repo` ready to
/// run: the ignored files of the base checkout it needs, and direnv
/// where the base checkout allows it. Returns what was done, one line
/// each; nothing here fails the worktree.
pub async fn set_up(repo: &Path, path: &Path) -> Vec<String> {
    let mut setup = Vec::new();
    match include(repo, path).await {
        Ok(copied) if !copied.is_empty() => {
            setup.push(format!(
                "copied from the base checkout: {}",
                copied.join(", ")
            ));
        }
        Ok(_) => {}
        Err(e) => setup.push(format!("ignored files were not copied ({e:#})")),
    }
    setup.extend(direnv(repo, path).await);
    setup
}

/// Leaves the marker in the worktree's git directory; a worktree works
/// without one.
async fn mark(path: &Path, session: Option<&str>) {
    let Ok(dir) = git(path, &["rev-parse", "--absolute-git-dir"]).await else {
        return;
    };
    let made = Made {
        session: session.map(str::to_owned),
        at: now_ms(),
    };
    if let Ok(text) = serde_json::to_string(&made) {
        let _ = std::fs::write(Path::new(&dir).join(MARKER), text);
    }
}

/// Who made the worktree whose git directory is `git_dir`, when ccdash
/// did.
pub fn made(git_dir: &Path) -> Option<Made> {
    serde_json::from_str(&std::fs::read_to_string(git_dir.join(MARKER)).ok()?).ok()
}

/// Copies into the worktree the ignored files of the base checkout it
/// needs to run: those `.worktreeinclude` names, else the usual local
/// ones. Returns what was copied.
async fn include(repo: &Path, path: &Path) -> Result<Vec<String>> {
    let mut args = vec!["ls-files", "-z", "--others", "--ignored"];
    let from_file = repo.join(INCLUDE_FILE).is_file();
    let exclude_from = format!("--exclude-from={INCLUDE_FILE}");
    if from_file {
        args.push(&exclude_from);
    } else {
        for pattern in &INCLUDE_DEFAULT {
            args.extend(["-x", pattern]);
        }
    }
    let wanted = git(repo, &args).await?;
    // NOTE: only what git itself ignores travels: an untracked file may be work in progress
    let ignored = git(
        repo,
        &[
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
        ],
    )
    .await?;
    let ignored: std::collections::HashSet<&str> = ignored.split('\0').collect();
    let mut copied = Vec::new();
    for rel in wanted.split('\0').filter(|rel| !rel.is_empty()) {
        if copied.len() == INCLUDE_MAX_FILES {
            break;
        }
        if rel.starts_with(DIR) || !ignored.contains(rel) {
            continue;
        }
        let (from, to) = (repo.join(rel), path.join(rel));
        let Ok(meta) = std::fs::symlink_metadata(&from) else {
            continue;
        };
        if to.symlink_metadata().is_ok() || meta.len() > INCLUDE_MAX_BYTES {
            continue;
        }
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let done = if meta.file_type().is_symlink() {
            link_like(&from, &to)
        } else if meta.is_file() {
            std::fs::copy(&from, &to).is_ok()
        } else {
            false
        };
        if done {
            copied.push(rel.to_owned());
        }
    }
    Ok(copied)
}

/// Makes `to` a link to what `from` links to.
#[cfg(unix)]
fn link_like(from: &Path, to: &Path) -> bool {
    std::fs::read_link(from)
        .and_then(|target| std::os::unix::fs::symlink(target, to))
        .is_ok()
}

#[cfg(not(unix))]
fn link_like(_from: &Path, _to: &Path) -> bool {
    false
}

/// Allows the worktree's `.envrc` when it is the very file the base
/// checkout has and direnv allows there. Says what it did, or what is
/// left to do.
async fn direnv(repo: &Path, path: &Path) -> Option<String> {
    let theirs = std::fs::read(path.join(".envrc")).ok()?;
    let todo = || Some("run `direnv allow` in the worktree before using its environment".into());
    if std::fs::read(repo.join(".envrc")).ok()? != theirs {
        return todo();
    }
    let status = Command::new("direnv")
        .args(["status", "--json"])
        .current_dir(repo)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await
        .ok()?;
    let status: serde_json::Value = serde_json::from_slice(&status.stdout).ok()?;
    if status["state"]["foundRC"]["allowed"] != 0 {
        return todo();
    }
    let allowed = Command::new("direnv")
        .arg("allow")
        .current_dir(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .is_ok_and(|s| s.success());
    if allowed {
        Some("direnv: allowed, its `.envrc` is the base checkout's".into())
    } else {
        todo()
    }
}

/// Removes the worktree of `task` from the repository at `repo`, and its
/// branch when that is the task's own and nothing is lost with it.
/// Without `discard` a worktree that holds uncommitted files, or commits
/// the base checkout lacks, stays. Returns what was done.
///
/// # Errors
///
/// No such worktree, work that would be lost, or git's own refusal (a
/// locked worktree).
pub async fn remove(repo: &Path, task: &str, discard: bool) -> Result<String> {
    remove_at(repo, &repo.join(DIR).join(task), discard).await
}

/// Removes the worktree at `path` from the repository at `repo`, by the
/// rules of [`remove`]. One whose directory is gone has its registration
/// cleared. The branch goes along only for a worktree in the sessions'
/// place whose branch carries its name.
///
/// # Errors
///
/// As [`remove`].
pub async fn remove_at(repo: &Path, path: &Path, discard: bool) -> Result<String> {
    base_checkout(repo)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let listed = parse_list(&git(repo, &["worktree", "list", "--porcelain"]).await?);
    let Some(found) = listed
        .iter()
        .skip(1)
        .find(|w| same_place(Path::new(&w.path), path))
    else {
        bail!("{} has no worktree at {}", repo.display(), path.display());
    };
    let gone = found.prunable || !path.is_dir();
    if !gone && !discard {
        let (changed, untracked, _) =
            parse_status(&git(path, &["status", "--porcelain=v1", "-z"]).await?);
        let ahead: u32 = git(
            path,
            &["rev-list", "--count", "HEAD", "--not", &listed[0].head],
        )
        .await?
        .trim()
        .parse()
        .unwrap_or(0);
        let mut held = Vec::new();
        if changed > 0 {
            held.push(format!("{changed} changed file(s)"));
        }
        if untracked > 0 {
            held.push(format!("{untracked} new file(s)"));
        }
        if ahead > 0 {
            held.push(format!("{ahead} commit(s) the base checkout lacks"));
        }
        if !held.is_empty() {
            bail!(
                "the worktree `{name}` holds {}: land it first, or discard it",
                held.join(", ")
            );
        }
    }
    let target = path.to_string_lossy().into_owned();
    if gone {
        // NOTE: this one's entry only: another worktree whose directory is
        // gone was not removed, and its entry going would say it was
        crate::workspace::units::clear_registration(&repo.join(".git"), path)?;
        return Ok(format!(
            "cleared the worktree `{name}`, whose directory was gone"
        ));
    }
    if discard {
        git(repo, &["worktree", "remove", "--force", &target]).await?;
    } else {
        git(repo, &["worktree", "remove", &target]).await?;
    }
    let mut done = format!("removed the worktree `{name}`");
    let own_place = same_place(path, &repo.join(DIR).join(&name));
    if own_place && found.branch.as_deref() == Some(name.as_str()) {
        let flag = if discard { "-D" } else { "-d" };
        match git(repo, &["branch", flag, &name]).await {
            Ok(_) => done.push_str(" and its branch"),
            Err(e) => done.push_str(&format!("; its branch stays ({e:#})")),
        }
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktrees::tests::{fixture_commit, fixture_git};

    #[test]
    fn task_names_are_plain() {
        for good in ["fix", "rate-limits", "h16.2_door", "A1"] {
            assert_eq!(task_problem(good), None, "{good}");
        }
        for bad in ["", "a/b", "a b", "..", ".hidden", "-x", "x.", "a..b", "ž"] {
            assert!(task_problem(bad).is_some(), "{bad}");
        }
        assert!(task_problem(&"x".repeat(TASK_MAX + 1)).is_some());
    }

    #[tokio::test]
    async fn a_worktree_is_made_set_up_found_again_and_removed_only_when_nothing_is_lost() {
        let root = std::env::temp_dir().join(format!("ccdash-door-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = root.join("app");
        std::fs::create_dir_all(app.join("src")).unwrap();
        fixture_git(&app, &["init", "-q", "-b", "main"]);
        // NOTE: the door runs git as the machine has it set up: on Windows that converts line ends
        fixture_git(&app, &["config", "core.autocrlf", "false"]);
        std::fs::write(app.join("src/a.rs"), "one\n").unwrap();
        std::fs::write(app.join(".gitignore"), ".env\nbuild/\n").unwrap();
        fixture_commit(&app, "base");
        std::fs::write(app.join(".env"), "KEY=1\n").unwrap();
        std::fs::create_dir_all(app.join("build")).unwrap();
        std::fs::write(app.join("build/out"), "big\n").unwrap();
        std::fs::write(app.join("notes.txt"), "untracked, not ignored\n").unwrap();

        assert!(create(&app, "a/b", None, None).await.is_err());
        assert!(
            create(&root, "fix", None, None).await.is_err(),
            "not a repository"
        );
        assert!(create(&app, "fix", Some("nope"), None).await.is_err());

        let made_one = create(&app, "fix", None, Some("s1")).await.unwrap();
        let fix = app.join(".claude/worktrees/fix");
        assert_eq!(
            (made_one.path.as_path(), made_one.branch.as_str()),
            (fix.as_path(), "fix")
        );
        assert!(!made_one.existed);
        assert_eq!(
            std::fs::read_to_string(fix.join("src/a.rs")).unwrap(),
            "one\n"
        );
        assert_eq!(
            std::fs::read_to_string(fix.join(".env")).unwrap(),
            "KEY=1\n"
        );
        assert!(!fix.join("build").exists() && !fix.join("notes.txt").exists());
        assert!(
            made_one.setup.iter().any(|line| line.contains(".env")),
            "{:?}",
            made_one.setup
        );
        let git_dir = PathBuf::from(fixture_git(&fix, &["rev-parse", "--absolute-git-dir"]));
        assert_eq!(made(&git_dir).unwrap().session.as_deref(), Some("s1"));
        assert!(
            create(&fix, "nested", None, None).await.is_err(),
            "a worktree is no base"
        );

        let again = create(&app, "fix", None, None).await.unwrap();
        assert!(again.existed && again.setup.is_empty());

        // work in it keeps it; the ignored copy alone does not
        assert!(remove(&app, "nope", false).await.is_err());
        std::fs::write(fix.join("src/a.rs"), "two\n").unwrap();
        let kept = remove(&app, "fix", false).await.unwrap_err().to_string();
        assert!(kept.contains("1 changed file"), "{kept}");
        assert!(fix.is_dir());
        std::fs::write(fix.join("src/a.rs"), "one\n").unwrap();
        let done = remove(&app, "fix", false).await.unwrap();
        assert!(done.contains("and its branch"), "{done}");
        assert!(!fix.exists());
        assert!(fixture_git(&app, &["branch", "--list", "fix"]).is_empty());

        // an existing branch is checked out as it is; discarding takes work along
        fixture_git(&app, &["branch", "old"]);
        assert!(create(&app, "old", Some("main"), None).await.is_err());
        let old = create(&app, "old", None, None).await.unwrap();
        std::fs::write(old.path.join("new.txt"), "x\n").unwrap();
        assert!(remove(&app, "old", false).await.is_err());
        assert!(
            remove(&app, "old", true)
                .await
                .unwrap()
                .contains("and its branch")
        );
        assert!(!old.path.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Clearing a worktree whose directory is gone takes that worktree's
    /// entry and no other: another one whose directory is gone too was
    /// not removed, and git goes on listing it.
    #[tokio::test]
    async fn a_worktree_whose_directory_is_gone_is_cleared_alone() {
        let root = std::env::temp_dir().join(format!("ccdash-door-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = root.join("app");
        std::fs::create_dir_all(&app).unwrap();
        fixture_git(&app, &["init", "-q", "-b", "main"]);
        std::fs::write(app.join("a.txt"), "one\n").unwrap();
        fixture_commit(&app, "base");
        let one = create(&app, "one", None, None).await.unwrap();
        let two = create(&app, "two", None, None).await.unwrap();
        std::fs::remove_dir_all(&one.path).unwrap();
        std::fs::remove_dir_all(&two.path).unwrap();

        let done = remove(&app, "one", false).await.unwrap();
        assert!(done.contains("whose directory was gone"), "{done}");
        let listed = fixture_git(&app, &["worktree", "list", "--porcelain"]);
        assert!(!listed.contains("worktrees/one"), "{listed}");
        assert!(listed.contains("worktrees/two"), "{listed}");
        assert!(
            remove(&app, "one", false).await.is_err(),
            "nothing left of it"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
