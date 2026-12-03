//! The linked git worktrees under this machine's workspaces: where
//! sessions change a repository without touching its base checkout.
//! Found by asking git in each repository, so a worktree made by a
//! session, by Claude Code itself (`--worktree`, `EnterWorktree`) or by
//! hand shows up the same. Reading only: nothing here writes to a
//! repository.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use tokio::process::Command;
use ts_rs::TS;

use crate::{protocol::WorkspaceDir, workspace::UnitState};

pub mod changes;
pub mod door;
pub mod front;
pub mod log;
pub mod tryout;

/// Where a repository keeps the worktrees of sessions, below its root.
pub const DIR: &str = ".claude/worktrees";

/// What a starting session is told where the hub's `knowledge.worktrees`
/// is on.
pub const GUIDE: &str = "### Worktrees (ccdash)\n\
    Change a repository in a worktree of its own, not in its base checkout: \
    `worktree_new` (a task name, the project) makes one at \
    `<project>/.claude/worktrees/<task>` on a branch of that name and sets it up to run; \
    use the same task name in every repository a piece of work touches, and edit, build \
    and test there. `worktree_list` shows the worktrees here, `worktree_remove` takes one \
    away once its work has landed. Without the tools: `ccdash worktree new <repo> <task>`.";

/// How long one git command may take before the worktree is reported
/// without what it would have told.
const GIT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a measured size is kept: walking a tree with its
/// dependencies takes seconds.
const SIZE_TTL: Duration = Duration::from_secs(600);
/// Files a size walk looks at before it gives up on a tree.
const SIZE_MAX_ENTRIES: usize = 2_000_000;
/// Changed files whose time is read for `changed_at`.
const CHANGED_AT_SAMPLE: usize = 200;

/// A linked worktree of a repository under a workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Worktree {
    pub workspace: String,
    /// The repository's directory under the workspace; None for the
    /// workspace root's own repository.
    pub project: Option<String>,
    /// The last component of its path: the task it was made for.
    pub name: String,
    /// Where it is on the machine.
    pub path: String,
    /// The branch checked out in it; None when its `HEAD` is detached.
    pub branch: Option<String>,
    /// Its `HEAD`, abbreviated.
    pub head: String,
    /// The branch of the base checkout, which `ahead` and `behind` are
    /// counted against; None when that one is detached.
    pub base: Option<String>,
    /// Commits it has that the base checkout has not, and the other way
    /// round; None when git did not answer.
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    /// Tracked files with uncommitted changes.
    pub changed: u32,
    /// Files git does not track yet (a directory of them counts once).
    pub untracked: u32,
    /// Bytes on disk, dependencies and build output included; None until
    /// measured.
    #[ts(type = "number | null")]
    pub size: Option<u64>,
    /// The newest change in it, in milliseconds: of its uncommitted
    /// files, else of its directory.
    #[ts(type = "number")]
    pub changed_at: i64,
    /// Git still lists it, but its directory is gone.
    pub missing: bool,
    /// Locked against removal (a running Claude Code session holds one).
    pub locked: bool,
    /// The session that had it made through ccdash, and when (in
    /// milliseconds); None for one made another way.
    #[serde(default)]
    pub made_by: Option<String>,
    #[serde(default)]
    #[ts(type = "number | null")]
    pub made_at: Option<i64>,
    /// Its changes are in the base checkout now, as uncommitted changes
    /// that follow it ("Try it here", `tryout`).
    #[serde(default)]
    pub tried: bool,
}

/// What the panel asks a machine about one of its worktrees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeAsk {
    /// What it holds that its base checkout lacks: the files and one diff.
    Changes,
    /// The same without the diff: the files and the size of their change.
    Summary,
    /// Remove it, when nothing is lost with it.
    Remove,
    /// Bring its changes into the base checkout, to follow it from then
    /// on (`tryout::start`).
    Try,
    /// Take them out of the base checkout again (`tryout::stop`).
    Back,
}

/// A machine's answer to a [`WorktreeAsk`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeReply {
    Changes(Box<changes::Changes>),
    /// What was done, in words.
    Done(String),
}

