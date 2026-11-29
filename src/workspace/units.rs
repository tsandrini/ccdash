//! Units of the workspace root: where they are, what kind they are, the
//! hidden repository of a plain directory, what a unit's sync refs are
//! called, and what makes a unit unsafe to touch (a lock, a rebase in
//! progress).

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, bail};

use super::{
    DIVERGED_REFS, HELD_REFS, SYNC_REFS, TIPS_REFS, UnitKind,
    git::{Git, Opts, Repo},
};

/// A directory found at unit depth, or a repository nested deeper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Relative to the root, `/`-separated.
    pub id: String,
    pub kind: UnitKind,
    /// Why it can never be a unit (a linked worktree: its refs are the
    /// main repository's), naming that repository.
    pub unsyncable: Option<String>,
}

/// Why `dir` cannot be a repository unit, when it is a linked worktree:
/// "a linked worktree of <its repository>".
pub fn linked_worktree(dir: &Path) -> Option<String> {
    let dot = dir.join(".git");
    if !fs::symlink_metadata(&dot).ok()?.is_file() {
        return None;
    }
    let text = fs::read_to_string(&dot).ok()?;
    let target = text
        .lines()
        .next()?
        .strip_prefix("gitdir:")
        .map(str::trim)?;
    let target = if Path::new(target).is_absolute() {
        PathBuf::from(target)
    } else {
        dir.join(target)
    };
    if !target.components().any(|c| c.as_os_str() == "worktrees") {
        return None;
    }
    let main = target
        .ancestors()
        .find(|p| p.file_name().is_some_and(|n| n == ".git"))
        .and_then(Path::parent)
        .map_or_else(|| target.display().to_string(), |p| p.display().to_string());
    Some(format!("a linked worktree of {main}"))
}

/// Where everything lives: the collector's state directory for the sync
/// (`$XDG_STATE_HOME/ccdash/workspace`), and how a unit's id leads to its
/// directory. Under a workspace root an id is a path below it. Without
/// one (worktrees travel, the workspace does not) an id starts with a
/// workspace's name and goes on below this machine's directory of that
/// workspace, as the hub names it.
#[derive(Debug, Clone)]
pub struct Layout {
    /// The workspace root; none when only worktrees travel.
    pub root: Option<PathBuf>,
    pub state: PathBuf,
    /// Workspace name → this machine's directory of it; read only
    /// without a root.
    workspaces: Arc<Mutex<BTreeMap<String, PathBuf>>>,
}

impl Layout {
    /// Units are paths below `root`.
    pub fn rooted(root: PathBuf, state: PathBuf) -> Self {
        Self {
            root: Some(root),
            state,
            workspaces: Arc::default(),
        }
    }

    /// Units are found through this machine's workspaces, none known yet
    /// (`set_workspaces`).
    pub fn by_workspace(state: PathBuf) -> Self {
        Self {
            root: None,
            state,
            workspaces: Arc::default(),
        }
    }

    /// Takes this machine's directories of the workspaces (name and
    /// directory) as the hub last named them; whether they changed.
    pub fn set_workspaces(&self, dirs: impl IntoIterator<Item = (String, PathBuf)>) -> bool {
        let new: BTreeMap<String, PathBuf> = dirs.into_iter().collect();
        let Ok(mut held) = self.workspaces.lock() else {
            return false;
        };
        let changed = *held != new;
        *held = new;
        changed
    }

    /// The directory of the unit `id`: the one place it is decided. An id
    /// in a workspace this machine has no directory of leads to a path
    /// that does not exist.
    pub fn unit_dir(&self, id: &str) -> PathBuf {
        if let Some(root) = &self.root {
            return root.join(id);
        }
        let (workspace, rest) = id.split_once('/').unwrap_or((id, ""));
        let held = self.workspaces.lock().ok();
        match held.as_ref().and_then(|w| w.get(workspace)) {
            Some(dir) if rest.is_empty() => dir.clone(),
            Some(dir) => dir.join(rest),
            None => self.state.join("no-such-workspace").join(id),
        }
    }

    /// Without a root: the repositories of this machine's workspaces that
    /// can have worktrees, each with the id a unit of it would have: a
    /// workspace's own directory (`work`) and the directories directly
    /// under it (`work/app`), where they are repositories of their own.
    pub fn repositories(&self) -> Vec<(String, PathBuf)> {
        let Ok(held) = self.workspaces.lock() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let is_repository = |dir: &Path| matches!(dot_git(dir), Ok((_, false)));
        for (name, dir) in held.iter() {
            if is_repository(dir) {
                out.push((name.clone(), dir.clone()));
            }
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let Ok(child) = entry.file_name().into_string() else {
                    continue;
                };
                if !child.starts_with('.') && is_repository(&entry.path()) {
                    out.push((format!("{name}/{child}"), entry.path()));
                }
            }
        }
        out.sort();
        out
    }

    /// The unit `id` as it is on this machine.
    pub fn site(&self, id: &str, kind: UnitKind) -> Site {
        Site {
            kind,
            dir: self.unit_dir(id),
            scratch: self.state.join(format!("{id}.ccdash")),
            hidden_git: self.state.join(format!("{id}.git")),
            refs: match kind {
                UnitKind::Worktree => RefNames::worktree(),
                UnitKind::Git | UnitKind::Plain => RefNames::default(),
            },
        }
    }
}

/// What a unit's sync refs are called in its repository on this machine.
/// On the hub they are `refs/sync/<host>` and `refs/sync-tips/<host>/…`
/// whatever they are called here; `default()` gives the same names.
///
/// # Examples
///
/// ```ignore
/// let refs = RefNames::default();
/// assert_eq!(refs.chain("navi"), "refs/sync/navi");
/// assert_eq!(refs.diverged("flat", "refs/heads/main"), "refs/sync/diverged/flat/main");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefNames {
    /// Under it one chain of snapshots per host, and `diverged/` and
    /// `held/`.
    chain: String,
    /// Under it the other hosts' branch tips, tags and stashes.
    tips: String,
}

