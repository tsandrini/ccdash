//! Workspaces: the top-level directories the projects live in, the scope of
//! history and analytics queries, and (H9, `meta/plans/ccdash-hub/h9.md`) the
//! workspace sync that keeps every unit of the workspace root in step
//! across machines through bare repositories on the hub. This file holds
//! what hub, collector and panel share: the configuration, the unit
//! identities and the wire types.

pub mod git;
pub mod remotes;
pub mod snapshot;
pub mod units;

use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard},
};

use serde::{Deserialize, Serialize};

use crate::TS;

/// The length of a Windows path's root: `C:\` or `C:/`, or a share's
/// `\\server\share\` (either separator); none for any other path.
pub fn windows_root(path: &str) -> Option<usize> {
    let b = path.as_bytes();
    let sep = |c: &u8| matches!(c, b'\\' | b'/');
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && sep(&b[2]) {
        return Some(3);
    }
    if !(b.len() >= 2 && sep(&b[0]) && sep(&b[1])) {
        return None;
    }
    // NOTE: past the server and the share
    let mut end = 2;
    for _ in 0..2 {
        match b[end..].iter().position(sep) {
            Some(i) => end += i + 1,
            None => return Some(b.len()),
        }
    }
    Some(end)
}

/// Whether `path` is a Windows path: `C:\…`, `C:/…`, `\\server\…` or
/// `//server/…`.
pub fn windows_path(path: &str) -> bool {
    windows_root(path).is_some()
}

/// `path` with `/` separators when it is a Windows path, so a hub on Linux
/// and a collector on Windows match the same way; any other path unchanged.
pub fn slashed(path: &str) -> Cow<'_, str> {
    if path.contains('\\') && windows_path(path) {
        Cow::Owned(path.replace('\\', "/"))
    } else {
        Cow::Borrowed(path)
    }
}

/// `path` as directories and cwds compare: a Windows path with `/`
/// separators and in lower case (any letter: Windows ignores case for
/// `Účty` too); any other path unchanged.
pub fn path_key(path: &str) -> Cow<'_, str> {
    if windows_path(path) {
        Cow::Owned(path.chars().flat_map(key_char).collect())
    } else {
        Cow::Borrowed(path)
    }
}

/// `name`, a component, as it stands in keys under the directory of the key
/// `dir`: a Windows directory's are in lower case.
fn path_key_like<'a>(name: &'a str, dir: &str) -> Cow<'a, str> {
    if windows_path(dir) {
        Cow::Owned(name.chars().flat_map(key_char).collect())
    } else {
        Cow::Borrowed(name)
    }
}

/// A character of a Windows path's key: one by one, as `str::to_lowercase`
/// would read a final sigma by what follows it.
fn key_char(c: char) -> std::char::ToLowercase {
    if c == '\\' { '/' } else { c }.to_lowercase()
}

/// What follows the start of `path` whose [`path_key`] is `key_len` bytes
/// long; a letter's lower case may be longer or shorter than it.
pub fn after_key(path: &str, key_len: usize) -> Option<&str> {
    if !windows_path(path) {
        return path.get(key_len..);
    }
    let mut len = 0;
    for (at, c) in path.char_indices() {
        if len >= key_len {
            return (len == key_len).then(|| &path[at..]);
        }
        len += key_char(c).map(char::len_utf8).sum::<usize>();
    }
    (len == key_len).then_some("")
}

/// The workspaces the hub keeps (`hub::workspaces`), each by its
/// identifier, and the directory each has on each machine. A directory is a
/// workspace's where a record says so ([`Held`]) and nowhere else: the same
/// path on another machine may be anything. Clones share one table: the
/// hub's holders all see a workspace made or a directory recorded. A
/// machine's own table (from a hub's welcome) names no machine: it is all
/// about that one.
///
/// What looks a workspace up by its identifier (`names`, `dir_on`,
/// `of_host`, …) knows the active ones; what places a path (`locate`,
/// `below`, …) knows the archived ones too, and what a deleted one left
/// ([`Reach`]), so that a private project's sessions stay the project's.
#[derive(Debug, Clone, Default)]
pub struct Workspaces {
    table: Arc<RwLock<Table>>,
}

#[derive(Debug, Default)]
struct Table {
    /// As the hub keeps them, in their order.
    kept: Vec<Kept>,
    /// Where each machine has its home and its root.
    places: BTreeMap<String, Place>,
    /// Every directory they have or had, worked out of `kept`.
    dirs: Vec<Dir>,
}

/// How far a workspace still counts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Reach {
    /// Offered, searched, served to the machines.
    #[default]
    Active,
    /// Put away: found by a path, by nothing else.
    Archived,
    /// Deleted: these projects of it were private, and paths in them still
    /// lead to it, so they stay out of sight.
    Trace(BTreeSet<String>),
}

/// A workspace as the hub keeps it, for [`Workspaces::set`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Kept {
    /// Its identifier: what everything holds it by. It never changes.
    pub id: String,
    /// What it is called; any text.
    pub name: String,
    /// Where a machine without a record is looked at first, as an entry:
    /// `~/…` under its home, a relative path under its workspace root, or a
    /// path of its own.
    pub usual: String,
    pub reach: Reach,
    /// The directories it has, and those it had.
    pub dirs: Vec<Held>,
    /// The machines it is left out on, as the owner said.
    pub left_out: Vec<String>,
}

impl Kept {
    /// An active workspace called by its identifier, in `dirs`.
    pub fn active(id: &str, usual: &str, dirs: Vec<Held>) -> Self {
        Self {
            id: id.to_owned(),
            name: id.to_owned(),
            usual: usual.to_owned(),
            dirs,
            ..Self::default()
        }
    }
}

/// A directory recorded as a workspace's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Held {
    /// The machine it is on; none in a machine's own table.
    pub host: Option<String>,
    pub path: String,
    /// Where `path` leads when a part of it is a symbolic link: Claude Code
    /// names the directory a session runs in by this one.
    pub real: Option<String>,
    /// From when (ms). What ran there before is the workspace's too, unless
    /// the directory was another's then.
    pub since: i64,
    /// Until when (ms); none for the directory it has now.
    pub until: Option<i64>,
}

impl Held {
    /// The directory `path` of `host`, from the start and still.
    pub fn on(host: &str, path: &str) -> Self {
        Self {
            host: Some(host.to_owned()),
            path: path.to_owned(),
            ..Self::default()
        }
    }
}

/// A workspace as it is named to people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorkspaceLabel {
    /// Its identifier.
    pub id: String,
    /// What it is called.
    pub name: String,
}

/// A directory as it is written, on whatever machine.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    /// A path of its own.
    Path(String),
    /// What follows `~/`: under each machine's home.
    Home(String),
    /// A relative path: under each machine's workspace root.
    Root(String),
}