/// A worktree with the sessions seen working in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorktreeView {
    #[serde(flatten)]
    pub worktree: Worktree,
    /// Sessions of its machine that run in it, or that changed a file in
    /// it in their current turn: their ids.
    pub sessions: Vec<String>,
    /// The unit it is of the sync through the hub, where worktrees travel
    /// (`worktrees.sync`) and it is at a repository's
    /// `.claude/worktrees/<name>`; whether it travels is the unit's state.
    pub unit: Option<String>,
    /// Where that unit stands on this machine; None for a worktree that
    /// is no unit.
    pub sync: Option<UnitSync>,
}

/// Where a worktree stands in the sync between machines, as its card
/// shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct UnitSync {
    /// The hub lists the unit for every machine: it travels.
    pub travels: bool,
    /// How it stands on this machine, as its collector last said; None
    /// before it has.
    pub state: Option<UnitState>,
    /// What the state leaves unsaid: why a pass failed, why a copy of a
    /// removed worktree stays.
    pub detail: Option<String>,
    /// Conflicts open in it on this machine.
    pub conflicts: u32,
    /// The machine a worktree of this name was removed on, while a copy
    /// of that one is left somewhere.
    pub removed_on: Option<String>,
    /// This machine's worktree is such a copy: it goes once nothing is
    /// lost with it, and `detail` says why it stays. Otherwise it is
    /// another worktree under the name, which travels once the copies
    /// are gone.
    pub copy: bool,
}

/// The worktrees a machine last reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HostWorktrees {
    pub host: String,
    /// When the machine reported them, in milliseconds; they are kept as
    /// they were while it is offline.
    #[ts(type = "number")]
    pub at: i64,
    pub worktrees: Vec<WorktreeView>,
}

/// A session's starting context with the worktree guidance after it,
/// where that is `on`; the guidance alone when there are no notes.
pub fn guided(notes: Option<String>, on: bool) -> Option<String> {
    match (notes, on) {
        (Some(notes), true) => Some(format!("{notes}\n{GUIDE}\n")),
        (None, true) => Some(format!("{GUIDE}\n")),
        (notes, false) => notes,
    }
}

/// One entry of `git worktree list --porcelain`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Listed {
    path: String,
    head: String,
    branch: Option<String>,
    locked: bool,
    prunable: bool,
}

/// The entries of `git worktree list --porcelain`, the base checkout
/// first, as git prints them.
fn parse_list(out: &str) -> Vec<Listed> {
    let mut all = Vec::new();
    let mut cur: Option<Listed> = None;
    for line in out.lines() {
        if line.is_empty() {
            all.extend(cur.take());
            continue;
        }
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        if key == "worktree" {
            all.extend(cur.take());
            cur = Some(Listed {
                path: value.to_owned(),
                ..Listed::default()
            });
            continue;
        }
        let Some(entry) = cur.as_mut() else { continue };
        match key {
            "HEAD" => entry.head = value.to_owned(),
            "branch" => {
                entry.branch = Some(
                    value
                        .strip_prefix("refs/heads/")
                        .unwrap_or(value)
                        .to_owned(),
                );
            }
            "locked" => entry.locked = true,
            "prunable" => entry.prunable = true,
            _ => {}
        }
    }
    all.extend(cur);
    all
}

/// What `git status --porcelain=v1 -z` lists: tracked files with changes,
/// untracked entries, and the paths of both.
fn parse_status(out: &str) -> (u32, u32, Vec<&str>) {
    let (mut changed, mut untracked, mut paths) = (0, 0, Vec::new());
    let mut fields = out.split('\0');
    while let Some(field) = fields.next() {
        let Some((code, path)) = field.split_at_checked(3) else {
            continue;
        };
        if code.starts_with("??") {
            untracked += 1;
        } else {
            changed += 1;
            // NOTE: a rename or copy is followed by the path it came from
            if code.starts_with(['R', 'C']) {
                fields.next();
            }
        }
        paths.push(path);
    }
    (changed, untracked, paths)
}

