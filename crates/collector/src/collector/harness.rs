//! Writes the hub's published instructions and skills to this machine's
//! disk, where Claude Code reads them: `rules/<name>.md` and
//! `skills/<name>/` in the Claude directory and in each workspace's
//! `.claude`.
//!
//! What holds, whatever the hub says:
//!
//! - A file ccdash did not write is never written over, moved or deleted.
//!   What it wrote is in a record of its own ([`Record`]), with each
//!   file's digest, and nothing else is its. A name that is there already
//!   is taken ([`OnState::Taken`]), also when the text is the same.
//! - What it wrote and somebody changed since is left alone and proposed
//!   to the hub ([`OnState::Changed`]). It is written over only when the
//!   owner turned down that very text ([`Wanted::refused`]).
//! - Nothing is written or read through a symbolic link below the Claude
//!   directory or the workspace's root ([`look`]).
//! - A copy is taken away only for an entry the hub says was removed
//!   ([`Gone`]), and only while it is as it was written. An entry the hub
//!   merely does not name stays, as everything does while there is no hub.
//!
//! A file is written beside its place and moved there, so Claude Code
//! never reads half of one, and is read-only, as a sign. The record says
//! what is about to be written before it is ([`Put::was`]): a collector
//! that is stopped in between knows its own files again. What lies there
//! is looked at once more right before the move: an edit that comes in
//! between stays, and the write is tried again later.
//!
//! All of it runs on one thread, in the order the messages came
//! ([`Writer`]).

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ffi::OsStr,
    fs,
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, mpsc},
};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::UnboundedSender;
use tracing::{info, warn};

use super::found::{NOT_OF_A_SKILL, Roots, open_file};
use crate::{
    fsx,
    harness::{
        Body, File, FoundFile, FoundKind, Gone, Kind, MAX_FILE_BYTES, MAX_FILES, MAX_SEGMENTS, On,
        OnState, Scope, Wanted, check_found_files, digest, tree_of,
    },
    protocol::ToHub,
};

/// How often the written files are looked at for changes.
pub const EVERY_MS: i64 = 60_000;
/// How many versions are asked for at once.
const ASKS: usize = 8;

/// A file as it was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Put {
    digest: String,
    /// What lies there until the write is through: also ccdash's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    was: Option<String>,
}

impl Put {
    /// Whether a file of that digest is one ccdash put there.
    fn wrote(&self, digest: &str) -> bool {
        self.digest == digest || self.was.as_deref() == Some(digest)
    }
}

/// An entry as it was written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Held {
    kind: Kind,
    scope: Scope,
    name: String,
    /// The version that lies there whole; none until the first one does.
    version: Option<u32>,
    /// The directory it was last written under ([`base_of`]).
    root: PathBuf,
    files: BTreeMap<String, Put>,
    /// What was last proposed from here, by digest: a file somebody put
    /// beside a skill is ccdash's once a version holds it as proposed.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    offered: BTreeMap<String, String>,
}

impl Held {
    /// The files of it under `base`. A workspace that lies somewhere else
    /// than when it was written took its files along, or it did not: there
    /// only a file that reads as ccdash wrote it is ccdash's.
    fn known(&self, base: &Path) -> BTreeMap<String, Put> {
        let mut known = self.files.clone();
        if self.root != base {
            known.retain(|path, put| {
                let place = place_of(self.kind, &self.scope, &self.name, path);
                matches!(digest_at(base, &place), Ok(Some(there)) if put.wrote(&there))
            });
        }
        known
    }
}

/// What ccdash wrote on this machine, kept in the state directory.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Record {
    entries: Vec<Held>,
}

impl Record {
    fn at(&self, kind: Kind, scope: &Scope, name: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|held| held.kind == kind && held.scope == *scope && held.name == name)
    }
}

/// The files ccdash wrote, for the workspace sync: they come from the hub
/// on every machine and travel in no snapshot. Cheap to clone.
#[derive(Clone, Default)]
pub struct Written(Arc<Mutex<BTreeMap<PathBuf, Vec<String>>>>);