impl Entry {
    /// An entry as written, or why it names no directory.
    fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix("~/") {
            return below(rest).map(Self::Home);
        }
        // NOTE: a share is written as Windows writes it (`\\nas\x`): a POSIX `//x` is `/x`
        if text.starts_with("//") {
            let path = format!("/{}", text.trim_start_matches('/'));
            return Ok(Self::Path(trimmed(&path).to_owned()));
        }
        if text.starts_with('/') || windows_path(text) {
            return Ok(Self::Path(trimmed(&slashed(text)).to_owned()));
        }
        below(text).map(Self::Root)
    }

    /// The last component: what a workspace there is called unless it is
    /// given a name.
    fn name(&self) -> String {
        let (Self::Path(path) | Self::Home(path) | Self::Root(path)) = self;
        Path::new(path)
            .file_name()
            .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned())
    }

    /// The entry as it is written and kept.
    fn text(&self) -> String {
        match self {
            Self::Path(path) | Self::Root(path) => path.clone(),
            Self::Home(rest) => format!("~/{rest}"),
        }
    }

    /// The directory it is on a machine that keeps its own at `place`.
    fn under(&self, place: &Place) -> Option<String> {
        match self {
            Self::Path(path) => Some(path.clone()),
            Self::Home(rest) => Some(join(&Place::base(place.home.as_deref())?, rest)),
            Self::Root(rest) => Some(join(&Place::base(place.root.as_deref())?, rest)),
        }
    }
}

/// A path below a home or a root, with `/` separators; refused when it is
/// empty or leaves the directory it is under.
fn below(text: &str) -> Result<String, String> {
    let parts: Vec<&str> = text
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if parts.is_empty() {
        return Err(format!("{text:?} names no directory"));
    }
    if parts.contains(&"..") || text.starts_with('~') {
        return Err(format!(
            "{text:?} is neither a path, a path under `~/`, nor one below a machine's root"
        ));
    }
    Ok(parts.join("/"))
}

/// Where a machine has its user's home, for the `~/…` entries, and its
/// workspace root (`[workspace] root`), for the relative ones, as its
/// collector says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(default)]
pub struct Place {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub home: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub root: Option<String>,
}

impl Place {
    /// `text` as a directory entries resolve under: an absolute path with
    /// `/` separators; none otherwise.
    fn base(text: Option<&str>) -> Option<String> {
        let text = text?.trim();
        (text.starts_with('/') || windows_path(text)).then(|| trimmed(&slashed(text)).to_owned())
    }
}

/// One directory, with its [`path_key`] worked out once.
#[derive(Debug, Clone)]
struct Dir {
    /// Its workspace's identifier.
    id: String,
    dir: String,
    key: String,
    /// The machine it is on; none for every machine.
    host: Option<String>,
    /// It is where the recorded one leads ([`Held::real`]).
    real: bool,
    since: i64,
    until: Option<i64>,
    reach: Reach,
}

impl Dir {
    fn new(of: &Kept, held: &Held, path: &str, real: bool) -> Self {
        let dir = trimmed(&slashed(path)).to_owned();
        Self {
            id: of.id.clone(),
            key: path_key(&dir).into_owned(),
            dir,
            host: held.host.clone(),
            real,
            since: held.since,
            until: held.until,
            reach: of.reach.clone(),
        }
    }

    fn trace(&self) -> bool {
        matches!(self.reach, Reach::Trace(_))
    }

    /// Whether the workspace has it now; what a deleted one left goes on.
    fn current(&self) -> bool {
        self.until.is_none() || self.trace()
    }

    /// Whether the path of the key `key` leads here: it is this directory
    /// or below it, and for a trace in one of its projects.
    fn holds(&self, key: &str) -> bool {
        within(key, &self.key)
            && match &self.reach {
                Reach::Active | Reach::Archived => true,
                Reach::Trace(projects) => {
                    let rest = key[self.key.len()..].trim_start_matches('/');
                    let project = rest.split('/').next().unwrap_or_default();
                    projects
                        .iter()
                        .any(|p| path_key_like(p, &self.key) == project)
                }
            }
    }

    fn on(&self, host: &str) -> bool {
        self.host.as_deref().is_none_or(|own| own == host)
    }

    /// How well it explains what ran in it at `at`, the higher the better:
    /// it was the workspace's then, it became one's later, or it is what a
    /// deleted one left. None when it was none's any more.
    fn at(&self, at: i64) -> Option<u8> {
        match self.until {
            Some(until) if until <= at => self.trace().then_some(0),
            _ if self.since > at => Some(1),
            _ => Some(2),
        }
    }
}

impl Table {
    /// Works out every directory again from what is kept.
    fn resolve(&mut self) {
        self.dirs = self
            .kept
            .iter()
            .flat_map(|of| of.dirs.iter().map(move |held| (of, held)))
            .flat_map(|(of, held)| {
                let own = Dir::new(of, held, &held.path, false);
                let real = held.real.as_ref().map(|to| Dir::new(of, held, to, true));
                let real = real.filter(|real| real.key != own.key);
                std::iter::once(own).chain(real)
            })
            .collect();
    }

    /// The directory of `host` that `cwd` lies in now.
    fn matching(&self, host: &str, cwd: &str) -> Option<&Dir> {
        let key = path_key(trimmed(&slashed(cwd))).into_owned();
        self.dirs
            .iter()
            .filter(|d| d.current() && d.on(host) && d.holds(&key))
            .max_by_key(|d| (d.key.len(), !d.trace()))
    }

    /// The directory that `cwd` lay in on `host` at `at`. A transcript may
    /// have been brought by a machine it did not run on, so a directory of
    /// another machine counts as well, unless `host` has a place of its own
    /// at that very path: there it is known to be none.
    fn matching_at(&self, host: &str, cwd: &str, at: i64) -> Option<&Dir> {
        let key = path_key(trimmed(&slashed(cwd))).into_owned();
        let best = |own: bool| {
            self.dirs
                .iter()
                .filter(|d| d.holds(&key) && (d.on(host) || (!own && !self.usual_at(host, d))))
                .filter_map(|d| Some((d.at(at)?, d)))
                .max_by_key(|(fits, d)| (*fits, d.key.len(), std::cmp::Reverse(d.since)))
                .map(|(_, d)| d)
        };
        best(true).or_else(|| best(false))
    }

    /// Whether `dir`, another machine's, is where `host` would have the
    /// same workspace.
    fn usual_at(&self, host: &str, dir: &Dir) -> bool {
        self.kept
            .iter()
            .filter(|k| k.id == dir.id)
            .any(|k| self.usual_on(host, k).is_some_and(|key| key == dir.key))
    }

    /// The key of the usual place of `of` on `host`.
    fn usual_on(&self, host: &str, of: &Kept) -> Option<String> {
        let there = Entry::parse(&of.usual).ok()?.under(self.places.get(host)?);
        there.map(|dir| path_key(&dir).into_owned())
    }

    /// The directories the active workspace `id` has now.
    fn named<'a, 'n>(&'a self, id: &'n str) -> impl Iterator<Item = &'a Dir> + use<'a, 'n> {
        self.dirs
            .iter()
            .filter(move |d| d.reach == Reach::Active && d.until.is_none() && !d.real && d.id == id)
    }

    fn dir_on(&self, host: &str, id: &str) -> Option<&Dir> {
        self.named(id).find(|d| d.on(host))
    }
}

/// Where a path sits in its workspace, whatever machine it is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Below {
    pub workspace: String,
    /// The path below the workspace's directory, `/` separated; empty for
    /// the directory itself.
    pub rest: String,
    /// A Windows path: its letters' case does not count.
    folds: bool,
}

impl Below {
    /// Whether this is `held` or below it, in the same workspace: the same
    /// place on two machines that keep the workspace under other paths.
    /// Case counts only when both are on a file system where it does.
    pub fn within(&self, held: &Self) -> bool {
        if self.workspace != held.workspace {
            return false;
        }
        let under = |rest: &str, held: &str| {
            held.is_empty()
                || rest == held
                || rest
                    .strip_prefix(held)
                    .is_some_and(|more| more.starts_with('/'))
        };
        if self.folds || held.folds {
            under(&self.rest.to_lowercase(), &held.rest.to_lowercase())
        } else {
            under(&self.rest, &held.rest)
        }
    }
}