/// Runs a reading git command in `dir`: its output, or None when git
/// failed, is missing or took too long.
async fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let run = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        // NOTE: no index refresh written back, no lock a session could trip on
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(GIT_TIMEOUT, run).await.ok()?.ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The git directory of the worktree at `path`, as its `.git` file names
/// it.
fn admin_dir(path: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(path.join(".git")).ok()?;
    let target = Path::new(text.lines().next()?.strip_prefix("gitdir:")?.trim());
    Some(match target.is_absolute() {
        true => target.to_owned(),
        false => path.join(target),
    })
}

fn modified_ms(path: &Path) -> Option<i64> {
    let at = std::fs::symlink_metadata(path).ok()?.modified().ok()?;
    i64::try_from(at.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

/// Bytes under `root`, links not followed; None for a tree too large to
/// walk.
fn size_of(root: &Path) -> Option<u64> {
    let (mut total, mut seen) = (0u64, 0usize);
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            seen += 1;
            if seen > SIZE_MAX_ENTRIES {
                return None;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                pending.push(entry.path());
            } else {
                total += meta.len();
            }
        }
    }
    Some(total)
}

/// The repositories of a workspace that can have worktrees: its root and
/// the directories directly under it. Only those git already keeps
/// worktrees for are returned, read from the repository without running
/// git.
fn repositories(ws: &WorkspaceDir) -> Vec<(Option<String>, PathBuf)> {
    let root = PathBuf::from(&ws.dir);
    let has_worktrees = |repo: &Path| {
        std::fs::read_dir(repo.join(".git").join("worktrees"))
            .is_ok_and(|mut entries| entries.next().is_some())
    };
    let mut repos = Vec::new();
    if has_worktrees(&root) {
        repos.push((None, root.clone()));
    }
    let Ok(entries) = std::fs::read_dir(&root) else {
        return repos;
    };
    let mut projects: Vec<(Option<String>, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| (Some(e.file_name().to_string_lossy().into_owned()), e.path()))
        .filter(|(_, path)| has_worktrees(path))
        .collect();
    projects.sort();
    repos.extend(projects);
    repos
}

/// Reads the worktrees of this machine, keeping the sizes it measured
/// between scans.
#[derive(Debug, Default)]
pub struct Scanner {
    sizes: HashMap<String, (Option<u64>, Instant)>,
}

/// A repository whose worktrees are reported: how the list names it and
/// where it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepoAt {
    pub workspace: String,
    pub project: Option<String>,
    pub dir: PathBuf,
}

impl Scanner {
    /// Every linked worktree of the repositories under `workspaces`, in
    /// the order of workspace, project and name.
    pub async fn scan(&mut self, workspaces: &[WorkspaceDir]) -> Vec<Worktree> {
        let mut all = Vec::new();
        for ws in workspaces {
            for (project, repo) in repositories(ws) {
                all.extend(
                    self.of_repository(&ws.name, project.as_deref(), &repo)
                        .await,
                );
            }
        }
        self.sizes
            .retain(|path, _| all.iter().any(|w: &Worktree| &w.path == path));
        all
    }

    /// Reads one repository's worktrees again and puts them where they
    /// stand in `all`, the list of a scan: for a worktree that just
    /// changed, without going over every repository.
    pub async fn rescan(&mut self, all: &mut Vec<Worktree>, repo: &RepoAt) {
        let found = self
            .of_repository(&repo.workspace, repo.project.as_deref(), &repo.dir)
            .await;
        let its = |w: &Worktree| w.workspace == repo.workspace && w.project == repo.project;
        // NOTE: a repository's worktrees stand together in a scan
        let at = all.iter().position(its).unwrap_or(all.len());
        all.retain(|w| !its(w));
        let at = at.min(all.len());
        all.splice(at..at, found);
    }

    async fn of_repository(
        &mut self,
        workspace: &str,
        project: Option<&str>,
        repo: &Path,
    ) -> Vec<Worktree> {
        let Some(out) = git(repo, &["worktree", "list", "--porcelain"]).await else {
            return Vec::new();
        };
        let mut listed = parse_list(&out).into_iter();
        let Some(base) = listed.next() else {
            return Vec::new();
        };
        let tried = tryout::tried(&tryout::dir());
        let mut found = Vec::new();
        for entry in listed {
            let path = PathBuf::from(&entry.path);
            let mut worktree = Worktree {
                workspace: workspace.to_owned(),
                project: project.map(str::to_owned),
                name: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                path: entry.path.clone(),
                branch: entry.branch,
                head: entry.head.chars().take(8).collect(),
                base: base.branch.clone(),
                ahead: None,
                behind: None,
                changed: 0,
                untracked: 0,
                size: None,
                changed_at: 0,
                missing: entry.prunable || !path.is_dir(),
                locked: entry.locked,
                made_by: None,
                made_at: None,
                tried: tryout::is_tried(&tried, &path),
            };
            if !worktree.missing {
                self.read(&mut worktree, &path, &base.head).await;
            }
            found.push(worktree);
        }
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found
    }

