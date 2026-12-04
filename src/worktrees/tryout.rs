//! "Try it here": a worktree's changes brought into its repository's base
//! checkout as uncommitted changes, where the dev server already runs
//! with its data, and taken out again.
//!
//! While a worktree is tried, the files it changed since its branch left
//! the base checkout's (committed or not, new files included) are copied
//! over the base checkout's, and a pass every few seconds keeps them in
//! step with the worktree. What was copied is written down, so "Put it
//! back" restores exactly those files to what the base checkout's commit
//! has, and nothing else.
//!
//! The base checkout's own work is never touched: a file that has changes
//! of its own there is not tried, and a tried file that was edited there
//! afterwards is left as it is, at every step. One worktree at a time per
//! repository. Nothing here commits, stages or merges.

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
    time::UNIX_EPOCH,
};

use ring::digest;
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use super::{GIT_TIMEOUT, git, parse_list};
use crate::{util::now_ms, workspace::units::real};

/// How many paths go on one git command line.
const PATHS_PER_CALL: usize = 200;
/// How many file names a refusal lists before "and N more".
const NAMED: usize = 5;

/// A file of the worktree as it was copied into the base checkout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Applied {
    /// What was put there: the content's fingerprint, None for a file the
    /// worktree deleted.
    hash: Option<String>,
    /// The base checkout's commit has the file: taking it back restores
    /// it; a file it does not have is removed.
    tracked: bool,
    /// The worktree's file when it was copied (length and modification
    /// time): while they stand, it is not read again.
    stamp: Option<(u64, u128)>,
}

/// What is tried in one repository: written next to the collector's
/// state, one file per repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tryout {
    pub repo: PathBuf,
    pub worktree: PathBuf,
    pub since: i64,
    files: BTreeMap<String, Applied>,
    /// Files of the worktree that are not in the base checkout because it
    /// has work of its own in them.
    #[serde(default)]
    left: BTreeSet<String>,
}

/// What a pass did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pass {
    /// Files written or removed in the base checkout.
    pub changed: usize,
    /// The worktree is gone and its files were taken back.
    pub ended: bool,
}

/// Where this machine writes down what is tried: one file per repository.
pub fn dir() -> PathBuf {
    crate::paths::state_dir().join("tryout")
}

/// What a pass over everything tried did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Followed {
    /// The repositories whose base checkout was written to.
    pub repos: Vec<PathBuf>,
    /// Tryouts that ended by themselves: their worktree is gone.
    pub ended: usize,
}

/// A file's content as a fingerprint: equal for equal bytes; a link by
/// where it points. None when it cannot be read or is no file (and for a
/// link where links are no plain thing to make: they stay out there).
fn fingerprint(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    #[cfg(unix)]
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(path).ok()?;
        return Some(format!("link:{}", target.to_string_lossy()));
    }
    if !meta.is_file() {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let sum = digest::digest(&digest::SHA256, &bytes);
    Some(sum.as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// A file's length and modification time; None when it is not there.
fn stamp(path: &Path) -> Option<(u64, u128)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some((meta.len(), modified.as_nanos()))
}

/// Where the tryout of `repo` is written, in `dir`: named by the place as
/// the file system has it, so the collector, the command line and git's
/// own spelling of the path agree.
fn file_of(dir: &Path, repo: &Path) -> PathBuf {
    let sum = digest::digest(&digest::SHA256, real(repo).to_string_lossy().as_bytes());
    let name: String = sum.as_ref()[..12]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    dir.join(format!("{name}.json"))
}

/// The tryouts written in `dir`, each with its file.
fn stored(dir: &Path) -> Vec<(PathBuf, Tryout)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let text = std::fs::read_to_string(&path).ok()?;
            Some((path, serde_json::from_str(&text).ok()?))
        })
        .collect()
}

/// The worktrees tried now, each as the file system has its path
/// (`is_tried` asks), for the machine's report.
pub fn tried(dir: &Path) -> HashSet<PathBuf> {
    stored(dir)
        .into_iter()
        .map(|(_, t)| real(&t.worktree))
        .collect()
}

/// Whether the worktree at `path` is one of `tried`.
pub fn is_tried(tried: &HashSet<PathBuf>, path: &Path) -> bool {
    !tried.is_empty() && tried.contains(&real(path))
}

