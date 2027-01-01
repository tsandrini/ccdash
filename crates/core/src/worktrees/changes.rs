//! What a worktree holds that its base checkout lacks, for the panel's
//! review: the files and one diff, from where its branch left the base
//! checkout's to its working tree as it is now, committed or not, new
//! files included. Computed when asked and never kept. Reading only, and
//! without the diff or text conversion programs a repository may
//! configure: this runs on a request from the hub.

use std::{path::Path, process::Stdio};

use serde::{Deserialize, Serialize};
use tokio::{io::AsyncReadExt, process::Command};

use super::{GIT_TIMEOUT, git, parse_list};
use crate::TS;

/// The most diff text sent, in bytes.
pub const DIFF_MAX: usize = 512 * 1024;
/// The largest new file whose content joins the diff.
const NEW_FILE_MAX: u64 = 256 * 1024;
/// The most of one file's diff sent with all of its lines, in bytes.
const FILE_MAX: usize = 1024 * 1024;
/// A diff with so many lines around each change has all of the file.
const WHOLE: &str = "--unified=10000000";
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

/// The commit the changes of the worktree at `path` start from: where its
/// branch left the base checkout's.
async fn start_of(path: &Path) -> Result<String, String> {
    let listed = git(path, &["worktree", "list", "--porcelain"])
        .await
        .ok_or("git did not answer in that directory")?;
    let base_head = parse_list(&listed)
        .first()
        .map(|base| base.head.clone())
        .filter(|head| !head.is_empty())
        .ok_or("that directory belongs to no repository with a checkout")?;
    Ok(git(path, &["merge-base", &base_head, "HEAD"])
        .await
        .map(|out| out.trim().to_owned())
        .filter(|commit| !commit.is_empty())
        .unwrap_or(base_head))
}

/// The diff of the file `rel` git does not track yet, every line of it an
/// addition, at most `max` bytes: with their number (None for a binary
/// file) and whether more came.
async fn additions(path: &Path, rel: &str, max: usize) -> Option<(String, Option<u32>, bool)> {
    let mut args = vec!["diff", "--no-index"];
    args.extend(PLAIN);
    args.extend(["--", "/dev/null", rel]);
    let (text, more) = git_capped(path, &args, max).await?;
    let added = (!text.contains("\nBinary files ")).then(|| {
        text.lines()
            .filter(|line| line.starts_with('+') && !line.starts_with("+++"))
            .count()
    });
    Some((text, added.and_then(|n| u32::try_from(n).ok()), more))
}

/// One file the worktree at `path` changed, by its path `rel` in it: as
/// [`of`] has it, for that file alone, and its diff with every line of the
/// file. `truncated` where that is more than is sent.
///
/// # Errors
///
/// In words for the panel: as [`of`], or the file is not among the
/// changes. So nothing but what the worktree changed can be read.
pub async fn file(path: &Path, rel: &str) -> Result<Changes, String> {
    let from = start_of(path).await?;
    // NOTE: a name is a name here, whatever `*` or `:(top)` is in it
    let asked = |what: &[&'static str]| {
        let mut args = vec!["--literal-pathspecs", "diff"];
        args.extend(what);
        args.extend(PLAIN);
        args.extend([from.as_str(), "--", rel]);
        args
    };
    let (numstat, name_status) = (asked(&["--numstat", "-z"]), asked(&["--name-status", "-z"]));
    let files = files_of(
        &git(path, &numstat).await.unwrap_or_default(),
        &git(path, &name_status).await.unwrap_or_default(),
    );
    let (file, diff, truncated) = if let Some(tracked) = files.into_iter().find(|f| f.path == rel) {
        let (diff, more) = git_capped(path, &asked(&[WHOLE]), FILE_MAX)
            .await
            .ok_or("git did not give the diff")?;
        (tracked, diff, more)
    } else {
        let others = [
            "--literal-pathspecs",
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
            rel,
        ];
        let listed = git(path, &others).await.unwrap_or_default();
        if rel.is_empty() || !listed.split('\0').any(|other| other == rel) {
            return Err(format!("{rel} is not among the changes of that worktree"));
        }
        let (diff, added, more) = additions(path, rel, FILE_MAX)
            .await
            .ok_or("git did not give the diff")?;
        let new = ChangedFile {
            path: rel.to_owned(),
            status: "new".to_owned(),
            added,
            removed: Some(0),
        };
        (new, diff, more)
    };
    Ok(Changes {
        base: from.chars().take(8).collect(),
        files: vec![file],
        diff,
        truncated,
    })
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
    let from = start_of(path).await?;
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
        } else if let Some((text, added, more)) = additions(path, rel, left).await {
            new.added = added;
            diff.push_str(&text);
            truncated |= more;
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
mod tests;
