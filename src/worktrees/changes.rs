//! What a worktree holds that its base checkout lacks, for the panel's
//! review: the files and one diff, from where its branch left the base
//! checkout's to its working tree as it is now, committed or not, new
//! files included. Computed when asked and never kept. Reading only, and
//! without the diff or text conversion programs a repository may
//! configure: this runs on a request from the hub.

use std::{path::Path, process::Stdio};

use serde::{Deserialize, Serialize};
use tokio::{io::AsyncReadExt, process::Command};
use ts_rs::TS;

use super::{GIT_TIMEOUT, git, parse_list};

/// The most diff text sent, in bytes.
pub const DIFF_MAX: usize = 512 * 1024;
/// The largest new file whose content joins the diff.
const NEW_FILE_MAX: u64 = 256 * 1024;
/// The most files listed.
const FILES_MAX: usize = 500;
/// How every diff is asked for: no renames (a file is its path), and
/// nothing a repository's configuration could make git run.
const PLAIN: [&str; 4] = [
    "--no-renames",
    "--no-ext-diff",
    "--no-textconv",
    "--no-color",
];

/// A file a worktree changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ChangedFile {
    pub path: String,
    /// `modified`, `added`, `deleted`, or `new` for one git does not
    /// track yet.
    pub status: String,
    /// Lines added and removed; None for a binary file.
    pub added: Option<u32>,
    pub removed: Option<u32>,
}

/// What a worktree holds that its base checkout lacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Changes {
    /// The commit the diff starts from, abbreviated: where the worktree's
    /// branch left the base checkout's.
    pub base: String,
    pub files: Vec<ChangedFile>,
    /// One unified diff of all of it, new files as additions.
    pub diff: String,
    /// The diff or the list was cut: there is more than is shown.
    pub truncated: bool,
}

/// Runs a reading git command in `dir` and gives at most `max` bytes of
/// its output with whether more came, whatever its exit status (`diff
/// --no-index` exits 1 when the files differ). None when git did not run
/// or took too long.
async fn git_capped(dir: &Path, args: &[&str], max: usize) -> Option<(String, bool)> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let out = child.stdout.take()?;
    let mut bytes = Vec::new();
    let mut limited = out.take(max as u64 + 1);
    tokio::time::timeout(GIT_TIMEOUT, limited.read_to_end(&mut bytes))
        .await
        .ok()?
        .ok()?;
    let more = bytes.len() > max;
    bytes.truncate(max);
    // NOTE: dropping the child ends a git that still has output to give
    Some((String::from_utf8_lossy(&bytes).into_owned(), more))
}

fn status_word(code: &str) -> &'static str {
    match code.chars().next() {
        Some('A') => "added",
        Some('D') => "deleted",
        _ => "modified",
    }
}

/// The files of `git diff --numstat -z` and `--name-status -z` taken
/// together.
fn files_of(numstat: &str, name_status: &str) -> Vec<ChangedFile> {
    let mut status = std::collections::HashMap::new();
    let mut fields = name_status.split('\0');
    while let (Some(code), Some(path)) = (fields.next(), fields.next()) {
        status.insert(path, status_word(code));
    }
    numstat
        .split('\0')
        .filter_map(|entry| {
            let mut parts = entry.splitn(3, '\t');
            let (added, removed, path) = (parts.next()?, parts.next()?, parts.next()?);
            Some(ChangedFile {
                path: path.to_owned(),
                status: status.get(path).copied().unwrap_or("modified").to_owned(),
                added: added.parse().ok(),
                removed: removed.parse().ok(),
            })
        })
        .collect()
}

/// The lines of a file git does not track yet, as a diff would add them;
/// None for a binary file, one over `NEW_FILE_MAX` or one that cannot be
/// read.
fn lines_of(file: &Path) -> Option<u32> {
    let meta = std::fs::symlink_metadata(file).ok()?;
    if !meta.is_file() || meta.len() > NEW_FILE_MAX {
        return None;
    }
    let bytes = std::fs::read(file).ok()?;
    // NOTE: git's own test for a binary file: a NUL in its first 8000 bytes
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return None;
    }
    let lines = bytes.iter().filter(|b| **b == b'\n').count()
        + usize::from(bytes.last().is_some_and(|b| *b != b'\n'));
    u32::try_from(lines).ok()
}