    /// Fills in what the worktree's own files and history tell.
    async fn read(&mut self, worktree: &mut Worktree, path: &Path, base_head: &str) {
        if let Some(made) = admin_dir(path).and_then(|dir| door::made(&dir)) {
            worktree.made_by = made.session;
            worktree.made_at = Some(made.at);
        }
        let mut newest = modified_ms(path).unwrap_or(0);
        if let Some(status) = git(path, &["status", "--porcelain=v1", "-z"]).await {
            let (changed, untracked, paths) = parse_status(&status);
            worktree.changed = changed;
            worktree.untracked = untracked;
            for rel in paths.into_iter().take(CHANGED_AT_SAMPLE) {
                newest = newest.max(modified_ms(&path.join(rel)).unwrap_or(0));
            }
        }
        worktree.changed_at = newest;
        if !base_head.is_empty()
            && let Some(counts) = git(
                path,
                &[
                    "rev-list",
                    "--left-right",
                    "--count",
                    &format!("{base_head}...HEAD"),
                ],
            )
            .await
        {
            let mut counts = counts.split_whitespace().map(str::parse::<u32>);
            worktree.behind = counts.next().and_then(Result::ok);
            worktree.ahead = counts.next().and_then(Result::ok);
        }
        worktree.size = self.size(path).await;
    }

    /// The size of the tree at `path`, measured at most every
    /// [`SIZE_TTL`].
    async fn size(&mut self, path: &Path) -> Option<u64> {
        let key = path.to_string_lossy().into_owned();
        if let Some((size, at)) = self.sizes.get(&key)
            && at.elapsed() < SIZE_TTL
        {
            return *size;
        }
        let root = path.to_owned();
        let size = tokio::task::spawn_blocking(move || size_of(&root))
            .await
            .ok()
            .flatten();
        self.sizes.insert(key, (size, Instant::now()));
        size
    }
}

/// `path` as the same place in the base checkout: a leading
/// `<repo>/.claude/worktrees/<name>` loses those three components. Other
/// paths come back as they are. By the path alone, so it also answers
/// for a machine that is not this one.
///
/// ```ignore
/// assert_eq!(base_path("/w/app/.claude/worktrees/fix/src/a.rs"), "/w/app/src/a.rs");
/// ```
pub fn base_path(path: &str) -> String {
    match split(path) {
        Some((repo, _, "")) => repo.to_owned(),
        Some((repo, _, rest)) => {
            let sep = if repo.contains('\\') { '\\' } else { '/' };
            format!("{repo}{sep}{rest}")
        }
        None => path.to_owned(),
    }
}

/// Whether `path` is `dir` or lies below it.
pub fn within(path: &str, dir: &str) -> bool {
    path.strip_prefix(dir)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
}

/// The worktree `path` lies in, by its path: the name after
/// `.claude/worktrees/`.
pub fn name_of(path: &str) -> Option<&str> {
    split(path).map(|(_, name, _)| name)
}