impl Default for RefNames {
    fn default() -> Self {
        Self {
            chain: SYNC_REFS.into(),
            tips: TIPS_REFS.into(),
        }
    }
}

impl RefNames {
    /// The names of a worktree unit: git keeps `refs/worktree/*` apart
    /// for each worktree, so its chain cannot meet its repository's and
    /// goes when the worktree does.
    pub fn worktree() -> Self {
        Self {
            chain: "refs/worktree/sync".into(),
            tips: "refs/worktree/sync-tips".into(),
        }
    }

    /// The chain of `host`'s snapshots.
    pub fn chain(&self, host: &str) -> String {
        format!("{}/{host}", self.chain)
    }

    /// The snapshot of `host` the held guard stopped.
    pub fn held(&self, host: &str) -> String {
        format!("{}/held/{host}", self.chain)
    }

    /// Where `host`'s tip of `branch` (`refs/heads/<name>`) is kept when
    /// the branch moved on both sides.
    pub fn diverged(&self, host: &str, branch: &str) -> String {
        let short = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        format!("{}/diverged/{host}/{short}", self.chain)
    }

    /// The prefix the chains are listed under.
    pub fn chains(&self) -> String {
        format!("{}/", self.chain)
    }

    /// The host whose chain the ref `name` is; None for any other ref
    /// (the diverged tips and the held snapshots among them).
    pub fn chain_host<'a>(&self, name: &'a str) -> Option<&'a str> {
        name.strip_prefix(self.chain.as_str())?
            .strip_prefix('/')
            .filter(|host| !host.is_empty() && !host.contains('/'))
    }

    /// The refspecs that fetch the other hosts' chains and tips from the
    /// hub into this repository; `me` is this host, whose own are left
    /// out.
    pub fn fetch(&self, me: &str) -> Vec<String> {
        vec![
            format!("+{SYNC_REFS}/*:{}/*", self.chain),
            format!("^{SYNC_REFS}/{me}"),
            format!("^{DIVERGED_REFS}/*"),
            format!("^{HELD_REFS}/*"),
            format!("+{TIPS_REFS}/*:{}/*", self.tips),
            format!("^{TIPS_REFS}/{me}/*"),
        ]
    }

    /// The refspecs that push this host's chain to the hub, with its
    /// branch tips, tags, remote-tracking refs and the stashes (`stash`:
    /// number and commit) so their objects travel.
    pub fn push(&self, me: &str, stash: &[(u32, String)]) -> Vec<String> {
        let mut specs = vec![
            format!("+{}:{SYNC_REFS}/{me}", self.chain(me)),
            format!("+refs/heads/*:{TIPS_REFS}/{me}/heads/*"),
            format!("+refs/tags/*:{TIPS_REFS}/{me}/tags/*"),
            format!("+refs/remotes/*:{TIPS_REFS}/{me}/remotes/*"),
        ];
        for (n, sha) in stash {
            specs.push(format!("+{sha}:{TIPS_REFS}/{me}/stash/{n}"));
        }
        specs
    }

    /// The refspec that puts the commit `head` a worktree stands on into
    /// its repository's store on the hub, where that repository is no
    /// unit: the worktree's own repository borrows from there, so the
    /// history is pushed once for all the repository's worktrees.
    pub fn store(me: &str, worktree: &str, head: &str) -> String {
        format!("+{head}:{TIPS_REFS}/{me}/store/{worktree}")
    }

    /// As `push`, for a unit that carries no ref but its own HEAD (a
    /// worktree): this host's chain, and the commit `head` so its objects
    /// travel.
    pub fn push_head(&self, me: &str, head: Option<&str>) -> Vec<String> {
        let mut specs = vec![format!("+{}:{SYNC_REFS}/{me}", self.chain(me))];
        if let Some(sha) = head {
            specs.push(format!("+{sha}:{TIPS_REFS}/{me}/head"));
        }
        specs
    }
}

/// A unit as it is on this machine: its directory, where its repository
/// and its scratch files are, and what its sync refs are called. Made by
/// `Layout::site`; what touches a unit takes these from here.
#[derive(Debug, Clone)]
pub struct Site {
    pub kind: UnitKind,
    /// The working tree.
    pub dir: PathBuf,
    /// Temporary index files and the unit's excludes file.
    pub scratch: PathBuf,
    /// The hidden repository of a plain unit.
    pub hidden_git: PathBuf,
    pub refs: RefNames,
}

impl Site {
    /// The git dir of the unit: `.git` under it (a directory, or a file
    /// pointing at one), the hidden one of a plain unit, or the entry a
    /// worktree has under its repository's `.git/worktrees/`.
    ///
    /// # Errors
    ///
    /// A `.git` file that cannot be followed; a linked worktree where a
    /// repository is expected (its refs are shared with another unit), or
    /// the other way round.
    pub fn git_dir(&self) -> Result<PathBuf> {
        if self.kind == UnitKind::Plain {
            return Ok(self.hidden_git.clone());
        }
        let worktree = self.kind == UnitKind::Worktree;
        let (target, linked) = dot_git(&self.dir)?;
        if linked && !worktree {
            // NOTE: its refs live in the main repository; it cannot be a unit of its own
            bail!(
                "a linked worktree of {}: exclude it",
                target
                    .ancestors()
                    .find(|p| p.file_name().is_some_and(|n| n == ".git"))
                    .and_then(Path::parent)
                    .map_or_else(|| target.display().to_string(), |p| p.display().to_string())
            );
        }
        if worktree && !linked {
            bail!("{} is not a linked worktree", self.dir.display());
        }
        Ok(target)
    }

    /// The repository to run git in for the unit.
    ///
    /// # Errors
    ///
    /// As `git_dir`.
    pub fn repo(&self) -> Result<Repo> {
        Ok(Repo {
            git_dir: self.git_dir()?,
            work_tree: self.dir.clone(),
        })
    }