/// What follows the directory `found` in `cwd`, without its leading slash.
fn rest_below<'a>(cwd: &'a str, found: &Dir) -> &'a str {
    after_key(trimmed(cwd), found.key.len())
        .unwrap_or("")
        .trim_start_matches('/')
}

/// The workspace of `found` and the project `cwd` lies in: the first path
/// component below the directory (a repo clone), none at the directory
/// itself.
fn placed(cwd: &str, found: &Dir) -> (String, Option<String>) {
    // NOTE: a worktree stands for its repository, the workspace root's own too
    let cwd = crate::worktrees::base_path(&slashed(cwd));
    // NOTE: cut from the cwd itself, so the project keeps its case
    let project = rest_below(&cwd, found)
        .split('/')
        .next()
        .filter(|p| !p.is_empty())
        .map(str::to_owned);
    (found.id.clone(), project)
}

impl Workspaces {
    /// One machine's table: active workspaces in `dirs`, each named by the
    /// last component of its directory, `~/` being `home` (tests, the
    /// demo). One that names no directory is left out, with a warning.
    pub fn new(dirs: &[String], home: &str) -> Self {
        let place = Place {
            home: Some(home.to_owned()),
            root: None,
        };
        let kept: Vec<Kept> = dirs
            .iter()
            .filter_map(|text| {
                let entry = Entry::parse(text)
                    .inspect_err(|e| tracing::warn!("workspaces: {e}, left out"))
                    .ok()?;
                let held = Held {
                    path: entry.under(&place)?,
                    ..Held::default()
                };
                Some(Kept::active(&entry.name(), &entry.text(), vec![held]))
            })
            .collect();
        let workspaces = Self::default();
        workspaces.set(&kept);
        workspaces
    }

    /// Takes `kept` as the workspaces there are, in their order, for every
    /// holder of the table; true when something is other than before. Where
    /// the machines have their homes stays known.
    pub fn set(&self, kept: &[Kept]) -> bool {
        let mut table = self.write();
        if table.kept == kept {
            return false;
        }
        table.kept = kept.to_vec();
        table.resolve();
        true
    }

