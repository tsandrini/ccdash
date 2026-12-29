//! Applying another host's snapshot to this unit: fast-forward when
//! nothing changed here, a 3-way merge otherwise. A snapshot's tree holds
//! the working tree under `work/` and the staged state under `index/`, so
//! one `merge-tree` merges both: conflicted text gets markers that read
//! the same whichever host merged (so hosts that merged the same two
//! snapshots settle on one), binaries keep the local version, a path
//! staged differently on both sides ends unstaged; both blobs are
//! reported. HEAD, branches, tags and stashes
//! follow the snapshot; a branch moved on both sides is set aside under
//! `refs/sync/diverged/`; a branch a linked worktree has checked out is
//! left alone and noted (`snapshot::left_alone`); remotes and upstreams
//! the unit lacks are added (`remotes.rs`). The working tree is written
//! through `read-tree -u -m`, which refuses when a file changed underneath
//! (the pass retries after the next snapshot). Someone may run git here at
//! the same time: only what the apply changes is written, and a branch only
//! while it stands where the snapshot saw it ([`set_refs`]). See
//! `meta/plans/ccdash-hub/h9.md`.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use anyhow::{Context, Result, bail};
use tracing::debug;

use super::{
    ConflictMode, ConflictReport, Diverged, EMPTY_TREE, Rules, Side, UnitKind,
    git::{Conflicted, EMPTY_OID, Git, Opts, Repo},
    remotes,
    snapshot::{Local, Meta, expand, left_alone, set_left_alone, work_index},
    units::{RefNames, blocker, checked_out_elsewhere},
};
use crate::util::now_ms;

/// What applying came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The remote snapshot is already in this host's chain.
    Ahead,
    /// Adopted as is: the host's chain is the remote snapshot now.
    FastForward { commit: String },
    /// Merged: the host's chain is a two-parent commit to push.
    Merged { commit: String },
    /// Not now (a lock, a file changed underneath); why.
    Retry(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub outcome: Outcome,
    pub conflicts: Vec<ConflictReport>,
    pub diverged: Vec<Diverged>,
    /// Quiescent directories left as they were: path and the process.
    pub waiting: Vec<(String, String)>,
    /// Paths the working tree changed in.
    pub files: u64,
    /// Refs that could not follow (their objects are missing here), and
    /// remotes that could not be added.
    pub notes: Vec<String>,
    /// Remotes and upstreams this unit lacked, added from the snapshot
    /// (`remote.origin`, `branch.main`).
    pub added: Vec<String>,
}

/// Everything an apply needs.
pub struct Apply<'a> {
    pub git: &'a Git,
    pub repo: &'a Repo,
    pub scratch: &'a Path,
    pub excludes: Option<&'a Path>,
    pub rules: &'a Rules,
    /// What the unit's sync refs are called in `repo`.
    pub refs: &'a RefNames,
    pub host: &'a str,
    /// This host's fresh snapshot; None for a unit being created.
    pub local: Option<&'a Local>,
    pub other: &'a str,
    /// The other host's snapshot commit.
    pub remote: &'a str,
    pub busy: &'a dyn Fn(&Path) -> Option<String>,
    /// An adoption where one side wins outright instead of merging: the
    /// result is that side's content (set only for the adopting pass).
    pub prefer: Option<Side>,
    /// A git unit takes the remotes and upstreams it lacks; a plain
    /// unit's hidden repository takes none.
    pub kind: UnitKind,
    /// The hub has `local` as this host's snapshot. One it does not have
    /// (a merge commit its guard refused) gives way to a remote snapshot
    /// of the same content, which every host can see.
    pub pushed: bool,
    /// The files another part of ccdash writes here itself
    /// ([`snapshot::Take::apart`](super::snapshot::Take::apart)): what the
    /// result holds there is kept in the snapshot, and not written.
    pub apart: &'a [String],
}

/// A snapshot commit read back.
#[derive(Debug, Clone)]
pub struct Snap {
    /// The wrapper tree.
    pub tree: String,
    pub work: String,
    pub index: String,
    pub meta: Meta,
}

/// The trees and meta of a snapshot commit; a real commit (one both
/// chains started from) counts as "committed state, nothing staged".
pub fn read_snapshot(git: &Git, repo: &Repo, commit: &str) -> Result<Snap> {
    let tree = git.tree_of(repo, commit)?;
    let raw = git.ok(
        Some(repo),
        &["cat-file", "commit", commit],
        &Opts::default(),
    )?;
    let text = String::from_utf8_lossy(&raw.stdout);
    let message = text.split_once("\n\n").map_or("", |(_, m)| m);
    match Meta::parse(message) {
        Some(mut meta) => {
            let work = git
                .rev(repo, &format!("{tree}:work"))?
                .with_context(|| format!("snapshot {commit} has no work tree"))?;
            let index = git
                .rev(repo, &format!("{tree}:index"))?
                .with_context(|| format!("snapshot {commit} has no index tree"))?;
            meta.index = index.clone();
            Ok(Snap {
                tree,
                work,
                index,
                meta,
            })
        }
        None => Ok(Snap {
            tree: git.wrap(repo, &tree, &tree)?,
            work: tree.clone(),
            index: tree.clone(),
            meta: Meta {
                head: Some(commit.to_owned()),
                branch: None,
                index: tree,
                ..Meta::default()
            },
        }),
    }
}

/// Applies `remote` to the unit.
///
/// # Errors
///
/// git fails.
pub fn apply(a: &Apply) -> Result<Report> {
    let mut report = Report {
        outcome: Outcome::Ahead,
        conflicts: Vec::new(),
        diverged: Vec::new(),
        waiting: Vec::new(),
        files: 0,
        notes: Vec::new(),
        added: Vec::new(),
    };
    if let Some(reason) = blocker(&a.repo.git_dir) {
        report.outcome = Outcome::Retry(reason.into());
        return Ok(report);
    }
    fs::create_dir_all(a.scratch)?;
    let remote = read_snapshot(a.git, a.repo, a.remote)?;
    let empty = Local {
        commit: String::new(),
        tree: EMPTY_TREE.into(),
        work: EMPTY_TREE.into(),
        index: EMPTY_TREE.into(),
        meta: Meta {
            index: EMPTY_TREE.into(),
            ..Meta::default()
        },
        tracked: 0,
    };
    let creating = a.local.is_none();
    let local = a.local.unwrap_or(&empty);

    // what the merge is based on
    let base = if creating {
        None
    } else {
        if local.commit == a.remote {
            return Ok(report);
        }
        let mb = a.git.merge_base(a.repo, &local.commit, a.remote)?;
        if mb.as_deref() == Some(a.remote) {
            return Ok(report);
        }
        mb
    };
    let fast_forward = creating || base.as_deref() == Some(local.commit.as_str());
    let (target_work, target_index, mut target_meta) = if fast_forward {
        (
            remote.work.clone(),
            remote.index.clone(),
            remote.meta.clone(),
        )
    } else if let Some(side) = a.prefer {
        // NOTE: an adoption; the first snapshots of a repository share the
        // HEAD commit as a base, a plain directory has none, either way one
        // side's content is the result
        preferred(a, side, local, &remote, &mut report)?
    } else {
        let (base_snap, base_known) = match &base {
            Some(c) => {
                let snap = read_snapshot(a.git, a.repo, c)?;
                let known = Meta::host_of(&commit_message(a.git, a.repo, c)?).is_some();
                (Some(snap), known)
            }
            None => (None, false),
        };
        let base_tree = base_snap.as_ref().map_or(EMPTY_TREE, |s| s.tree.as_str());
        let base_meta = base_snap
            .as_ref()
            .map_or_else(|| empty.meta.clone(), |s| s.meta.clone());
        let (ours, theirs) = labels(a, local, a.remote)?;
        let merged = a.git.merge_tree(a.repo, base_tree, &ours, &theirs)?;
        let head_tree = pick_head_tree(a, &base_meta, &local.meta, &remote.meta, base_known)?;
        let mut head_entries: Option<BTreeMap<String, (String, String)>> = None;
        let mut set: Vec<(String, String, String)> = Vec::new();
        let mut remove: Vec<String> = Vec::new();
        for c in &merged.conflicts {
            if let Some(path) = c.path.strip_prefix("index/") {
                // NOTE: staged differently on both sides: unstaged (HEAD's version)
                let entries = match &head_entries {
                    Some(h) => h,
                    None => head_entries.insert(a.git.ls_tree(a.repo, &head_tree)?),
                };
                match entries.get(path) {
                    Some((mode, oid)) => set.push((mode.clone(), oid.clone(), c.path.clone())),
                    None => remove.push(c.path.clone()),
                }
                continue;
            }
            let Some(path) = c.path.strip_prefix("work/") else {
                continue;
            };
            let kind = conflict_kind(a, c)?;
            let keep_local = kind == "binary" || a.rules.conflicts == ConflictMode::SetAside;
            if keep_local {
                match &c.ours {
                    Some(oid) => set.push((c.mode.clone(), oid.clone(), c.path.clone())),
                    None => remove.push(c.path.clone()),
                }
            } else if let (Some(ours), Some(theirs)) = (&c.ours, &c.theirs) {
                // NOTE: `merge-tree` names the sides by who merges and puts
                // ours first: three hosts would hold three files and merge
                // those into each other again
                let text = a.git.merge_file(a.repo, c.base.as_deref(), ours, theirs)?;
                let mode = if ours <= theirs {
                    &c.mode
                } else {
                    &c.their_mode
                };
                set.push((mode.clone(), text, c.path.clone()));
            }
            report.conflicts.push(ConflictReport {
                path: path.to_owned(),
                kind,
                ours: c.ours.clone().unwrap_or_default(),
                theirs: c.theirs.clone().unwrap_or_default(),
                other_host: a.other.to_owned(),
                at: now_ms(),
            });
        }
        let tree = if set.is_empty() && remove.is_empty() {
            merged.tree
        } else {
            edit_tree(a, &merged.tree, &set, &remove)?
        };
        // NOTE: a merge that empties a side drops its entry from the wrapper
        let work = a
            .git
            .rev(a.repo, &format!("{tree}:work"))?
            .unwrap_or_else(|| EMPTY_TREE.into());
        let index = a
            .git
            .rev(a.repo, &format!("{tree}:index"))?
            .unwrap_or_else(|| EMPTY_TREE.into());
        let (refs, diverged, notes) =
            merge_refs(a, &base_meta, &local.meta, &remote.meta, base_known)?;
        report.diverged = diverged;
        report.notes = notes;
        let (head, branch) = merge_head(&base_meta, &local.meta, &remote.meta, base_known, &refs);
        let mut stash = local.meta.stash.clone();
        for (_, sha) in &remote.meta.stash {
            if !stash.iter().any(|(_, s)| s == sha) {
                stash.push((0, sha.clone()));
            }
        }
        let stash = stash
            .into_iter()
            .enumerate()
            .map(|(n, (_, sha))| (u32::try_from(n).unwrap_or(u32::MAX), sha))
            .collect();
        let dirs: BTreeSet<String> = local
            .meta
            .dirs
            .iter()
            .chain(&remote.meta.dirs)
            .cloned()
            .collect();
        (
            work,
            index.clone(),
            Meta {
                head,
                branch,
                index,
                refs,
                stash,
                dirs: dirs.into_iter().collect(),
                config: Vec::new(),
            },
        )
    };

    // quiescent directories a process holds open stay as they are in the
    // working tree; the snapshot still takes the merged content, and the
    // directory catches up once the process lets go (`catch_up`)
    let mut keep: Vec<String> = Vec::new();
    for entry in a.rules.sync_ignored.iter().filter(|e| e.quiescent) {
        for path in expand(&a.repo.work_tree, &entry.pattern) {
            if let Some(process) = (a.busy)(&a.repo.work_tree.join(&path)) {
                keep.push(path.clone());
                report.waiting.push((path, process));
            }
        }
    }
    keep.extend(a.apart.iter().cloned());
    let written_work = if keep.is_empty() {
        target_work.clone()
    } else {
        keep_subtrees(a, &target_work, &local.work, &keep)?
    };

    // nothing may have moved under the snapshot
    if !creating && let Some(what) = moved(a, local)? {
        report.outcome = Outcome::Retry(what);
        return Ok(report);
    }

    // NOTE: a branch belongs to the checkout that has it checked out; this
    // checkout's own branch is its own whatever another one says
    let worktree = a.kind == UnitKind::Worktree;
    let mut held = checked_out_elsewhere(&a.repo.git_dir);
    if let Some(branch) = &target_meta.branch {
        let short = branch.strip_prefix("refs/heads/").unwrap_or(branch);
        if local.meta.branch.as_ref() != Some(branch) {
            if let Some(dir) = held.get(branch) {
                let checkout = if worktree { "" } else { "the worktree " };
                bail!(
                    "{} switched to {short}, which {checkout}{} has checked out here",
                    a.other,
                    dir.display()
                );
            }
            // NOTE: a worktree moving onto a branch that holds other commits
            // here would drop them from it
            if worktree
                && let Some(theirs) = target_meta.refs.get(branch)
                && let Some(here) = a.git.rev(a.repo, branch)?
                && !a.git.is_ancestor(a.repo, &here, theirs)?
            {
                bail!(
                    "{short} holds commits here that {}'s worktree lacks",
                    a.other
                );
            }
        }
        held.remove(branch);
    }
    if worktree {
        // NOTE: a worktree's apply touches no ref but the branch it is on
        let own = target_meta.branch.clone();
        target_meta
            .refs
            .retain(|name, _| Some(name) == own.as_ref());
    }

    // NOTE: the branch tips travel in a push of their own; applying without
    // their objects would lose a branch here, so the apply waits for them
    let mut missing = Vec::new();
    for (name, sha) in &target_meta.refs {
        if a.git.rev(a.repo, sha)?.is_none() {
            missing.push(format!("{name} {}", &sha[..8.min(sha.len())]));
        }
    }
    if !missing.is_empty() {
        report.outcome = Outcome::Retry(format!(
            "waiting for objects {} has not pushed yet: {}",
            a.other,
            missing.join(", ")
        ));
        return Ok(report);
    }

    // the working tree
    if a.repo.git_dir.join("index.lock").exists() {
        report.outcome = Outcome::Retry("git is running (index.lock)".into());
        return Ok(report);
    }
    // NOTE: once more, right before writing: finding out what to write took a while
    if !creating && let Some(what) = moved(a, local)? {
        report.outcome = Outcome::Retry(what);
        return Ok(report);
    }
    let Some((moves, left)) = ref_moves(a, &target_meta, &held, &mut report)? else {
        return Ok(report);
    };
    let changes = creating || local.work != written_work || local.index != target_index;
    if changes && let Some(why) = write_files(a, local, &written_work, &target_index, &mut report)?
    {
        report.outcome = Outcome::Retry(why);
        return Ok(report);
    }
    for dir in &target_meta.dirs {
        if !dir.contains("..") {
            let _ = fs::create_dir_all(a.repo.work_tree.join(dir));
        }
    }

    // refs, HEAD, stashes
    for (name, from, to) in &moves {
        if !a
            .git
            .move_ref(a.repo, name, from.as_deref(), to.as_deref())?
        {
            report.outcome = Outcome::Retry(format!("{name} moved since the snapshot"));
            return Ok(report);
        }
    }
    if !worktree && left != left_alone(a.scratch) {
        set_left_alone(a.scratch, &left)?;
    }
    for d in &report.diverged {
        if a.git.rev(a.repo, &d.remote)?.is_some() {
            a.git
                .update_ref(a.repo, &a.refs.diverged(&d.host, &d.branch), &d.remote)?;
        }
    }
    if !set_head(a, &target_meta)? {
        report.outcome = Outcome::Retry("HEAD moved since the snapshot".into());
        return Ok(report);
    }
    // NOTE: a worktree's snapshot carries none: the stashes are its repository's
    let wanted = !target_meta.stash.is_empty();
    let have: BTreeSet<String> = if wanted && a.git.rev(a.repo, "refs/stash")?.is_some() {
        let out = a.git.run(
            Some(a.repo),
            &["reflog", "show", "--format=%H", "refs/stash"],
            &Opts::default(),
        )?;
        if out.ok {
            out.text().lines().map(|l| l.trim().to_owned()).collect()
        } else {
            BTreeSet::new()
        }
    } else {
        BTreeSet::new()
    };
    for (_, sha) in target_meta.stash.iter().rev() {
        if have.contains(sha) {
            continue;
        }
        if a.git.rev(a.repo, sha)?.is_none() {
            report
                .notes
                .push(format!("stash {}: not here yet", &sha[..8.min(sha.len())]));
            continue;
        }
        let subject = a
            .git
            .ok(
                Some(a.repo),
                &["log", "-1", "--format=%s", sha],
                &Opts::default(),
            )?
            .text();
        let stored = a.git.run(
            Some(a.repo),
            &["stash", "store", "-m", &subject, sha],
            &Opts::default(),
        )?;
        if !stored.ok {
            report
                .notes
                .push(format!("stash {}: {}", &sha[..8], stored.stderr.trim()));
        }
    }

    // NOTE: added only, never changed: hosts may disagree on a URL for good
    if a.kind == UnitKind::Git {
        match remotes::add_missing(a.git, a.repo, &remote.meta.config) {
            Ok(added) => report.added = added,
            Err(e) => report.notes.push(format!("remotes: {e:#}")),
        }
    }

    // this host's snapshot
    let own = a.refs.chain(a.host);
    if fast_forward {
        a.git.update_ref(a.repo, &own, a.remote)?;
        report.outcome = Outcome::FastForward {
            commit: a.remote.to_owned(),
        };
    } else {
        let tree = a.git.wrap(a.repo, &target_work, &target_index)?;
        let same_as_theirs = tree == remote.tree && meta_matches(&target_meta, &remote.meta);
        let same_as_ours = tree == local.tree && meta_matches(&target_meta, &local.meta);
        if same_as_theirs && (!same_as_ours || !a.pushed || a.remote < local.commit.as_str()) {
            // NOTE: their snapshot holds everything of ours: take it as this
            // host's instead of minting a merge commit the others would merge
            // again (criss-cross between three hosts never ends otherwise);
            // identical content on both sides settles on the smaller id, and
            // on theirs when ours never reached the hub: nobody would come
            // over to a commit only this host holds
            a.git.update_ref(a.repo, &own, a.remote)?;
            report.outcome = Outcome::FastForward {
                commit: a.remote.to_owned(),
            };
        } else if same_as_ours && report.conflicts.is_empty() && a.prefer.is_none() {
            // NOTE: theirs added nothing: no merge commit, ours stands. The
            // other host sees the same and takes ours over; a merge commit
            // here would name a tip that has moved on and be refused for ever.
            // A conflict kept local, or an adoption that prefers ours, does mint
            // one: the other host must fast-forward to it, not merge by itself
            report.outcome = Outcome::Ahead;
        } else {
            let config = match a.kind {
                UnitKind::Git => remotes::read(a.git, a.repo)?,
                UnitKind::Plain | UnitKind::Worktree => Vec::new(),
            };
            let meta = Meta {
                config,
                ..target_meta
            };
            let commit = a.git.commit_tree(
                a.repo,
                &tree,
                &[&local.commit, a.remote],
                &meta.message(a.host),
            )?;
            a.git.update_ref(a.repo, &own, &commit)?;
            report.outcome = Outcome::Merged { commit };
        }
    }
    debug!(
        "applied {} from {} to {}: {:?}, {} files",
        &a.remote[..8.min(a.remote.len())],
        a.other,
        a.repo.work_tree.display(),
        report.outcome,
        report.files
    );
    Ok(report)
}