    /// Creates the hidden repository of a plain unit when it is missing.
    ///
    /// # Errors
    ///
    /// git fails.
    pub fn ensure_hidden(&self, git: &Git) -> Result<Repo> {
        let repo = Repo {
            git_dir: self.hidden_git.clone(),
            work_tree: self.dir.clone(),
        };
        fs::create_dir_all(&repo.work_tree)?;
        if repo.git_dir.join("HEAD").is_file() {
            return Ok(repo);
        }
        if let Some(parent) = repo.git_dir.parent() {
            fs::create_dir_all(parent)?;
        }
        git.ok(Some(&repo), &["init", "-q"], &Opts::default())?;
        git.ok(
            Some(&repo),
            &["config", "core.worktree", &repo.work_tree.to_string_lossy()],
            &Opts::default(),
        )?;
        Ok(repo)
    }

    /// Creates the repository of a git unit the hub has and this host
    /// lacks: `git init` in the (new, empty, or repository-less)
    /// directory. Returns the repository and whether the directory held
    /// files already (a hand-copied unit: to adopt, not to fast-forward).
    ///
    /// # Errors
    ///
    /// The directory holds a repository with commits, or git fails.
    pub fn create_git(&self, git: &Git) -> Result<(Repo, bool)> {
        let dir = &self.dir;
        let repo = Repo {
            git_dir: dir.join(".git"),
            work_tree: dir.clone(),
        };
        let had_files = dir.exists()
            && fs::read_dir(dir)?
                .flatten()
                .any(|e| e.file_name() != ".git");
        if repo.git_dir.join("HEAD").is_file() {
            if git.rev(&repo, "HEAD")?.is_some() || !git.refs(&repo, "refs/")?.is_empty() {
                bail!("{} already holds a repository with history", dir.display());
            }
            return Ok((repo, had_files));
        }
        fs::create_dir_all(dir)?;
        git.ok(Some(&repo), &["init", "-q"], &Opts::default())?;
        Ok((repo, had_files))
    }

    /// Whether the unit's directory holds files (besides `.git`).
    pub fn has_files(&self) -> bool {
        fs::read_dir(&self.dir)
            .map(|d| d.flatten().any(|e| e.file_name() != ".git"))
            .unwrap_or(false)
    }

    /// Makes the worktree of a worktree unit the hub has and this host
    /// lacks: an empty linked worktree of the repository above it (`git
    /// worktree add --no-checkout --detach`), for the apply to fill and
    /// to put on its branch. Returns its repository, and whether a
    /// worktree was there already (made here by hand: to adopt).
    ///
    /// # Errors
    ///
    /// The directory is not at `<repository>/.claude/worktrees/<name>`,
    /// the repository has no checkout on this machine, files are in the
    /// way, or git refuses.
    pub fn create_worktree(&self, git: &Git) -> Result<(Repo, bool)> {
        let base = self
            .base()
            .with_context(|| format!("{} is not a worktree's place", self.dir.display()))?;
        if self.dir.join(".git").exists() {
            return Ok((self.repo()?, true));
        }
        let Some(main) = self.repository() else {
            bail!("no checkout of {} on this machine", base.display());
        };
        if self.has_files() {
            bail!("{} holds files and is no worktree", self.dir.display());
        }
        // NOTE: an entry whose directory is gone would be in the way; only
        // this one's goes, the others' say their worktrees were not removed
        clear_registration(&main.git_dir, &self.dir)?;
        git.ok(
            Some(&main),
            &[
                "worktree",
                "add",
                "--no-checkout",
                "--detach",
                &self.dir.to_string_lossy(),
            ],
            &Opts::default(),
        )?;
        Ok((self.repo()?, false))
    }

    /// Takes a worktree `create_worktree` made away again while it holds
    /// nothing: its directory and its entry in the repository.
    pub fn discard_worktree(&self) {
        let Some(main) = self.repository() else {
            return;
        };
        if self.has_files() {
            return;
        }
        let _ = fs::remove_dir_all(&self.dir);
        let _ = clear_registration(&main.git_dir, &self.dir);
    }

    /// For a worktree unit: the directory of its repository's own
    /// checkout, three levels up from `<repository>/.claude/worktrees/<name>`.
    /// None for a directory that is not at a worktree's place.
    pub fn base(&self) -> Option<&Path> {
        self.dir
            .ancestors()
            .nth(3)
            .filter(|_| self.dir.parent().is_some_and(|p| p.ends_with(WORKTREES)))
    }

    /// For a worktree unit: its repository as this machine has it checked
    /// out. None while there is no checkout of it here (or the directory
    /// there is itself a linked worktree).
    pub fn repository(&self) -> Option<Repo> {
        let base = self.base()?;
        match dot_git(base) {
            Ok((git_dir, false)) => Some(Repo {
                git_dir,
                work_tree: base.to_path_buf(),
            }),
            _ => None,
        }
    }

    /// For a worktree unit: its name, the last component of its directory.
    pub fn name(&self) -> Option<&str> {
        self.dir.file_name().and_then(|name| name.to_str())
    }
}

/// Where a repository's git directory keeps note of the worktrees whose
/// sync this checkout took part in: one empty file per worktree name.
///
/// The note lives with the checkout on purpose. A worktree whose
/// registration is gone was removed only if this very checkout had it; a
/// repository cloned anew has no notes, so its worktrees are made again
/// instead of being reported as removed everywhere.
const SYNCED: &str = "ccdash-synced-worktrees";

/// Notes in the repository at `git_dir` that its worktree `name` was in
/// step with the hub from this checkout (a snapshot of it was taken
/// here, or it was made here from the hub).
pub fn note_synced(git_dir: &Path, name: &str) {
    let note = git_dir.join(SYNCED).join(name);
    if !note.exists() {
        let _ = fs::create_dir_all(git_dir.join(SYNCED));
        let _ = fs::write(note, "");
    }
}