    fn read(&self) -> RwLockReadGuard<'_, Table> {
        self.table.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, Table> {
        self.table.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// Says where `host` has its home and its root.
    pub fn place(&self, host: &str, place: Place) {
        self.write().places.insert(host.to_owned(), place);
    }

    /// Forgets where `host` has its home and its root.
    pub fn displace(&self, host: &str) {
        self.write().places.remove(host);
    }

    /// Why nothing of ccdash's reaches `path` on `host`, for an error: it
    /// lies in no workspace, in one that is archived, or in a directory
    /// that may be one and nobody said so yet.
    pub fn outside(&self, host: &str, path: &str) -> String {
        let table = self.read();
        let kept = |id: &str| table.kept.iter().find(|k| k.id == id);
        if let Some(found) = table.matching(host, path)
            && found.reach == Reach::Archived
        {
            let name = kept(&found.id).map_or(&*found.id, |k| &k.name);
            return archived(name);
        }
        let key = path_key(trimmed(&slashed(path))).into_owned();
        let asked = table.kept.iter().find(|k| {
            k.reach == Reach::Active
                && !k.left_out.iter().any(|h| h == host)
                && table.dir_on(host, &k.id).is_none()
                && table.usual_on(host, k).is_some_and(|at| within(&key, &at))
        });
        if let Some(of) = asked {
            return format!(
                "{path} is not known to be the workspace {} on {host}: the user says in ccdash \
                whether it is (Workspaces › {})",
                of.name, of.name
            );
        }
        if table
            .kept
            .iter()
            .any(|k| !matches!(k.reach, Reach::Trace(_)))
        {
            format!("{path} is outside every ccdash workspace")
        } else {
            format!(
                "{path} is outside every ccdash workspace: the hub has none yet. The user makes \
                one in ccdash (Workspaces › New workspace)"
            )
        }
    }

    /// Whether `id` is an active workspace: neither archived nor what a
    /// deleted one left.
    pub fn is_active(&self, id: &str) -> bool {
        let table = self.read();
        let mut kept = table.kept.iter();
        kept.any(|k| k.id == id && k.reach == Reach::Active)
    }

    /// Whether `id` is an archived workspace.
    pub fn is_archived(&self, id: &str) -> bool {
        let table = self.read();
        let mut kept = table.kept.iter();
        kept.any(|k| k.id == id && k.reach == Reach::Archived)
    }

    /// The identifiers of the active and the archived workspaces, in their
    /// order: every one a token's limit may hold.
    pub fn kept_names(&self) -> Vec<String> {
        let table = self.read();
        let kept = table.kept.iter();
        kept.filter(|k| !matches!(k.reach, Reach::Trace(_)))
            .map(|k| k.id.clone())
            .collect()
    }

    /// The identifiers of the active workspaces, in their order, one no
    /// machine has a directory of included.
    pub fn names(&self) -> Vec<String> {
        self.labels().into_iter().map(|label| label.id).collect()
    }

    /// The active workspaces with what they are called, in their order.
    pub fn labels(&self) -> Vec<WorkspaceLabel> {
        let table = self.read();
        let kept = table.kept.iter();
        kept.filter(|k| k.reach == Reach::Active)
            .map(|k| WorkspaceLabel {
                id: k.id.clone(),
                name: k.name.clone(),
            })
            .collect()
    }

    /// The directories the active workspaces have now, on every machine.
    pub fn entries(&self) -> Vec<crate::protocol::WorkspaceDir> {
        self.served(|_| true)
    }

    /// `host`'s directories, each with its workspace.
    pub fn of_host(&self, host: &str) -> Vec<crate::protocol::WorkspaceDir> {
        self.served(|dir| dir.on(host))
    }

    fn served(&self, serves: impl Fn(&Dir) -> bool) -> Vec<crate::protocol::WorkspaceDir> {
        let table = self.read();
        let own = |d: &&Dir| d.reach == Reach::Active && d.until.is_none() && !d.real && serves(d);
        let leads = |d: &Dir| {
            let mut all = table.dirs.iter();
            all.find(|r| r.real && r.until.is_none() && r.id == d.id && r.host == d.host)
        };
        let dirs = table.dirs.iter().filter(own);
        dirs.map(|d| crate::protocol::WorkspaceDir {
            name: d.id.clone(),
            dir: d.dir.clone(),
            real: leads(d).map(|r| r.dir.clone()),
        })
        .collect()
    }

    /// Rebuilt from what a hub sent.
    pub fn from_entries(entries: &[crate::protocol::WorkspaceDir]) -> Self {
        let kept: Vec<Kept> = entries
            .iter()
            .map(|e| {
                let held = Held {
                    path: e.dir.clone(),
                    real: e.real.clone(),
                    ..Held::default()
                };
                Kept::active(&e.name, &e.dir, vec![held])
            })
            .collect();
        let workspaces = Self::default();
        workspaces.set(&kept);
        workspaces
    }

    /// The first directory of `id`: a machine's own table has one.
    pub fn dir(&self, id: &str) -> Option<String> {
        self.read().named(id).next().map(|d| d.dir.clone())
    }

    /// `host`'s directory of the workspace `id`.
    pub fn dir_on(&self, host: &str, id: &str) -> Option<String> {
        self.read().dir_on(host, id).map(|d| d.dir.clone())
    }

    /// Where on `to` the work goes on that was done in `cwd` on `from` at
    /// `at`: the same place below `to`'s directory of the workspace. `cwd`
    /// itself when `to` has no directory of it; none outside every
    /// workspace.
    pub fn on(&self, (from, cwd): (&str, &str), at: i64, to: &str) -> Option<String> {
        let table = self.read();
        let found = table.matching_at(from, cwd, at)?;
        if found.current() && found.on(to) {
            return Some(cwd.to_owned());
        }
        let path = slashed(cwd);
        Some(match table.dir_on(to, &found.id) {
            Some(there) => match rest_below(&path, found) {
                "" => there.dir.clone(),
                rest => join(&there.dir, rest),
            },
            None => cwd.to_owned(),
        })
    }

    /// Where `path` on `host` sits in its workspace; none outside every
    /// workspace.
    pub fn below(&self, host: &str, path: &str) -> Option<Below> {
        let table = self.read();
        let found = table.matching(host, path)?;
        let folds = windows_path(path);
        let path = slashed(path);
        let rest = rest_below(&path, found).trim_end_matches('/').to_owned();
        Some(Below {
            workspace: found.id.clone(),
            rest,
            folds,
        })
    }

    /// `path` on `host` as a path below that machine's workspace root
    /// (`[workspace] root`), `/` separated: how the workspace sync names
    /// a unit there. None outside the root, or for a machine without one.
    pub fn below_root(&self, host: &str, path: &str) -> Option<String> {
        let table = self.read();
        let root = Place::base(table.places.get(host)?.root.as_deref())?;
        let path = slashed(path);
        let path = trimmed(&path);
        let root_key = path_key(&root);
        if !within(&path_key(path), &root_key) {
            return None;
        }
        let rest = after_key(path, root_key.len())?.trim_matches('/');
        (!rest.is_empty()).then(|| rest.to_owned())
    }

    /// The home of `host`'s user, `/` separated; none for a machine that
    /// did not say.
    pub fn home_on(&self, host: &str) -> Option<String> {
        Place::base(self.read().places.get(host)?.home.as_deref())
    }

    /// The directory of a workspace that holds `cwd` on `host`.
    pub fn dir_of(&self, host: &str, cwd: &str) -> Option<String> {
        self.read().matching(host, cwd).map(|d| d.dir.clone())
    }

    /// Where the workspace sync's `unit` sits (a path below a machine's
    /// workspace root, `/` separated): its workspace and project, as
    /// [`Self::locate`] gives them for the unit's directory on the machines
    /// that say where their root is. None when no machine places it in a
    /// workspace, or when two of them place it in different ones.
    pub fn locate_unit(&self, unit: &str) -> Option<(String, Option<String>)> {
        let dirs: Vec<(String, String)> = {
            let table = self.read();
            let places = table.places.iter();
            places
                .filter_map(|(host, p)| Some((host.clone(), Place::base(p.root.as_deref())?)))
                .map(|(host, root)| (host, join(&root, unit)))
                .collect()
        };
        let mut found = None;
        for (host, dir) in dirs {
            let Some(placed) = self.locate(&host, &dir) else {
                continue;
            };
            if found.as_ref().is_some_and(|known| *known != placed) {
                return None;
            }
            found = Some(placed);
        }
        found
    }

    /// The workspace that holds `cwd` on `host` now, and the project in it:
    /// the first path component below the workspace's directory (a repo
    /// clone), none at the directory itself.
    pub fn locate(&self, host: &str, cwd: &str) -> Option<(String, Option<String>)> {
        let table = self.read();
        table.matching(host, cwd).map(|found| placed(cwd, found))
    }

    /// [`Self::locate`] for what ran in `cwd` on `host` at `at` and has no
    /// record of its own: by the directories the workspaces had then.
    pub fn locate_at(&self, host: &str, cwd: &str, at: i64) -> Option<(String, Option<String>)> {
        let table = self.read();
        table
            .matching_at(host, cwd, at)
            .map(|found| placed(cwd, found))
    }
}

/// What a session in the archived workspace called `name` is told.
fn archived(name: &str) -> String {
    format!(
        "the workspace {name} is archived in ccdash: its notes rest, and nothing is written to \
        it. The user can restore it (Workspaces)"
    )
}

/// Whether the directory `path` is called `name`, as its file system
/// compares names: a Windows one does not tell letters by their case.
///
/// # Examples
///
/// ```
/// # use ccdash_core::workspace::is_called;
/// assert!(is_called("/home/me/code/acme/", "acme"));
/// assert!(is_called(r"C:\code\Acme", "acme"));
/// assert!(!is_called("/home/me/code/Acme", "acme"));
/// ```
pub fn is_called(path: &str, name: &str) -> bool {
    let key = path_key(path);
    let last = key.trim_end_matches('/').rsplit('/').next();
    last == Some(path_key_like(name, path).as_ref())
}

/// `text` as a workspace's directory is kept, and what the workspace is
/// identified by: the directory's own name (its last component).
///
/// # Errors
///
/// Why `text` names no directory.
pub fn named_dir(text: &str) -> Result<(String, String), String> {
    let entry = Entry::parse(text)?;
    Ok((entry.name(), entry.text()))
}

/// How a directory stands to that of a workspace there is, by its
/// identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clash {
    /// It is that workspace's own.
    Same(String),
    /// It lies in that workspace.
    Inside(String),
    /// That workspace lies in it.
    Around(String),
}

impl Workspaces {
    /// The directory `typed` on `host` as an entry that means the same on
    /// the other machines: one under the machine's home is `~/…` there too.
    ///
    /// # Errors
    ///
    /// Why it is no directory a workspace can have: no path, the home
    /// itself, the root of a file system.
    pub fn entry_on(&self, host: &str, typed: &str) -> Result<String, String> {
        let typed = typed.trim();
        if matches!(typed, "~" | "~/") {
            return Err("the home directory itself is no workspace: name one in it".into());
        }
        let entry = Entry::parse(typed)?;
        let Entry::Path(path) = &entry else {
            return Ok(entry.text());
        };
        if path == "/" || windows_root(path).is_some_and(|root| root >= path.len()) {
            return Err(format!(
                "{typed:?} is a whole file system: name a directory in it"
            ));
        }
        let Some(home) = self.home_on(host) else {
            return Ok(entry.text());
        };
        let (key, home_key) = (path_key(path), path_key(&home));
        if within(&home_key, &key) {
            return Err(format!(
                "{typed:?} holds the whole home directory: name one in it"
            ));
        }
        if !within(&key, &home_key) {
            return Ok(entry.text());
        }
        let rest = after_key(path, home_key.len()).unwrap_or_default();
        Ok(Entry::Home(rest.trim_matches('/').to_owned()).text())
    }

    /// Where `typed` is on `host` when it is a directory to look around in,
    /// the ones no workspace can have ([`Self::entry_on`]) included: the
    /// home and the root of a file system.
    pub fn browse_on(&self, host: &str, typed: &str) -> Option<String> {
        let typed = typed.trim();
        if matches!(typed, "~" | "~/") {
            return self.home_on(host);
        }
        match Entry::parse(typed) {
            Ok(Entry::Path(path)) => Some(path),
            _ => self.resolve_on(host, typed),
        }
    }