/// The commit message of `commit`.
fn commit_message(git: &Git, repo: &Repo, commit: &str) -> Result<String> {
    let raw = git.ok(
        Some(repo),
        &["cat-file", "commit", commit],
        &Opts::default(),
    )?;
    let text = String::from_utf8_lossy(&raw.stdout);
    Ok(text.split_once("\n\n").map_or("", |(_, m)| m).to_owned())
}

/// An adoption where one side wins outright: that side's working tree,
/// staged state and HEAD; the branches and tags of both sides, the
/// winning tip where they disagree (the other tip is set aside under
/// `refs/sync/diverged/<host>/<branch>` unless it is an ancestor); the
/// stashes and empty directories of both.
fn preferred(
    a: &Apply,
    side: Side,
    local: &Local,
    remote: &Snap,
    report: &mut Report,
) -> Result<(String, String, Meta)> {
    let (win, lose, lose_host) = match side {
        Side::Mine => (&local.meta, &remote.meta, a.other),
        Side::Theirs => (&remote.meta, &local.meta, a.host),
    };
    let mut refs = win.refs.clone();
    for (name, sha) in &lose.refs {
        match win.refs.get(name) {
            None => {
                refs.insert(name.clone(), sha.clone());
            }
            Some(kept) if kept != sha => {
                let behind = a.git.merge_base(a.repo, sha, kept)?.as_deref() == Some(sha.as_str());
                if !behind {
                    report.diverged.push(Diverged {
                        branch: name.clone(),
                        local: kept.clone(),
                        remote: sha.clone(),
                        host: lose_host.to_owned(),
                    });
                }
            }
            Some(_) => {}
        }
    }
    let mut stash = win.stash.clone();
    for (_, sha) in &lose.stash {
        if !stash.iter().any(|(_, s)| s == sha) {
            stash.push((0, sha.clone()));
        }
    }
    let stash = stash
        .into_iter()
        .enumerate()
        .map(|(n, (_, sha))| (u32::try_from(n).unwrap_or(u32::MAX), sha))
        .collect();
    let dirs: BTreeSet<String> = win.dirs.iter().chain(&lose.dirs).cloned().collect();
    let (work, index) = match side {
        Side::Mine => (local.work.clone(), local.index.clone()),
        Side::Theirs => (remote.work.clone(), remote.index.clone()),
    };
    Ok((
        work,
        index.clone(),
        Meta {
            head: win.head.clone(),
            branch: win.branch.clone(),
            index,
            refs,
            stash,
            dirs: dirs.into_iter().collect(),
            config: Vec::new(),
        },
    ))
}

/// The arguments naming the two sides for `merge-tree`: the sync refs
/// when they still point at the commits, else the commits. They show in
/// what `merge-tree` itself names after a side (a path it has to move out
/// of the way); a text conflict's markers are written again so that they
/// read the same on every host (`Git::merge_file`).
fn labels(a: &Apply, local: &Local, remote: &str) -> Result<(String, String)> {
    let own = a.refs.chain(a.host);
    let theirs = a.refs.chain(a.other);
    let ours = if a.git.rev(a.repo, &own)?.as_deref() == Some(local.commit.as_str()) {
        own
    } else {
        local.commit.clone()
    };
    let theirs = if a.git.rev(a.repo, &theirs)?.as_deref() == Some(remote) {
        theirs
    } else {
        remote.to_owned()
    };
    Ok((ours, theirs))
}

/// `text`, `binary` or `deleted` (one side removed the file).
fn conflict_kind(a: &Apply, c: &Conflicted) -> Result<String> {
    if c.ours.is_none() || c.theirs.is_none() {
        return Ok("deleted".into());
    }
    for oid in [&c.ours, &c.theirs].into_iter().flatten() {
        if a.git.is_binary(a.repo, oid)? {
            return Ok("binary".into());
        }
    }
    Ok("text".into())
}

/// `tree` with entries set and paths removed, through a temporary index.
fn edit_tree(
    a: &Apply,
    tree: &str,
    set: &[(String, String, String)],
    remove: &[String],
) -> Result<String> {
    let idx = a.scratch.join("idx-edit");
    let _ = fs::remove_file(&idx);
    a.git.ok(
        Some(a.repo),
        &["read-tree", tree],
        &Opts {
            index: Some(&idx),
            ..Opts::default()
        },
    )?;
    // NOTE: removals first: a path in both lists is replaced, not dropped
    let mut info = Vec::new();
    for path in remove {
        info.extend_from_slice(format!("0 {EMPTY_OID}\t{path}\0").as_bytes());
    }
    for (mode, oid, path) in set {
        info.extend_from_slice(format!("{mode} {oid}\t{path}\0").as_bytes());
    }
    a.git.ok(
        Some(a.repo),
        &["update-index", "-z", "--index-info"],
        &Opts {
            index: Some(&idx),
            stdin: Some(&info),
            ..Opts::default()
        },
    )?;
    a.git.write_tree(a.repo, &idx)
}

/// `target` with the subtrees at `paths` taken from `local` instead.
fn keep_subtrees(a: &Apply, target: &str, local: &str, paths: &[String]) -> Result<String> {
    let mut set = Vec::new();
    let mut remove = Vec::new();
    let under = |tree: &str, paths: &[String]| {
        let mut args = vec!["ls-tree", "-r", "-z", tree, "--"];
        args.extend(paths.iter().map(String::as_str));
        a.git.run(Some(a.repo), &args, &Opts::default())
    };
    // NOTE: argv has limits
    for paths in paths.chunks(200) {
        let gone = under(target, paths)?;
        for record in gone.records() {
            if let Some((_, p)) = record.split_once('\t') {
                remove.push(p.to_owned());
            }
        }
        let kept = under(local, paths)?;
        for record in kept.records() {
            if let Some((head, p)) = record.split_once('\t') {
                let mut parts = head.split(' ');
                if let (Some(mode), Some(_), Some(oid)) = (parts.next(), parts.next(), parts.next())
                {
                    set.push((mode.to_owned(), oid.to_owned(), p.to_owned()));
                }
            }
        }
    }
    if set.is_empty() && remove.is_empty() {
        return Ok(target.to_owned());
    }
    edit_tree(a, target, &set, &remove)
}

/// The tree of the HEAD the merge lands on, for unstaging conflicted
/// index entries.
fn pick_head_tree(
    a: &Apply,
    base: &Meta,
    local: &Meta,
    remote: &Meta,
    base_known: bool,
) -> Result<String> {
    let (head, _) = merge_head(base, local, remote, base_known, &BTreeMap::new());
    match head {
        Some(sha) if a.git.rev(a.repo, &sha)?.is_some() => a.git.tree_of(a.repo, &sha),
        _ => Ok(EMPTY_TREE.to_owned()),
    }
}

/// Branch and tag tips after the merge, the branches that moved on both
/// sides, and notes on what could not be followed.
#[allow(clippy::type_complexity)]
fn merge_refs(
    a: &Apply,
    base: &Meta,
    local: &Meta,
    remote: &Meta,
    base_known: bool,
) -> Result<(BTreeMap<String, String>, Vec<Diverged>, Vec<String>)> {
    let mut out = BTreeMap::new();
    let mut diverged = Vec::new();
    let mut notes = Vec::new();
    let names: BTreeSet<&String> = local
        .refs
        .keys()
        .chain(remote.refs.keys())
        .chain(base.refs.keys().filter(|_| base_known))
        .collect();
    for name in names {
        let (b, l, r) = (
            base.refs.get(name).filter(|_| base_known),
            local.refs.get(name),
            remote.refs.get(name),
        );
        let pick: Option<String> = if l == r || r == b {
            l.cloned()
        } else if l == b {
            r.cloned()
        } else {
            match (l, r) {
                (Some(l), Some(r)) => {
                    if a.git.is_ancestor(a.repo, l, r)? {
                        Some(r.clone())
                    } else if a.git.is_ancestor(a.repo, r, l)? {
                        Some(l.clone())
                    } else {
                        // NOTE: a remote-tracking ref that moved apart (the
                        // remote was rewritten between two fetches) is not
                        // the owner's to merge: the local one stays, the
                        // next fetch settles it
                        if !name.starts_with("refs/remotes/") {
                            diverged.push(Diverged {
                                branch: name.clone(),
                                local: l.clone(),
                                remote: r.clone(),
                                host: a.other.to_owned(),
                            });
                        }
                        Some(l.clone())
                    }
                }
                // NOTE: added on one side with an unknown base: it stays
                (Some(l), None) => Some(l.clone()),
                (None, Some(r)) if b.is_none() => Some(r.clone()),
                (None, Some(_)) => {
                    notes.push(format!("{name}: deleted here, moved on {}", a.other));
                    None
                }
                (None, None) => None,
            }
        };
        if let Some(sha) = pick {
            out.insert(name.clone(), sha);
        }
    }
    Ok((out, diverged, notes))
}

/// Whether two snapshots' metadata agree, remote-tracking refs that only
/// one side has left aside: a clone carries `refs/remotes/origin/*`, a unit
/// created from the hub does not, and the difference must not keep one
/// host from taking the other's snapshot over (the merge would never
/// settle).
fn meta_matches(a: &Meta, b: &Meta) -> bool {
    let shared = |m: &Meta, other: &Meta| -> BTreeMap<String, String> {
        m.refs
            .iter()
            .filter(|(name, _)| {
                !name.starts_with("refs/remotes/") || other.refs.contains_key(*name)
            })
            .map(|(n, s)| (n.clone(), s.clone()))
            .collect()
    };
    a.head == b.head
        && a.branch == b.branch
        && a.index == b.index
        && a.stash == b.stash
        && a.dirs == b.dirs
        && shared(a, b) == shared(b, a)
}

/// HEAD and the checked-out branch after the merge: the side that moved
/// since the base; both moved → the local one stays.
fn merge_head(
    base: &Meta,
    local: &Meta,
    remote: &Meta,
    base_known: bool,
    refs: &BTreeMap<String, String>,
) -> (Option<String>, Option<String>) {
    let branch = if local.branch == remote.branch {
        local.branch.clone()
    } else if base_known && local.branch == base.branch {
        remote.branch.clone()
    } else {
        local.branch.clone()
    };
    let head = match &branch {
        Some(b) => refs.get(b).cloned().or_else(|| {
            if branch == remote.branch {
                remote.head.clone()
            } else {
                local.head.clone()
            }
        }),
        None => {
            if local.head == remote.head || remote.head == base.head {
                local.head.clone()
            } else if local.head == base.head {
                remote.head.clone()
            } else {
                local.head.clone()
            }
        }
    };
    (head, branch)
}

/// Sets the real index (which lists the working tree after the checkout)
/// to the staged state: only the entries that differ lose their stat data.
fn set_staged(git: &Git, repo: &Repo, work_tree: &str, index_tree: &str) -> Result<()> {
    if work_tree == index_tree {
        return Ok(());
    }
    let out = git.ok(
        Some(repo),
        &["diff-tree", "-r", "-z", work_tree, index_tree],
        &Opts::default(),
    )?;
    let records = out.records();
    let mut info = Vec::new();
    let mut i = 0;
    while i + 1 < records.len() {
        let (head, path) = (&records[i], &records[i + 1]);
        i += 2;
        let fields: Vec<&str> = head.trim_start_matches(':').split(' ').collect();
        let [_mode_a, mode_b, _oid_a, oid_b, status] = fields[..] else {
            continue;
        };
        if status.starts_with('D') {
            info.extend_from_slice(format!("0 {EMPTY_OID}\t{path}\0").as_bytes());
        } else {
            info.extend_from_slice(format!("{mode_b} {oid_b}\t{path}\0").as_bytes());
        }
    }
    if info.is_empty() {
        return Ok(());
    }
    git.ok(
        Some(repo),
        &["update-index", "-z", "--index-info"],
        &Opts {
            stdin: Some(&info),
            ..Opts::default()
        },
    )?;
    Ok(())
}