/// Whether the worktree `name` of the repository at `git_dir` was ever in
/// step with the hub from this checkout (`note_synced`).
pub fn was_synced(git_dir: &Path, name: &str) -> bool {
    git_dir.join(SYNCED).join(name).exists()
}

/// Drops the note `note_synced` left for the worktree `name`.
pub fn forget_synced(git_dir: &Path, name: &str) {
    let _ = fs::remove_file(git_dir.join(SYNCED).join(name));
    // NOTE: refuses while other notes are left
    let _ = fs::remove_dir(git_dir.join(SYNCED));
}

/// The names of the worktrees noted in the repository at `git_dir`
/// (`note_synced`).
pub fn synced(git_dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(git_dir.join(SYNCED))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// `path` as the file system has it, so that two spellings of one
/// directory agree: git writes a worktree's path its own way (resolved,
/// and on Windows with `/`, the long name and the disk's case), while a
/// unit's directory is spelled as the configuration has it. One that is
/// gone is resolved through the directory that held it.
pub fn real(path: &Path) -> PathBuf {
    if let Ok(real) = fs::canonicalize(path) {
        return real;
    }
    match (
        path.parent().and_then(|above| fs::canonicalize(above).ok()),
        path.file_name(),
    ) {
        (Some(above), Some(name)) => above.join(name),
        _ => path.to_path_buf(),
    }
}

/// The entry under `<git_dir>/worktrees/` that names a worktree at `dir`,
/// whether or not the directory is still there.
fn registration(git_dir: &Path, dir: &Path) -> Option<PathBuf> {
    let wanted = real(dir);
    fs::read_dir(git_dir.join("worktrees"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .find(|admin| {
            fs::read_to_string(admin.join("gitdir")).is_ok_and(|dot| {
                let dot = admin.join(dot.trim());
                dot.parent()
                    .is_some_and(|there| there == dir || real(there) == wanted)
            })
        })
}

/// Whether the repository at `git_dir` still lists a worktree at `dir`:
/// what `git worktree remove` and `git worktree prune` take away, and a
/// directory that merely vanished leaves behind.
pub fn registered(git_dir: &Path, dir: &Path) -> bool {
    registration(git_dir, dir).is_some()
}

/// Takes the entry for a worktree at `dir` out of the repository at
/// `git_dir`, as `git worktree prune` would for that one worktree and no
/// other. Returns whether there was one.
///
/// # Errors
///
/// The entry is locked, or cannot be removed.
pub fn clear_registration(git_dir: &Path, dir: &Path) -> Result<bool> {
    let Some(admin) = registration(git_dir, dir) else {
        return Ok(false);
    };
    if admin.join("locked").exists() {
        bail!("the worktree at {} is locked", dir.display());
    }
    fs::remove_dir_all(&admin).with_context(|| format!("removing {}", admin.display()))?;
    // NOTE: as git leaves it; refuses while other worktrees are listed
    let _ = fs::remove_dir(git_dir.join("worktrees"));
    Ok(true)
}

/// Where a repository keeps the worktrees of sessions, under its
/// directory.
pub const WORKTREES: &str = ".claude/worktrees";

/// The unit a worktree unit's repository is, and the worktree's name:
/// `app/.claude/worktrees/fix` → (`app`, `fix`). None for any other id.
pub fn worktree_of(id: &str) -> Option<(&str, &str)> {
    let (base, name) = id.rsplit_once(&format!("/{WORKTREES}/"))?;
    (!base.is_empty() && !name.is_empty() && !name.contains('/')).then_some((base, name))
}

/// What `dir/.git` leads to: the git directory, and whether that is a
/// linked worktree's entry in its repository.
///
/// # Errors
///
/// There is no `.git`, or it is a file that cannot be followed.
fn dot_git(dir: &Path) -> Result<(PathBuf, bool)> {
    let dot = dir.join(".git");
    let meta =
        fs::symlink_metadata(&dot).with_context(|| format!("{} has no .git", dir.display()))?;
    if meta.is_dir() {
        return Ok((dot, false));
    }
    let text = fs::read_to_string(&dot)?;
    let target = text
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("gitdir:"))
        .map(str::trim)
        .with_context(|| format!("{} is not a gitdir link", dot.display()))?;
    let target = if Path::new(target).is_absolute() {
        PathBuf::from(target)
    } else {
        dir.join(target)
    };
    let linked = target.components().any(|c| c.as_os_str() == "worktrees");
    Ok((target, linked))
}

/// Directories at unit depth under `root`, and the repositories at
/// shallower levels (bundle roots). Dot-directories count; symlinks are
/// not followed. Under a bundle root that is a repository only
/// repositories are units: a plain directory there is part of the root's
/// working tree.
pub fn discover(root: &Path, depth: u32) -> Vec<Found> {
    let mut out = Vec::new();
    walk(root, "", 1, depth.max(1), false, &mut out);
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn walk(root: &Path, rel: &str, level: u32, depth: u32, in_repo: bool, out: &mut Vec<Found>) {
    let dir = if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name == ".git" {
            continue;
        }
        let Ok(meta) = entry.path().symlink_metadata() else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let id = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let has_git = entry.path().join(".git").exists();
        let unsyncable = has_git.then(|| linked_worktree(&entry.path())).flatten();
        if level >= depth {
            if has_git {
                out.push(Found {
                    id,
                    kind: UnitKind::Git,
                    unsyncable,
                });
            } else if !in_repo {
                out.push(Found {
                    id,
                    kind: UnitKind::Plain,
                    unsyncable: None,
                });
            }
        } else {
            if has_git {
                out.push(Found {
                    id: id.clone(),
                    kind: UnitKind::Git,
                    unsyncable,
                });
            }
            walk(root, &id, level + 1, depth, in_repo || has_git, out);
        }
    }
}

/// Whether a directory name is one `always_exclude` names (a pattern
/// without `/`).
pub fn excluded_name(name: &str, always_exclude: &[String]) -> bool {
    always_exclude
        .iter()
        .filter(|p| !p.contains('/'))
        .any(|p| crate::sync::glob(p, name))
}

/// Files and bytes under `dir` (`.git` included), the always excluded
/// directories left out, symlinks counted but not followed.
pub fn size_of(dir: &Path, always_exclude: &[String]) -> (u64, u64) {
    let m = measure(dir, always_exclude, false);
    (m.files, m.bytes)
}

/// What a directory weighs: what would travel, and what the always
/// excluded directories inside keep home, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Measured {
    pub files: u64,
    pub bytes: u64,
    /// Excluded directory name → bytes under every directory of that name
    /// (only when asked for).
    pub excluded: BTreeMap<String, u64>,
}

/// Measures `dir`; with `excluded_too` the always excluded directories are
/// walked as well and summed by name.
pub fn measure(dir: &Path, always_exclude: &[String], excluded_too: bool) -> Measured {
    let mut m = Measured::default();
    // (directory, the excluded name it is under, if any)
    let mut stack = vec![(dir.to_path_buf(), None::<String>)];
    while let Some((d, under)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if meta.is_dir() {
                if under.is_some() {
                    stack.push((entry.path(), under.clone()));
                } else if !excluded_name(&name, always_exclude) {
                    stack.push((entry.path(), None));
                } else if excluded_too {
                    stack.push((entry.path(), Some(name)));
                }
            } else {
                match &under {
                    Some(name) => *m.excluded.entry(name.clone()).or_insert(0) += meta.len(),
                    None => {
                        m.files += 1;
                        m.bytes += meta.len();
                    }
                }
            }
        }
    }
    m
}