    /// The directory the entry `dir` is on `host`; none for a machine that
    /// did not say where its home, or its workspace root, is.
    pub fn resolve_on(&self, host: &str, dir: &str) -> Option<String> {
        let entry = Entry::parse(dir).ok()?;
        match self.read().places.get(host) {
            Some(place) => entry.under(place),
            None => entry.under(&Place::default()),
        }
    }

    /// The workspace, active or archived, that stands in the way of one in
    /// the directory `path` of `host`, which leads to `real`; `own` is left
    /// out: the one that is to have it. A workspace neither lies in another
    /// nor holds one, on any one machine.
    pub fn clash(
        &self,
        host: &str,
        path: &str,
        real: Option<&str>,
        own: Option<&str>,
    ) -> Option<Clash> {
        let table = self.read();
        let keys: Vec<String> = std::iter::once(path)
            .chain(real)
            .map(|p| path_key(trimmed(&slashed(p))).into_owned())
            .collect();
        let others = |d: &&Dir| d.on(host) && d.until.is_none() && !d.trace();
        table
            .dirs
            .iter()
            .filter(others)
            .filter(|d| Some(d.id.as_str()) != own)
            .find_map(|d| {
                keys.iter().find_map(|key| {
                    if *key == d.key {
                        Some(Clash::Same(d.id.clone()))
                    } else if within(key, &d.key) {
                        Some(Clash::Inside(d.id.clone()))
                    } else if within(&d.key, key) {
                        Some(Clash::Around(d.id.clone()))
                    } else {
                        None
                    }
                })
            })
    }

    /// What the workspace `id` is called, active or archived; `id` itself
    /// for one the table does not have.
    pub fn name_of(&self, id: &str) -> String {
        let table = self.read();
        let mut kept = table.kept.iter();
        kept.find(|k| k.id == id && !matches!(k.reach, Reach::Trace(_)))
            .map_or_else(|| id.to_owned(), |k| k.name.clone())
    }
}

/// `name` under the workspace directory `dir`, whose root keeps its own
/// slash (`C:/`, `/`).
pub fn join(dir: &str, name: &str) -> String {
    format!("{}/{name}", dir.trim_end_matches('/'))
}

/// Whether `cwd` is `dir` or below it; a root (`/`, `c:/`) ends in `/`.
pub fn within(cwd: &str, dir: &str) -> bool {
    cwd == dir
        || cwd
            .strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/') || dir.ends_with('/'))
}

/// `path` without trailing slashes; a root keeps its own (`/`, `C:/`).
pub fn trimmed(path: &str) -> &str {
    let rest = path.trim_end_matches('/');
    if rest.is_empty() && !path.is_empty() {
        "/"
    } else if windows_root(path) == Some(3) && rest.len() == 2 {
        &path[..3]
    } else {
        rest
    }
}

/// What a history or analytics query covers.
#[derive(Debug, Clone)]
pub struct Scope {
    pub since: i64,
    pub until: i64,
    pub now: i64,
    /// Workspaces, by identifier: the sessions recorded in one of them.
    /// None covers everything, sessions outside every workspace included.
    pub workspaces: Option<Vec<String>>,
    /// The sessions of these machines only, by name; None covers every host.
    pub hosts: Option<Vec<String>>,
}

impl Scope {
    /// Whether what ran on `host` and is recorded in `workspace` is in
    /// scope.
    pub fn covers(&self, host: &str, workspace: Option<&str>) -> bool {
        self.hosts
            .as_ref()
            .is_none_or(|all| all.iter().any(|h| h == host))
            && self
                .workspaces
                .as_ref()
                .is_none_or(|all| workspace.is_some_and(|ws| all.iter().any(|w| w == ws)))
    }

    /// The workspaces for [`IN_SCOPE`]'s `:workspaces`.
    pub fn workspaces_param(&self) -> Option<String> {
        self.workspaces.as_deref().map(workspaces_param)
    }

    /// The machines for [`IN_SCOPE`]'s `:hosts`: a JSON list.
    pub fn hosts_param(&self) -> Option<String> {
        self.hosts
            .as_deref()
            .map(|all| serde_json::json!(all).to_string())
    }
}

/// Workspaces for [`IN_SCOPE`]'s `:workspaces`: a JSON list.
pub fn workspaces_param(workspaces: &[String]) -> String {
    serde_json::json!(workspaces).to_string()
}

/// SQL condition on a `sessions` row aliased `x`, bound to `:workspaces`
/// ([`Scope::workspaces_param`]) and `:hosts` ([`Scope::hosts_param`]): the
/// workspace it is recorded in, wherever that one's directory is now.
pub const IN_SCOPE: &str = "((:hosts IS NULL OR x.machine_id IN (SELECT id FROM machines
        WHERE name IN (SELECT value FROM json_each(:hosts))))
    AND (:workspaces IS NULL OR x.workspace_id IN (SELECT id FROM workspaces
        WHERE identifier IN (SELECT value FROM json_each(:workspaces)))))";

/// A host's chain of snapshots in a unit's repository on the hub:
/// `<prefix>/<host>`, written only by that host. A unit's repository on a
/// machine uses the same names for this and the three below unless it
/// names its refs otherwise (`units::RefNames`).
pub const SYNC_REFS: &str = "refs/sync";
/// Branch tips, tags and stashes of a host, mirrored so their objects
/// travel with the snapshot (`<prefix>/<host>/heads/*`, `tags/*`,
/// `stash/<n>`).
pub const TIPS_REFS: &str = "refs/sync-tips";
/// A branch moved on both sides since the base: the remote tip is kept
/// here (`<prefix>/<host>/<branch>`) for the owner to merge by hand.
pub const DIVERGED_REFS: &str = "refs/sync/diverged";
/// A snapshot the held guard stopped, kept until the panel applies or
/// drops it (`<prefix>/<host>`).
pub const HELD_REFS: &str = "refs/sync/held";
/// The empty tree, the merge base of units without a common ancestor.
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
/// Directories that never travel, wherever they appear, unless
/// `sync_ignored` names them for a unit.
pub const DEFAULT_ALWAYS_EXCLUDE: &[&str] = &[
    "node_modules",
    ".venv",
    "venv",
    ".direnv",
    ".devenv",
    "target",
    "result",
    "result-*",
    "__pycache__",
    ".cache",
];
/// Gitignored files that travel anyway (handoff's `keep_ignored`).
pub const DEFAULT_SYNC_IGNORED: &[&str] = &[".env", ".env.*", ".envrc.local"];
/// Untracked files above this are skipped and listed.
pub const DEFAULT_MAX_FILE_MB: u64 = 64;
/// A new directory under this (working tree plus `.git`, the always
/// excluded directories left out) is included by itself.
pub const DEFAULT_AUTO_INCLUDE_MB: u64 = 500;
/// A snapshot adding or deleting more files than this in one settle is held.
pub const HELD_FILES: u64 = 2000;
/// …or more than this share of the tracked set.
pub const HELD_SHARE: f64 = 0.2;
/// Directories whose `sync_ignored` entries are quiescent by default.
pub const QUIESCENT_PREFIX: &str = ".devenv/state";

crate::text_enum! {
    /// A git repository, a plain directory or a repository's worktree under
    /// the workspace root.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
    #[ts(export_to = "types.ts")]
    #[serde(rename_all = "snake_case")]
    pub enum UnitKind {
        /// Has its own `.git` (a repository at unit depth, nested deeper, or a
        /// bundle root).
        #[default]
        Git = "git",
        /// A directory without `.git`: a hidden repository under the state dir
        /// snapshots it.
        Plain = "plain",
        /// A linked worktree of a unit's repository, at
        /// `<repository>/.claude/worktrees/<name>`: its files, its staged
        /// state, its HEAD and the branch it has checked out. Everything else
        /// of the repository stays with the repository's own unit.
        Worktree = "worktree",
    }
}