/// `path` cut at the first `/.claude/worktrees/<name>`: what is before
/// it, the name, and what follows the name.
fn split(path: &str) -> Option<(&str, &str, &str)> {
    // NOTE: a Windows machine reports its paths with backslashes
    let (at, len) = ["/.claude/worktrees/", "\\.claude\\worktrees\\"]
        .iter()
        .filter_map(|marker| path.find(marker).map(|at| (at, marker.len())))
        .min()?;
    let after = &path[at + len..];
    let (name, rest) = after.split_once(['/', '\\']).unwrap_or((after, ""));
    (!name.is_empty()).then_some((&path[..at], name, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs git in `dir` for a fixture, cut off from the machine's own git
    /// configuration, and gives its output.
    pub(super) fn fixture_git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@ccdash.test")
            .env("GIT_COMMITTER_NAME", "fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@ccdash.test")
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    /// Records the files of `repo` as a commit on `main`, through
    /// plumbing: no hooks, no signing.
    pub(super) fn fixture_commit(repo: &Path, message: &str) {
        fixture_git(repo, &["add", "-A"]);
        let tree = fixture_git(repo, &["write-tree"]);
        let parent = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["rev-parse", "-q", "--verify", "refs/heads/main"])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned());
        let mut args = vec!["commit-tree", tree.as_str(), "-m", message];
        if let Some(parent) = &parent {
            args.extend(["-p", parent.as_str()]);
        }
        let commit = fixture_git(repo, &args);
        fixture_git(repo, &["update-ref", "refs/heads/main", &commit]);
        fixture_git(repo, &["reset", "-q", "--hard", "main"]);
    }

    #[tokio::test]
    async fn a_scan_finds_the_worktrees_of_a_workspace_with_their_state() {
        let root = std::env::temp_dir().join(format!("ccdash-worktrees-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let app = root.join("app");
        std::fs::create_dir_all(app.join("src")).unwrap();
        std::fs::create_dir_all(root.join("plain")).unwrap();
        fixture_git(&app, &["init", "-q", "-b", "main"]);
        std::fs::write(app.join("src/a.rs"), "one\n").unwrap();
        fixture_commit(&app, "base");
        let workspaces = [WorkspaceDir {
            name: "w".into(),
            dir: root.to_string_lossy().into_owned(),
        }];
        let mut scanner = Scanner::default();
        assert!(
            scanner.scan(&workspaces).await.is_empty(),
            "a repository without worktrees is not asked"
        );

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
        std::fs::write(fix.join("src/a.rs"), "two\n").unwrap();
        std::fs::write(fix.join("new.txt"), "new\n").unwrap();
        let found = scanner.scan(&workspaces).await;
        assert_eq!(found.len(), 1);
        let w = &found[0];
        assert_eq!(
            (w.workspace.as_str(), w.project.as_deref(), w.name.as_str()),
            ("w", Some("app"), "fix")
        );
        assert_eq!(
            (w.branch.as_deref(), w.base.as_deref()),
            (Some("fix"), Some("main"))
        );
        assert_eq!((w.changed, w.untracked), (1, 1));
        assert_eq!((w.ahead, w.behind), (Some(0), Some(0)));
        assert!(!w.missing && !w.locked && w.head.len() == 8);
        assert!(w.size.is_some_and(|bytes| bytes > 0) && w.changed_at > 0);
        // NOTE: git spells the path its own way (on Windows `/` and the long name)
        let real = |path: &Path| std::fs::canonicalize(path).unwrap();
        assert!(real(Path::new(&w.path)).starts_with(real(&app)));

        // one repository read again stands where it stood, the others as they were
        let lib = root.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        fixture_git(&lib, &["init", "-q", "-b", "main"]);
        std::fs::write(lib.join("l.rs"), "l\n").unwrap();
        fixture_commit(&lib, "base");
        fixture_git(
            &lib,
            &["worktree", "add", "-q", ".claude/worktrees/z", "-b", "z"],
        );
        fixture_git(
            &app,
            &[
                "worktree",
                "add",
                "-q",
                ".claude/worktrees/also",
                "-b",
                "also",
            ],
        );
        let mut all = scanner.scan(&workspaces).await;
        let names = |all: &[Worktree]| all.iter().map(|w| w.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&all), ["also", "fix", "z"]);
        std::fs::write(fix.join("more.txt"), "more\n").unwrap();
        std::fs::write(lib.join(".claude/worktrees/z/unseen.txt"), "z\n").unwrap();
        let app_at = RepoAt {
            workspace: "w".into(),
            project: Some("app".into()),
            dir: app.clone(),
        };
        scanner.rescan(&mut all, &app_at).await;
        assert_eq!(names(&all), ["also", "fix", "z"]);
        assert_eq!((all[1].untracked, all[2].untracked), (2, 0));
        assert_eq!(all, {
            let mut whole = scanner.scan(&workspaces).await;
            whole[2].untracked = 0;
            whole[2].changed_at = all[2].changed_at;
            whole[2].size = all[2].size;
            whole
        });
        fixture_git(
            &app,
            &["worktree", "remove", "--force", ".claude/worktrees/also"],
        );
        scanner.rescan(&mut all, &app_at).await;
        assert_eq!(names(&all), ["fix", "z"]);
        std::fs::remove_file(fix.join("more.txt")).unwrap();

        // the base checkout moves on, the worktree's directory goes away
        std::fs::write(app.join("src/b.rs"), "b\n").unwrap();
        fixture_commit(&app, "more");
        assert_eq!(scanner.scan(&workspaces).await[0].behind, Some(1));
        std::fs::remove_dir_all(&fix).unwrap();
        let gone = scanner.scan(&workspaces).await;
        assert!(gone[0].missing && gone[0].changed == 0);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn list_is_parsed_with_branch_lock_and_missing() {
        let out = [
            "worktree /w/app",
            "HEAD 1111111111111111",
            "branch refs/heads/main",
            "",
            "worktree /w/app/.claude/worktrees/fix",
            "HEAD 2222222222222222",
            "branch refs/heads/fix",
            "locked claude session",
            "",
            "worktree /w/app/.claude/worktrees/gone",
            "HEAD 3333333333333333",
            "detached",
            "prunable gitdir file points to non-existent location",
            "",
        ]
        .join("\n");
        let listed = parse_list(&out);
        assert_eq!(listed.len(), 3);
        assert_eq!(listed[0].branch.as_deref(), Some("main"));
        assert_eq!(listed[1].path, "/w/app/.claude/worktrees/fix");
        assert!(listed[1].locked && !listed[1].prunable);
        assert_eq!(listed[2].branch, None);
        assert!(listed[2].prunable);
    }

    #[test]
    fn the_guidance_follows_the_notes_only_where_it_is_on() {
        assert_eq!(guided(None, false), None);
        assert_eq!(
            guided(Some("notes".into()), false).as_deref(),
            Some("notes")
        );
        assert!(guided(None, true).unwrap().starts_with("### Worktrees"));
        let both = guided(Some("notes".into()), true).unwrap();
        assert!(both.starts_with("notes\n### Worktrees") && both.contains("worktree_new"));
    }

    #[test]
    fn status_counts_changes_untracked_and_skips_the_source_of_a_rename() {
        let out = " M src/a.rs\0?? new/\0R  src/b.rs\0src/old.rs\0A  src/c.rs\0";
        let (changed, untracked, paths) = parse_status(out);
        assert_eq!((changed, untracked), (3, 1));
        assert_eq!(paths, ["src/a.rs", "new/", "src/b.rs", "src/c.rs"]);
    }

    #[test]
    fn a_path_in_a_worktree_maps_to_the_base_checkout() {
        assert_eq!(
            base_path("/w/app/.claude/worktrees/fix/src/a.rs"),
            "/w/app/src/a.rs"
        );
        assert_eq!(base_path("/w/app/.claude/worktrees/fix"), "/w/app");
        assert_eq!(
            base_path("/w/.claude/worktrees/meta/CLAUDE.md"),
            "/w/CLAUDE.md"
        );
        assert_eq!(base_path("/w/app/src/a.rs"), "/w/app/src/a.rs");
        assert_eq!(
            base_path("/w/app/.claude/worktrees/"),
            "/w/app/.claude/worktrees/"
        );
        assert_eq!(name_of("/w/app/.claude/worktrees/fix/src"), Some("fix"));
        assert_eq!(name_of("/w/app/.claude/skills/x"), None);
        assert_eq!(
            base_path(r"C:\w\app\.claude\worktrees\fix\src\a.rs"),
            r"C:\w\app\src\a.rs"
        );
        assert!(within(
            "/w/app/.claude/worktrees/fix/src",
            "/w/app/.claude/worktrees/fix"
        ));
        assert!(within("/w/app", "/w/app"));
        assert!(!within("/w/app-two/src", "/w/app"));
    }
}