/// The linked worktrees registered in the repository at `git_dir`: each
/// one's own git directory (`<git_dir>/worktrees/<name>`) and its working
/// directory, read without a git call. One whose directory is gone is
/// listed only while it is locked (a drive that is away).
pub fn linked_worktrees(git_dir: &Path) -> Vec<(PathBuf, PathBuf)> {
    let mut out = Vec::new();
    let entries = fs::read_dir(git_dir.join("worktrees"));
    for admin in entries.into_iter().flatten().flatten().map(|e| e.path()) {
        let Some(dot) = fs::read_to_string(admin.join("gitdir"))
            .ok()
            .map(|path| admin.join(path.trim()))
        else {
            continue;
        };
        if !dot.exists() && !admin.join("locked").exists() {
            continue;
        }
        let dir = dot.parent().unwrap_or(&dot).to_path_buf();
        out.push((admin, dir));
    }
    out.sort();
    out
}

/// The branches the checkout whose git directory is `git_dir` holds: the
/// one HEAD is on, and the one a rebase or a bisect there started from.
fn held_by(git_dir: &Path) -> Vec<String> {
    let read = |file: &str| {
        fs::read_to_string(git_dir.join(file))
            .ok()
            .map(|text| text.trim().to_owned())
    };
    let head = read("HEAD").and_then(|h| h.strip_prefix("ref:").map(|b| b.trim().to_owned()));
    let started_from = ["rebase-merge/head-name", "rebase-apply/head-name"]
        .into_iter()
        .filter_map(read)
        .chain(read("BISECT_START").map(|b| format!("refs/heads/{b}")));
    head.into_iter()
        .chain(started_from)
        .filter(|branch| branch.starts_with("refs/heads/"))
        .collect()
}

/// The branches the linked worktrees of the repository at `git_dir` have
/// checked out, each with its worktree's directory: what `git branch -d`
/// refuses as "used by worktree at". Read from the worktrees' entries
/// under `<git_dir>/worktrees/`, without a git call.
///
/// A worktree in a rebase or a bisect holds the branch it started from, as
/// for git itself. An entry whose directory is gone holds nothing, unless
/// it is locked (a drive that is away).
///
/// # Examples
///
/// ```ignore
/// let held = worktree_branches(Path::new("/src/app/.git"));
/// assert_eq!(
///     held.get("refs/heads/fix"),
///     Some(&PathBuf::from("/src/app/.claude/worktrees/fix"))
/// );
/// ```
pub fn worktree_branches(git_dir: &Path) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    for (admin, dir) in linked_worktrees(git_dir) {
        for branch in held_by(&admin) {
            out.entry(branch).or_insert_with(|| dir.clone());
        }
    }
    out
}

/// The branches checked out in the other checkouts of the repository
/// that the checkout with the git directory `git_dir` belongs to, each
/// with the directory that has it. For a repository's own checkout these
/// are its linked worktrees' (`worktree_branches`); for a linked worktree,
/// the repository's own checkout and its other worktrees.
pub fn checked_out_elsewhere(git_dir: &Path) -> BTreeMap<String, PathBuf> {
    // NOTE: a linked worktree's git directory names its repository's in `commondir`
    let Ok(common) = fs::read_to_string(git_dir.join("commondir")) else {
        return worktree_branches(git_dir);
    };
    let common = git_dir.join(common.trim());
    let common = fs::canonicalize(&common).unwrap_or(common);
    let mut out = BTreeMap::new();
    let main = common.parent().unwrap_or(&common).to_path_buf();
    for branch in held_by(&common) {
        out.insert(branch, main.clone());
    }
    for (admin, dir) in linked_worktrees(&common) {
        if admin.file_name() == git_dir.file_name() {
            continue;
        }
        for branch in held_by(&admin) {
            out.entry(branch).or_insert_with(|| dir.clone());
        }
    }
    out
}