/// How a text conflict lands in the working tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum ConflictMode {
    /// Standard markers in the file, both versions on the hub.
    #[default]
    Markers,
    /// The local version stays; the other is held on the hub.
    SetAside,
}

/// A gitignored file or directory that travels anyway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Ignored {
    /// Glob relative to the unit (`*` spans directories).
    pub pattern: String,
    /// Snapshotted and applied only while no local process holds a file
    /// under it open (a dev database, a running server).
    #[serde(default)]
    pub quiescent: bool,
}

/// What one bundle (a directory directly under the root) overrides.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(default)]
pub struct BundleOverride {
    pub auto_include_mb: Option<u64>,
    pub sync_ignored: Vec<Ignored>,
    pub always_exclude: Vec<String>,
}

/// What one unit overrides.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(default)]
pub struct UnitOverride {
    /// Forces the unit in or out, over the globs.
    pub include: Option<bool>,
    /// Nothing moves in either direction.
    pub paused: bool,
    pub always_exclude: Vec<String>,
    pub sync_ignored: Vec<Ignored>,
    pub max_file_mb: Option<u64>,
    pub conflicts: Option<ConflictMode>,
}

/// The unit scope and the rules, owned by the hub and edited in the
/// panel; collectors cache the last one they got for an offline start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(default)]
pub struct WorkspaceConfig {
    /// Units are expected this many levels below the root (`2` means
    /// `<root>/<bundle>/<repo>`); a repository at a shallower level (a
    /// bundle root) is a unit too, a nested one deeper is its own unit.
    pub depth: u32,
    /// Globs on unit ids (`<bundle>/<repo>`); empty includes every unit.
    pub include: Vec<String>,
    /// Globs on unit ids that never travel; wins over `include`.
    pub exclude: Vec<String>,
    /// Directory names (or `/`-containing relative paths) that never
    /// travel, wherever they appear.
    pub always_exclude: Vec<String>,
    /// Gitignored files and directories that travel anyway; wins over
    /// `always_exclude` for the unit.
    pub sync_ignored: Vec<Ignored>,
    /// Untracked files above this are skipped and listed.
    pub max_file_mb: u64,
    /// New directories under this are included by themselves.
    pub auto_include_mb: u64,
    pub conflicts: ConflictMode,
    pub bundles: BTreeMap<String, BundleOverride>,
    pub units: BTreeMap<String, UnitOverride>,
}

impl Default for WorkspaceConfig {
    fn default() -> Self {
        Self {
            depth: 2,
            include: Vec::new(),
            exclude: Vec::new(),
            always_exclude: DEFAULT_ALWAYS_EXCLUDE
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            sync_ignored: DEFAULT_SYNC_IGNORED
                .iter()
                .map(|s| Ignored {
                    pattern: (*s).to_owned(),
                    quiescent: false,
                })
                .collect(),
            max_file_mb: DEFAULT_MAX_FILE_MB,
            auto_include_mb: DEFAULT_AUTO_INCLUDE_MB,
            conflicts: ConflictMode::Markers,
            bundles: BTreeMap::new(),
            units: BTreeMap::new(),
        }
    }
}

/// The rules in force for one unit: the defaults, the bundle's and the
/// unit's overrides folded in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    pub always_exclude: Vec<String>,
    pub sync_ignored: Vec<Ignored>,
    pub max_file_mb: u64,
    pub conflicts: ConflictMode,
    pub paused: bool,
}

impl WorkspaceConfig {
    /// The bundle a unit id belongs to: its first path component.
    pub fn bundle_of(unit: &str) -> &str {
        unit.split('/').next().unwrap_or(unit)
    }

    /// Whether the globs (and the unit's override) select `unit`.
    pub fn selects(&self, unit: &str) -> bool {
        if let Some(force) = self.units.get(unit).and_then(|u| u.include) {
            return force;
        }
        if self.exclude.iter().any(|p| crate::sync::glob(p, unit)) {
            return false;
        }
        // NOTE: a bundle root (`tsandrini`) counts as in when its units are (`tsandrini/*`)
        let as_bundle = (!unit.contains('/')).then(|| format!("{unit}/"));
        self.include.is_empty()
            || self.include.iter().any(|p| {
                crate::sync::glob(p, unit)
                    || as_bundle
                        .as_deref()
                        .is_some_and(|b| crate::sync::glob(p, b))
            })
    }

    /// Why the globs select `unit` or not: the rule that decided.
    pub fn explain(&self, unit: &str) -> Decision {
        if let Some(force) = self.units.get(unit).and_then(|u| u.include) {
            return if force {
                Decision::ForcedIn
            } else {
                Decision::ForcedOut
            };
        }
        if let Some(rule) = self.exclude.iter().find(|p| crate::sync::glob(p, unit)) {
            return Decision::Excluded { rule: rule.clone() };
        }
        if self.include.is_empty() {
            return Decision::Selected { rule: None };
        }
        let as_bundle = (!unit.contains('/')).then(|| format!("{unit}/"));
        match self.include.iter().find(|p| {
            crate::sync::glob(p, unit)
                || as_bundle
                    .as_deref()
                    .is_some_and(|b| crate::sync::glob(p, b))
        }) {
            Some(rule) => Decision::Selected {
                rule: Some(rule.clone()),
            },
            None => Decision::Unmatched,
        }
    }

    /// The size under which a new directory of `bundle` is included by
    /// itself, in bytes.
    pub fn auto_include_bytes(&self, bundle: &str) -> u64 {
        self.bundles
            .get(bundle)
            .and_then(|b| b.auto_include_mb)
            .unwrap_or(self.auto_include_mb)
            << 20
    }

    /// The rules in force for `unit`.
    pub fn rules(&self, unit: &str) -> Rules {
        let bundle = self.bundles.get(Self::bundle_of(unit));
        let over = self.units.get(unit);
        let mut always_exclude = self.always_exclude.clone();
        let mut sync_ignored = self.sync_ignored.clone();
        if let Some(b) = bundle {
            always_exclude.extend(b.always_exclude.iter().cloned());
            sync_ignored.extend(b.sync_ignored.iter().cloned());
        }
        if let Some(u) = over {
            always_exclude.extend(u.always_exclude.iter().cloned());
            sync_ignored.extend(u.sync_ignored.iter().cloned());
        }
        for entry in &mut sync_ignored {
            if entry.pattern.starts_with(QUIESCENT_PREFIX) {
                entry.quiescent = true;
            }
        }
        Rules {
            always_exclude,
            sync_ignored,
            max_file_mb: over.and_then(|u| u.max_file_mb).unwrap_or(self.max_file_mb),
            conflicts: over.and_then(|u| u.conflicts).unwrap_or(self.conflicts),
            paused: over.is_some_and(|u| u.paused),
        }
    }
}

/// Whether `unit` is a well-formed unit id: plain path segments, no `.git`
/// segment, short enough to be a directory on the hub.
pub fn valid_unit(unit: &str) -> bool {
    !unit.is_empty()
        && unit.len() <= 512
        && crate::sync::valid_path(unit)
        && !unit.split('/').any(|seg| seg.eq_ignore_ascii_case(".git"))
}

/// Whether `host` can name a ref and a directory.
pub fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 64
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !host.starts_with('.')
        && host != "diverged"
        && host != "held"
}

