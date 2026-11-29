//! Units of the workspace root: where they are, what kind they are, the
//! hidden repository of a plain directory, what a unit's sync refs are
//! called, and what makes a unit unsafe to touch (a lock, a rebase in
//! progress).

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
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

/// The main repository of a linked worktree whose `.git` file is at
/// `dot`, when it is one.
fn linked_worktree(dir: &Path) -> Option<String> {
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

/// Where everything lives: the workspace root and the collector's state
/// directory for the workspace (`$XDG_STATE_HOME/ccdash/workspace`).
#[derive(Debug, Clone)]
pub struct Layout {
    pub root: PathBuf,
    pub state: PathBuf,
}

impl Layout {
    /// The directory of the unit `id`: the one place it is decided.
    pub fn unit_dir(&self, id: &str) -> PathBuf {
        self.root.join(id)
    }

    /// The unit `id` as it is on this machine.
    pub fn site(&self, id: &str, kind: UnitKind) -> Site {
        Site {
            kind,
            dir: self.unit_dir(id),
            scratch: self.state.join(format!("{id}.ccdash")),
            hidden_git: self.state.join(format!("{id}.git")),
            refs: RefNames::default(),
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
    /// Names under other prefixes than the hub's.
    #[cfg(test)]
    pub(crate) fn under(chain: &str, tips: &str) -> Self {
        Self {
            chain: chain.into(),
            tips: tips.into(),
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
    /// pointing at one), or the hidden one.
    ///
    /// # Errors
    ///
    /// A `.git` file that cannot be followed, or a linked worktree (its
    /// refs are shared with another unit).
    pub fn git_dir(&self) -> Result<PathBuf> {
        match self.kind {
            UnitKind::Plain => Ok(self.hidden_git.clone()),
            UnitKind::Git => {
                let dot = self.dir.join(".git");
                let meta = fs::symlink_metadata(&dot)
                    .with_context(|| format!("{} has no .git", self.dir.display()))?;
                if meta.is_dir() {
                    return Ok(dot);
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
                    self.dir.join(target)
                };
                if target.components().any(|c| c.as_os_str() == "worktrees") {
                    // NOTE: its refs live in the main repository; it cannot be a unit
                    bail!(
                        "a linked worktree of {}: exclude it",
                        target
                            .ancestors()
                            .find(|p| p.file_name().is_some_and(|n| n == ".git"))
                            .and_then(Path::parent)
                            .map_or_else(
                                || target.display().to_string(),
                                |p| p.display().to_string()
                            )
                    );
                }
                Ok(target)
            }
        }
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
    let entries = fs::read_dir(git_dir.join("worktrees"));
    for admin in entries.into_iter().flatten().flatten().map(|e| e.path()) {
        let read = |file: &str| {
            fs::read_to_string(admin.join(file))
                .ok()
                .map(|text| text.trim().to_owned())
        };
        let Some(dot) = read("gitdir").map(|path| admin.join(path)) else {
            continue;
        };
        if !dot.exists() && !admin.join("locked").exists() {
            continue;
        }
        let dir = dot.parent().unwrap_or(&dot).to_path_buf();
        let head = read("HEAD").and_then(|h| h.strip_prefix("ref:").map(|b| b.trim().to_owned()));
        let started_from = ["rebase-merge/head-name", "rebase-apply/head-name"]
            .into_iter()
            .filter_map(read)
            .chain(read("BISECT_START").map(|b| format!("refs/heads/{b}")));
        for branch in head.into_iter().chain(started_from) {
            if branch.starts_with("refs/heads/") {
                out.entry(branch).or_insert_with(|| dir.clone());
            }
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
        let layout = Layout {
            root: root.clone(),
            state: root.join("state"),
        };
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

        let own = RefNames::under("refs/worktree/sync", "refs/worktree/sync-tips");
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
        // a path relative to the entry (`worktree.useRelativePaths`)
        fs::write(
            git_dir.join("worktrees/fix/gitdir"),
            "../../../../wt/fix/.git\n",
        )
        .unwrap();
        assert!(worktree_branches(&git_dir).contains_key("refs/heads/fix"));
        fs::remove_dir_all(&root).unwrap();
    }
}