/// A git operation in progress makes the unit unsafe to snapshot or
/// write; the reason, or None.
pub fn blocker(git_dir: &Path) -> Option<&'static str> {
    [
        ("index.lock", "git is running (index.lock)"),
        ("MERGE_HEAD", "merge in progress"),
        ("rebase-merge", "rebase in progress"),
        ("rebase-apply", "rebase in progress"),
        ("CHERRY_PICK_HEAD", "cherry-pick in progress"),
        ("REVERT_HEAD", "revert in progress"),
        ("BISECT_LOG", "bisect in progress"),
    ]
    .into_iter()
    .find(|(marker, _)| git_dir.join(marker).exists())
    .map(|(_, reason)| reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_units_at_depth_and_bundle_roots() {
        let root = std::env::temp_dir().join(format!("ccdash-units-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for d in [
            "tsandrini/.git",
            "tsandrini/ccdash/.git",
            "tsandrini/notes",
            "tsandrini/.claude",
            "meteopress/radar/.git/objects",
            "meteopress/tmp/x",
            ".hidden/repo/.git",
        ] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        fs::write(root.join("tsandrini/README"), "x").unwrap();
        fs::write(root.join("meteopress/tmp/x/f"), "0123").unwrap();
        let found = discover(&root, 2);
        assert!(found.iter().all(|f| f.unsyncable.is_none()));
        let ids: Vec<(&str, UnitKind)> = found.iter().map(|f| (f.id.as_str(), f.kind)).collect();
        // NOTE: `.claude` and `notes` are part of the tsandrini root repository
        assert_eq!(
            ids,
            vec![
                (".hidden/repo", UnitKind::Git),
                ("meteopress/radar", UnitKind::Git),
                ("meteopress/tmp", UnitKind::Plain),
                ("tsandrini", UnitKind::Git),
                ("tsandrini/ccdash", UnitKind::Git),
            ]
        );
        let layout = Layout::rooted(root.clone(), root.join("state"));
        assert_eq!(
            layout
                .site("tsandrini/ccdash", UnitKind::Git)
                .git_dir()
                .unwrap(),
            root.join("tsandrini/ccdash/.git")
        );
        assert_eq!(
            layout
                .site("tsandrini/notes", UnitKind::Plain)
                .git_dir()
                .unwrap(),
            root.join("state/tsandrini/notes.git")
        );
        fs::create_dir_all(root.join("main/.git/worktrees/wt")).unwrap();
        fs::create_dir_all(root.join("wt")).unwrap();
        fs::write(root.join("wt/.git"), "gitdir: ../main/.git/worktrees/wt\n").unwrap();
        assert!(layout.site("wt", UnitKind::Git).git_dir().is_err());
        let wt = discover(&root, 1)
            .into_iter()
            .find(|f| f.id == "wt")
            .unwrap();
        assert_eq!(
            wt.unsyncable.as_deref(),
            Some(
                format!(
                    "a linked worktree of {}",
                    root.join("wt").join("../main").display()
                )
                .as_str()
            )
        );
        fs::create_dir_all(root.join("main/.git/modules/sub")).unwrap();
        fs::create_dir_all(root.join("main/sub")).unwrap();
        fs::write(root.join("main/sub/.git"), "gitdir: ../.git/modules/sub\n").unwrap();
        assert_eq!(
            layout.site("main/sub", UnitKind::Git).git_dir().unwrap(),
            root.join("main/sub/../.git/modules/sub")
        );
        let (files, bytes) = size_of(&root.join("meteopress/tmp"), &["x".into()]);
        assert_eq!((files, bytes), (0, 0));
        let (files, bytes) = size_of(&root.join("meteopress/tmp"), &["node_modules".into()]);
        assert_eq!((files, bytes), (1, 4));
        fs::create_dir_all(root.join("meteopress/tmp/node_modules/pkg/node_modules")).unwrap();
        fs::write(root.join("meteopress/tmp/node_modules/pkg/i.js"), "12345").unwrap();
        fs::write(
            root.join("meteopress/tmp/node_modules/pkg/node_modules/j.js"),
            "12",
        )
        .unwrap();
        let m = measure(&root.join("meteopress/tmp"), &["node_modules".into()], true);
        assert_eq!((m.files, m.bytes), (1, 4));
        // NOTE: a nested excluded directory counts under the outer name
        assert_eq!(m.excluded, BTreeMap::from([("node_modules".to_owned(), 7)]));
        assert!(excluded_name("result-3", &["result-*".into()]));
        assert!(!excluded_name(
            "src",
            &["node_modules".into(), "a/b".into()]
        ));
        fs::write(root.join("tsandrini/.git/index.lock"), "").unwrap();
        assert_eq!(
            blocker(&root.join("tsandrini/.git")),
            Some("git is running (index.lock)")
        );
        assert_eq!(blocker(&root.join("tsandrini/ccdash/.git")), None);
        fs::remove_dir_all(&root).unwrap();
    }

    /// Without a root a unit's id starts with a workspace's name and goes
    /// on below this machine's directory of it; the repositories that can
    /// have worktrees are a workspace's own directory and those directly
    /// under it.
    #[test]
    fn without_a_root_units_are_found_through_the_workspaces() {
        let root = std::env::temp_dir().join(format!("ccdash-rootless-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for d in [
            "code/work/.git",
            "code/work/app/.git",
            "code/work/notes",
            "code/work/.hidden/.git",
            "code/work/deep/inner/.git",
            "other/solo/.git",
        ] {
            fs::create_dir_all(root.join(d)).unwrap();
        }
        // a linked worktree directly under a workspace is no repository
        fs::create_dir_all(root.join("code/work/wt")).unwrap();
        fs::write(
            root.join("code/work/wt/.git"),
            "gitdir: ../app/.git/worktrees/wt\n",
        )
        .unwrap();
        let layout = Layout::by_workspace(root.join("state"));
        assert!(layout.repositories().is_empty(), "no workspace named yet");
        assert!(!layout.unit_dir("work/app").exists());
        let dirs = || {
            [
                ("work".to_owned(), root.join("code/work")),
                ("solo".to_owned(), root.join("other/solo")),
            ]
        };
        assert!(layout.set_workspaces(dirs()));
        assert!(!layout.set_workspaces(dirs()), "the same again");
        assert_eq!(layout.unit_dir("work"), root.join("code/work"));
        assert_eq!(
            layout.unit_dir("work/app/.claude/worktrees/fix"),
            root.join("code/work/app/.claude/worktrees/fix")
        );
        assert_eq!(
            layout.repositories(),
            [
                ("solo".to_owned(), root.join("other/solo")),
                ("work".to_owned(), root.join("code/work")),
                ("work/app".to_owned(), root.join("code/work/app")),
            ]
        );
        // a workspace this machine has no directory of
        let nowhere = layout.unit_dir("elsewhere/app/.claude/worktrees/fix");
        assert!(nowhere.starts_with(root.join("state")) && !nowhere.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    /// The default names are the ones the sync has always used, and the
    /// hub's side of every refspec stays the same under other names.
    #[test]
    fn ref_names_default_to_the_hubs_and_map_others_onto_them() {
        let refs = RefNames::default();
        assert_eq!(refs.chain("navi"), "refs/sync/navi");
        assert_eq!(refs.held("navi"), "refs/sync/held/navi");
        assert_eq!(
            refs.diverged("flat", "refs/heads/fix/a"),
            "refs/sync/diverged/flat/fix/a"
        );
        assert_eq!(refs.chains(), "refs/sync/");
        assert_eq!(refs.chain_host("refs/sync/flat"), Some("flat"));
        for other in [
            "refs/sync/diverged/flat/main",
            "refs/sync/held/navi",
            "refs/sync-tips/flat/heads/main",
            "refs/sync/",
            "refs/heads/main",
        ] {
            assert_eq!(refs.chain_host(other), None, "{other}");
        }
        assert_eq!(
            refs.fetch("navi"),
            [
                "+refs/sync/*:refs/sync/*",
                "^refs/sync/navi",
                "^refs/sync/diverged/*",
                "^refs/sync/held/*",
                "+refs/sync-tips/*:refs/sync-tips/*",
                "^refs/sync-tips/navi/*",
            ]
        );
        assert_eq!(
            refs.push("navi", &[(0, "abc".into())]),
            [
                "+refs/sync/navi:refs/sync/navi",
                "+refs/heads/*:refs/sync-tips/navi/heads/*",
                "+refs/tags/*:refs/sync-tips/navi/tags/*",
                "+refs/remotes/*:refs/sync-tips/navi/remotes/*",
                "+abc:refs/sync-tips/navi/stash/0",
            ]
        );

        let own = RefNames::worktree();
        assert_eq!(own.chain("navi"), "refs/worktree/sync/navi");
        assert_eq!(own.held("navi"), "refs/worktree/sync/held/navi");
        assert_eq!(own.chain_host("refs/worktree/sync/flat"), Some("flat"));
        assert_eq!(own.chain_host("refs/sync/flat"), None);
        assert_eq!(
            own.fetch("navi")[0],
            "+refs/sync/*:refs/worktree/sync/*",
            "the hub's names on the left"
        );
        assert_eq!(own.fetch("navi")[1], "^refs/sync/navi");
        assert_eq!(
            own.fetch("navi")[4],
            "+refs/sync-tips/*:refs/worktree/sync-tips/*"
        );
        assert_eq!(
            own.push("navi", &[])[0],
            "+refs/worktree/sync/navi:refs/sync/navi"
        );
    }

    #[test]
    fn worktrees_hold_the_branch_they_are_on_or_started_from() {
        let root = std::env::temp_dir().join(format!("ccdash-held-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let git_dir = root.join("app/.git");
        assert!(worktree_branches(&git_dir).is_empty(), "no worktrees");
        let sha = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
        // an entry: its HEAD, whether its directory is there, further files
        let entry = |name: &str, head: &str, there: bool, files: &[(&str, &str)]| {
            let admin = git_dir.join("worktrees").join(name);
            let dir = root.join("wt").join(name);
            fs::create_dir_all(&admin).unwrap();
            fs::write(admin.join("HEAD"), head).unwrap();
            fs::write(
                admin.join("gitdir"),
                format!("{}\n", dir.join(".git").display()),
            )
            .unwrap();
            if there {
                fs::create_dir_all(&dir).unwrap();
                fs::write(dir.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
            }
            for (file, text) in files {
                fs::create_dir_all(admin.join(file).parent().unwrap()).unwrap();
                fs::write(admin.join(file), text).unwrap();
            }
        };
        entry("fix", "ref: refs/heads/fix\n", true, &[]);
        entry("detached", sha, true, &[]);
        let head_name = [("rebase-merge/head-name", "refs/heads/topic\n")];
        entry("rebasing", sha, true, &head_name);
        let head_name = [("rebase-apply/head-name", "detached HEAD\n")];
        entry("applying", sha, true, &head_name);
        entry("bisecting", sha, true, &[("BISECT_START", "main\n")]);
        entry("gone", "ref: refs/heads/gone\n", false, &[]);
        entry(
            "away",
            "ref: refs/heads/away\n",
            false,
            &[("locked", "usb")],
        );
        let held = worktree_branches(&git_dir);
        assert_eq!(
            held.keys().map(String::as_str).collect::<Vec<_>>(),
            vec![
                "refs/heads/away",
                "refs/heads/fix",
                "refs/heads/main",
                "refs/heads/topic",
            ]
        );
        assert_eq!(held["refs/heads/fix"], root.join("wt/fix"));
        // seen from one of the worktrees: the repository's own checkout
        // and the other worktrees, not itself
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/trunk\n").unwrap();
        fs::write(git_dir.join("worktrees/fix/commondir"), "../..\n").unwrap();
        let elsewhere = checked_out_elsewhere(&git_dir.join("worktrees/fix"));
        assert_eq!(
            elsewhere.keys().map(String::as_str).collect::<Vec<_>>(),
            vec![
                "refs/heads/away",
                "refs/heads/main",
                "refs/heads/topic",
                "refs/heads/trunk",
            ]
        );
        assert_eq!(
            elsewhere["refs/heads/trunk"],
            fs::canonicalize(root.join("app")).unwrap()
        );
        assert_eq!(checked_out_elsewhere(&git_dir), held, "the checkout's view");
        assert_eq!(
            linked_worktrees(&git_dir)
                .iter()
                .filter_map(|(_, dir)| dir.file_name()?.to_str())
                .collect::<Vec<_>>(),
            [
                "applying",
                "away",
                "bisecting",
                "detached",
                "fix",
                "rebasing"
            ]
        );

        // a worktree unit's git directory is its entry; a repository is none
        let layout = Layout::rooted(root.join("wt"), root.join("state"));
        assert_eq!(
            layout.site("fix", UnitKind::Worktree).git_dir().unwrap(),
            git_dir.join("worktrees/fix")
        );
        assert_eq!(
            layout.site("fix", UnitKind::Worktree).refs,
            RefNames::worktree()
        );
        let repository = Layout::rooted(root.clone(), root.join("state"));
        fs::create_dir_all(root.join("app")).unwrap();
        let refused = repository.site("app", UnitKind::Worktree).git_dir();
        assert!(format!("{:#}", refused.unwrap_err()).ends_with("is not a linked worktree"),);
        assert_eq!(
            worktree_of("ts/app/.claude/worktrees/fix"),
            Some(("ts/app", "fix"))
        );
        for no in [
            "ts/app",
            "ts/app/.claude/worktrees",
            "ts/app/.claude/worktrees/fix/deeper",
            "/.claude/worktrees/fix",
        ] {
            assert_eq!(worktree_of(no), None, "{no}");
        }
        // a path relative to the entry (`worktree.useRelativePaths`)
        fs::write(
            git_dir.join("worktrees/fix/gitdir"),
            "../../../../wt/fix/.git\n",
        )
        .unwrap();
        assert!(worktree_branches(&git_dir).contains_key("refs/heads/fix"));
        fs::remove_dir_all(&root).unwrap();
    }

    /// What tells a removed worktree from one whose directory vanished:
    /// the repository's entry for it, found by where it points whether or
    /// not the directory is there, and cleared for that worktree alone.
    #[test]
    fn a_worktrees_entry_is_found_without_its_directory_and_cleared_alone() {
        let root = std::env::temp_dir().join(format!("ccdash-wtentry-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let app = root.join("app");
        let git_dir = app.join(".git");
        let place = app.join(WORKTREES);
        for name in ["fix", "other", "held"] {
            let admin = git_dir.join("worktrees").join(name);
            fs::create_dir_all(&admin).unwrap();
            fs::create_dir_all(place.join(name)).unwrap();
            fs::write(place.join(name).join(".git"), "gitdir: unused\n").unwrap();
            fs::write(
                admin.join("gitdir"),
                format!("{}\n", place.join(name).join(".git").display()),
            )
            .unwrap();
        }
        // NOTE: `worktree.useRelativePaths` names the directory from the entry
        fs::write(
            git_dir.join("worktrees/other/gitdir"),
            "../../../.claude/worktrees/other/.git\n",
        )
        .unwrap();
        fs::write(git_dir.join("worktrees/held/locked"), "").unwrap();
        assert!(registered(&git_dir, &place.join("fix")));
        assert!(registered(&git_dir, &place.join("other")));
        assert!(!registered(&git_dir, &place.join("none")));

        // the directories go: git still lists them
        fs::remove_dir_all(place.join("fix")).unwrap();
        fs::remove_dir_all(place.join("other")).unwrap();
        fs::remove_dir_all(place.join("held")).unwrap();
        assert!(registered(&git_dir, &place.join("fix")));
        assert!(registered(&git_dir, &place.join("other")));

        // one entry is cleared, the others stay; a locked one is refused
        assert!(clear_registration(&git_dir, &place.join("fix")).unwrap());
        assert!(!registered(&git_dir, &place.join("fix")));
        assert!(registered(&git_dir, &place.join("other")));
        assert!(!clear_registration(&git_dir, &place.join("fix")).unwrap());
        let refused = clear_registration(&git_dir, &place.join("held")).unwrap_err();
        assert!(format!("{refused:#}").ends_with("is locked"), "{refused:#}");
        assert!(registered(&git_dir, &place.join("held")));

        // a worktree unit knows its repository, and the checkout keeps note
        // of the worktrees it had in step
        let layout = Layout::rooted(root.clone(), root.join("state"));
        let site = layout.site("app/.claude/worktrees/fix", UnitKind::Worktree);
        assert_eq!(
            (site.base(), site.name()),
            (Some(app.as_path()), Some("fix"))
        );
        assert_eq!(site.repository().unwrap().git_dir, git_dir);
        let elsewhere = layout.site("app/src/fix", UnitKind::Worktree);
        assert!(elsewhere.base().is_none() && elsewhere.repository().is_none());
        assert!(
            layout
                .site("absent/.claude/worktrees/fix", UnitKind::Worktree)
                .repository()
                .is_none()
        );
        assert!(!was_synced(&git_dir, "fix"));
        note_synced(&git_dir, "fix");
        note_synced(&git_dir, "other");
        note_synced(&git_dir, "fix");
        assert!(was_synced(&git_dir, "fix") && !was_synced(&git_dir, "none"));
        assert_eq!(synced(&git_dir), ["fix", "other"]);
        forget_synced(&git_dir, "fix");
        assert_eq!(synced(&git_dir), ["other"]);
        forget_synced(&git_dir, "other");
        assert!(synced(&git_dir).is_empty() && !git_dir.join(SYNCED).exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