impl Written {
    /// The paths of those under `dir`, relative to it, with `/`: `dir` may
    /// be a workspace's root, a directory in it or one above it.
    pub fn under(&self, dir: &Path) -> Vec<String> {
        let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        let dir = real(dir);
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut under = Vec::new();
        for (root, paths) in all.iter() {
            let root = real(root);
            for path in paths {
                if let Ok(path) = root.join(path).strip_prefix(&dir) {
                    under.push(path.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        under
    }

    /// One file under `root`, for the tests of the sync.
    #[cfg(test)]
    pub fn one(root: &Path, path: &str) -> Self {
        let written = Self::default();
        written.now(root, &[path]);
        written
    }

    /// Those under `root` and no others, for the tests of the sync.
    #[cfg(test)]
    pub fn now(&self, root: &Path, paths: &[&str]) {
        let paths = paths.iter().map(|path| (*path).to_owned()).collect();
        *self.0.lock().unwrap() = BTreeMap::from([(root.to_owned(), paths)]);
    }

    fn set(&self, record: &Record) {
        let mut all: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
        for held in &record.entries {
            let paths = all.entry(held.root.clone()).or_default();
            for path in held.files.keys() {
                let place = place_of(held.kind, &held.scope, &held.name, path);
                // NOTE: also what it is written as first (`put`)
                paths.push(beside_of(&place));
                paths.push(place);
            }
        }
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = all;
    }
}

/// Where a file of an entry lies under its base ([`base_of`]), with `/`.
fn place_of(kind: Kind, scope: &Scope, name: &str, path: &str) -> String {
    let claude = match scope {
        Scope::Everywhere => "",
        Scope::Workspace { .. } => ".claude/",
    };
    match kind {
        Kind::Instruction => format!("{claude}rules/{path}"),
        Kind::Skill => format!("{claude}skills/{name}/{path}"),
    }
}

/// The directory entries of `scope` are written under: the Claude
/// directory, or the workspace's root (of several paths the first that is
/// there). None where it is not on this machine: neither is made.
fn base_of(roots: &Roots, scope: &Scope) -> Option<PathBuf> {
    match scope {
        Scope::Everywhere => Some(&roots.claude).filter(|dir| dir.is_dir()),
        Scope::Workspace { workspace } => {
            let of = roots
                .workspaces
                .iter()
                .filter(|(name, _)| name == workspace);
            of.map(|(_, dir)| dir).find(|dir| dir.is_dir())
        }
    }
    .cloned()
}

/// What the file at `place` is written as before it is moved there.
fn beside_of(place: &str) -> String {
    match place.rsplit_once('/') {
        Some((dir, name)) => format!("{dir}/.ccdash-{name}.tmp"),
        None => format!(".ccdash-{place}.tmp"),
    }
}

/// What lies at a path.
enum There {
    Nothing,
    File(Vec<u8>),
    /// A link, a directory, a file that cannot be read or is too large to
    /// be ccdash's, or a way there that leads through one of these.
    Other,
}

/// Looks at `place` under `base`, one name at a time and through no link.
fn look(base: &Path, place: &str) -> There {
    let mut at = base.to_owned();
    let mut names = place.split('/').peekable();
    while let Some(name) = names.next() {
        at.push(name);
        let meta = match fs::symlink_metadata(&at) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return There::Nothing,
            Err(_) => return There::Other,
        };
        let fits = match names.peek() {
            Some(_) => meta.is_dir(),
            None => meta.is_file(),
        };
        if !fits {
            return There::Other;
        }
    }
    let mut content = Vec::new();
    let read = open_file(&at).and_then(|file| {
        file.take(MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut content)
    });
    match read {
        Ok(_) if content.len() <= MAX_FILE_BYTES => There::File(content),
        _ => There::Other,
    }
}

/// The digest of the file at `place`: `Ok(None)` for nothing there, an
/// error for what is no file of its own.
fn digest_at(base: &Path, place: &str) -> Result<Option<String>, ()> {
    match look(base, place) {
        There::Nothing => Ok(None),
        There::File(content) => Ok(Some(digest(&content))),
        There::Other => Err(()),
    }
}

/// The mode a file is written with: read-only, as a sign.
fn mode(executable: bool) -> u32 {
    if executable { 0o555 } else { 0o444 }
}

/// The error for a file that is another than a moment ago.
fn moved(place: &str) -> io::Error {
    let why = format!("`{place}` changed while it was written");
    io::Error::new(io::ErrorKind::InvalidData, why)
}

/// Writes `file` at `place` under `base`: beside it, then moved there,
/// `over` what ccdash has there, or into the place of nothing. Whatever
/// came there meanwhile stays, and is an error.
fn put(base: &Path, place: &str, file: &File, over: Option<&Put>) -> io::Result<()> {
    let at = base.join(place);
    let dir = at.parent().unwrap_or(base);
    fs::create_dir_all(dir)?;
    let beside = base.join(beside_of(place));
    let _ = fs::remove_file(&beside);
    let written = (|| {
        let mut out = fs::File::options()
            .write(true)
            .create_new(true)
            .open(&beside)?;
        out.write_all(&file.content)?;
        out.sync_all()?;
        fsx::set_mode(&beside, mode(file.executable))?;
        if let Some(own) = over {
            // NOTE: once more, after the sync to disk, which takes its time
            return match digest_at(base, place) {
                Ok(Some(there)) if own.wrote(&there) => fs::rename(&beside, &at),
                _ => Err(moved(place)),
            };
        }
        match fs::hard_link(&beside, &at) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
            // NOTE: a file system without hard links: a rename, after one more look
            Err(_) if fs::symlink_metadata(&at).is_err() => fs::rename(&beside, &at),
            linked => linked,
        }
    })();
    let _ = fs::remove_file(&beside);
    written
}

/// Takes away the directories of a skill that hold nothing, from the
/// deepest up; the ones the files at `places` lay in.
fn prune<'a>(base: &Path, kind: Kind, places: impl Iterator<Item = &'a String>) {
    if kind != Kind::Skill {
        return;
    }
    for place in places {
        let mut dir = Path::new(place).parent();
        // NOTE: `skills` itself stays: the skill's own directory is the last to go
        while let Some(at) = dir.filter(|at| at.file_name() != Some(OsStr::new("skills"))) {
            // NOTE: refused by the file system for one that holds something
            if fs::remove_dir(base.join(at)).is_err() {
                break;
            }
            dir = at.parent();
        }
    }
}

/// The files somebody put beside a skill's own: no link, nothing hidden,
/// not `known`. None where there are more than a version holds.
fn beside(dir: &Path, known: &BTreeMap<String, Put>) -> Option<Vec<File>> {
    let mut files = Vec::new();
    let mut todo = vec![(dir.to_owned(), String::new(), 1_usize)];
    while let Some((at, prefix, depth)) = todo.pop() {
        for entry in fs::read_dir(&at).ok()?.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || NOT_OF_A_SKILL.contains(&name.as_str()) {
                continue;
            }
            let path = format!("{prefix}{name}");
            let kind = entry.file_type().ok()?;
            if kind.is_dir() && depth < MAX_SEGMENTS {
                todo.push((entry.path(), format!("{path}/"), depth + 1));
            } else if kind.is_file() && !known.contains_key(&path) {
                if files.len() >= MAX_FILES {
                    return None;
                }
                let There::File(content) = look(dir, &path) else {
                    return None;
                };
                files.push(File {
                    executable: runs(&entry.path()),
                    path,
                    content,
                });
            }
        }
    }
    Some(files)
}