/// What of the index and HEAD is no longer as `local` has it; None when
/// nothing is.
fn moved(a: &Apply, local: &Local) -> Result<Option<String>> {
    let check = a.scratch.join("idx-check");
    match fs::copy(a.repo.git_dir.join("index"), &check) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let _ = fs::remove_file(&check);
        }
        Err(e) => return Err(e).context("copying the index"),
    }
    if a.git.write_tree(a.repo, &check)? != local.index {
        return Ok(Some("the index changed since the snapshot".into()));
    }
    if a.git.rev(a.repo, "HEAD")? != local.meta.head
        || a.git.head_branch(a.repo)? != local.meta.branch
    {
        return Ok(Some("HEAD moved since the snapshot".into()));
    }
    Ok(None)
}

/// Brings the working tree from `local`'s to `work`, with `index` staged.
/// Why not, when a file changed underneath: nothing is written then.
fn write_files(
    a: &Apply,
    local: &Local,
    work: &str,
    index: &str,
    report: &mut Report,
) -> Result<Option<String>> {
    let creating = a.local.is_none();
    let real_index = a.repo.git_dir.join("index");
    if creating {
        a.git
            .ok(Some(a.repo), &["read-tree", "--empty"], &Opts::default())?;
    } else {
        fs::copy(work_index(a.scratch), &real_index).context("installing the work index")?;
    }
    let changed = a.git.diff_names(a.repo, &local.work, work)?;
    report.files = changed.len() as u64;
    let checkout = a.git.run(
        Some(a.repo),
        &["read-tree", "-u", "-m", &local.work, work],
        &Opts {
            excludes: a.excludes,
            ..Opts::default()
        },
    )?;
    if !checkout.ok {
        if !creating {
            // NOTE: nothing was written; the staged index goes back in place
            if fs::copy(a.scratch.join("idx-stage"), &real_index).is_err() {
                let _ = fs::remove_file(&real_index);
            }
        }
        return Ok(Some(format!(
            "the working tree changed underneath: {}",
            checkout
                .stderr
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("read-tree refused")
                .trim()
        )));
    }
    set_staged(a.git, a.repo, work, index)?;
    Ok(None)
}

/// A ref to move: its name, where it is and where it goes, None being no
/// such ref.
type RefMove = (String, Option<String>, Option<String>);

/// What makes the repository's branches, tags and remote-tracking refs the
/// target's. One the target has where the snapshot saw it is none of it,
/// wherever it is by now: the next snapshot tells the others. One the
/// apply has to move, or to delete, and that is no longer where the
/// snapshot saw it makes the apply retry (None, with the outcome set).
///
/// A branch another checkout has checked out (`held`) is left alone and
/// returned beside the moves, for `set_left_alone`; one that was left alone
/// before and is free now follows only when nothing is lost with that. A
/// worktree's apply moves the branch it is on and no other.
fn ref_moves(
    a: &Apply,
    target_meta: &Meta,
    held: &BTreeMap<String, std::path::PathBuf>,
    report: &mut Report,
) -> Result<Option<(Vec<RefMove>, BTreeSet<String>)>> {
    let worktree = a.kind == UnitKind::Worktree;
    let current: BTreeMap<String, String> = super::snapshot::REF_PREFIXES
        .into_iter()
        .map(|p| a.git.refs(a.repo, p))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect();
    let was_left = if worktree {
        BTreeSet::new()
    } else {
        left_alone(a.scratch)
    };
    let mut seen = a
        .local
        .map_or_else(|| current.clone(), |local| local.meta.refs.clone());
    // NOTE: of the ones left alone the snapshot repeats the chain's value, and
    // a branch a worktree moves onto is in no snapshot of it
    let unseen = target_meta.refs.keys().filter(|_| worktree);
    let unseen: Vec<_> = unseen.filter(|name| !seen.contains_key(*name)).collect();
    for name in was_left.iter().chain(unseen) {
        match current.get(name) {
            Some(sha) => seen.insert(name.clone(), sha.clone()),
            None => seen.remove(name),
        };
    }
    if worktree {
        seen.retain(|name, _| target_meta.refs.contains_key(name));
    }
    let mut left = BTreeSet::new();
    let mut moves = Vec::new();
    let names: BTreeSet<&String> = target_meta.refs.keys().chain(seen.keys()).collect();
    for name in names {
        let (from, to) = (seen.get(name), target_meta.refs.get(name));
        let here = current.get(name);
        if here == to || from == to {
            continue;
        }
        if !worktree && held.contains_key(name) {
            left.insert(name.clone());
            continue;
        }
        if was_left.contains(name)
            && let Some(here) = here
        {
            let Some(to) = to else {
                continue;
            };
            if !a.git.is_ancestor(a.repo, here, to)? {
                // NOTE: its worktree let go of it with commits the snapshot lacks:
                // they stay, and what the others have is set aside when it holds more
                if !a.git.is_ancestor(a.repo, to, here)? {
                    report.diverged.push(Diverged {
                        branch: name.clone(),
                        local: here.clone(),
                        remote: to.clone(),
                        host: a.other.to_owned(),
                    });
                }
                continue;
            }
        }
        if here != from {
            report.outcome = Outcome::Retry(format!("{name} moved since the snapshot"));
            return Ok(None);
        }
        moves.push((name.clone(), from.cloned(), to.cloned()));
    }
    Ok(Some((moves, left)))
}

/// HEAD as the target meta has it. One the apply does not change stays
/// wherever it is by now. False when it is to change, and is on another
/// branch than the snapshot saw.
fn set_head(a: &Apply, target: &Meta) -> Result<bool> {
    let on = a.git.head_branch(a.repo)?;
    if let Some(local) = a.local {
        let same = target.branch == local.meta.branch;
        if same && (target.branch.is_some() || target.head == local.meta.head) {
            return Ok(true);
        }
        if on != local.meta.branch {
            return Ok(false);
        }
    }
    match &target.branch {
        Some(branch) => {
            if on.as_deref() != Some(branch.as_str()) {
                a.git.ok(
                    Some(a.repo),
                    &["symbolic-ref", "HEAD", branch],
                    &Opts::default(),
                )?;
            }
        }
        None => {
            if let Some(sha) = &target.head
                && a.git.rev(a.repo, sha)?.is_some()
            {
                a.git.ok(
                    Some(a.repo),
                    &["update-ref", "--no-deref", "HEAD", sha],
                    &Opts::default(),
                )?;
            }
        }
    }
    Ok(true)
}

/// Fast-forwards an empty repository to `remote` (a unit the hub has and
/// this host lacks).
///
/// # Errors
///
/// git fails.
#[allow(clippy::too_many_arguments)]
pub fn create(
    git: &Git,
    repo: &Repo,
    scratch: &Path,
    rules: &Rules,
    refs: &RefNames,
    host: &str,
    other: &str,
    remote: &str,
    kind: UnitKind,
    apart: &[String],
) -> Result<Report> {
    apply(&Apply {
        git,
        repo,
        scratch,
        excludes: None,
        rules,
        refs,
        host,
        local: None,
        other,
        remote,
        busy: &|_| None,
        prefer: None,
        kind,
        pushed: true,
        apart,
    })
}

/// Writes the snapshot's content of `paths` (quiescent directories that
/// lagged while a process held them) into the working tree, through a
/// temporary index so the real one is untouched; the paths that are
/// still held stay.
///
/// # Errors
///
/// git fails.
pub fn catch_up(
    git: &Git,
    repo: &Repo,
    scratch: &Path,
    snapshot: &Local,
    paths: &[String],
    busy: &dyn Fn(&Path) -> Option<String>,
) -> Result<Vec<String>> {
    let mut done = Vec::new();
    let free: Vec<&String> = paths
        .iter()
        .filter(|p| busy(&repo.work_tree.join(p)).is_none())
        .collect();
    if free.is_empty() {
        return Ok(done);
    }
    let idx = scratch.join("idx-catchup");
    let _ = fs::remove_file(&idx);
    let opts = Opts {
        index: Some(&idx),
        ..Opts::default()
    };
    // the directory as it is now
    git.ok(Some(repo), &["read-tree", &snapshot.work], &opts)?;
    for p in &free {
        let listed = git.run(
            Some(repo),
            &["ls-tree", "-r", "-z", &snapshot.work, "--", p],
            &Opts::default(),
        )?;
        let mut info = Vec::new();
        for record in listed.records() {
            if let Some((_, path)) = record.split_once('\t') {
                info.extend_from_slice(format!("0 {EMPTY_OID}\t{path}\0").as_bytes());
            }
        }
        if !info.is_empty() {
            git.ok(
                Some(repo),
                &["update-index", "-z", "--index-info"],
                &Opts {
                    index: Some(&idx),
                    stdin: Some(&info),
                    ..Opts::default()
                },
            )?;
        }
        git.ok(
            Some(repo),
            &["add", "-f", "--ignore-errors", "--", p],
            &opts,
        )?;
    }
    let current = git.write_tree(repo, &idx)?;
    if current == snapshot.work {
        return Ok(free.into_iter().cloned().collect());
    }
    let out = git.run(
        Some(repo),
        &["read-tree", "-u", "-m", &current, &snapshot.work],
        &opts,
    )?;
    if !out.ok {
        bail!(
            "catching up: {}",
            out.stderr
                .lines()
                .next()
                .unwrap_or("read-tree refused")
                .trim()
        );
    }
    done.extend(free.into_iter().cloned());
    Ok(done)
}

/// Puts the working tree and the staged state back to `previous` from
/// `held_work` (the held snapshot's working tree, which is what the tree
/// holds now): the drop of a held snapshot.
///
/// # Errors
///
/// git fails, or the working tree changed meanwhile.
pub fn roll_back(
    git: &Git,
    repo: &Repo,
    scratch: &Path,
    held_work: &str,
    previous: &Local,
) -> Result<()> {
    if let Some(reason) = blocker(&repo.git_dir) {
        bail!("{reason}");
    }
    let real_index = repo.git_dir.join("index");
    fs::copy(work_index(scratch), &real_index).context("installing the work index")?;
    let out = git.run(
        Some(repo),
        &["read-tree", "-u", "-m", held_work, &previous.work],
        &Opts::default(),
    )?;
    if !out.ok {
        let _ = fs::copy(scratch.join("idx-stage"), &real_index);
        bail!(
            "the working tree changed underneath: {}",
            out.stderr
                .lines()
                .next()
                .unwrap_or("read-tree refused")
                .trim()
        );
    }
    set_staged(git, repo, &previous.work, &previous.index)
}

/// Writes one side of a conflict over the file: `mine` the local blob,
/// `theirs` the other host's; the next snapshot carries it. An empty blob
/// id deletes the file (the side that had none).
///
/// # Errors
///
/// The blob is missing or the file cannot be written.
pub fn resolve(git: &Git, repo: &Repo, path: &str, blob: &str) -> Result<()> {
    if !crate::sync::valid_path(path) {
        bail!("bad path {path:?}");
    }
    let target = repo.work_tree.join(path);
    if blob.is_empty() {
        return match fs::remove_file(&target) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        };
    }
    let data = git.blob(repo, blob)?;
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = target.with_extension("ccdash-resolve");
    fs::write(&tmp, data)?;
    fs::rename(&tmp, &target)?;
    Ok(())
}

/// Whether a file still carries conflict markers.
pub fn has_markers(path: &Path) -> bool {
    let Ok(text) = fs::read(path) else {
        return false;
    };
    let text = String::from_utf8_lossy(&text);
    text.lines().any(|l| l.starts_with("<<<<<<< "))
        && text.lines().any(|l| l.starts_with(">>>>>>> "))
}