/// A worktree that was removed on one machine while others held a copy
/// of it: no longer a unit that travels, and kept by the hub until every
/// one of those machines has let go of its copy or said why it stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[ts(export_to = "types.ts")]
pub struct Removal {
    /// The machine it was removed on.
    pub by: String,
    pub at: i64,
    /// The machines that held a copy then and still may: each with why
    /// its copy stays, once it has said so (none: it has not answered,
    /// it is offline or about to remove its copy).
    pub holders: BTreeMap<String, Option<String>>,
}

/// What the hub sends collectors: the configuration and the units it
/// has decided are in (`units`), versioned so a collector knows what it
/// has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct WorkspaceSetup {
    pub version: i64,
    pub config: WorkspaceConfig,
    /// Unit id → kind, for every unit that travels.
    pub units: BTreeMap<String, UnitKind>,
    /// The worktrees removed on one machine that another still holds a
    /// copy of: each of those removes its own when nothing is lost with
    /// it.
    #[serde(default)]
    pub removed: BTreeMap<String, Removal>,
}

/// A directory at unit depth (or a nested repository) a collector found,
/// for the hub's list of what exists where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct SeenUnit {
    pub unit: String,
    pub kind: UnitKind,
    /// Working tree plus `.git`, the always excluded directories left out.
    pub size: u64,
    /// Whether the globs select it.
    pub selected: bool,
    /// Bytes under each never-travelling directory name found inside
    /// (`node_modules` → 347 MB): what stays home, by rule.
    #[serde(default)]
    pub excluded: BTreeMap<String, u64>,
    /// Why the directory can never be a unit (a linked worktree): the hub
    /// leaves it out and says so.
    #[serde(default)]
    pub unsyncable: Option<String>,
}

/// Where a unit stands on one host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum UnitState {
    /// The hub's snapshots and this copy agree.
    InStep,
    /// Changes here not yet on the hub.
    Ahead,
    /// Snapshots from other hosts not yet applied.
    Behind,
    /// A merge or fast-forward is under way.
    Merging,
    /// Open conflicts in the working tree.
    Conflict,
    /// A snapshot waits for the owner (the held guard).
    Held,
    Paused,
    /// Left alone for now (`index.lock`, a rebase in progress, a live
    /// tool call); `detail` says why.
    Skipped,
    /// A quiescent directory is open on this host.
    Waiting,
    /// The last pass failed; `detail` says how.
    Failed,
    /// The first snapshot of a unit the hub does not have yet.
    Seeding,
    /// Exists here and on the hub without a sync record: `ccdash
    /// workspace adopt` merges them.
    Unadopted,
    /// The hub has it, this host does not yet: being created.
    Creating,
    /// The hub has it; the directory disappeared here.
    Missing,
    /// A worktree taken away on this machine (its registration in the
    /// repository is gone); or, of one removed on another machine,
    /// nothing of it is left here.
    Removed,
    /// A worktree removed on another machine whose copy here stays;
    /// `detail` says what it still holds.
    Kept,
}

/// A conflicted path, as the collector that holds it reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ConflictReport {
    pub path: String,
    /// `text` (markers in the file) or `binary` (the local version kept).
    pub kind: String,
    /// This host's blob, as the unit's repository has it.
    pub ours: String,
    /// The other host's blob (in the hub's repository).
    pub theirs: String,
    pub other_host: String,
    pub at: i64,
}

/// A held snapshot, with the numbers that held it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HeldReport {
    pub commit: String,
    pub added: u64,
    pub deleted: u64,
    pub tracked: u64,
    pub at: i64,
}

/// A branch that moved on both sides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Diverged {
    pub branch: String,
    pub local: String,
    pub remote: String,
    pub host: String,
}

/// An ignored directory present in a unit, with what carrying it would cost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct IgnoredDir {
    pub path: String,
    pub files: u64,
    pub bytes: u64,
    /// Whether `sync_ignored` carries it.
    pub carried: bool,
    pub quiescent: bool,
}

/// One unit on one host, as the collector reports it after each pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct UnitStatus {
    pub unit: String,
    pub kind: UnitKind,
    pub state: UnitState,
    #[serde(default)]
    pub detail: Option<String>,
    /// This host's snapshot (`refs/sync/<host>`).
    #[serde(default)]
    pub snapshot: Option<String>,
    /// Files tracked by the last snapshot.
    pub files: u64,
    #[serde(default)]
    pub last_pass: Option<i64>,
    /// Since when passes have failed, when they do.
    #[serde(default)]
    pub failing_since: Option<i64>,
    #[serde(default)]
    pub conflicts: Vec<ConflictReport>,
    #[serde(default)]
    pub held: Option<HeldReport>,
    #[serde(default)]
    pub diverged: Vec<Diverged>,
    #[serde(default)]
    pub ignored: Vec<IgnoredDir>,
}

/// What the sync has cost this host since its collector started:
/// cumulative counters (the hub keeps the deltas per hour) and two gauges.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(default)]
pub struct Cost {
    /// When the counters started (the collector's start), so the hub
    /// tells a restart from a decrease.
    pub since: i64,
    /// CPU time of the sync's own threads (scheduler, workers, watcher).
    pub cpu_ms: u64,
    /// CPU time of the git processes it ran (user + system).
    pub git_cpu_ms: u64,
    pub git_calls: u64,
    pub git_wall_ms: u64,
    /// Bytes git read from and wrote to the disk (block I/O, not cache hits).
    pub io_read: u64,
    pub io_write: u64,
    /// The largest resident set a git process reached, in kB.
    pub max_rss_kb: u64,
    pub passes: u64,
    /// Snapshot commits taken.
    pub snapshots: u64,
    pub pushes: u64,
    pub fetches: u64,
    pub push_ms: u64,
    pub fetch_ms: u64,
    /// Passes that ended in an error.
    pub failures: u64,
    /// The collector process's resident set now, in kB (the whole
    /// process, not only the sync).
    pub rss_kb: u64,
    /// inotify watches held for the workspace.
    pub watches: u64,
}

/// How a host's collector stands as a whole.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorkspaceStatus {
    pub root: String,
    /// The setup version the collector runs on.
    pub setup_version: i64,
    pub watching: bool,
    pub units: u64,
    pub in_step: u64,
    pub pending: u64,
    #[serde(default)]
    pub error: Option<String>,
    /// While every unit is seeded, created or adopted: done and total.
    #[serde(default)]
    pub progress: Option<(u64, u64)>,
    pub last_pass: Option<i64>,
    #[serde(default)]
    pub cost: Option<Cost>,
}

crate::text_enum! {
    /// Which side a conflict is resolved to.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
    #[ts(export_to = "types.ts")]
    #[serde(rename_all = "snake_case")]
    pub enum Side {
        /// This host's version (`ours`).
        Mine = "mine",
        /// The other host's version (`theirs`).
        Theirs = "theirs",
    }
}

/// What to do with a held snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum HeldAction {
    /// Push it as it is.
    Apply,
    /// Restore the previous snapshot's working tree.
    Drop,
}

/// One snapshot in a unit's history (`GET /api/v1/workspace/units/{unit}/history`).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HistoryEntry {
    pub commit: String,
    pub host: String,
    pub at: i64,
    /// A merge of another host's snapshot.
    pub merge: bool,
    /// Files changed against the previous snapshot of the host.
    pub files: u64,
    pub branch: Option<String>,
}