/// The tryout of `repo`, when one is on.
pub fn of(dir: &Path, repo: &Path) -> Option<Tryout> {
    let text = std::fs::read_to_string(file_of(dir, repo)).ok()?;
    serde_json::from_str(&text).ok()
}

fn save(dir: &Path, tryout: &Tryout) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let file = file_of(dir, &tryout.repo);
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(tryout)?)?;
        std::fs::rename(tmp, file)
    };
    write().map_err(|e| format!("the tryout could not be written down: {e}"))
}

/// Names `paths` for a message: the first few, then how many more.
fn named<'a>(paths: impl IntoIterator<Item = &'a String>) -> String {
    let all: Vec<&String> = paths.into_iter().collect();
    let mut text = all
        .iter()
        .take(NAMED)
        .map(|p| p.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if all.len() > NAMED {
        text.push_str(&format!(" and {} more", all.len() - NAMED));
    }
    text
}

fn files(n: usize) -> String {
    format!("{n} file{}", if n == 1 { "" } else { "s" })
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.to_string_lossy().into_owned(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// The NUL-separated paths of a git listing.
fn listed(out: &str) -> impl Iterator<Item = &str> {
    out.split('\0').filter(|path| !path.is_empty())
}

/// The files the worktree at `worktree` changed since `from`, committed
/// or not, with the ones git does not track yet: each with whether it is
/// still there (false for one it deleted).
async fn changed_in(worktree: &Path, from: &str) -> Result<BTreeMap<String, bool>, String> {
    let status = git(
        worktree,
        &[
            "diff",
            "--name-status",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            from,
        ],
    )
    .await
    .ok_or("git did not list the worktree's changes")?;
    let mut changed = BTreeMap::new();
    let mut fields = status.split('\0');
    while let (Some(code), Some(path)) = (fields.next(), fields.next()) {
        changed.insert(path.to_owned(), !code.starts_with('D'));
    }
    let untracked = git(
        worktree,
        &["ls-files", "--others", "--exclude-standard", "-z"],
    )
    .await
    .ok_or("git did not list the worktree's new files")?;
    for path in listed(&untracked) {
        changed.insert(path.to_owned(), true);
    }
    // NOTE: a directory where a file was reads as "there" above; only files and links travel
    changed.retain(|path, there| !*there || fingerprint(&worktree.join(path)).is_some());
    Ok(changed)
}

/// Where the worktree's branch left the base checkout's: the commit its
/// changes are counted from.
async fn fork_point(repo: &Path, worktree: &Path) -> Result<String, String> {
    let head = git(repo, &["rev-parse", "HEAD"])
        .await
        .map(|out| out.trim().to_owned())
        .filter(|head| !head.is_empty())
        .ok_or("the repository has no commit to try anything on")?;
    Ok(git(worktree, &["merge-base", &head, "HEAD"])
        .await
        .map(|out| out.trim().to_owned())
        .filter(|commit| !commit.is_empty())
        .unwrap_or(head))
}

/// What stands in the way of `paths` in the base checkout: those it has
/// changes of its own in (modified, staged, or a file git does not track
/// there), and those its commits changed since `from`.
async fn in_the_way(
    repo: &Path,
    from: &str,
    paths: &BTreeSet<String>,
) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
    let status = git(
        repo,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )
    .await
    .ok_or("git did not say how the repository stands")?;
    let mut own = BTreeSet::new();
    let mut entries = status.split('\0');
    while let Some(entry) = entries.next() {
        let Some((code, path)) = entry.split_at_checked(3) else {
            continue;
        };
        if paths.contains(path) {
            own.insert(path.to_owned());
        }
        // NOTE: a rename is followed by the name it had
        if (code.starts_with('R') || code.starts_with('C'))
            && let Some(before) = entries.next().filter(|before| paths.contains(*before))
        {
            own.insert(before.to_owned());
        }
    }
    let moved = git(
        repo,
        &["diff", "--name-only", "-z", "--no-renames", from, "HEAD"],
    )
    .await
    .ok_or("git did not say what the repository changed since")?;
    let moved = listed(&moved)
        .filter(|path| paths.contains(*path))
        .map(str::to_owned)
        .collect();
    Ok((own, moved))
}

/// Which of `paths` the base checkout's commit has.
async fn tracked(repo: &Path, paths: &BTreeSet<String>) -> Result<BTreeSet<String>, String> {
    let all = git(repo, &["ls-tree", "-r", "--name-only", "-z", "HEAD"])
        .await
        .ok_or("git did not list the repository's files")?;
    Ok(listed(&all)
        .filter(|path| paths.contains(*path))
        .map(str::to_owned)
        .collect())
}

/// Copies the worktree's `rel` over the base checkout's: whole, and in
/// place at once, so nothing that watches the file sees half of it.
fn copy(worktree: &Path, repo: &Path, rel: &str) -> std::io::Result<()> {
    let (from, to) = (worktree.join(rel), repo.join(rel));
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = to.with_file_name(format!(
        ".{}.ccdash-try",
        to.file_name().unwrap_or_default().to_string_lossy()
    ));
    let _ = std::fs::remove_file(&tmp);
    #[cfg(unix)]
    if std::fs::symlink_metadata(&from)?.file_type().is_symlink() {
        std::os::unix::fs::symlink(std::fs::read_link(&from)?, &tmp)?;
        return std::fs::rename(&tmp, &to);
    }
    std::fs::copy(&from, &tmp)?;
    std::fs::rename(&tmp, &to)
}

/// Removes the base checkout's `rel`, and the directories that emptied.
fn remove(repo: &Path, rel: &str) {
    let path = repo.join(rel);
    let _ = std::fs::remove_file(&path);
    let mut dir = path.parent();
    while let Some(d) = dir.filter(|d| *d != repo && d.starts_with(repo)) {
        if std::fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
}

/// Puts the base checkout's `paths` back to what its commit has. The one
/// git command here that writes: to the working tree only.
async fn restore(repo: &Path, paths: &[String]) -> Result<(), String> {
    for chunk in paths.chunks(PATHS_PER_CALL) {
        let run = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["restore", "--source=HEAD", "--worktree", "--"])
            .args(chunk)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(GIT_TIMEOUT, run)
            .await
            .map_err(|_| "git took too long to put the files back".to_owned())?
            .map_err(|e| format!("git could not be run: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "git did not put the files back: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    }
    Ok(())
}

impl Tryout {
    /// Whether the base checkout's `rel` is still what was put there.
    fn untouched(&self, rel: &str) -> bool {
        self.files
            .get(rel)
            .is_some_and(|applied| fingerprint(&self.repo.join(rel)) == applied.hash)
    }

    /// Takes `rels` out of the base checkout again: back to its commit's
    /// file, or gone where it has none. A file edited there since is left.
    ///
    /// Returns the files left as they are.
    async fn take_back(&mut self, rels: &[String]) -> Result<Vec<String>, String> {
        let mut kept = Vec::new();
        let mut restoring = Vec::new();
        for rel in rels {
            let Some(applied) = self.files.get(rel) else {
                continue;
            };
            if !self.untouched(rel) {
                kept.push(rel.clone());
            } else if applied.tracked {
                restoring.push(rel.clone());
            } else {
                remove(&self.repo, rel);
            }
        }
        restore(&self.repo, &restoring).await?;
        for rel in rels {
            self.files.remove(rel);
        }
        Ok(kept)
    }

    /// Brings the base checkout in step with the worktree as it is now.
    /// `strict` is the first pass: anything in the way refuses the whole
    /// of it, where a later pass leaves that file alone.
    async fn pass(&mut self, strict: bool) -> Result<Pass, String> {
        if !self.worktree.is_dir() {
            let all: Vec<String> = self.files.keys().cloned().collect();
            let changed = all.len();
            self.take_back(&all).await?;
            return Ok(Pass {
                changed,
                ended: true,
            });
        }
        let from = fork_point(&self.repo, &self.worktree).await?;
        let there = changed_in(&self.worktree, &from).await?;

        // What the worktree no longer changes goes back first.
        let gone: Vec<String> = self
            .files
            .keys()
            .filter(|rel| !there.contains_key(*rel))
            .cloned()
            .collect();
        let mut changed = gone.len();
        self.take_back(&gone).await?;
        self.left.retain(|rel| there.contains_key(rel));

        // Then what is new, or stands differently in the worktree now.
        let mut fresh = BTreeSet::new();
        let mut stale = Vec::new();
        for (rel, is_there) in &there {
            let now = is_there.then(|| stamp(&self.worktree.join(rel))).flatten();
            match self.files.get(rel) {
                None => {
                    fresh.insert(rel.clone());
                }
                Some(applied) if applied.stamp != now || applied.hash.is_some() != *is_there => {
                    stale.push(rel.clone());
                }
                Some(_) => {}
            }
        }
        if !fresh.is_empty() {
            let (mut own, moved) = in_the_way(&self.repo, &from, &fresh).await?;
            let has = tracked(&self.repo, &fresh).await?;
            // NOTE: a file there that its commit lacks is its own, also one git ignores
            own.extend(
                fresh
                    .iter()
                    .filter(|rel| {
                        !has.contains(*rel) && fingerprint(&self.repo.join(rel)).is_some()
                    })
                    .cloned(),
            );
            if strict && !(own.is_empty() && moved.is_empty()) {
                let repo = name_of(&self.repo);
                return Err(if own.is_empty() {
                    let then = "Bring the worktree up to date first";
                    format!(
                        "{repo} has changed these since the worktree branched off: {}. {then}",
                        named(&moved)
                    )
                } else {
                    format!("{repo} has changes of its own in: {}", named(&own))
                });
            }
            for rel in fresh {
                if own.contains(&rel) || moved.contains(&rel) {
                    self.left.insert(rel);
                    continue;
                }
                self.left.remove(&rel);
                self.files.insert(
                    rel.clone(),
                    Applied {
                        // NOTE: what the base checkout holds now, so the write below is "untouched"
                        hash: fingerprint(&self.repo.join(&rel)),
                        tracked: has.contains(&rel),
                        stamp: None,
                    },
                );
                stale.push(rel);
            }
        }
        for rel in stale {
            let source = self.worktree.join(&rel);
            let hash = there[&rel].then(|| fingerprint(&source)).flatten();
            let applied = &self.files[&rel];
            if applied.stamp.is_some() && applied.hash == hash {
                // NOTE: touched, not changed: the stamp alone moves on
                self.files.get_mut(&rel).expect("listed").stamp = stamp(&source);
                continue;
            }
            if !self.untouched(&rel) {
                // NOTE: edited in the base checkout since: that edit stays. The file is still
                // counted as tried: it is followed again once the edit is undone, and named
                // when the rest is put back
                continue;
            }
            match &hash {
                Some(_) => copy(&self.worktree, &self.repo, &rel)
                    .map_err(|e| format!("{rel} could not be written: {e}"))?,
                None => remove(&self.repo, &rel),
            }
            let entry = self.files.get_mut(&rel).expect("listed");
            entry.hash = hash;
            entry.stamp = stamp(&source);
            changed += 1;
        }
        Ok(Pass {
            changed,
            ended: false,
        })
    }
}

/// Brings the changes of the worktree at `worktree` into `repo`, its base
/// checkout, and writes down in `dir` that they are there.
///
/// # Errors
///
/// In words for the panel: another worktree is tried there, the worktree
/// holds nothing, or the base checkout has work of its own in the same
/// files (then nothing is written at all).
pub async fn start(dir: &Path, repo: &Path, worktree: &Path) -> Result<String, String> {
    let listed = git(worktree, &["worktree", "list", "--porcelain"])
        .await
        .ok_or("git did not answer in that directory")?;
    let base = parse_list(&listed)
        .first()
        .map(|base| PathBuf::from(&base.path))
        .ok_or("that directory belongs to no repository with a checkout")?;
    if !super::door::same_place(&base, repo) || super::door::same_place(worktree, repo) {
        return Err("that is no worktree of the repository".into());
    }
    if let Some(on) = of(dir, repo) {
        return Err(if super::door::same_place(&on.worktree, worktree) {
            format!("{} is tried there already", name_of(worktree))
        } else {
            format!(
                "{} is tried in {} now: put it back first",
                name_of(&on.worktree),
                name_of(repo)
            )
        });
    }
    let mut tryout = Tryout {
        repo: repo.to_owned(),
        worktree: worktree.to_owned(),
        since: now_ms(),
        files: BTreeMap::new(),
        left: BTreeSet::new(),
    };
    let pass = tryout.pass(true).await;
    // NOTE: written down before anything is said, also when a write failed half way: what was
    // copied can then be taken back
    if !tryout.files.is_empty() {
        save(dir, &tryout)?;
    }
    pass?;
    if tryout.files.is_empty() {
        return Err(format!(
            "{} holds nothing that {} lacks",
            name_of(worktree),
            name_of(repo)
        ));
    }
    Ok(format!(
        "{} of {} are in {} now and follow the worktree until you put them back",
        files(tryout.files.len()),
        name_of(worktree),
        name_of(repo)
    ))
}

/// Takes what is tried in `repo` out of it again.
///
/// # Errors
///
/// In words for the panel: nothing is tried there, or git did not put a
/// file back (the tryout then stays written down).
pub async fn stop(dir: &Path, repo: &Path) -> Result<String, String> {
    let mut tryout =
        of(dir, repo).ok_or_else(|| format!("nothing is tried in {}", name_of(repo)))?;
    let all: Vec<String> = tryout.files.keys().cloned().collect();
    let kept = tryout.take_back(&all).await?;
    let _ = std::fs::remove_file(file_of(dir, repo));
    let back = all.len() - kept.len();
    Ok(if kept.is_empty() {
        format!("{} is as it was: {} put back", name_of(repo), files(back))
    } else {
        format!(
            "{} put back in {}; left as you changed {} there: {}",
            files(back),
            name_of(repo),
            if kept.len() == 1 { "it" } else { "them" },
            named(&kept)
        )
    })
}

/// One pass over everything tried on this machine: each base checkout
/// follows its worktree, and a worktree that is gone has its files taken
/// back.
pub async fn follow(dir: &Path) -> Followed {
    let mut followed = Followed::default();
    for (file, mut tryout) in stored(dir) {
        let before = tryout.clone();
        match tryout.pass(false).await {
            Ok(pass) if pass.ended => {
                let _ = std::fs::remove_file(&file);
                followed.repos.push(tryout.repo.clone());
                followed.ended += 1;
            }
            Ok(pass) => {
                if tryout != before && save(dir, &tryout).is_err() {
                    continue;
                }
                if pass.changed > 0 {
                    followed.repos.push(tryout.repo.clone());
                }
            }
            Err(why) => tracing::debug!("tryout of {}: {why}", tryout.repo.display()),
        }
    }
    followed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktrees::tests::{fixture_commit, fixture_git};

    /// A repository with a worktree `fix` that changed, removed and added
    /// files, one of the changes committed.
    fn fixture(tag: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("ccdash-try-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = root.join("app");
        std::fs::create_dir_all(app.join("src")).unwrap();
        fixture_git(&app, &["init", "-q", "-b", "main"]);
        std::fs::write(app.join("src/a.rs"), "one\ntwo\n").unwrap();
        std::fs::write(app.join("src/b.rs"), "b\n").unwrap();
        std::fs::write(app.join("gone.txt"), "bye\n").unwrap();
        std::fs::write(app.join("own.txt"), "own\n").unwrap();
        std::fs::write(app.join(".gitignore"), "build/\n.claude/\n").unwrap();
        // NOTE: what is tested runs git as the machine has it set up, the fixture's git is cut
        // off from that: without this a restored file has other line ends than the fixture's
        // git expects (`core.autocrlf` on Windows) and reads as changed
        std::fs::write(app.join(".gitattributes"), "* -text\n").unwrap();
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
        std::fs::write(fix.join("src/a.rs"), "one\n2\nthree\n").unwrap();
        std::fs::remove_file(fix.join("gone.txt")).unwrap();
        std::fs::create_dir_all(fix.join("docs/new")).unwrap();
        std::fs::write(fix.join("docs/new/page.md"), "# new\n").unwrap();
        std::fs::create_dir_all(fix.join("build")).unwrap();
        std::fs::write(fix.join("build/out"), "ignored\n").unwrap();
        (root.clone(), app, fix, root.join("state"))
    }

    /// A file's text. NOTE: without `\r`: a machine's git may write a
    /// restored file with its own line ends (Windows).
    fn read(path: &Path) -> Option<String> {
        Some(std::fs::read_to_string(path).ok()?.replace('\r', ""))
    }

    /// How the checkout stands, a line per file: nothing here is staged.
    fn status(repo: &Path) -> Vec<String> {
        fixture_git(repo, &["status", "--porcelain"])
            .lines()
            .map(|line| line.trim().to_owned())
            .collect()
    }

    const CLEAN: [&str; 0] = [];

    #[tokio::test]
    async fn a_worktree_s_changes_come_into_the_checkout_follow_it_and_go_back() {
        let (root, app, fix, state) = fixture("round");
        let said = start(&state, &app, &fix).await.unwrap();
        assert!(said.starts_with("3 files of fix are in app now"), "{said}");
        assert_eq!(
            read(&app.join("src/a.rs")).as_deref(),
            Some("one\n2\nthree\n")
        );
        assert_eq!(
            read(&app.join("docs/new/page.md")).as_deref(),
            Some("# new\n")
        );
        assert!(!app.join("gone.txt").exists());
        assert!(!app.join("build").exists(), "what git ignores stays out");
        assert!(is_tried(&tried(&state), &fix) && !is_tried(&tried(&state), &app));
        // uncommitted in the checkout, nothing staged
        assert_eq!(status(&app), ["D gone.txt", "M src/a.rs", "?? docs/"]);

        // a second one is refused, and the same one says so
        let again = start(&state, &app, &fix).await.unwrap_err();
        assert!(again.contains("tried there already"), "{again}");

        // the worktree moves on: an edit, a revert, a new file, a delete
        std::fs::write(fix.join("src/a.rs"), "one\n2\nthree\nfour\n").unwrap();
        std::fs::write(fix.join("gone.txt"), "bye\n").unwrap();
        std::fs::write(fix.join("src/c.rs"), "c\n").unwrap();
        std::fs::remove_file(fix.join("docs/new/page.md")).unwrap();
        assert_eq!(follow(&state).await.repos, std::slice::from_ref(&app));
        assert_eq!(
            read(&app.join("src/a.rs")).as_deref(),
            Some("one\n2\nthree\nfour\n")
        );
        assert_eq!(read(&app.join("gone.txt")).as_deref(), Some("bye\n"));
        assert_eq!(read(&app.join("src/c.rs")).as_deref(), Some("c\n"));
        assert!(
            !app.join("docs").exists(),
            "the directory that emptied went too"
        );
        // nothing moved: nothing is written
        assert_eq!(follow(&state).await, Followed::default());

        let said = stop(&state, &app).await.unwrap();
        assert_eq!(said, "app is as it was: 2 files put back");
        assert_eq!(status(&app), CLEAN);
        assert_eq!(read(&app.join("src/a.rs")).as_deref(), Some("one\ntwo\n"));
        assert!(tried(&state).is_empty());
        assert!(
            stop(&state, &app)
                .await
                .unwrap_err()
                .contains("nothing is tried")
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn the_checkout_s_own_work_is_never_touched() {
        let (root, app, fix, state) = fixture("own");
        // the checkout has work of its own in a file the worktree changed
        std::fs::write(app.join("src/a.rs"), "mine\n").unwrap();
        let refused = start(&state, &app, &fix).await.unwrap_err();
        assert_eq!(refused, "app has changes of its own in: src/a.rs");
        assert_eq!(read(&app.join("src/a.rs")).as_deref(), Some("mine\n"));
        assert!(app.join("gone.txt").exists() && !app.join("docs").exists());
        assert!(tried(&state).is_empty(), "nothing was written at all");

        // elsewhere its own work is no obstacle, and stays through it all
        fixture_git(
            &app,
            &["restore", "--source=HEAD", "--worktree", "--", "src/a.rs"],
        );
        std::fs::write(app.join("own.txt"), "own, edited\n").unwrap();
        start(&state, &app, &fix).await.unwrap();

        // edited in the checkout while tried: the worktree's next change is left out
        std::fs::write(app.join("src/a.rs"), "edited here\n").unwrap();
        std::fs::write(fix.join("src/a.rs"), "edited there\n").unwrap();
        // a file of the checkout's own turns up where the worktree adds one later
        std::fs::write(app.join("clash.txt"), "the checkout's\n").unwrap();
        std::fs::write(fix.join("clash.txt"), "the worktree's\n").unwrap();
        follow(&state).await;
        assert_eq!(
            read(&app.join("src/a.rs")).as_deref(),
            Some("edited here\n")
        );
        assert_eq!(
            read(&app.join("clash.txt")).as_deref(),
            Some("the checkout's\n")
        );

        // and a tried file that is edited there and not touched again by the worktree
        std::fs::write(app.join("docs/new/page.md"), "# new, edited here\n").unwrap();
        // an edit that is undone is followed again
        std::fs::write(fix.join("src/b.rs"), "b, tried\n").unwrap();
        follow(&state).await;
        std::fs::write(app.join("src/b.rs"), "b, edited here\n").unwrap();
        std::fs::write(fix.join("src/b.rs"), "b, tried twice\n").unwrap();
        follow(&state).await;
        assert_eq!(
            read(&app.join("src/b.rs")).as_deref(),
            Some("b, edited here\n")
        );
        std::fs::write(app.join("src/b.rs"), "b, tried\n").unwrap();
        follow(&state).await;
        assert_eq!(
            read(&app.join("src/b.rs")).as_deref(),
            Some("b, tried twice\n")
        );

        let said = stop(&state, &app).await.unwrap();
        assert_eq!(
            said,
            "2 files put back in app; left as you changed them there: docs/new/page.md, src/a.rs"
        );
        assert_eq!(
            read(&app.join("src/a.rs")).as_deref(),
            Some("edited here\n")
        );
        assert_eq!(read(&app.join("own.txt")).as_deref(), Some("own, edited\n"));
        assert_eq!(
            read(&app.join("clash.txt")).as_deref(),
            Some("the checkout's\n")
        );
        assert_eq!(
            read(&app.join("docs/new/page.md")).as_deref(),
            Some("# new, edited here\n")
        );
        assert!(app.join("gone.txt").exists());
        assert!(tried(&state).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[tokio::test]
    async fn commits_on_both_sides_and_a_worktree_that_goes() {
        let (root, app, fix, state) = fixture("moved");
        // the worktree commits its work; the repository moves on in another file
        fixture_git(&fix, &["add", "-A"]);
        let tree = fixture_git(&fix, &["write-tree"]);
        let parent = fixture_git(&fix, &["rev-parse", "HEAD"]);
        let commit = fixture_git(&fix, &["commit-tree", &tree, "-p", &parent, "-m", "fix"]);
        fixture_git(&fix, &["update-ref", "refs/heads/fix", &commit]);
        fixture_git(&fix, &["reset", "-q", "--hard", "fix"]);
        std::fs::write(app.join("src/b.rs"), "b, later\n").unwrap();
        fixture_commit(&app, "later");

        start(&state, &app, &fix).await.unwrap();
        assert_eq!(
            read(&app.join("src/a.rs")).as_deref(),
            Some("one\n2\nthree\n")
        );
        assert_eq!(
            read(&app.join("src/b.rs")).as_deref(),
            Some("b, later\n"),
            "not undone"
        );
        stop(&state, &app).await.unwrap();
        assert_eq!(status(&app), CLEAN);

        // the repository moves on in a file the worktree changed: said, nothing written
        std::fs::write(app.join("src/a.rs"), "one\ntwo\nlater\n").unwrap();
        fixture_commit(&app, "the same file");
        let refused = start(&state, &app, &fix).await.unwrap_err();
        assert!(
            refused.starts_with("app has changed these since the worktree branched off: src/a.rs"),
            "{refused}"
        );
        assert_eq!(status(&app), CLEAN);

        // a worktree that is removed while tried takes its files with it
        let (root2, app2, fix2, state2) = fixture("gone");
        start(&state2, &app2, &fix2).await.unwrap();
        fixture_git(
            &app2,
            &["worktree", "remove", "--force", ".claude/worktrees/fix"],
        );
        assert_eq!(
            follow(&state2).await,
            Followed {
                repos: vec![app2.clone()],
                ended: 1
            }
        );
        assert_eq!(status(&app2), CLEAN);
        assert!(tried(&state2).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
        std::fs::remove_dir_all(&root2).unwrap();
    }
}