/// The host's chain (`refs/sync/<host>`) read back as this host's snapshot
/// (after a restart).
pub fn own_snapshot(git: &Git, repo: &Repo, refs: &RefNames, host: &str) -> Result<Option<Local>> {
    let Some(commit) = git.rev(repo, &refs.chain(host))? else {
        return Ok(None);
    };
    let snap = read_snapshot(git, repo, &commit)?;
    let tracked = git.ls_tree(repo, &snap.work)?.len() as u64;
    Ok(Some(Local {
        commit,
        tree: snap.tree,
        work: snap.work,
        index: snap.index,
        meta: snap.meta,
        tracked,
    }))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::workspace::{
        Ignored,
        git::tests::fixture,
        snapshot::{Outcome as Snap, tests::take_in},
        units::Site,
    };

    fn rules() -> Rules {
        Rules {
            always_exclude: vec!["node_modules".into()],
            sync_ignored: vec![Ignored {
                pattern: ".devenv/state/pg".into(),
                quiescent: true,
            }],
            max_file_mb: 64,
            conflicts: ConflictMode::Markers,
            paused: false,
        }
    }

    /// A second clone of the fixture repository, as another host has it.
    fn clone_as(git: &Git, from: &Repo, dir: &Path, host: &str) -> (Git, Repo) {
        let to = Repo {
            git_dir: dir.join(format!("{host}/.git")),
            work_tree: dir.join(host),
        };
        git.ok(
            None,
            &[
                "clone",
                "-q",
                &from.work_tree.to_string_lossy(),
                &to.work_tree.to_string_lossy(),
            ],
            &Opts::default(),
        )
        .unwrap();
        // NOTE: the tests model two copies of one repository, not a clone of
        // the other: remote-tracking refs travel now, and a clone's
        // `origin/*` (which the source lacks) would be one more round
        git.ok(Some(&to), &["remote", "remove", "origin"], &Opts::default())
            .unwrap();
        let mut g = git.clone();
        g.host = host.to_owned();
        (g, to)
    }

    /// Carries `refs/sync/<host>` and the tips from one repository to
    /// another, as a fetch from the hub would.
    fn carry(from: &Repo, to: &Repo, git: &Git, host: &str) {
        git.ok(
            Some(to),
            &[
                "fetch",
                "-q",
                &from.git_dir.to_string_lossy(),
                &format!("+refs/sync/{host}:refs/sync/{host}"),
                &format!("+refs/heads/*:refs/sync-tips/{host}/heads/*"),
            ],
            &Opts::default(),
        )
        .unwrap();
        // NOTE: the stash ref may not exist on the source
        let _ = git.run(
            Some(to),
            &[
                "fetch",
                "-q",
                &from.git_dir.to_string_lossy(),
                &format!("+refs/stash:refs/sync-tips/{host}/stash/0"),
            ],
            &Opts::default(),
        );
    }

    fn snapshot(git: &Git, repo: &Repo, scratch: &Path, prev: Option<&Local>) -> Local {
        match take_in(git, repo, scratch, &rules(), prev, &|_| None).outcome {
            Snap::Taken(local) => *local,
            Snap::Unchanged => prev.unwrap().clone(),
            other => panic!("{other:?}"),
        }
    }

    /// This host's snapshot as it stands, with the scratch work index
    /// refreshed (what the scheduler does before every apply).
    fn fresh(git: &Git, repo: &Repo, scratch: &Path) -> Local {
        let own = own_snapshot(git, repo, &RefNames::default(), &git.host)
            .unwrap()
            .unwrap();
        snapshot(git, repo, scratch, Some(&own))
    }

    /// Whether `text` holds a conflict of the blobs `one` and `other` as
    /// every host writes it: the sides in the order of their ids, each
    /// named by the start of its id.
    fn marked(text: &str, one: &str, other: &str) -> bool {
        let (first, second) = if one <= other {
            (one, other)
        } else {
            (other, one)
        };
        text.contains(&format!("<<<<<<< {}\n", &first[..8]))
            && text.contains(&format!(">>>>>>> {}\n", &second[..8]))
    }

    fn apply_from(
        git: &Git,
        repo: &Repo,
        scratch: &Path,
        local: &Local,
        other: &str,
        remote: &str,
    ) -> Report {
        apply_pref(git, repo, scratch, local, other, remote, None)
    }

    fn apply_pref(
        git: &Git,
        repo: &Repo,
        scratch: &Path,
        local: &Local,
        other: &str,
        remote: &str,
        prefer: Option<Side>,
    ) -> Report {
        apply_as(git, repo, scratch, local, other, remote, prefer, true)
    }

    /// `pushed`: the hub has `local` as this host's snapshot.
    #[allow(clippy::too_many_arguments)]
    fn apply_as(
        git: &Git,
        repo: &Repo,
        scratch: &Path,
        local: &Local,
        other: &str,
        remote: &str,
        prefer: Option<Side>,
        pushed: bool,
    ) -> Report {
        apply(&Apply {
            git,
            repo,
            scratch,
            excludes: None,
            rules: &rules(),
            refs: &RefNames::default(),
            host: &git.host,
            local: Some(local),
            other,
            remote,
            busy: &|_| None,
            prefer,
            kind: UnitKind::Git,
            pushed,
            apart: &[],
        })
        .unwrap()
    }

    /// A snapshot that holds everything of the other's mints no merge
    /// commit; the other host takes it over. Both end on one commit.
    #[test]
    fn a_merge_adding_nothing_mints_no_commit() {
        let (dir, navi_git, navi) = fixture("superset");
        let (flat_git, flat) = clone_as(&navi_git, &navi, &dir, "flat");
        let (ns, fsx) = (dir.join("scratch-navi"), dir.join("scratch-flat"));
        let f0 = snapshot(&flat_git, &flat, &fsx, None);
        let n0 = snapshot(&navi_git, &navi, &ns, None);
        carry(&navi, &flat, &flat_git, "navi");
        apply_from(&flat_git, &flat, &fsx, &f0, "navi", &n0.commit);
        let f1 = fresh(&flat_git, &flat, &fsx);
        carry(&flat, &navi, &navi_git, "flat");
        apply_from(&navi_git, &navi, &ns, &n0, "flat", &f1.commit);
        let n1 = fresh(&navi_git, &navi, &ns);
        assert_eq!(n1.commit, f1.commit);

        // navi adds a file; flat changes nothing: flat's snapshot is a subset
        fs::write(navi.work_tree.join("more.txt"), "more\n").unwrap();
        let n2 = snapshot(&navi_git, &navi, &ns, Some(&n1));
        fs::write(flat.work_tree.join("touch.tmp"), "x").unwrap();
        fs::remove_file(flat.work_tree.join("touch.tmp")).unwrap();
        let f2 = snapshot(&flat_git, &flat, &fsx, Some(&f1));
        assert_eq!(f2.commit, f1.commit, "flat is unchanged");
        carry(&flat, &navi, &navi_git, "flat");
        let r = apply_from(&navi_git, &navi, &ns, &n2, "flat", &f2.commit);
        assert!(matches!(r.outcome, Outcome::Ahead), "{r:?}");
        assert_eq!(
            fresh(&navi_git, &navi, &ns).commit,
            n2.commit,
            "no commit minted"
        );
        carry(&navi, &flat, &flat_git, "navi");
        let r = apply_from(&flat_git, &flat, &fsx, &f2, "navi", &n2.commit);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(fresh(&flat_git, &flat, &fsx).commit, n2.commit);
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A stale copy adopts with the hub winning; the freshest copy adopts
    /// with itself winning: no union, no markers, deletions respected.
    #[test]
    fn adoption_prefers_one_side() {
        for side in [Side::Theirs, Side::Mine] {
            let (dir, navi_git, navi) = fixture(&format!("prefer-{side:?}"));
            let (flat_git, flat) = clone_as(&navi_git, &navi, &dir, "flat");
            let (ns, fsx) = (dir.join("scratch-navi"), dir.join("scratch-flat"));
            // flat is the stale copy: the old line, a file navi deleted since
            fs::write(flat.work_tree.join("old.txt"), "gone on navi\n").unwrap();
            fs::write(navi.work_tree.join("a.txt"), "one\nnew\n").unwrap();
            fs::write(navi.work_tree.join("fresh.txt"), "fresh\n").unwrap();
            let f0 = snapshot(&flat_git, &flat, &fsx, None);
            let n0 = snapshot(&navi_git, &navi, &ns, None);
            match side {
                Side::Theirs => {
                    // flat adopts, the hub (navi) wins
                    carry(&navi, &flat, &flat_git, "navi");
                    let r = apply_pref(&flat_git, &flat, &fsx, &f0, "navi", &n0.commit, Some(side));
                    assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
                    assert!(r.conflicts.is_empty(), "{r:?}");
                    assert_eq!(
                        fs::read_to_string(flat.work_tree.join("a.txt")).unwrap(),
                        "one\nnew\n"
                    );
                    assert!(flat.work_tree.join("fresh.txt").is_file());
                    assert!(
                        !flat.work_tree.join("old.txt").exists(),
                        "the stale file is gone"
                    );
                    assert_eq!(fresh(&flat_git, &flat, &fsx).commit, n0.commit);
                }
                Side::Mine => {
                    // navi adopts against flat's stale seed, navi wins; flat fast-forwards
                    carry(&flat, &navi, &navi_git, "flat");
                    let r = apply_pref(&navi_git, &navi, &ns, &n0, "flat", &f0.commit, Some(side));
                    assert!(matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
                    assert!(r.conflicts.is_empty(), "{r:?}");
                    assert_eq!(
                        fs::read_to_string(navi.work_tree.join("a.txt")).unwrap(),
                        "one\nnew\n"
                    );
                    assert!(
                        !navi.work_tree.join("old.txt").exists(),
                        "nothing came back"
                    );
                    let n1 = fresh(&navi_git, &navi, &ns);
                    assert_eq!(n1.work, n0.work, "navi's tree is untouched");
                    carry(&navi, &flat, &flat_git, "navi");
                    let r = apply_from(&flat_git, &flat, &fsx, &f0, "navi", &n1.commit);
                    assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
                    assert!(!flat.work_tree.join("old.txt").exists());
                    assert!(flat.work_tree.join("fresh.txt").is_file());
                }
            }
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// Three hosts merging each other's snapshots at once settle on one
    /// commit instead of merging each other's merge commits forever.
    #[test]
    fn three_hosts_settle_without_criss_cross() {
        let (dir, navi_git, navi) = fixture("crisscross");
        let (flat_git, flat) = clone_as(&navi_git, &navi, &dir, "flat");
        let (krup_git, krup) = clone_as(&navi_git, &navi, &dir, "krup");
        let hosts = [
            ("navi", &navi_git, &navi, dir.join("s-navi")),
            ("flat", &flat_git, &flat, dir.join("s-flat")),
            ("krup", &krup_git, &krup, dir.join("s-krup")),
        ];
        fs::write(navi.work_tree.join("a.txt"), "navi\n").unwrap();
        fs::write(flat.work_tree.join("b.txt"), "flat\n").unwrap();
        for (_, git, repo, scratch) in &hosts {
            snapshot(git, repo, scratch, None);
        }
        let mut merges = Vec::new();
        for _round in 0..8 {
            let mut made = 0;
            for (name, git, repo, scratch) in &hosts {
                for (other, _, other_repo, _) in &hosts {
                    if other == name {
                        continue;
                    }
                    carry(other_repo, repo, git, other);
                    let local = fresh(git, repo, scratch);
                    let remote = git
                        .rev(repo, &format!("refs/sync/{other}"))
                        .unwrap()
                        .unwrap();
                    let r = apply_from(git, repo, scratch, &local, other, &remote);
                    if matches!(r.outcome, Outcome::Merged { .. }) {
                        made += 1;
                    }
                    assert!(r.conflicts.is_empty(), "{r:?}");
                }
            }
            merges.push(made);
            if made == 0 {
                break;
            }
        }
        assert_eq!(
            *merges.last().unwrap(),
            0,
            "merge commits kept coming: {merges:?}"
        );
        assert!(merges.len() <= 4, "{merges:?}");
        let tips: Vec<String> = hosts
            .iter()
            .map(|(name, git, repo, _)| {
                git.rev(repo, &format!("refs/sync/{name}"))
                    .unwrap()
                    .unwrap()
            })
            .collect();
        assert!(tips.iter().all(|t| t == &tips[0]), "{tips:?}");
        for (_, _, repo, _) in &hosts {
            assert_eq!(
                fs::read_to_string(repo.work_tree.join("a.txt")).unwrap(),
                "navi\n"
            );
            assert_eq!(
                fs::read_to_string(repo.work_tree.join("b.txt")).unwrap(),
                "flat\n"
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A round in which every host applies the others' snapshots as they
    /// stood when the round began: all of them merge before any sees
    /// another's merge. Returns whether a host's chain moved.
    fn round_at_once(hosts: &[(&str, &Git, &Repo, PathBuf)]) -> bool {
        let tip = |name: &str, git: &Git, repo: &Repo| {
            git.rev(repo, &format!("refs/sync/{name}"))
                .unwrap()
                .unwrap()
        };
        let before: Vec<String> = hosts.iter().map(|(n, g, r, _)| tip(n, g, r)).collect();
        for (_, git, repo, _) in hosts {
            for (other, _, other_repo, _) in hosts {
                if *other != git.host {
                    carry(other_repo, repo, git, other);
                }
            }
        }
        for (name, git, repo, scratch) in hosts {
            for ((other, ..), theirs) in hosts.iter().zip(&before) {
                if other != name {
                    let local = fresh(git, repo, scratch);
                    apply_from(git, repo, scratch, &local, other, theirs);
                }
            }
        }
        let after: Vec<String> = hosts.iter().map(|(n, g, r, _)| tip(n, g, r)).collect();
        after != before
    }

    /// Two hosts change the same line at once while a third holds the unit
    /// too, and each merges before it sees another's merge. The conflict
    /// reads the same whoever merged, so the three results are one content:
    /// the hosts settle on one commit with one set of markers instead of
    /// merging each other's markers into ever deeper ones. The fix of one
    /// host then reaches the others as an ordinary change.
    #[test]
    fn a_text_conflict_reads_the_same_on_three_hosts_and_settles() {
        let (dir, navi_git, navi) = fixture("samelines");
        let (flat_git, flat) = clone_as(&navi_git, &navi, &dir, "flat");
        let (krup_git, krup) = clone_as(&navi_git, &navi, &dir, "krup");
        let hosts = [
            ("navi", &navi_git, &navi, dir.join("s-navi")),
            ("flat", &flat_git, &flat, dir.join("s-flat")),
            ("krup", &krup_git, &krup, dir.join("s-krup")),
        ];
        let settle = |what: &str| {
            let mut rounds = 0;
            while round_at_once(&hosts) {
                rounds += 1;
                assert!(rounds <= 3, "{what}: the chains kept moving");
            }
            let tips: Vec<String> = hosts
                .iter()
                .map(|(_, git, repo, scratch)| fresh(git, repo, scratch).commit)
                .collect();
            assert!(tips.iter().all(|t| t == &tips[0]), "{what}: {tips:?}");
        };
        for (_, git, repo, scratch) in &hosts {
            snapshot(git, repo, scratch, None);
        }
        settle("the first snapshots");

        // the same line on navi and on flat, and another file on krup
        fs::write(navi.work_tree.join("a.txt"), "navi\n").unwrap();
        fs::write(flat.work_tree.join("a.txt"), "flat\n").unwrap();
        fs::write(krup.work_tree.join("k.txt"), "krup\n").unwrap();
        for (_, git, repo, scratch) in &hosts {
            fresh(git, repo, scratch);
        }
        settle("the conflict");
        let texts: Vec<String> = hosts
            .iter()
            .map(|(_, _, repo, _)| fs::read_to_string(repo.work_tree.join("a.txt")).unwrap())
            .collect();
        assert!(texts.iter().all(|t| t == &texts[0]), "{texts:?}");
        let lines: Vec<&str> = texts[0].lines().collect();
        assert_eq!(lines.len(), 5, "one set of markers: {}", texts[0]);
        assert!(lines[0].starts_with("<<<<<<< ") && lines[4].starts_with(">>>>>>> "));
        assert_eq!(lines[2], "=======");
        let mut sides = [lines[1], lines[3]];
        sides.sort_unstable();
        assert_eq!(sides, ["flat", "navi"]);
        assert!(krup.work_tree.join("k.txt").is_file() && navi.work_tree.join("k.txt").is_file());

        // krup fixes the file: an ordinary change for the two others
        fs::write(krup.work_tree.join("a.txt"), "both\n").unwrap();
        fresh(&krup_git, &krup, &hosts[2].3);
        settle("the fix");
        for (name, _, repo, _) in &hosts {
            assert_eq!(
                fs::read_to_string(repo.work_tree.join("a.txt")).unwrap(),
                "both\n",
                "{name}"
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Two hosts that merged each other's snapshot at once hold two merge
    /// commits of one content. The hub takes one and refuses the other
    /// (it names a tip that moved on). The host whose commit was refused
    /// takes the other's over whatever the ids say: it would wait for
    /// ever for the other to come over to a commit only it holds, and
    /// its next change would meet the other's without a common merge.
    #[test]
    fn a_merge_the_hub_refused_gives_way_to_the_same_content() {
        let (dir, navi_git, navi) = fixture("refused");
        let (flat_git, flat) = clone_as(&navi_git, &navi, &dir, "flat");
        let hosts = [
            ("navi", &navi_git, &navi, dir.join("s-navi")),
            ("flat", &flat_git, &flat, dir.join("s-flat")),
        ];
        for (_, git, repo, scratch) in &hosts {
            snapshot(git, repo, scratch, None);
        }
        while round_at_once(&hosts) {}
        fs::write(navi.work_tree.join("n.txt"), "navi\n").unwrap();
        fs::write(flat.work_tree.join("f.txt"), "flat\n").unwrap();
        for (_, git, repo, scratch) in &hosts {
            fresh(git, repo, scratch);
        }
        assert!(round_at_once(&hosts));
        let (ns, fsx) = (&hosts[0].3, &hosts[1].3);
        let (n, f) = (fresh(&navi_git, &navi, ns), fresh(&flat_git, &flat, fsx));
        assert_ne!(n.commit, f.commit, "each minted its own merge");
        assert_eq!(n.tree, f.tree, "of one content");

        // on the hub both: the larger id comes over, the smaller stands
        carry(&navi, &flat, &flat_git, "navi");
        let stood = apply_from(&flat_git, &flat, fsx, &f, "navi", &n.commit);
        match &stood.outcome {
            Outcome::FastForward { commit } => assert!(*commit == n.commit && n.commit < f.commit),
            Outcome::Ahead => assert!(f.commit < n.commit),
            other => panic!("{other:?}"),
        }

        // flat's never reached the hub: it comes over either way
        flat_git
            .update_ref(&flat, "refs/sync/flat", &f.commit)
            .unwrap();
        let f = fresh(&flat_git, &flat, fsx);
        let gave = apply_as(&flat_git, &flat, fsx, &f, "navi", &n.commit, None, false);
        assert_eq!(
            gave.outcome,
            Outcome::FastForward {
                commit: n.commit.clone()
            }
        );
        assert_eq!(fresh(&flat_git, &flat, fsx).commit, n.commit);
        assert!(flat.work_tree.join("n.txt").is_file() && flat.work_tree.join("f.txt").is_file());
        fs::remove_dir_all(&dir).unwrap();
    }

    fn status(git: &Git, repo: &Repo) -> String {
        let out = git
            .ok(Some(repo), &["status", "--porcelain"], &Opts::default())
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim_end().to_owned()
    }

    #[test]
    fn fast_forwards_merges_and_marks_conflicts() {
        let (dir, navi_git, navi) = fixture("apply");
        let (flat_git, flat) = clone_as(&navi_git, &navi, &dir, "flat");
        let (ns, fsx) = (dir.join("scratch-navi"), dir.join("scratch-flat"));

        // both take a first snapshot off the same commit: identical content,
        // so they settle on one of the two commits without a merge commit
        let f0 = snapshot(&flat_git, &flat, &fsx, None);
        let n0 = snapshot(&navi_git, &navi, &ns, None);
        carry(&navi, &flat, &flat_git, "navi");
        let r = apply_from(&flat_git, &flat, &fsx, &f0, "navi", &n0.commit);
        assert!(!matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        let f1 = fresh(&flat_git, &flat, &fsx);
        carry(&flat, &navi, &navi_git, "flat");
        let r = apply_from(&navi_git, &navi, &ns, &n0, "flat", &f1.commit);
        assert!(!matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        let n1 = fresh(&navi_git, &navi, &ns);
        assert_eq!(n1.commit, f1.commit);
        assert!(n1.commit == n0.commit || n1.commit == f0.commit);

        // an edit, a staged file and an empty directory on navi fast-forward flat
        fs::write(navi.work_tree.join("a.txt"), "one\ntwo\n").unwrap();
        fs::write(navi.work_tree.join("new.txt"), "n").unwrap();
        fs::create_dir_all(navi.work_tree.join("empty")).unwrap();
        navi_git
            .ok(Some(&navi), &["add", "new.txt"], &Opts::default())
            .unwrap();
        let n2 = snapshot(&navi_git, &navi, &ns, Some(&n1));
        assert_ne!(n2.index, n1.index, "new.txt is staged");
        carry(&navi, &flat, &flat_git, "navi");
        let r = apply_from(&flat_git, &flat, &fsx, &f1, "navi", &n2.commit);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert!(r.conflicts.is_empty());
        assert_eq!(
            fs::read_to_string(flat.work_tree.join("a.txt")).unwrap(),
            "one\ntwo\n"
        );
        assert!(flat.work_tree.join("empty").is_dir());
        let staged = flat_git
            .write_tree(&flat, &flat.git_dir.join("index"))
            .unwrap();
        assert_eq!(staged, n2.index, "new.txt is staged on flat too");
        assert_eq!(status(&flat_git, &flat), " M a.txt\nA  new.txt");
        assert_eq!(
            flat_git.rev(&flat, "refs/sync/flat").unwrap().as_deref(),
            Some(n2.commit.as_str())
        );
        let f2 = fresh(&flat_git, &flat, &fsx);
        assert_eq!(f2.commit, n2.commit, "the trees agree, nothing new");

        // disjoint concurrent edits merge on both sides
        fs::write(navi.work_tree.join("a.txt"), "zero\none\ntwo\n").unwrap();
        let n3 = snapshot(&navi_git, &navi, &ns, Some(&n2));
        fs::write(flat.work_tree.join("b.txt"), "b\n").unwrap();
        let f3 = snapshot(&flat_git, &flat, &fsx, Some(&f2));
        carry(&navi, &flat, &flat_git, "navi");
        let r = apply_from(&flat_git, &flat, &fsx, &f3, "navi", &n3.commit);
        let Outcome::Merged { commit: m } = &r.outcome else {
            panic!("{r:?}");
        };
        assert!(r.conflicts.is_empty());
        assert_eq!(
            fs::read_to_string(flat.work_tree.join("a.txt")).unwrap(),
            "zero\none\ntwo\n"
        );
        assert!(flat.work_tree.join("b.txt").is_file());
        assert_eq!(status(&flat_git, &flat), " M a.txt\nA  new.txt\n?? b.txt");
        carry(&flat, &navi, &navi_git, "flat");
        let r = apply_from(&navi_git, &navi, &ns, &n3, "flat", m);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert!(navi.work_tree.join("b.txt").is_file());
        assert_eq!(status(&navi_git, &navi), status(&flat_git, &flat));
        let n4 = fresh(&navi_git, &navi, &ns);
        let f4 = fresh(&flat_git, &flat, &fsx);
        assert_eq!(
            (n4.commit.as_str(), f4.commit.as_str()),
            (m.as_str(), m.as_str())
        );

        // the same hunk on both sides: markers on the applying side, both blobs reported
        fs::write(navi.work_tree.join("a.txt"), "NAVI\none\ntwo\n").unwrap();
        let n5 = snapshot(&navi_git, &navi, &ns, Some(&n4));
        fs::write(flat.work_tree.join("a.txt"), "FLAT\none\ntwo\n").unwrap();
        let f5 = snapshot(&flat_git, &flat, &fsx, Some(&f4));
        carry(&navi, &flat, &flat_git, "navi");
        let r = apply_from(&flat_git, &flat, &fsx, &f5, "navi", &n5.commit);
        assert!(matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        assert_eq!(r.conflicts.len(), 1, "{r:?}");
        let c = &r.conflicts[0];
        assert_eq!(
            (c.path.as_str(), c.kind.as_str(), c.other_host.as_str()),
            ("a.txt", "text", "navi")
        );
        let text = fs::read_to_string(flat.work_tree.join("a.txt")).unwrap();
        assert!(marked(&text, &c.ours, &c.theirs), "{text}");
        assert!(has_markers(&flat.work_tree.join("a.txt")));
        assert_eq!(flat_git.blob(&flat, &c.ours).unwrap(), b"FLAT\none\ntwo\n");
        assert_eq!(
            flat_git.blob(&flat, &c.theirs).unwrap(),
            b"NAVI\none\ntwo\n"
        );
        // keep mine, as the panel would
        resolve(&flat_git, &flat, "a.txt", &c.ours).unwrap();
        assert!(!has_markers(&flat.work_tree.join("a.txt")));
        let f6 = fresh(&flat_git, &flat, &fsx);
        carry(&flat, &navi, &navi_git, "flat");
        let r = apply_from(&navi_git, &navi, &ns, &n5, "flat", &f6.commit);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(
            fs::read_to_string(navi.work_tree.join("a.txt")).unwrap(),
            "FLAT\none\ntwo\n"
        );

        // a binary conflict keeps the local bytes
        let n7 = fresh(&navi_git, &navi, &ns);
        fs::write(navi.work_tree.join("img.bin"), [0u8, 1, 2, 3, 0, 9]).unwrap();
        let n8 = snapshot(&navi_git, &navi, &ns, Some(&n7));
        let f8 = fresh(&flat_git, &flat, &fsx);
        fs::write(flat.work_tree.join("img.bin"), [0u8, 7, 7, 7, 0, 9]).unwrap();
        let f9 = snapshot(&flat_git, &flat, &fsx, Some(&f8));
        carry(&navi, &flat, &flat_git, "navi");
        let r = apply_from(&flat_git, &flat, &fsx, &f9, "navi", &n8.commit);
        assert!(matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        assert_eq!(r.conflicts.len(), 1);
        assert_eq!(r.conflicts[0].kind, "binary");
        assert_eq!(
            fs::read(flat.work_tree.join("img.bin")).unwrap(),
            [0u8, 7, 7, 7, 0, 9]
        );

        // staging the same file differently on both sides unstages it
        let n9 = fresh(&navi_git, &navi, &ns);
        let f10 = fresh(&flat_git, &flat, &fsx);
        for (git, repo, text) in [(&navi_git, &navi, "N\n"), (&flat_git, &flat, "F\n")] {
            fs::write(repo.work_tree.join("s.txt"), text).unwrap();
            git.ok(Some(repo), &["add", "s.txt"], &Opts::default())
                .unwrap();
        }
        let n10 = snapshot(&navi_git, &navi, &ns, Some(&n9));
        let f11 = snapshot(&flat_git, &flat, &fsx, Some(&f10));
        carry(&navi, &flat, &flat_git, "navi");
        let r = apply_from(&flat_git, &flat, &fsx, &f11, "navi", &n10.commit);
        assert!(matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        assert!(r.conflicts.iter().any(|c| c.path == "s.txt"), "{r:?}");
        let st = status(&flat_git, &flat);
        assert!(st.contains("?? s.txt"), "unstaged again: {st}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn branches_head_and_stashes_follow_and_diverge() {
        let (dir, navi_git, navi) = fixture("refs");
        let (flat_git, flat) = clone_as(&navi_git, &navi, &dir, "flat");
        let (ns, fsx) = (dir.join("scratch-navi"), dir.join("scratch-flat"));
        let f0 = snapshot(&flat_git, &flat, &fsx, None);
        let n0 = snapshot(&navi_git, &navi, &ns, None);
        carry(&navi, &flat, &flat_git, "navi");
        let r = apply_from(&flat_git, &flat, &fsx, &f0, "navi", &n0.commit);
        assert!(!matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        let f1 = fresh(&flat_git, &flat, &fsx);
        carry(&flat, &navi, &navi_git, "flat");
        let r = apply_from(&navi_git, &navi, &ns, &n0, "flat", &f1.commit);
        assert!(!matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        let n1 = fresh(&navi_git, &navi, &ns);
        assert_eq!(n1.commit, f1.commit);

        // navi commits on main and switches to a new branch; flat follows
        fs::write(navi.work_tree.join("c.txt"), "c").unwrap();
        navi_git
            .ok(Some(&navi), &["add", "c.txt"], &Opts::default())
            .unwrap();
        let tree = navi_git
            .write_tree(&navi, &navi.git_dir.join("index"))
            .unwrap();
        let head = navi_git.rev(&navi, "HEAD").unwrap().unwrap();
        let c = navi_git.commit_tree(&navi, &tree, &[&head], "c").unwrap();
        navi_git.update_ref(&navi, "refs/heads/main", &c).unwrap();
        navi_git
            .update_ref(&navi, "refs/heads/feature", &c)
            .unwrap();
        navi_git
            .ok(
                Some(&navi),
                &["symbolic-ref", "HEAD", "refs/heads/feature"],
                &Opts::default(),
            )
            .unwrap();
        // a stash made of plumbing: the index commit as the second parent
        let idx = navi_git
            .commit_tree(&navi, &tree, &[&c], "index on feature")
            .unwrap();
        let st = navi_git
            .commit_tree(&navi, &tree, &[&c, &idx], "WIP on feature: stash")
            .unwrap();
        navi_git
            .ok(
                Some(&navi),
                &[
                    "update-ref",
                    "--create-reflog",
                    "-m",
                    "WIP on feature",
                    "refs/stash",
                    &st,
                ],
                &Opts::default(),
            )
            .unwrap();
        let n2 = snapshot(&navi_git, &navi, &ns, Some(&n1));
        assert_eq!(n2.meta.branch.as_deref(), Some("refs/heads/feature"));
        assert_eq!(n2.meta.stash.len(), 1);
        carry(&navi, &flat, &flat_git, "navi");
        let r = apply_from(&flat_git, &flat, &fsx, &f1, "navi", &n2.commit);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(
            flat_git.head_branch(&flat).unwrap().as_deref(),
            Some("refs/heads/feature")
        );
        assert_eq!(
            flat_git.rev(&flat, "refs/heads/main").unwrap().as_deref(),
            Some(c.as_str())
        );
        assert_eq!(
            flat_git
                .rev(&flat, "refs/heads/feature")
                .unwrap()
                .as_deref(),
            Some(c.as_str())
        );
        assert!(flat.work_tree.join("c.txt").is_file());
        let stashes = flat_git
            .ok(Some(&flat), &["stash", "list"], &Opts::default())
            .unwrap()
            .text();
        assert!(
            stashes.contains("WIP on feature"),
            "{stashes} {:?}",
            r.notes
        );
        assert_eq!(
            status(&flat_git, &flat),
            "",
            "clean after following a commit"
        );

        // both move main: the local one stays, the remote is set aside
        let f2 = fresh(&flat_git, &flat, &fsx);
        for (git, repo, name) in [(&navi_git, &navi, "n"), (&flat_git, &flat, "f")] {
            fs::write(repo.work_tree.join(format!("{name}.txt")), name).unwrap();
            git.ok(
                Some(repo),
                &["add", &format!("{name}.txt")],
                &Opts::default(),
            )
            .unwrap();
            let t = git.write_tree(repo, &repo.git_dir.join("index")).unwrap();
            let cm = git.commit_tree(repo, &t, &[&c], name).unwrap();
            git.update_ref(repo, "refs/heads/main", &cm).unwrap();
        }
        // navi fetched origin further than flat: the remote-tracking ref
        // follows it (an ancestor rule, never a diverged entry)
        navi_git
            .update_ref(
                &navi,
                "refs/remotes/origin/main",
                &navi_git.rev(&navi, "refs/heads/main").unwrap().unwrap(),
            )
            .unwrap();
        flat_git
            .update_ref(&flat, "refs/remotes/origin/main", &c)
            .unwrap();
        let n3 = snapshot(&navi_git, &navi, &ns, Some(&n2));
        assert!(n3.meta.refs.contains_key("refs/remotes/origin/main"));
        let f3 = snapshot(&flat_git, &flat, &fsx, Some(&f2));
        carry(&navi, &flat, &flat_git, "navi");
        let r = apply_from(&flat_git, &flat, &fsx, &f3, "navi", &n3.commit);
        assert!(matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        assert_eq!(r.diverged.len(), 1, "{r:?}");
        assert_eq!(r.diverged[0].branch, "refs/heads/main");
        assert_eq!(
            flat_git
                .rev(&flat, "refs/remotes/origin/main")
                .unwrap()
                .as_deref(),
            Some(n3.meta.refs["refs/remotes/origin/main"].as_str()),
            "the remote-tracking ref followed the host that fetched further"
        );
        assert_eq!(
            flat_git.rev(&flat, "refs/heads/main").unwrap().as_deref(),
            Some(f3.meta.refs["refs/heads/main"].as_str())
        );
        assert_eq!(
            flat_git
                .rev(&flat, "refs/sync/diverged/navi/main")
                .unwrap()
                .as_deref(),
            Some(n3.meta.refs["refs/heads/main"].as_str())
        );
        assert!(r.conflicts.is_empty(), "{r:?}");
        assert!(flat.work_tree.join("n.txt").is_file() && flat.work_tree.join("f.txt").is_file());

        // a file changed under the apply makes it retry, the index intact
        let f4 = fresh(&flat_git, &flat, &fsx);
        fs::write(navi.work_tree.join("z.txt"), "z").unwrap();
        let n4 = snapshot(&navi_git, &navi, &ns, Some(&n3));
        carry(&navi, &flat, &flat_git, "navi");
        fs::write(flat.work_tree.join("z.txt"), "mine").unwrap();
        let r = apply_from(&flat_git, &flat, &fsx, &f4, "navi", &n4.commit);
        assert!(matches!(r.outcome, Outcome::Retry(_)), "{r:?}");
        assert_eq!(
            fs::read_to_string(flat.work_tree.join("z.txt")).unwrap(),
            "mine"
        );
        let staged = flat_git
            .write_tree(&flat, &flat.git_dir.join("index"))
            .unwrap();
        assert_eq!(staged, f4.index, "the staged state survived the refusal");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn creates_a_unit_from_the_hub_and_keeps_busy_state_dirs() {
        let (dir, navi_git, navi) = fixture("create");
        let ns = dir.join("scratch-navi");
        fs::create_dir_all(navi.work_tree.join(".devenv/state/pg")).unwrap();
        fs::write(navi.work_tree.join(".devenv/state/pg/data"), "v1").unwrap();
        fs::write(navi.work_tree.join(".gitignore"), ".devenv\n").unwrap();
        let n0 = snapshot(&navi_git, &navi, &ns, None);
        assert!(
            navi_git
                .ls_tree(&navi, &n0.work)
                .unwrap()
                .contains_key(".devenv/state/pg/data")
        );

        // an empty repository on another host fast-forwards from nothing
        let krup = Repo {
            git_dir: dir.join("krup/.git"),
            work_tree: dir.join("krup"),
        };
        fs::create_dir_all(&krup.work_tree).unwrap();
        let mut krup_git = navi_git.clone();
        krup_git.host = "krup".into();
        krup_git
            .ok(Some(&krup), &["init", "-q"], &Opts::default())
            .unwrap();
        carry(&navi, &krup, &krup_git, "navi");
        let ks = dir.join("scratch-krup");
        let r = create(
            &krup_git,
            &krup,
            &ks,
            &rules(),
            &RefNames::default(),
            "krup",
            "navi",
            &n0.commit,
            UnitKind::Git,
            &[],
        )
        .unwrap();
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(
            fs::read_to_string(krup.work_tree.join("a.txt")).unwrap(),
            "one\n"
        );
        assert_eq!(
            fs::read_to_string(krup.work_tree.join(".devenv/state/pg/data")).unwrap(),
            "v1"
        );
        assert_eq!(
            krup_git.head_branch(&krup).unwrap().as_deref(),
            Some("refs/heads/main")
        );
        assert_eq!(krup_git.rev(&krup, "HEAD").unwrap(), n0.meta.head);
        assert_eq!(status(&krup_git, &krup), "?? .gitignore", "as on navi");

        // the state dir is left alone while a process holds it
        let k0 = fresh(&krup_git, &krup, &ks);
        fs::write(navi.work_tree.join(".devenv/state/pg/data"), "v2").unwrap();
        fs::write(navi.work_tree.join("a.txt"), "edited\n").unwrap();
        let n1 = snapshot(&navi_git, &navi, &ns, Some(&n0));
        carry(&navi, &krup, &krup_git, "navi");
        let busy = |p: &Path| {
            p.ends_with(".devenv/state/pg")
                .then(|| "postgres".to_owned())
        };
        let r = apply(&Apply {
            git: &krup_git,
            repo: &krup,
            scratch: &ks,
            excludes: None,
            rules: &rules(),
            refs: &RefNames::default(),
            host: "krup",
            local: Some(&k0),
            other: "navi",
            remote: &n1.commit,
            busy: &busy,
            prefer: None,
            kind: UnitKind::Git,
            pushed: true,
            apart: &[],
        })
        .unwrap();
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(
            r.waiting,
            [(".devenv/state/pg".to_owned(), "postgres".to_owned())]
        );
        assert_eq!(
            fs::read_to_string(krup.work_tree.join("a.txt")).unwrap(),
            "edited\n"
        );
        assert_eq!(
            fs::read_to_string(krup.work_tree.join(".devenv/state/pg/data")).unwrap(),
            "v1"
        );
        // once the process is gone the next snapshot carries v1 again
        let k1 = fresh(&krup_git, &krup, &ks);
        assert_ne!(
            k1.commit, n1.commit,
            "the kept directory made a new snapshot"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    fn config_of(git: &Git, repo: &Repo) -> Vec<(String, String)> {
        remotes::read(git, repo).unwrap()
    }

    /// A pass of the scheduler after `ccdash workspace resync`.
    fn resync(git: &Git, repo: &Repo, scratch: &Path, prev: &Local) -> Snap {
        crate::workspace::snapshot::take(&crate::workspace::snapshot::Take {
            git,
            repo,
            scratch,
            excludes: None,
            rules: &rules(),
            kind: UnitKind::Git,
            refs: &RefNames::default(),
            host: &git.host,
            children: &[],
            apart: &Vec::new,
            previous: Some(prev),
            busy: &|_| None,
            resync: true,
        })
        .unwrap()
        .outcome
    }

    /// Remotes and upstreams reach a unit created from the hub; afterwards
    /// a resync carries what a host lacks, never a change, and hosts that
    /// disagree on a URL settle.
    #[test]
    fn remotes_and_upstreams_travel_added_only() {
        let (dir, navi_git, navi) = fixture("remotes-travel");
        let ns = dir.join("scratch-navi");
        let o = Opts::default();
        for args in [
            &["remote", "add", "origin", "git@example.com:r.git"][..],
            &["config", "branch.main.remote", "origin"],
            &["config", "branch.main.merge", "refs/heads/main"],
        ] {
            navi_git.ok(Some(&navi), args, &o).unwrap();
        }
        let n0 = snapshot(&navi_git, &navi, &ns, None);
        assert_eq!(n0.meta.config, config_of(&navi_git, &navi));
        assert_eq!(n0.meta.config.len(), 4, "{:?}", n0.meta.config);

        // a unit created from the hub gets them
        let krup = Repo {
            git_dir: dir.join("krup/.git"),
            work_tree: dir.join("krup"),
        };
        fs::create_dir_all(&krup.work_tree).unwrap();
        let mut krup_git = navi_git.clone();
        krup_git.host = "krup".into();
        krup_git.ok(Some(&krup), &["init", "-q"], &o).unwrap();
        carry(&navi, &krup, &krup_git, "navi");
        let ks = dir.join("scratch-krup");
        let r = create(
            &krup_git,
            &krup,
            &ks,
            &rules(),
            &RefNames::default(),
            "krup",
            "navi",
            &n0.commit,
            UnitKind::Git,
            &[],
        )
        .unwrap();
        assert_eq!(r.added, ["remote.origin", "branch.main"]);
        assert_eq!(config_of(&krup_git, &krup), n0.meta.config);
        let k0 = fresh(&krup_git, &krup, &ks);
        assert_eq!(k0.commit, n0.commit, "nothing to snapshot after creating");

        // a changed remote alone makes no snapshot, a resync does; the other
        // host adds what it lacks and keeps the URL it has
        krup_git
            .ok(
                Some(&krup),
                &[
                    "remote",
                    "set-url",
                    "origin",
                    "git@mirror.example.com:r.git",
                ],
                &o,
            )
            .unwrap();
        navi_git
            .ok(
                Some(&navi),
                &["remote", "add", "upstream", "git@example.com:up.git"],
                &o,
            )
            .unwrap();
        assert_eq!(fresh(&navi_git, &navi, &ns).commit, n0.commit);
        let Snap::Taken(n1) = resync(&navi_git, &navi, &ns, &n0) else {
            panic!("a resync snapshots changed remotes");
        };
        assert!(matches!(
            resync(&navi_git, &navi, &ns, &n1),
            Snap::Unchanged
        ));
        carry(&navi, &krup, &krup_git, "navi");
        let r = apply_from(&krup_git, &krup, &ks, &k0, "navi", &n1.commit);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(r.added, ["remote.upstream"]);
        let url = |git: &Git, repo: &Repo| {
            git.ok(Some(repo), &["remote", "get-url", "origin"], &o)
                .unwrap()
                .text()
        };
        assert_eq!(url(&krup_git, &krup), "git@mirror.example.com:r.git");

        // krup's resync carries its own URL; navi keeps its own; both settle
        let k1 = fresh(&krup_git, &krup, &ks);
        assert_eq!(
            k1.commit, n1.commit,
            "a differing URL alone makes no snapshot"
        );
        let Snap::Taken(k2) = resync(&krup_git, &krup, &ks, &k1) else {
            panic!("krup's remotes differ from navi's snapshot");
        };
        carry(&krup, &navi, &navi_git, "krup");
        let n1 = fresh(&navi_git, &navi, &ns);
        let r = apply_from(&navi_git, &navi, &ns, &n1, "krup", &k2.commit);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert!(r.added.is_empty(), "{:?}", r.added);
        assert_eq!(url(&navi_git, &navi), "git@example.com:r.git");
        assert_eq!(fresh(&navi_git, &navi, &ns).commit, k2.commit, "settled");
        assert_eq!(fresh(&krup_git, &krup, &ks).commit, k2.commit, "settled");

        // a plain unit's hidden repository takes none
        let plain = Repo {
            git_dir: dir.join("hidden/plain.git"),
            work_tree: dir.join("plain"),
        };
        fs::create_dir_all(&plain.work_tree).unwrap();
        fs::create_dir_all(&plain.git_dir).unwrap();
        krup_git.ok(Some(&plain), &["init", "-q"], &o).unwrap();
        carry(&navi, &plain, &krup_git, "navi");
        let ps = dir.join("scratch-plain");
        let r = create(
            &krup_git,
            &plain,
            &ps,
            &rules(),
            &RefNames::default(),
            "krup",
            "navi",
            &n1.commit,
            UnitKind::Plain,
            &[],
        )
        .unwrap();
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert!(r.added.is_empty() && config_of(&krup_git, &plain).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Every sync ref of a unit is named by the names it is given:
    /// snapshots, a merge with a conflict and a branch moved on both
    /// sides, under other names, leave nothing under the usual ones.
    #[test]
    fn a_unit_keeps_to_the_ref_names_it_is_given() {
        let names = RefNames::worktree();
        let (dir, navi_git, navi) = fixture("names");
        let (flat_git, flat) = clone_as(&navi_git, &navi, &dir, "flat");
        let (ns, fsx) = (dir.join("scratch-navi"), dir.join("scratch-flat"));
        let take = |git: &Git, repo: &Repo, scratch: &Path| -> Local {
            let previous = own_snapshot(git, repo, &names, &git.host).unwrap();
            let report = crate::workspace::snapshot::take(&crate::workspace::snapshot::Take {
                git,
                repo,
                scratch,
                excludes: None,
                rules: &rules(),
                kind: UnitKind::Git,
                refs: &names,
                host: &git.host,
                children: &[],
                apart: &Vec::new,
                previous: previous.as_ref(),
                busy: &|_| None,
                resync: false,
            })
            .unwrap();
            match report.outcome {
                Snap::Taken(local) => *local,
                Snap::Unchanged => previous.unwrap(),
                other => panic!("{other:?}"),
            }
        };
        // a fresh snapshot here, the other's chain and tips as a fetch from
        // the hub lands them, then the apply
        let pull = |git: &Git, repo: &Repo, scratch: &Path, from: &Repo, other: &str| -> Report {
            let local = take(git, repo, scratch);
            let chain = names.chain(other);
            git.ok(
                Some(repo),
                &[
                    "fetch",
                    "-q",
                    &from.git_dir.to_string_lossy(),
                    &format!("+{chain}:{chain}"),
                    &format!("+refs/heads/*:refs/worktree/sync-tips/{other}/heads/*"),
                ],
                &Opts::default(),
            )
            .unwrap();
            let remote = git.rev(repo, &chain).unwrap().unwrap();
            apply(&Apply {
                git,
                repo,
                scratch,
                excludes: None,
                rules: &rules(),
                refs: &names,
                host: &git.host,
                local: Some(&local),
                other,
                remote: &remote,
                busy: &|_| None,
                prefer: None,
                kind: UnitKind::Git,
                pushed: true,
                apart: &[],
            })
            .unwrap()
        };
        take(&navi_git, &navi, &ns);
        pull(&flat_git, &flat, &fsx, &navi, "navi");
        pull(&navi_git, &navi, &ns, &flat, "flat");
        assert_eq!(
            take(&navi_git, &navi, &ns).commit,
            take(&flat_git, &flat, &fsx).commit
        );

        // the same line edited on both, and main committed on both
        let first = navi_git.rev(&navi, "HEAD").unwrap().unwrap();
        let tree = navi_git.tree_of(&navi, &first).unwrap();
        for (git, repo, name) in [(&navi_git, &navi, "navi"), (&flat_git, &flat, "flat")] {
            fs::write(repo.work_tree.join("a.txt"), format!("{name}\n")).unwrap();
            let moved = git.commit_tree(repo, &tree, &[&first], name).unwrap();
            git.update_ref(repo, "refs/heads/main", &moved).unwrap();
        }
        take(&navi_git, &navi, &ns);
        let r = pull(&flat_git, &flat, &fsx, &navi, "navi");
        assert!(matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        assert_eq!((r.conflicts.len(), r.diverged.len()), (1, 1), "{r:?}");
        let text = fs::read_to_string(flat.work_tree.join("a.txt")).unwrap();
        assert!(
            marked(&text, &r.conflicts[0].ours, &r.conflicts[0].theirs),
            "{text}"
        );
        assert!(
            flat_git
                .rev(&flat, "refs/worktree/sync/diverged/navi/main")
                .unwrap()
                .is_some()
        );
        for (git, repo) in [(&navi_git, &navi), (&flat_git, &flat)] {
            assert!(git.rev(repo, &names.chain(&git.host)).unwrap().is_some());
            for usual in ["refs/sync/", "refs/sync-tips/"] {
                assert_eq!(git.refs(repo, usual).unwrap(), [], "{usual}");
            }
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// One host's copy of the fixture repository.
    struct Host {
        git: Git,
        repo: Repo,
        scratch: PathBuf,
    }

    impl Host {
        /// The host's snapshot of the copy as it stands.
        fn fresh(&self) -> Local {
            fresh(&self.git, &self.repo, &self.scratch)
        }

        /// A pass's apply of `from`'s snapshot, after a fresh one here.
        fn try_pull(&self, from: &Self) -> Result<Report> {
            self.try_pull_during(from, || ())
        }

        /// The same, with `meanwhile` done here between the snapshot and
        /// the apply.
        fn try_pull_during(&self, from: &Self, meanwhile: impl FnOnce()) -> Result<Report> {
            let local = self.fresh();
            meanwhile();
            let names = RefNames::default();
            let remote = own_snapshot(&from.git, &from.repo, &names, &from.git.host)?.unwrap();
            carry(&from.repo, &self.repo, &self.git, &from.git.host);
            apply(&Apply {
                git: &self.git,
                repo: &self.repo,
                scratch: &self.scratch,
                excludes: None,
                rules: &rules(),
                refs: &RefNames::default(),
                host: &self.git.host,
                local: Some(&local),
                other: &from.git.host,
                remote: &remote.commit,
                busy: &|_| None,
                prefer: None,
                kind: UnitKind::Git,
                pushed: true,
                apart: &[],
            })
        }

        fn pull(&self, from: &Self) -> Report {
            self.try_pull(from).unwrap()
        }

        /// The worktree unit this host has in `worktree`.
        fn unit(&self, worktree: &Repo) -> Self {
            let name = worktree.work_tree.file_name().unwrap().to_string_lossy();
            Self {
                git: self.git.clone(),
                repo: worktree.clone(),
                scratch: self
                    .scratch
                    .with_file_name(format!("scratch-{}-{name}", self.git.host)),
            }
        }

        /// The host's snapshot of this worktree unit as it stands.
        fn take_worktree(&self) -> Local {
            let names = RefNames::worktree();
            let previous = own_snapshot(&self.git, &self.repo, &names, &self.git.host).unwrap();
            let report = crate::workspace::snapshot::take(&crate::workspace::snapshot::Take {
                git: &self.git,
                repo: &self.repo,
                scratch: &self.scratch,
                excludes: None,
                rules: &rules(),
                kind: UnitKind::Worktree,
                refs: &names,
                host: &self.git.host,
                children: &[],
                apart: &Vec::new,
                previous: previous.as_ref(),
                busy: &|_| None,
                resync: false,
            })
            .unwrap();
            match report.outcome {
                Snap::Taken(local) => *local,
                Snap::Unchanged => previous.unwrap(),
                other => panic!("{other:?}"),
            }
        }

        /// Pushes this worktree unit's chain to the bare repository at
        /// `hub` with the refspecs a pass uses.
        fn push_worktree(&self, hub: &Path) -> Local {
            let local = self.take_worktree();
            let specs = RefNames::worktree().push_head(&self.git.host, local.meta.head.as_deref());
            let mut args = vec!["push".to_owned(), "-q".to_owned()];
            args.push(hub.to_string_lossy().into_owned());
            args.extend(specs);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            self.git
                .ok(Some(&self.repo), &args, &Opts::default())
                .unwrap();
            local
        }

        /// Fetches the others' chains from `hub` with a pass's refspecs.
        fn fetch_worktree(&self, hub: &Path) {
            let mut args = vec!["fetch".to_owned(), "-q".to_owned()];
            args.push(hub.to_string_lossy().into_owned());
            args.extend(RefNames::worktree().fetch(&self.git.host));
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            self.git
                .ok(Some(&self.repo), &args, &Opts::default())
                .unwrap();
        }

        /// A pass's apply of `other`'s snapshot of this worktree unit.
        fn try_pull_worktree(&self, hub: &Path, other: &str) -> Result<Report> {
            let names = RefNames::worktree();
            let local = self.take_worktree();
            self.fetch_worktree(hub);
            let remote = self
                .git
                .rev(&self.repo, &names.chain(other))?
                .expect("the other host's chain");
            apply(&Apply {
                git: &self.git,
                repo: &self.repo,
                scratch: &self.scratch,
                excludes: None,
                rules: &rules(),
                refs: &names,
                host: &self.git.host,
                local: Some(&local),
                other,
                remote: &remote,
                busy: &|_| None,
                prefer: None,
                kind: UnitKind::Worktree,
                pushed: true,
                apart: &[],
            })
        }

        fn tip(&self, branch: &str) -> Option<String> {
            self.git
                .rev(&self.repo, &format!("refs/heads/{branch}"))
                .unwrap()
        }

        /// A linked worktree at `dir` with `branch` checked out.
        fn worktree(&self, dir: &Path, branch: &str) -> Repo {
            self.git
                .ok(
                    Some(&self.repo),
                    &["worktree", "add", "-q", &dir.to_string_lossy(), branch],
                    &Opts::default(),
                )
                .unwrap();
            Repo {
                git_dir: self
                    .repo
                    .git_dir
                    .join("worktrees")
                    .join(dir.file_name().unwrap()),
                work_tree: dir.to_path_buf(),
            }
        }

        fn remove_worktree(&self, worktree: &Repo) {
            self.git
                .ok(
                    Some(&self.repo),
                    &["worktree", "remove", &worktree.work_tree.to_string_lossy()],
                    &Opts::default(),
                )
                .unwrap();
        }

        /// A commit on `branch` that adds `file`, made of plumbing; the
        /// worktree that has the branch checked out, when one is given,
        /// is brought to it as a commit made there would leave it.
        fn commit_on(&self, branch: &str, file: &str, worktree: Option<&Repo>) -> String {
            let name = format!("refs/heads/{branch}");
            let tip = self.git.rev(&self.repo, &name).unwrap().unwrap();
            let idx = self.scratch.join("idx-test");
            let _ = fs::remove_file(&idx);
            let on_idx = Opts {
                index: Some(&idx),
                ..Opts::default()
            };
            self.git
                .ok(Some(&self.repo), &["read-tree", &tip], &on_idx)
                .unwrap();
            let blob = self
                .git
                .ok(
                    Some(&self.repo),
                    &["hash-object", "-w", "--stdin"],
                    &Opts {
                        stdin: Some(file.as_bytes()),
                        ..Opts::default()
                    },
                )
                .unwrap()
                .text();
            self.git
                .ok(
                    Some(&self.repo),
                    &[
                        "update-index",
                        "--add",
                        "--cacheinfo",
                        &format!("100644,{blob},{file}"),
                    ],
                    &on_idx,
                )
                .unwrap();
            let tree = self.git.write_tree(&self.repo, &idx).unwrap();
            let commit = self
                .git
                .commit_tree(&self.repo, &tree, &[&tip], file)
                .unwrap();
            self.git.update_ref(&self.repo, &name, &commit).unwrap();
            if let Some(worktree) = worktree {
                self.git
                    .ok(Some(worktree), &["reset", "-q", "--hard"], &Opts::default())
                    .unwrap();
            }
            commit
        }
    }

    /// navi and flat with one repository each, both holding `branches` at
    /// the first commit, in step on one snapshot.
    fn two_hosts(name: &str, branches: &[&str]) -> (PathBuf, Host, Host) {
        let (dir, navi_git, navi) = fixture(name);
        let (flat_git, flat) = clone_as(&navi_git, &navi, &dir, "flat");
        let first = navi_git.rev(&navi, "HEAD").unwrap().unwrap();
        for branch in branches {
            for (git, repo) in [(&navi_git, &navi), (&flat_git, &flat)] {
                git.update_ref(repo, &format!("refs/heads/{branch}"), &first)
                    .unwrap();
            }
        }
        let navi = Host {
            git: navi_git,
            repo: navi,
            scratch: dir.join("scratch-navi"),
        };
        let flat = Host {
            git: flat_git,
            repo: flat,
            scratch: dir.join("scratch-flat"),
        };
        snapshot(&flat.git, &flat.repo, &flat.scratch, None);
        snapshot(&navi.git, &navi.repo, &navi.scratch, None);
        flat.pull(&navi);
        navi.pull(&flat);
        assert_eq!(navi.fresh().commit, flat.fresh().commit);
        (dir, navi, flat)
    }

    /// A commit, a new branch and a deleted one that come between the
    /// snapshot and the apply are no change of the other host's: they stay,
    /// and the next snapshot tells of them.
    #[test]
    fn what_git_does_here_during_an_apply_stays() {
        let (dir, navi, flat) = two_hosts("during", &["mine", "theirs", "gone"]);
        let theirs = navi.commit_on("theirs", "n.txt", None);
        navi.fresh();
        let index = flat.repo.git_dir.join("index");
        let written = || fs::metadata(&index).unwrap().modified().unwrap();
        let before = written();
        let mut mine = String::new();
        let r = flat
            .try_pull_during(&navi, || {
                mine = flat.commit_on("mine", "f.txt", None);
                flat.git
                    .update_ref(&flat.repo, "refs/heads/new", &mine)
                    .unwrap();
                flat.git.delete_ref(&flat.repo, "refs/heads/gone").unwrap();
            })
            .unwrap();
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(flat.tip("theirs"), Some(theirs.clone()));
        assert_eq!(flat.tip("mine"), Some(mine.clone()));
        assert_eq!(flat.tip("new"), Some(mine.clone()));
        assert_eq!(flat.tip("gone"), None);
        assert_eq!(
            written(),
            before,
            "no file changed: the index is not written"
        );

        flat.fresh();
        let r = navi.pull(&flat);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(navi.tip("mine"), Some(mine.clone()));
        assert_eq!(navi.tip("new"), Some(mine));
        assert_eq!(navi.tip("gone"), None);
        assert_eq!(navi.tip("theirs"), Some(theirs));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A branch the other host moved, or deleted, and that is moved here
    /// between the snapshot and the apply: nothing is written, and the next
    /// pass sees both.
    #[test]
    fn a_branch_moved_on_both_sides_during_an_apply_is_tried_again() {
        let (dir, navi, flat) = two_hosts("both", &["both", "dropped"]);
        let theirs = navi.commit_on("both", "n.txt", None);
        fs::write(navi.repo.work_tree.join("new.txt"), "x").unwrap();
        navi.fresh();
        let chain = || {
            let own = RefNames::default().chain(&flat.git.host);
            flat.git.rev(&flat.repo, &own).unwrap()
        };
        let before = chain();
        let mut mine = String::new();
        let r = flat
            .try_pull_during(&navi, || mine = flat.commit_on("both", "f.txt", None))
            .unwrap();
        let Outcome::Retry(why) = &r.outcome else {
            panic!("{r:?}")
        };
        assert!(why.contains("refs/heads/both"), "{why}");
        assert_eq!(flat.tip("both"), Some(mine.clone()));
        assert!(!flat.repo.work_tree.join("new.txt").exists());
        assert_eq!(chain(), before);
        let r = flat.pull(&navi);
        assert!(matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        assert_eq!(r.diverged[0].remote, theirs);
        assert_eq!(flat.tip("both"), Some(mine));
        assert!(flat.repo.work_tree.join("new.txt").exists());

        navi.pull(&flat);
        navi.git
            .delete_ref(&navi.repo, "refs/heads/dropped")
            .unwrap();
        navi.fresh();
        let mut kept = String::new();
        let r = flat
            .try_pull_during(&navi, || kept = flat.commit_on("dropped", "k.txt", None))
            .unwrap();
        assert!(matches!(r.outcome, Outcome::Retry(_)), "{r:?}");
        assert_eq!(flat.tip("dropped"), Some(kept));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A merge in the checkout, with the files it brings, between the
    /// snapshot and the apply.
    #[test]
    fn a_fast_forward_of_the_checked_out_branch_during_an_apply_stays() {
        let (dir, navi, flat) = two_hosts("merged", &["task", "other"]);
        let task = flat.commit_on("task", "t.txt", None);
        navi.commit_on("other", "n.txt", None);
        navi.fresh();
        let merge = || {
            flat.git
                .ok(
                    Some(&flat.repo),
                    &["merge", "-q", "--ff-only", "task"],
                    &Opts::default(),
                )
                .unwrap();
        };
        flat.try_pull_during(&navi, merge).unwrap();
        let branch = flat.git.head_branch(&flat.repo).unwrap().unwrap();
        let on = || flat.git.rev(&flat.repo, &branch).unwrap();
        assert_eq!(on(), Some(task.clone()));
        assert_eq!(status(&flat.git, &flat.repo), "");
        flat.pull(&navi);
        assert_eq!(on(), Some(task));
        assert_eq!(status(&flat.git, &flat.repo), "");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A branch a linked worktree has checked out is that worktree's: the
    /// checkout's apply does not move it, and its snapshots do not hand
    /// the old value back to the host that moved it. Once the worktree is
    /// gone the branch follows when it was only behind, and stays, with
    /// the other tip set aside, when it holds commits of its own.
    #[test]
    fn a_branch_under_a_worktree_is_left_alone_and_the_hosts_settle() {
        let (dir, navi, flat) = two_hosts("held", &["task", "side"]);
        let first = flat.tip("task").unwrap();
        let navi_task = navi.worktree(&dir.join("navi-task"), "task");
        let flat_task = flat.worktree(&dir.join("flat-task"), "task");
        let flat_side = flat.worktree(&dir.join("flat-side"), "side");
        let in_step = flat.fresh().commit;

        // navi commits in its worktree, and moves a branch nothing holds there
        let task = navi.commit_on("task", "n-task.txt", Some(&navi_task));
        let side = navi.commit_on("side", "n-side.txt", None);
        let n1 = navi.fresh();
        assert_ne!(n1.commit, in_step);
        let r = flat.pull(&navi);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(flat.tip("task").as_deref(), Some(first.as_str()));
        assert_eq!(flat.tip("side").as_deref(), Some(first.as_str()));
        assert_eq!(status(&flat.git, &flat_task), "", "nothing moved under it");
        assert_eq!(status(&flat.git, &flat_side), "");
        assert_eq!(
            left_alone(&flat.scratch),
            BTreeSet::from(["refs/heads/side".to_owned(), "refs/heads/task".to_owned()])
        );
        // NOTE: a snapshot saying `first` again would move navi's branch back,
        // or, under a worktree there too, be answered for ever
        let f1 = flat.fresh();
        assert_eq!(f1.commit, n1.commit, "nothing to say: no turn-taking");
        assert_eq!(f1.meta.refs["refs/heads/task"], task);

        // a commit here that lacks navi's keeps this host quiet about the branch
        let own = flat.commit_on("side", "f-side.txt", Some(&flat_side));
        assert_eq!(flat.fresh().commit, n1.commit);
        assert_eq!(status(&navi.git, &navi_task), "");

        // the worktrees go: nothing is reported, the next apply settles both
        flat.remove_worktree(&flat_task);
        flat.remove_worktree(&flat_side);
        assert_eq!(flat.fresh().commit, n1.commit);
        fs::write(navi.repo.work_tree.join("more.txt"), "more").unwrap();
        let n2 = navi.fresh();
        let r = flat.pull(&navi);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(flat.tip("task"), Some(task), "only behind: it follows");
        assert_eq!(flat.tip("side").as_deref(), Some(own.as_str()));
        assert_eq!(r.diverged.len(), 1, "{r:?}");
        assert_eq!(
            (r.diverged[0].branch.as_str(), &r.diverged[0].remote),
            ("refs/heads/side", &side)
        );
        assert_eq!(
            flat.git
                .rev(&flat.repo, "refs/sync/diverged/navi/side")
                .unwrap(),
            Some(side)
        );
        assert!(left_alone(&flat.scratch).is_empty());

        // the branch is the checkout's again: its tip travels
        let f2 = flat.fresh();
        assert_ne!(f2.commit, n2.commit);
        assert_eq!(f2.meta.refs["refs/heads/side"], own);
        let r = navi.pull(&flat);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(navi.tip("side"), Some(own));
        assert_eq!(status(&navi.git, &navi_task), "");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A worktree is a unit of its own: its files, staged state, HEAD and
    /// branch travel through a bare repository under the hub's names,
    /// from one linked worktree into another that is made for it. Nothing
    /// else of either repository moves, and the worktree's chain is a ref
    /// only that worktree has.
    #[test]
    fn a_worktree_unit_travels_between_linked_worktrees() {
        let (dir, navi, flat) = two_hosts("wtunit", &["task"]);
        let hub = dir.join("hub.git");
        navi.git
            .ok(
                None,
                &["init", "-q", "--bare", &hub.to_string_lossy()],
                &Opts::default(),
            )
            .unwrap();
        let place = |host: &Host| host.repo.work_tree.join(".claude/worktrees/task");
        let navi_wt = navi.worktree(&place(&navi), "task");
        let navi_unit = navi.unit(&navi_wt);

        // a commit, a staged file and an untracked one in navi's worktree
        let commit = navi.commit_on("task", "c.txt", Some(&navi_wt));
        fs::write(navi_wt.work_tree.join("staged.txt"), "staged\n").unwrap();
        navi.git
            .ok(Some(&navi_wt), &["add", "staged.txt"], &Opts::default())
            .unwrap();
        fs::write(navi_wt.work_tree.join("draft.txt"), "one\ntwo\n").unwrap();
        let n1 = navi_unit.push_worktree(&hub);
        assert_eq!(n1.meta.branch.as_deref(), Some("refs/heads/task"));
        assert_eq!(
            n1.meta.refs,
            BTreeMap::from([("refs/heads/task".to_owned(), commit.clone())]),
            "its own branch and no other ref"
        );
        assert!(n1.meta.stash.is_empty() && n1.meta.config.is_empty());
        let chain = "refs/worktree/sync/navi";
        assert_eq!(
            navi.git.rev(&navi_wt, chain).unwrap().as_ref(),
            Some(&n1.commit)
        );
        assert_eq!(
            navi.git.rev(&navi.repo, chain).unwrap(),
            None,
            "the worktree's alone"
        );
        let on_hub: Vec<String> = navi
            .git
            .refs(
                &Repo {
                    git_dir: hub.clone(),
                    work_tree: hub.clone(),
                },
                "refs/",
            )
            .unwrap()
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(on_hub, ["refs/sync-tips/navi/head", "refs/sync/navi"]);

        // flat has no such worktree: one is made, filled and put on the branch
        let before: Vec<(String, String)> = flat.git.refs(&flat.repo, "refs/").unwrap();
        let site = Site {
            kind: UnitKind::Worktree,
            dir: place(&flat),
            scratch: dir.join("scratch-flat-task"),
            hidden_git: dir.join("unused"),
            refs: RefNames::worktree(),
        };
        let (flat_wt, was_there) = site.create_worktree(&flat.git).unwrap();
        assert!(!was_there);
        let flat_unit = flat.unit(&flat_wt);
        flat_unit.fetch_worktree(&hub);
        let r = create(
            &flat.git,
            &flat_wt,
            &flat_unit.scratch,
            &rules(),
            &site.refs,
            "flat",
            "navi",
            &n1.commit,
            UnitKind::Worktree,
            &[],
        )
        .unwrap();
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(
            flat.git.head_branch(&flat_wt).unwrap().as_deref(),
            Some("refs/heads/task")
        );
        assert_eq!(flat.tip("task"), Some(commit.clone()));
        assert_eq!(
            status(&flat.git, &flat_wt),
            status(&navi.git, &navi_wt),
            "git sees the same worktree on both hosts"
        );
        assert_eq!(status(&flat.git, &flat_wt), "A  staged.txt\n?? draft.txt");
        let listed = flat
            .git
            .ok(
                Some(&flat.repo),
                &["worktree", "list", "--porcelain"],
                &Opts::default(),
            )
            .unwrap()
            .text();
        assert!(
            listed.contains("branch refs/heads/task") && !listed.contains("prunable"),
            "{listed}"
        );
        // nothing else of flat's repository moved
        let after: Vec<(String, String)> = flat
            .git
            .refs(&flat.repo, "refs/")
            .unwrap()
            .into_iter()
            .map(|(name, sha)| {
                let sha = if name == "refs/heads/task" {
                    before
                        .iter()
                        .find(|(n, _)| n == &name)
                        .map_or(sha.clone(), |(_, old)| old.clone())
                } else {
                    sha
                };
                (name, sha)
            })
            .collect();
        assert_eq!(after, before);
        assert_eq!(
            flat.git.head_branch(&flat.repo).unwrap().as_deref(),
            Some("refs/heads/main")
        );
        assert_eq!(status(&flat.git, &flat.repo), "?? .claude/");

        // an edit comes back, a second one on both sides merges with markers
        fs::write(flat_wt.work_tree.join("draft.txt"), "one\ntwo\nthree\n").unwrap();
        flat_unit.push_worktree(&hub);
        let r = navi_unit.try_pull_worktree(&hub, "flat").unwrap();
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(
            fs::read_to_string(navi_wt.work_tree.join("draft.txt")).unwrap(),
            "one\ntwo\nthree\n"
        );
        fs::write(navi_wt.work_tree.join("draft.txt"), "navi\ntwo\nthree\n").unwrap();
        fs::write(flat_wt.work_tree.join("draft.txt"), "flat\ntwo\nthree\n").unwrap();
        navi_unit.push_worktree(&hub);
        let r = flat_unit.try_pull_worktree(&hub, "navi").unwrap();
        assert!(matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        assert_eq!(r.conflicts.len(), 1, "{r:?}");
        let text = fs::read_to_string(flat_wt.work_tree.join("draft.txt")).unwrap();
        assert!(
            marked(&text, &r.conflicts[0].ours, &r.conflicts[0].theirs),
            "{text}"
        );

        // the checkouts' own snapshots leave the worktrees' directories out
        for host in [&navi, &flat] {
            let snap = host.fresh();
            let tree = host.git.ls_tree(&host.repo, &snap.work).unwrap();
            assert!(
                tree.keys().all(|path| !path.starts_with(".claude")),
                "{:?}",
                tree.keys().collect::<Vec<_>>()
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A commit made in a worktree reaches the other host through both
    /// units, in either order: the repository's unit leaves the branch to
    /// the worktree there, the worktree's unit moves it with its files,
    /// and the two hosts end on one snapshot of each.
    #[test]
    fn a_commit_in_a_worktree_follows_through_both_units() {
        for worktree_first in [false, true] {
            let (dir, navi, flat) = two_hosts(&format!("wtboth{worktree_first}"), &["task"]);
            let hub = dir.join("hub.git");
            navi.git
                .ok(
                    None,
                    &["init", "-q", "--bare", &hub.to_string_lossy()],
                    &Opts::default(),
                )
                .unwrap();
            let place = |host: &Host| host.repo.work_tree.join(".claude/worktrees/task");
            let navi_wt = navi.worktree(&place(&navi), "task");
            let flat_wt = flat.worktree(&place(&flat), "task");
            let (navi_unit, flat_unit) = (navi.unit(&navi_wt), flat.unit(&flat_wt));
            navi_unit.push_worktree(&hub);
            flat_unit.try_pull_worktree(&hub, "navi").unwrap();
            flat_unit.push_worktree(&hub);
            navi_unit.try_pull_worktree(&hub, "flat").unwrap();
            let first = flat.tip("task").unwrap();

            let commit = navi.commit_on("task", "c.txt", Some(&navi_wt));
            navi.fresh();
            navi_unit.push_worktree(&hub);
            let follow = |worktree: bool| {
                if worktree {
                    let r = flat_unit.try_pull_worktree(&hub, "navi").unwrap();
                    assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
                    assert_eq!(flat.tip("task").as_deref(), Some(commit.as_str()));
                } else {
                    let before = flat.tip("task");
                    let r = flat.pull(&navi);
                    // NOTE: once the worktree's unit has moved the branch, flat's
                    // own snapshot says what navi's does: two such settle on the
                    // smaller id, which is either one
                    assert!(
                        matches!(r.outcome, Outcome::FastForward { .. } | Outcome::Ahead),
                        "{r:?}"
                    );
                    assert!(r.conflicts.is_empty() && r.diverged.is_empty(), "{r:?}");
                    assert_eq!(flat.tip("task"), before, "the worktree's to move");
                }
            };
            follow(worktree_first);
            follow(!worktree_first);
            assert_ne!(first, commit);
            assert_eq!(status(&flat.git, &flat_wt), "", "clean on the commit");
            assert!(flat_wt.work_tree.join("c.txt").is_file());
            navi.pull(&flat);
            assert_eq!(flat.fresh().commit, navi.fresh().commit);
            assert!(left_alone(&flat.scratch).is_empty());
            assert_eq!(
                flat_unit.take_worktree().commit,
                navi_unit.take_worktree().commit
            );
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    /// A worktree is not put on a branch another checkout of the
    /// repository has, nor on one that holds other commits here.
    #[test]
    fn a_worktree_unit_takes_no_branch_that_is_in_use_or_ahead_here() {
        let (dir, navi, flat) = two_hosts("wtbusy", &["task", "side"]);
        let hub = dir.join("hub.git");
        navi.git
            .ok(
                None,
                &["init", "-q", "--bare", &hub.to_string_lossy()],
                &Opts::default(),
            )
            .unwrap();
        let place =
            |host: &Host, name: &str| host.repo.work_tree.join(".claude/worktrees").join(name);
        let navi_wt = navi.worktree(&place(&navi, "task"), "task");
        let navi_unit = navi.unit(&navi_wt);
        navi.commit_on("task", "c.txt", Some(&navi_wt));
        let n1 = navi_unit.push_worktree(&hub);

        // flat's own checkout is on the branch
        flat.git
            .ok(
                Some(&flat.repo),
                &["symbolic-ref", "HEAD", "refs/heads/task"],
                &Opts::default(),
            )
            .unwrap();
        let site = Site {
            kind: UnitKind::Worktree,
            dir: place(&flat, "task"),
            scratch: dir.join("scratch-flat-task"),
            hidden_git: dir.join("unused"),
            refs: RefNames::worktree(),
        };
        let made = |site: &Site| -> Result<Report> {
            let (repo, _) = site.create_worktree(&flat.git)?;
            flat.unit(&repo).fetch_worktree(&hub);
            create(
                &flat.git,
                &repo,
                &site.scratch,
                &rules(),
                &site.refs,
                "flat",
                "navi",
                &n1.commit,
                UnitKind::Worktree,
                &[],
            )
        };
        let refused = format!("{:#}", made(&site).unwrap_err());
        assert!(
            refused.starts_with("navi switched to task, which ")
                && refused.ends_with(" has checked out here"),
            "{refused}"
        );
        site.discard_worktree();
        assert!(!site.dir.exists(), "the empty worktree is taken away again");

        // the branch free again, but with a commit of flat's own on it
        flat.git
            .ok(
                Some(&flat.repo),
                &["symbolic-ref", "HEAD", "refs/heads/main"],
                &Opts::default(),
            )
            .unwrap();
        let own = flat.commit_on("task", "f.txt", None);
        let refused = format!("{:#}", made(&site).unwrap_err());
        assert_eq!(
            refused,
            "task holds commits here that navi's worktree lacks"
        );
        assert_eq!(flat.tip("task"), Some(own));
        site.discard_worktree();

        // no checkout of the repository: nothing is made
        let nowhere = Site {
            dir: dir.join("absent/.claude/worktrees/task"),
            ..site.clone()
        };
        let refused = format!("{:#}", nowhere.create_worktree(&flat.git).unwrap_err());
        assert!(refused.starts_with("no checkout of "), "{refused}");
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A merge keeps to the rule; and two worktrees that commit apart on
    /// one branch each keep their own, the host that merged holding the
    /// other tip as diverged.
    #[test]
    fn a_merge_leaves_a_branch_under_a_worktree_alone() {
        let (dir, navi, flat) = two_hosts("heldmerge", &["task", "both"]);
        let first = flat.tip("task").unwrap();
        let flat_task = flat.worktree(&dir.join("flat-task"), "task");

        // navi moves the branch while files change on both hosts
        let theirs = navi.commit_on("task", "n.txt", None);
        fs::write(navi.repo.work_tree.join("n-file.txt"), "n").unwrap();
        navi.fresh();
        fs::write(flat.repo.work_tree.join("f-file.txt"), "f").unwrap();
        let r = flat.pull(&navi);
        let Outcome::Merged { commit } = &r.outcome else {
            panic!("{r:?}");
        };
        assert!(r.diverged.is_empty(), "{r:?}");
        assert_eq!(flat.tip("task").as_deref(), Some(first.as_str()));
        assert_eq!(status(&flat.git, &flat_task), "");
        let f1 = flat.fresh();
        assert_eq!(&f1.commit, commit, "the merge stands as it was minted");
        assert_eq!(f1.meta.refs["refs/heads/task"], theirs);
        let r = navi.pull(&flat);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(navi.tip("task"), Some(theirs));
        assert_eq!(navi.fresh().commit, f1.commit);

        // a worktree on each host, a commit in each before either hears of the other
        let navi_both = navi.worktree(&dir.join("navi-both"), "both");
        let flat_both = flat.worktree(&dir.join("flat-both"), "both");
        let n_own = navi.commit_on("both", "n-both.txt", Some(&navi_both));
        let f_own = flat.commit_on("both", "f-both.txt", Some(&flat_both));
        // NOTE: files change on both too: a merge that adds nothing to one
        // side's files is answered "ahead" there and mints no commit
        fs::write(navi.repo.work_tree.join("n-file.txt"), "n again").unwrap();
        navi.fresh();
        fs::write(flat.repo.work_tree.join("f-file.txt"), "f again").unwrap();
        let r = flat.pull(&navi);
        assert!(matches!(r.outcome, Outcome::Merged { .. }), "{r:?}");
        assert_eq!(r.diverged.len(), 1, "{r:?}");
        assert_eq!(flat.tip("both").as_deref(), Some(f_own.as_str()));
        let f2 = flat.fresh();
        let r = navi.pull(&flat);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(navi.tip("both").as_deref(), Some(n_own.as_str()));
        assert_eq!(navi.fresh().commit, f2.commit, "settled on flat's merge");
        assert_eq!(flat.fresh().commit, f2.commit);
        for (host, worktree) in [(&navi, &navi_both), (&flat, &flat_both)] {
            assert_eq!(status(&host.git, worktree), "");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    /// A branch deleted on another host stays under its worktree here and
    /// comes back there; a worktree that takes the other host's commits
    /// has its branch reported again.
    #[test]
    fn a_branch_deleted_elsewhere_stays_under_its_worktree_and_comes_back() {
        let (dir, navi, flat) = two_hosts("helddel", &["task"]);
        let first = flat.tip("task").unwrap();
        let flat_task = flat.worktree(&dir.join("flat-task"), "task");

        navi.git.delete_ref(&navi.repo, "refs/heads/task").unwrap();
        let n1 = navi.fresh();
        assert!(!n1.meta.refs.contains_key("refs/heads/task"));
        let r = flat.pull(&navi);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(flat.tip("task").as_deref(), Some(first.as_str()));
        let f1 = flat.fresh();
        assert_ne!(f1.commit, n1.commit, "it is alive here");
        assert_eq!(f1.meta.refs.get("refs/heads/task"), Some(&first));
        assert!(left_alone(&flat.scratch).is_empty());
        navi.pull(&flat);
        assert_eq!(navi.tip("task").as_deref(), Some(first.as_str()));

        // navi moves it; here it waits until the worktree holds navi's commit
        let theirs = navi.commit_on("task", "n.txt", None);
        let n2 = navi.fresh();
        flat.pull(&navi);
        assert_eq!(flat.tip("task").as_deref(), Some(first.as_str()));
        assert_eq!(flat.fresh().commit, n2.commit);
        // NOTE: what `git merge --ff-only` in the worktree does
        flat.git
            .update_ref(&flat.repo, "refs/heads/task", &theirs)
            .unwrap();
        flat.git
            .ok(
                Some(&flat_task),
                &["reset", "-q", "--hard"],
                &Opts::default(),
            )
            .unwrap();
        let own = flat.commit_on("task", "f.txt", Some(&flat_task));
        let f2 = flat.fresh();
        assert_eq!(f2.meta.refs["refs/heads/task"], own);
        assert!(left_alone(&flat.scratch).is_empty());
        navi.pull(&flat);
        assert_eq!(navi.tip("task"), Some(own));
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Another host's checkout switching to a branch a worktree has
    /// checked out here cannot be followed: the apply fails with the
    /// reason and writes nothing, and goes through once the worktree is
    /// gone.
    #[test]
    fn a_checkout_does_not_switch_to_a_branch_a_worktree_holds() {
        let (dir, navi, flat) = two_hosts("heldhead", &["task"]);
        let flat_task = flat.worktree(&dir.join("flat-task"), "task");
        navi.git
            .ok(
                Some(&navi.repo),
                &["symbolic-ref", "HEAD", "refs/heads/task"],
                &Opts::default(),
            )
            .unwrap();
        fs::write(navi.repo.work_tree.join("n.txt"), "n").unwrap();
        let n1 = navi.fresh();
        assert_eq!(n1.meta.branch.as_deref(), Some("refs/heads/task"));
        let before = flat.fresh().commit;

        let refused = format!("{:#}", flat.try_pull(&navi).unwrap_err());
        assert!(
            refused.starts_with("navi switched to task, which the worktree ")
                && refused.contains("flat-task"),
            "{refused}"
        );
        assert_eq!(
            flat.git.head_branch(&flat.repo).unwrap().as_deref(),
            Some("refs/heads/main")
        );
        assert!(!flat.repo.work_tree.join("n.txt").exists());
        assert_eq!(flat.fresh().commit, before);

        flat.remove_worktree(&flat_task);
        let r = flat.pull(&navi);
        assert!(matches!(r.outcome, Outcome::FastForward { .. }), "{r:?}");
        assert_eq!(
            flat.git.head_branch(&flat.repo).unwrap().as_deref(),
            Some("refs/heads/task")
        );
        assert!(flat.repo.work_tree.join("n.txt").is_file());
        fs::remove_dir_all(&dir).unwrap();
    }
}