/// What the worktree at `path` holds that its base checkout lacks: the
/// files, and with `diff` one diff of all of it (without, `diff` is empty
/// and nothing of the files' content is read but the new ones' length).
///
/// # Errors
///
/// In words for the panel: git did not answer there, or the directory is
/// no worktree.
pub async fn of(path: &Path, diff: bool) -> Result<Changes, String> {
    let with_diff = diff;
    let listed = git(path, &["worktree", "list", "--porcelain"])
        .await
        .ok_or("git did not answer in that directory")?;
    let base_head = parse_list(&listed)
        .first()
        .map(|base| base.head.clone())
        .filter(|head| !head.is_empty())
        .ok_or("that directory belongs to no repository with a checkout")?;
    let from = git(path, &["merge-base", &base_head, "HEAD"])
        .await
        .map(|out| out.trim().to_owned())
        .filter(|commit| !commit.is_empty())
        .unwrap_or(base_head);
    let diff_of = |what: &'static str| {
        let mut args = vec!["diff", what, "-z"];
        args.extend(PLAIN);
        args.push(&from);
        args
    };
    let numstat = git(path, &diff_of("--numstat")).await.unwrap_or_default();
    let name_status = git(path, &diff_of("--name-status"))
        .await
        .unwrap_or_default();
    let mut files = files_of(&numstat, &name_status);

    let (mut diff, mut truncated) = if with_diff {
        let mut args = vec!["diff"];
        args.extend(PLAIN);
        args.push(&from);
        git_capped(path, &args, DIFF_MAX)
            .await
            .ok_or("git did not give the diff")?
    } else {
        (String::new(), false)
    };

    let untracked = git(path, &["ls-files", "--others", "--exclude-standard", "-z"])
        .await
        .unwrap_or_default();
    for rel in untracked.split('\0').filter(|rel| !rel.is_empty()) {
        let size = std::fs::symlink_metadata(path.join(rel)).map_or(0, |meta| meta.len());
        let mut new = ChangedFile {
            path: rel.to_owned(),
            status: "new".to_owned(),
            added: None,
            removed: Some(0),
        };
        let left = DIFF_MAX.saturating_sub(diff.len());
        if !with_diff {
            new.added = lines_of(&path.join(rel));
        } else if size > NEW_FILE_MAX || left == 0 {
            truncated = true;
        } else {
            let mut args = vec!["diff", "--no-index"];
            args.extend(PLAIN);
            args.extend(["--", "/dev/null", rel]);
            if let Some((text, more)) = git_capped(path, &args, left).await {
                if !text.contains("\nBinary files ") {
                    let added = text
                        .lines()
                        .filter(|line| line.starts_with('+') && !line.starts_with("+++"))
                        .count();
                    new.added = u32::try_from(added).ok();
                }
                diff.push_str(&text);
                truncated |= more;
            }
        }
        files.push(new);
    }
    if files.len() > FILES_MAX {
        files.truncate(FILES_MAX);
        truncated = true;
    }
    Ok(Changes {
        base: from.chars().take(8).collect(),
        files,
        diff,
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktrees::tests::{fixture_commit, fixture_git};

    #[test]
    fn numstat_and_status_make_the_file_list() {
        let files = files_of(
            &["3\t1\tsrc/a.rs", "-\t-\timg/logo.png", "0\t7\told.txt", ""].join("\0"),
            "M\0src/a.rs\0A\0img/logo.png\0D\0old.txt\0",
        );
        let brief: Vec<_> = files
            .iter()
            .map(|f| (f.path.as_str(), f.status.as_str(), f.added, f.removed))
            .collect();
        assert_eq!(
            brief,
            [
                ("src/a.rs", "modified", Some(3), Some(1)),
                ("img/logo.png", "added", None, None),
                ("old.txt", "deleted", Some(0), Some(7)),
            ]
        );
    }

    #[tokio::test]
    async fn the_changes_of_a_worktree_hold_committed_uncommitted_and_new_files() {
        let root = std::env::temp_dir().join(format!("ccdash-changes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = root.join("app");
        std::fs::create_dir_all(app.join("src")).unwrap();
        fixture_git(&app, &["init", "-q", "-b", "main"]);
        std::fs::write(app.join("src/a.rs"), "one\ntwo\n").unwrap();
        std::fs::write(app.join("gone.txt"), "bye\n").unwrap();
        std::fs::write(app.join(".gitignore"), "build/\n").unwrap();
        fixture_commit(&app, "base");
        fixture_git(
            &app,
            &[
                "worktree",
                "add",
                "-q",
                ".claude/worktrees/fix",
                "-b",
                "fix",
            ],
        );
        let fix = app.join(".claude/worktrees/fix");

        let none = of(&fix, true).await.unwrap();
        assert!(none.files.is_empty() && none.diff.is_empty() && !none.truncated);
        assert_eq!(none.base.len(), 8);

        std::fs::write(fix.join("src/a.rs"), "one\n2\nthree\n").unwrap();
        std::fs::remove_file(fix.join("gone.txt")).unwrap();
        std::fs::write(fix.join("new.md"), "# new\nline\n").unwrap();
        std::fs::create_dir_all(fix.join("build")).unwrap();
        std::fs::write(fix.join("build/out"), "ignored\n").unwrap();
        // the base checkout moves on: that is not the worktree's change
        std::fs::write(app.join("later.txt"), "later\n").unwrap();
        fixture_commit(&app, "later");

        let changes = of(&fix, true).await.unwrap();
        let brief: Vec<_> = changes
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.status.as_str(), f.added, f.removed))
            .collect();
        assert_eq!(
            brief,
            [
                ("gone.txt", "deleted", Some(0), Some(1)),
                ("src/a.rs", "modified", Some(2), Some(1)),
                ("new.md", "new", Some(2), Some(0)),
            ]
        );
        assert!(changes.diff.contains("+three") && changes.diff.contains("-two"));
        assert!(changes.diff.contains("+# new"), "{}", changes.diff);
        assert!(!changes.diff.contains("later") && !changes.diff.contains("ignored"));
        // without the diff: the same files and numbers, nothing of their content
        std::fs::write(fix.join("img.bin"), [0u8, 159, 146, 150]).unwrap();
        std::fs::write(fix.join("open.txt"), "no newline at its end").unwrap();
        let whole = of(&fix, true).await.unwrap();
        let brief = of(&fix, false).await.unwrap();
        assert_eq!(brief.files, whole.files);
        assert_eq!(
            brief.files.last().map(|f| (f.path.as_str(), f.added)),
            Some(("open.txt", Some(1)))
        );
        assert!(
            brief
                .files
                .iter()
                .any(|f| f.path == "img.bin" && f.added.is_none())
        );
        assert!(brief.diff.is_empty() && !brief.truncated && brief.base == whole.base);
        assert!(of(&root, true).await.is_err(), "no repository there");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