/// Whether the file at `path` may be run; never off Unix.
fn runs(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o100 != 0)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        false
    }
}

/// What came of going through one entry.
enum Step {
    Stands(OnState, Option<String>),
    /// Its files are to be asked for.
    Needs,
}

/// What the thread is told.
enum Task {
    Wanted(Roots, Vec<Wanted>, Vec<Gone>),
    Files(Roots, Body),
    Check(Roots),
}

/// The thread that writes, and its queue: what is handed to it is done in
/// that order. Dropping the last clone ends it.
#[derive(Clone)]
pub struct Writer(mpsc::Sender<Task>);

impl Writer {
    /// Starts the thread, with the record kept at `record`; `written` is
    /// kept up with it, and what is to be said goes to `hub`.
    pub fn start(record: PathBuf, written: Written, hub: UnboundedSender<ToHub>) -> Self {
        let (tx, rx) = mpsc::channel();
        let mut desk = Desk::open(record, written);
        let run = move || {
            while let Ok(task) = rx.recv() {
                desk.work(task, &|message| {
                    let _ = hub.send(message);
                });
            }
        };
        let thread = std::thread::Builder::new().name("harness".into());
        if let Err(e) = thread.spawn(run) {
            warn!("the harness is not written here: {e}");
        }
        Self(tx)
    }