/// One host's column in the panel's grid.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorkspaceHost {
    pub host: String,
    pub connected: bool,
    /// Round trip of the hub's last WebSocket ping to the collector.
    pub rtt_ms: Option<u64>,
    pub status: Option<WorkspaceStatus>,
}

/// One unit as the hub knows it, with every host's cell.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct UnitView {
    pub unit: String,
    pub workspace: String,
    pub kind: UnitKind,
    /// `included`, `waiting`, `excluded` or `ignored`.
    pub state: String,
    pub size: u64,
    /// Bumped on every accepted push.
    pub version: i64,
    pub at: i64,
    /// Host → its last report of the unit.
    pub hosts: BTreeMap<String, UnitStatus>,
    /// Host → its snapshot on the hub.
    pub refs: BTreeMap<String, String>,
    pub paused: bool,
}

/// A conflict the hub recorded.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorkspaceConflict {
    pub id: i64,
    pub unit: String,
    pub host: String,
    pub path: String,
    pub kind: String,
    pub ours: String,
    pub theirs: String,
    pub other_host: String,
    pub at: i64,
    pub pending: Option<Side>,
    pub error: Option<String>,
}

/// A held snapshot the hub knows about.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HeldView {
    pub unit: String,
    pub host: String,
    pub held: HeldReport,
}

/// A directory at unit depth the hub has not included.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct NewDir {
    pub unit: String,
    pub kind: UnitKind,
    pub size: u64,
    pub hosts: Vec<String>,
    /// `waiting` (over the threshold), `excluded` (the globs), `ignored`
    /// (the owner said so), `unsyncable` (a linked worktree) or `removed`
    /// (a worktree removed on one machine, kept on those listed).
    pub state: String,
    pub at: i64,
    /// Why it does not travel, when `unsyncable` or `removed`.
    pub reason: Option<String>,
}

/// `GET /api/v1/workspace`.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorkspaceView {
    pub enabled: bool,
    pub hosts: Vec<WorkspaceHost>,
    pub units: Vec<UnitView>,
    pub new_dirs: Vec<NewDir>,
    /// The worktrees removed on one machine that another still holds a
    /// copy of, by unit.
    pub removed: BTreeMap<String, Removal>,
    pub conflicts: Vec<WorkspaceConflict>,
    pub held: Vec<HeldView>,
    pub config: WorkspaceConfig,
    pub config_version: i64,
    /// Bytes the repositories take on the hub.
    pub bytes: u64,
    /// Bytes pushed per day (local dates), the last 30 days.
    pub growth: Vec<(String, i64)>,
}

/// What the globs decided for one unit, and by which rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Decision {
    /// An include glob matched (`rule`), or no include glob is set.
    Selected { rule: Option<String> },
    /// The unit's override says in.
    ForcedIn,
    /// The unit's override says out.
    ForcedOut,
    /// An exclude glob matched.
    Excluded { rule: String },
    /// Include globs are set and none matches.
    Unmatched,
}

/// One directory at unit depth as the coverage view sees it: whether it
/// travels, what decided, what it weighs and what inside it stays home.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct CoverageUnit {
    pub unit: String,
    pub kind: UnitKind,
    pub hosts: Vec<String>,
    /// What would travel (working tree plus `.git`), the largest copy.
    pub size: u64,
    /// Never-travelling directory name → bytes inside, the largest copy.
    pub excluded: BTreeMap<String, u64>,
    /// `travels`, `waiting` (over the threshold), `ignored` (the owner),
    /// `unsyncable` (a linked worktree), `removed` (a worktree removed on
    /// one machine and kept on another) or `left_out` (the globs).
    pub status: String,
    pub decision: Decision,
    /// Why it can never travel, when `unsyncable`.
    pub reason: Option<String>,
}

/// One machine's share of the coverage.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct CoverageHost {
    pub host: String,
    /// Directories at unit depth seen there.
    pub units: u64,
    /// Everything they weigh, the never-travelling directories included.
    pub bytes: u64,
    /// What travels from there.
    pub travels: u64,
}

/// A never-travelling directory name and what it keeps home.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct LeftOutName {
    pub name: String,
    pub bytes: u64,
    pub units: u64,
}

/// A gitignored directory inside a travelling unit (what the collectors
/// report live), carried or not.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HomeDir {
    pub unit: String,
    pub path: String,
    pub bytes: u64,
    pub files: u64,
    pub hosts: Vec<String>,
    pub carried: bool,
}

/// `GET /api/v1/workspace/coverage`: what travels and what stays home.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Coverage {
    pub hosts: Vec<CoverageHost>,
    pub units: Vec<CoverageUnit>,
    /// The never-travelling names, largest first.
    pub names: Vec<LeftOutName>,
    pub home: Vec<HomeDir>,
    /// Bytes the repositories take on the hub.
    pub hub_bytes: u64,
}

/// One glob of a proposed configuration and how many units it matches.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct GlobMatch {
    pub pattern: String,
    pub exclude: bool,
    pub matches: u64,
}

/// `POST /api/v1/workspace/config/preview`: what a configuration would
/// decide for every directory the hub knows.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Preview {
    pub units: Vec<CoverageUnit>,
    pub globs: Vec<GlobMatch>,
}

/// Traffic of one host in one bucket, one direction.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct TrafficRow {
    pub host: String,
    pub at: i64,
    /// `push` (receive-pack) or `fetch` (upload-pack, info/refs).
    pub kind: String,
    pub requests: u64,
    /// Bytes the host sent to the hub.
    pub bytes_in: u64,
    /// Bytes the hub sent to the host.
    pub bytes_out: u64,
    pub ms: u64,
    pub failures: u64,
}

/// The sync's cost on one host in one bucket (deltas of [`Cost`]).
#[derive(Debug, Clone, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct CostRow {
    pub host: String,
    pub at: i64,
    pub cpu_ms: u64,
    pub git_cpu_ms: u64,
    pub git_calls: u64,
    pub git_wall_ms: u64,
    pub io_read: u64,
    pub io_write: u64,
    pub passes: u64,
    pub snapshots: u64,
    pub pushes: u64,
    pub fetches: u64,
    pub push_ms: u64,
    pub fetch_ms: u64,
    pub failures: u64,
    /// The largest resident set reported in the bucket, in kB.
    pub rss_kb: u64,
    /// The last watch count reported in the bucket.
    pub watches: u64,
}

/// A large transfer, for the throughput view.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Transfer {
    pub host: String,
    pub unit: String,
    pub kind: String,
    pub bytes: u64,
    pub ms: u64,
    pub at: i64,
}

/// Pushes of one host in one bucket (from the event log).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct PushRow {
    pub host: String,
    pub at: i64,
    pub pushes: u64,
    pub bytes: u64,
}

/// A unit's repository on the hub and its size.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct RepoSize {
    pub unit: String,
    pub bytes: u64,
}

/// `GET /api/v1/workspace/stats?since=&until=`: traffic, cost and growth
/// over the span, in hourly buckets up to three days, else daily (local
/// midnights of the hub).
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorkspaceStats {
    pub since: i64,
    pub until: i64,
    pub bucket_ms: i64,
    pub traffic: Vec<TrafficRow>,
    pub cost: Vec<CostRow>,
    pub transfers: Vec<Transfer>,
    pub pushes: Vec<PushRow>,
    /// Conflicts recorded per bucket.
    pub conflicts: Vec<(i64, u64)>,
    pub repos: Vec<RepoSize>,
    pub hub_bytes: u64,
}

#[cfg(test)]
mod tests;