    /// `ToCollector::HarnessWanted`.
    pub fn wanted(&self, roots: Roots, entries: Vec<Wanted>, gone: Vec<Gone>) {
        let _ = self.0.send(Task::Wanted(roots, entries, gone));
    }

    /// `ToCollector::HarnessFiles`.
    pub fn files(&self, roots: Roots, body: Body) {
        let _ = self.0.send(Task::Files(roots, body));
    }

    /// Looks whether what was written is as it was.
    pub fn check(&self, roots: Roots) {
        let _ = self.0.send(Task::Check(roots));
    }
}

/// Everything the thread knows.
struct Desk {
    at: PathBuf,
    record: Record,
    written: Written,
    /// What this machine is to have; none until the hub said so.
    wanted: Option<Vec<Wanted>>,
    /// The versions asked for whose files did not come yet.
    asked: HashSet<(i64, u32)>,
    /// The versions whose files came and could not be written, and why. They
    /// are asked for again with the next look, not at once.
    failed: HashMap<(i64, u32), String>,
    /// What was changed and is with the hub by now, by entry.
    proposed: HashMap<i64, String>,
    /// How the entries stood when the hub was last told.
    said: Option<Vec<On>>,
}

impl Desk {
    /// Reads the record at `at`. One that does not read is moved aside:
    /// ccdash then knows none of its files, and all of them are taken.
    fn open(at: PathBuf, written: Written) -> Self {
        let record = match fs::read(&at) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                warn!("the record of the written harness does not read, moved aside: {e}");
                let _ = fs::rename(&at, at.with_extension("json.broken"));
                Record::default()
            }),
            Err(_) => Record::default(),
        };
        written.set(&record);
        Self {
            at,
            record,
            written,
            wanted: None,
            asked: HashSet::new(),
            failed: HashMap::new(),
            proposed: HashMap::new(),
            said: None,
        }
    }

    /// Keeps the record: what is not on the disk is not written there.
    fn save(&self) -> io::Result<()> {
        if let Some(dir) = self.at.parent() {
            fs::create_dir_all(dir)?;
        }
        let beside = self.at.with_extension("json.tmp");
        fs::write(&beside, serde_json::to_vec_pretty(&self.record)?)?;
        fsx::set_mode(&beside, 0o600)?;
        fs::rename(&beside, &self.at)?;
        self.written.set(&self.record);
        Ok(())
    }

    fn work(&mut self, task: Task, send: &dyn Fn(ToHub)) {
        match task {
            Task::Wanted(roots, entries, gone) => {
                for one in &gone {
                    self.take_away(&roots, one);
                }
                self.wanted = Some(entries);
                // NOTE: said after each welcome and each decision: the hub may have forgotten,
                // or have room for a proposal now
                self.proposed.clear();
                self.said = None;
                self.go_through(&roots, true, send);
            }
            Task::Files(roots, body) => {
                let key = (body.id, body.version);
                self.asked.remove(&key);
                let mut of = self.wanted.iter().flatten();
                let wanted = of.find(|one| (one.id, one.version) == key).cloned();
                if let Some(wanted) = wanted {
                    let step = match body.read(wanted.kind) {
                        Ok(files) => self.settle(&roots, &wanted, Some(&files), send),
                        Err(why) => Some(Step::Stands(OnState::Failed, Some(why))),
                    };
                    match step {
                        Some(Step::Stands(OnState::Failed, why)) => {
                            let why = why.unwrap_or_default();
                            warn!("`{}` is not written here: {why}", wanted.name);
                            self.failed.insert(key, why);
                        }
                        _ => {
                            self.failed.remove(&key);
                        }
                    }
                }
                if self.asked.is_empty() {
                    self.go_through(&roots, false, send);
                }
            }
            Task::Check(roots) => self.go_through(&roots, true, send),
        }
    }

    /// Goes through every wanted entry, asks for what is missing, and says
    /// how they stand when that changed. What could not be written is asked
    /// for only to try it `again`.
    fn go_through(&mut self, roots: &Roots, again: bool, send: &dyn Fn(ToHub)) {
        let Some(wanted) = self.wanted.take() else {
            return;
        };
        self.asked.clear();
        self.failed
            .retain(|key, _| wanted.iter().any(|one| (one.id, one.version) == *key));
        let mut on = Vec::new();
        for one in &wanted {
            let Some(step) = self.settle(roots, one, None, send) else {
                continue;
            };
            let held = self.record.at(one.kind, &one.scope, &one.name);
            let version = held.and_then(|at| self.record.entries[at].version);
            let (state, why) = match step {
                Step::Stands(state, why) => (state, why),
                Step::Needs => {
                    let key = (one.id, one.version);
                    let failed = self.failed.get(&key).cloned();
                    if self.asked.len() < ASKS && (again || failed.is_none()) {
                        self.asked.insert(key);
                        send(ToHub::HarnessNeed {
                            id: one.id,
                            version: one.version,
                        });
                    }
                    match failed {
                        Some(why) => (OnState::Failed, Some(why)),
                        // NOTE: on its way: the version before it is what lies there
                        None if version.is_some() => (OnState::Written, None),
                        None => continue,
                    }
                }
            };
            on.push(On {
                id: one.id,
                version,
                state,
                why,
            });
        }
        self.wanted = Some(wanted);
        if self.said.as_ref() != Some(&on) {
            self.said = Some(on.clone());
            send(ToHub::HarnessOn { entries: on });
        }
    }

    /// Brings one entry to what is wanted, as far as it may, with its
    /// `files` where they came. None where its scope is not on this
    /// machine.
    fn settle(
        &mut self,
        roots: &Roots,
        wanted: &Wanted,
        files: Option<&[File]>,
        send: &dyn Fn(ToHub),
    ) -> Option<Step> {
        let base = base_of(roots, &wanted.scope)?;
        let failed = |why: String| Some(Step::Stands(OnState::Failed, Some(why)));
        if let Err(why) = wanted.check() {
            return failed(why);
        }
        let place = |path: &str| place_of(wanted.kind, &wanted.scope, &wanted.name, path);
        let at = self.record.at(wanted.kind, &wanted.scope, &wanted.name);
        let held = at.map(|at| self.record.entries[at].clone());
        let mut known = held.as_ref().map(|h| h.known(&base)).unwrap_or_default();

        // what is there, of ccdash's files and of the wanted ones
        let mut there: BTreeMap<String, Result<Option<String>, ()>> = BTreeMap::new();
        for path in known.keys() {
            there.insert(path.clone(), digest_at(&base, &place(path)));
        }
        for file in &wanted.files {
            let look = || digest_at(&base, &place(&file.path));
            there.entry(file.path.clone()).or_insert_with(look);
        }
        // what was put beside a skill here, and is in this version as it was proposed
        let offered = held.as_ref().map(|h| &h.offered);
        for file in &wanted.files {
            if let Ok(Some(digest)) = &there[file.path.as_str()]
                && *digest == file.digest
                && offered.is_some_and(|all| all.get(&file.path) == Some(digest))
            {
                known.entry(file.path.clone()).or_insert_with(|| Put {
                    digest: digest.clone(),
                    was: None,
                });
            }
        }
        let as_wanted = wanted.files.iter().all(|file| {
            known.contains_key(&file.path)
                && matches!(&there[file.path.as_str()], Ok(Some(d)) if *d == file.digest)
        });
        let left_over = |path: &&String| !wanted.files.iter().any(|file| file.path == **path);
        let old_gone = known
            .keys()
            .filter(left_over)
            .all(|path| there[path.as_str()] == Ok(None));

        if held.is_some() && as_wanted && old_gone {
            // NOTE: a mode is set, never a reason to write: a file system may keep none
            for file in &wanted.files {
                let at = base.join(place(&file.path));
                if cfg!(unix) && runs(&at) != file.executable {
                    let _ = fsx::set_mode(&at, mode(file.executable));
                }
            }
            // NOTE: also what was changed here and published since
            self.wrote(wanted, base);
            return Some(Step::Stands(OnState::Written, None));
        }
        let edited = known
            .iter()
            .filter(|(path, put)| match &there[path.as_str()] {
                Ok(None) => false,
                Ok(Some(digest)) => !put.wrote(digest),
                Err(()) => true,
            })
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>();
        if !edited.is_empty() {
            match self.edited(&base, wanted, &known, &edited, send) {
                Ok(()) => {
                    // the owner turned this text down: from here on it counts as ccdash's
                    for path in &edited {
                        if let (Some(put), Ok(Some(digest))) =
                            (known.get_mut(path), &there[path.as_str()])
                        {
                            put.was = Some(digest.clone());
                        }
                    }
                }
                Err(why) => return Some(Step::Stands(OnState::Changed, Some(why))),
            }
        }
        for file in &wanted.files {
            let why = match &there[file.path.as_str()] {
                Ok(None) => continue,
                Ok(Some(_)) if known.contains_key(&file.path) => continue,
                Ok(Some(_)) => "is there already, and ccdash did not write it",
                Err(()) => "is a link, leads through one, or is no file ccdash could write",
            };
            let why = format!("`{}` {why}", place(&file.path));
            return Some(Step::Stands(OnState::Taken, Some(why)));
        }
        let Some(files) = files else {
            return Some(Step::Needs);
        };
        match self.write(&base, wanted, files, known) {
            Ok(()) => Some(Step::Stands(OnState::Written, None)),
            Err(e) => failed(e.to_string()),
        }
    }

    /// Notes that the wanted version lies there whole.
    fn wrote(&mut self, wanted: &Wanted, root: PathBuf) {
        let files = wanted.files.iter().map(|file| {
            let digest = file.digest.clone();
            (file.path.clone(), Put { digest, was: None })
        });
        let now = Held {
            kind: wanted.kind,
            scope: wanted.scope.clone(),
            name: wanted.name.clone(),
            version: Some(wanted.version),
            root,
            files: files.collect(),
            offered: BTreeMap::new(),
        };
        self.hold(now);
    }

    /// Puts `now` into the record, in the place of what it says of that
    /// entry, and keeps it where it is another.
    fn hold(&mut self, now: Held) {
        if let Err(e) = self.keep(now) {
            warn!("the record of the written harness is not kept: {e}");
        }
    }

    /// [`hold`](Self::hold), for who has to know that it was kept. An entry
    /// of no files is none.
    fn keep(&mut self, now: Held) -> io::Result<()> {
        match self.record.at(now.kind, &now.scope, &now.name) {
            Some(at) if self.record.entries[at] == now => return Ok(()),
            Some(at) if now.files.is_empty() => drop(self.record.entries.remove(at)),
            Some(at) => self.record.entries[at] = now,
            None if now.files.is_empty() => return Ok(()),
            None => self.record.entries.push(now),
        }
        self.save()
    }

    /// What to do with an entry of which the files `edited` are no more as
    /// ccdash wrote them: `Ok` where the owner turned this very text down,
    /// else it is proposed, once, and why it is left alone.
    fn edited(
        &mut self,
        base: &Path,
        wanted: &Wanted,
        known: &BTreeMap<String, Put>,
        edited: &[String],
        send: &dyn Fn(ToHub),
    ) -> Result<(), String> {
        let place = |path: &str| place_of(wanted.kind, &wanted.scope, &wanted.name, path);
        let mut files = Vec::new();
        for path in known.keys() {
            match look(base, &place(path)) {
                There::Nothing => {}
                There::File(content) => files.push(File {
                    executable: runs(&base.join(place(path))),
                    path: path.clone(),
                    content,
                }),
                There::Other => {
                    return Err(format!("`{}` is no file of its own any more", place(path)));
                }
            }
        }
        let kind = match wanted.kind {
            Kind::Instruction => FoundKind::Rule,
            Kind::Skill => {
                // NOTE: what lies beside goes with a change, where it fits: a session adds a file
                // and names it in SKILL.md; a cache does not fit and is left out
                let main = place("");
                if let Some(more) = beside(&base.join(main.trim_end_matches('/')), known) {
                    let whole: Vec<File> = files.iter().cloned().chain(more).collect();
                    if check_found_files(FoundKind::Skill, &whole).is_ok() {
                        files = whole;
                    }
                }
                FoundKind::Skill
            }
        };
        let names = edited.join("`, `");
        check_found_files(kind, &files)
            .map_err(|why| format!("`{names}` was changed here, and cannot be proposed: {why}"))?;
        let tree = tree_of(&files);
        if wanted.refused.contains(&tree) {
            return Ok(());
        }
        let held = self.record.at(wanted.kind, &wanted.scope, &wanted.name);
        let version = held.and_then(|at| self.record.entries[at].version);
        if self.proposed.get(&wanted.id) != Some(&tree) {
            self.proposed.insert(wanted.id, tree);
            if let Some(mut now) = held.map(|at| self.record.entries[at].clone()) {
                let digests = files.iter().map(|f| (f.path.clone(), digest(&f.content)));
                now.offered = digests.collect();
                self.hold(now);
            }
            send(ToHub::HarnessChanged(Body {
                id: wanted.id,
                version: version.unwrap_or(wanted.version),
                files: files.iter().map(FoundFile::of).collect(),
            }));
        }
        Err(format!(
            "`{names}` was changed here: left as it is until the change is published or rejected"
        ))
    }

    /// Writes the wanted version over what ccdash has there (`known`), the
    /// main file last. The record says so before the first file is moved.
    fn write(
        &mut self,
        base: &Path,
        wanted: &Wanted,
        files: &[File],
        known: BTreeMap<String, Put>,
    ) -> io::Result<()> {
        let place = |path: &str| place_of(wanted.kind, &wanted.scope, &wanted.name, path);
        let invalid = |why: String| io::Error::new(io::ErrorKind::InvalidData, why);
        let mut todo = Vec::new();
        for named in &wanted.files {
            let file = files
                .iter()
                .find(|file| file.path == named.path && digest(&file.content) == named.digest)
                .ok_or_else(|| invalid(format!("`{}` did not come as it was named", named.path)))?;
            todo.push(file);
        }
        let main = wanted.kind.main_file(&wanted.name);
        todo.sort_by_key(|file| file.path == main);

        let before = self.record.at(wanted.kind, &wanted.scope, &wanted.name);
        let before = before.map(|at| self.record.entries[at].clone());
        let mut now = Held {
            kind: wanted.kind,
            scope: wanted.scope.clone(),
            name: wanted.name.clone(),
            version: before.as_ref().and_then(|held| held.version),
            root: base.to_owned(),
            files: known.clone(),
            offered: before.map(|held| held.offered).unwrap_or_default(),
        };
        for file in &wanted.files {
            let place = place(&file.path);
            let was = match digest_at(base, &place) {
                Ok(None) => None,
                Ok(Some(there)) if known.get(&file.path).is_some_and(|put| put.wrote(&there)) => {
                    Some(there)
                }
                // NOTE: never into the record: it would be ccdash's from here on
                _ => return Err(moved(&place)),
            };
            let put = Put {
                digest: file.digest.clone(),
                was: was.filter(|was| *was != file.digest),
            };
            now.files.insert(file.path.clone(), put);
        }
        self.keep(now.clone())?;

        let mut new: Vec<&str> = Vec::new();
        let written = todo.iter().try_for_each(|file| {
            let place = place(&file.path);
            match (digest_at(base, &place), known.get(&file.path)) {
                (Ok(Some(there)), Some(_)) if there == digest(&file.content) => {
                    fsx::set_mode(&base.join(&place), mode(file.executable))
                }
                (Ok(Some(_)), own @ Some(_)) => put(base, &place, file, own),
                (Ok(None), _) => {
                    put(base, &place, file, None)?;
                    new.push(&file.path);
                    Ok(())
                }
                _ => Err(moved(&place)),
            }
        });
        if let Err(e) = written {
            // NOTE: what did not come to lie there is not ccdash's
            now.files
                .retain(|path, _| known.contains_key(path) || new.contains(&path.as_str()));
            self.hold(now);
            return Err(e);
        }
        let old: Vec<String> = known
            .iter()
            .filter(|(path, _)| !wanted.files.iter().any(|file| file.path == **path))
            .filter_map(|(path, put)| {
                let place = place(path);
                let there = digest_at(base, &place).ok().flatten()?;
                (put.wrote(&there) && fs::remove_file(base.join(&place)).is_ok()).then_some(place)
            })
            .collect();
        prune(base, wanted.kind, old.iter());
        self.wrote(wanted, base.to_owned());
        info!(
            "wrote version {} of `{}` under {}",
            wanted.version,
            wanted.name,
            base.display()
        );
        Ok(())
    }

    /// Takes away the copy of an entry that was removed: whole, or, where
    /// a file of it was changed, not at all. Either way it is not
    /// ccdash's any more.
    fn take_away(&mut self, roots: &Roots, gone: &Gone) {
        let Some(at) = self.record.at(gone.kind, &gone.scope, &gone.name) else {
            return;
        };
        let Some(base) = base_of(roots, &gone.scope) else {
            return;
        };
        let known = self.record.entries[at].known(&base);
        let place = |path: &str| place_of(gone.kind, &gone.scope, &gone.name, path);
        let own = known
            .iter()
            .all(|(path, put)| match digest_at(&base, &place(path)) {
                Ok(None) => true,
                Ok(Some(there)) => put.wrote(&there),
                Err(()) => false,
            });
        if own {
            let places: Vec<String> = known.keys().map(|path| place(path)).collect();
            for place in &places {
                if let Err(e) = fs::remove_file(base.join(place))
                    && e.kind() != io::ErrorKind::NotFound
                {
                    // NOTE: still in the record: tried again with the next list
                    warn!("taking `{}` away: {e}", gone.name);
                    return;
                }
            }
            prune(&base, gone.kind, places.iter());
            info!("took `{}` away under {}", gone.name, base.display());
        } else {
            info!(
                "`{}` was removed in the hub and changed here: left under {}",
                gone.name,
                base.display()
            );
        }
        self.record.entries.remove(at);
        if let Err(e) = self.save() {
            warn!("the record of the written harness is not kept: {e}");
        }
    }
}

#[cfg(test)]
mod tests;
