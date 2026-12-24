//! What lies on this machine's disk of the files Claude Code reads, for
//! the hub to keep beside its own entries (`ToHub::HarnessFound`): in the
//! Claude directory, in each workspace's root and in each directory
//! directly under one, the `CLAUDE.md` files, the rules
//! (`rules/**/*.md`) and the skills (`skills/<name>/` with a `SKILL.md`),
//! contents and all.
//!
//! Left where it is: a `.claude/worktrees`, a plugin's directory, the
//! account's synced skills, commands, agents, settings, credentials and
//! every other file of the Claude directory; inside a skill, what is
//! hidden (a name that starts with `.`).
//!
//! What is reached without a link below its place's directory (the Claude
//! directory, the workspace's root, the project's directory) is read. What
//! is reached through one, be it the item itself, its `.claude`, `rules`
//! or `skills`, a directory under them or a file of a skill, is read only
//! where one of these holds:
//!
//! - into the store: the link that leaves the place is written as an
//!   absolute path in the store ([`Roots::store`]: `/nix/store`, where
//!   Home Manager keeps what it links into a home), and everything from
//!   there on stays in the store. A link written as anything else whose
//!   target merely resolves into the store is not followed;
//! - a `CLAUDE.md` or a rule: what it leads to is a regular file whose
//!   name ends in `.md` and starts with no dot, in the item's place:
//!   anywhere in the Claude directory or in the project, and for a
//!   workspace's root directly in the root or under its `.claude`, never
//!   in a directory directly under the root (a project, whatever its
//!   name);
//! - in a skill: what a file or a directory of it leads to lies in the
//!   skill's own directory;
//! - a `.claude`, a `rules`, a `skills` or a skill's directory: what it
//!   leads to lies in the place (for a workspace's root under its
//!   `.claude`), and a directory under `rules` under that `rules`.
//!
//! A `CLAUDE.md`, a rule or a skill these keep out is reported with where
//! its link points ([`Found::link`]) and why, without its files, and so is
//! a skill that holds such a link; a `rules`, a `skills` or a directory
//! under `rules` that leads elsewhere is left where it is.
//!
//! The walk looks every path up itself, one name at a time from the
//! place's directory on ([`Walker::reach`]), so it knows each link on the
//! way as it is written. A file is opened by the path that came of it and
//! checked once it is open, before a byte is read ([`lies_at`]): the tree
//! may have changed in between.
//!
//! The walk goes by the shared crate's bounds: an item over one of a
//! version's limits, one that cannot be read and one whose main file is no
//! UTF-8 text are reported without their files, with the reason and what
//! was counted. It never fails as a whole: what is gone by the time it is
//! read is not there. A content is read again only when its file is
//! another or changed, and kept only for what was reported with its files
//! ([`Cache`]).

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    ffi::OsString,
    fs, io,
    io::Read as _,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::SystemTime,
};

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use tracing::{debug, info, warn};

use crate::{
    harness::{
        Encoding, File, Found, FoundFile, FoundKind, FoundPart, MAX_FILE_BYTES, MAX_FOUND_BYTES,
        MAX_FOUND_ITEMS, MAX_FOUND_LINK, MAX_FOUND_PART, MAX_FOUND_PROBLEM, MAX_RULE_DEPTH, Place,
        SKILL_FILE, check_found_files, check_found_shape, check_found_sizes, digest,
        found_file_name, tidy,
    },
    protocol::ToHub,
    workspace::Workspaces,
};

/// The protocol a hub takes `HarnessFound` from: an older one is not sent
/// it.
pub const SINCE: u32 = 31;

/// Claude Code's own directory under the Claude directory's `skills`.
const SYNCED: &str = "synced";
/// Directories of a skill that are no part of it, beside what is hidden.
pub(super) const NOT_OF_A_SKILL: &[&str] = &["node_modules", "__pycache__"];
/// Where Nix keeps what Home Manager links into a home.
const STORE: &str = "/nix/store";
/// The most files and directories looked at under one `rules` directory,
/// one skill, and directly under one workspace's root.
const MAX_ENTRIES: usize = 4096;
/// The most of what was left out that gets a line of its own in the log.
const MAX_SAID: usize = 8;
/// The most links followed on the way to one file or directory.
const MAX_LINKS: usize = 40;
/// Why an item has no files whose file was another one once it was open.
const CHANGED: &str = "it changed while it was read: not read";
/// Why a workspace's root has no files of a link that leads into one of
/// its projects.
const INTO_PROJECT: &str = "a link into a project: not read";
/// Why a `CLAUDE.md` or a rule has no file that leads to another kind of
/// file of its place.
const NO_MARKDOWN: &str = "a link to what is no Markdown file: not read";

/// The places a walk looks in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Roots {
    /// The Claude directory.
    pub claude: PathBuf,
    /// Each workspace's name with its root, by name.
    pub workspaces: Vec<(String, PathBuf)>,
    /// The one directory a link may lead into from every place, where the
    /// link is written as an absolute path in it: the Nix store, whose
    /// files every user of the machine reads anyway.
    pub store: PathBuf,
}

impl Roots {
    /// The Claude directory `claude` and the roots of `workspaces`.
    pub fn of(claude: &Path, workspaces: &Workspaces) -> Self {
        let mut roots: Vec<(String, PathBuf)> = workspaces
            .entries()
            .into_iter()
            .map(|workspace| (workspace.name, PathBuf::from(workspace.dir)))
            .collect();
        roots.sort();
        Self {
            claude: claude.to_owned(),
            workspaces: roots,
            store: PathBuf::from(STORE),
        }
    }
}

/// How a file is opened for reading. The walk hands it a path it looked
/// up itself (no name of it was a link then) and checks what it got before
/// it reads a byte ([`lies_at`]).
pub type OpenFile<'a> = dyn Fn(&Path) -> io::Result<fs::File> + 'a;

/// Opens `path` on the disk ([`OpenFile`]): never through a link in its
/// last name, and never waiting (a FIFO has no writer to wait for). A name
/// before the last one that became a link since the path was looked up is
/// followed all the same: the walk tells by what was opened.
///
/// # Errors
///
/// The file system's own.
pub fn open_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    options.open(path)
}

/// Why a file gave no content.
#[derive(Debug)]
enum Miss {
    /// It is not there any more.
    Gone,
    /// What was opened is not the file that lies at its path.
    Changed,
    /// It cannot be read.
    Failed(io::Error),
}

impl Miss {
    /// What a failed open says: a file that is gone, a last name that
    /// became a link, or the file system's own.
    fn of(e: io::Error) -> Self {
        #[cfg(unix)]
        if e.raw_os_error() == Some(libc::ELOOP) {
            return Self::Changed;
        }
        match e.kind() {
            io::ErrorKind::NotFound => Self::Gone,
            _ => Self::Failed(e),
        }
    }
}

/// Whether the open `file`, with `meta` asked of its handle, is the file
/// that lies at `real` now, the path it was opened by.
///
/// Between the look-up of the path and the open a name on the way may
/// have become a link, and the open followed it: out of the place. What
/// is asked, and what it holds against:
///
/// - On Linux, the kernel says where the open file lies
///   (`/proc/self/fd`): its own path, through no link, whatever the names
///   on the way were at the open or are since. A file that lies elsewhere
///   than at `real` does not pass, whatever is swapped and when.
/// - Everywhere, the path is resolved again and must come out as it is
///   (no name of it is a link), and on Unix the file that lies there,
///   asked without following a link in the last name, must be the one
///   that was opened: the same file of the same device. These are two
///   looks at two moments. They refuse a swap that still stands, and one
///   undone before both. They do not refuse a name swapped back before
///   the first look and forth again before the second: off Linux, and on
///   a Linux without `/proc`, that much is left, two more exchanges timed
///   between two calls of this function.
/// - Off Unix there is no file number to compare: the path resolved
///   again is all.
fn lies_at(file: &fs::File, meta: &fs::Metadata, real: &Path) -> bool {
    if fs::canonicalize(real).ok().as_deref() != Some(real) {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let same = |there: fs::Metadata| (there.dev(), there.ino()) == (meta.dev(), meta.ino());
        if !fs::symlink_metadata(real).is_ok_and(same) {
            return false;
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd as _;
        // NOTE: no /proc (a sandbox without one): the two looks above are all
        let told = fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()));
        if told.is_ok_and(|at| at != real) {
            return false;
        }
    }
    #[cfg(not(unix))]
    let _ = meta;
    #[cfg(not(target_os = "linux"))]
    let _ = file;
    true
}

/// Reads the file at the resolved path `real` through `open`: its first
/// [`MAX_FILE_BYTES`] and one more, so a file that grew past the limit is
/// told, with what its handle says of it. A regular file alone, and only
/// the one that lies at the path ([`lies_at`]).
///
/// # Errors
///
/// [`Miss`]: gone, another file than the path's, or what the file system
/// says (`InvalidInput` for what is no regular file).
fn read(open: &OpenFile<'_>, real: &Path) -> Result<(Vec<u8>, fs::Metadata), Miss> {
    let file = open(real).map_err(Miss::of)?;
    let meta = file.metadata().map_err(Miss::of)?;
    if !lies_at(&file, &meta, real) {
        return Err(Miss::Changed);
    }
    if !meta.is_file() {
        let kind = io::ErrorKind::InvalidInput;
        return Err(Miss::Failed(io::Error::new(kind, "no regular file")));
    }
    let mut bytes = Vec::new();
    let read = file.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes);
    read.map_err(Miss::Failed)?;
    Ok((bytes, meta))
}

/// What tells a file from another one and from itself after a change,
/// without reading it: its size and times, and on Unix which file of
/// which device it is. A Nix store's files all have the same time, so a
/// link that points to another one of the same size is told by the file.
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: SystemTime,
    /// The device, the file's number on it, and when its inode changed.
    #[cfg(unix)]
    node: (u64, u64, i64, i64),
    /// When it was made.
    #[cfg(not(unix))]
    node: Option<SystemTime>,
}

impl Stamp {
    /// The stamp of the file with `meta`; none where the file system tells
    /// no time of it: such a file is read every time.
    fn of(meta: &fs::Metadata) -> Option<Self> {
        #[cfg(unix)]
        let node = {
            use std::os::unix::fs::MetadataExt as _;
            (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
        };
        #[cfg(not(unix))]
        let node = meta.created().ok();
        Some(Self {
            len: meta.len(),
            modified: meta.modified().ok()?,
            node,
        })
    }
}

/// One file as it was last read.
struct Cached {
    stamp: Stamp,
    digest: String,
    content: Arc<Vec<u8>>,
}

/// The contents of the files the last walk reported, by their resolved
/// path: a walk reads a file again only when another file is there or it
/// changed ([`Stamp`]). Nothing is kept of a file whose item went without
/// its files.
#[derive(Default)]
pub struct Cache {
    files: HashMap<PathBuf, Cached>,
    /// What the walk under way has looked at; the rest is dropped at its
    /// end.
    seen: HashSet<PathBuf>,
}

/// One file of an item that was read.
struct Piece {
    /// Within the item.
    path: String,
    /// Where it was read: its resolved path.
    at: PathBuf,
    executable: bool,
    digest: String,
    content: Arc<Vec<u8>>,
}

/// One file of a skill before it is read.
struct Listed {
    /// Within the skill.
    path: String,
    /// Its resolved path.
    at: PathBuf,
    meta: fs::Metadata,
}

/// Where a resolved path lies, seen from a place.
#[derive(Debug, PartialEq, Eq)]
enum Lies {
    /// In the place.
    In,
    /// In a directory directly under the workspace's root the place is: a
    /// project, whatever its name.
    Project,
    /// Out of the place.
    Out,
}

/// What a path of a place leads to ([`Walker::reach`]).
struct Reached {
    /// The file or directory itself: no name of this path is a link.
    real: PathBuf,
    /// The directory the path's last name was looked up in, resolved.
    from: PathBuf,
    /// Where the first link on the way points, as it is written, with the
    /// names of the path that come after it; none: no name of the path is
    /// a link.
    link: Option<String>,
    /// Whether it lies in the store and was reached as the store may be:
    /// by a link of the place written as an absolute path in the store,
    /// and in the store from there on.
    stored: bool,
}

/// One place a walk looks in, with its directory.
struct Spot {
    place: Place,
    /// The place's directory as the file system names it.
    root: PathBuf,
}

impl Spot {
    /// Where `real` lies, a resolved path, as what a link of this place
    /// may lead to: a directory `dir`, or a file. A workspace's root has
    /// its own files directly in it and its directories under its
    /// `.claude`; every other directory in it is a project's.
    fn lies(&self, real: &Path, dir: bool) -> Lies {
        let Ok(rest) = real.strip_prefix(&self.root) else {
            return Lies::Out;
        };
        if self.place.workspace.is_none() || self.place.project.is_some() {
            return Lies::In;
        }
        let mut names = rest.components();
        match names.next() {
            Some(first) if first.as_os_str() == ".claude" => Lies::In,
            Some(_) if !dir && names.next().is_none() => Lies::In,
            Some(_) => Lies::Project,
            None => Lies::Out,
        }
    }

    /// Why what a link of this place leads to is not read, `reached` a
    /// directory `dir` or a file; none where it is: reached without a
    /// link, into the store, or in the place.
    fn kept_out(&self, reached: &Reached, dir: bool) -> Option<String> {
        if reached.link.is_none() || reached.stored {
            return None;
        }
        match self.lies(&reached.real, dir) {
            Lies::In => None,
            Lies::Project => Some(INTO_PROJECT.to_owned()),
            Lies::Out => Some(self.leaves()),
        }
    }

    /// What a link leaves that leads out of this place.
    fn named(&self) -> &'static str {
        match (&self.place.workspace, &self.place.project) {
            (None, _) => "the Claude directory",
            (Some(_), None) => "its workspace's root",
            (Some(_), Some(_)) => "its project",
        }
    }

    /// Why an item that is a link out of this place has no files.
    fn leaves(&self) -> String {
        format!("a link that leaves {}: not read", self.named())
    }
}

/// What an item holds: its files, or why they were not read.
enum Body {
    Read(Vec<Piece>),
    Unread {
        problem: String,
        count: u32,
        bytes: u64,
    },
}

impl Body {
    fn unread(problem: &str, count: usize, bytes: u64) -> Self {
        Self::Unread {
            problem: tidy(problem, MAX_FOUND_PROBLEM),
            count: u32::try_from(count).unwrap_or(u32::MAX),
            bytes,
        }
    }
}

/// One thing the walk found.
struct Item {
    place: Place,
    kind: FoundKind,
    path: String,
    link: Option<String>,
    body: Body,
}

impl Item {
    /// The item as the link carries it: a file as text, or in base64 where
    /// it is no text or text that would be longer written out.
    fn found(&self) -> Found {
        let (problem, count, bytes, files) = match &self.body {
            Body::Unread {
                problem,
                count,
                bytes,
            } => (Some(problem.clone()), *count, *bytes, Vec::new()),
            Body::Read(pieces) => {
                let files = pieces.iter().map(|piece| {
                    let (content, encoding) = written(&piece.content);
                    FoundFile {
                        path: piece.path.clone(),
                        content,
                        encoding,
                        executable: piece.executable,
                    }
                });
                (None, 0, 0, files.collect())
            }
        };
        Found {
            place: self.place.clone(),
            kind: self.kind,
            path: self.path.clone(),
            link: self.link.clone(),
            problem,
            count,
            bytes,
            files,
        }
    }
}

/// How many bytes `text` takes as a JSON string, without its quotes.
fn json_len(text: &str) -> usize {
    text.bytes()
        .map(|byte| match byte {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' | 0x08 | 0x0c => 2,
            0..=0x1f => 6,
            _ => 1,
        })
        .sum()
}

/// `content` as the link carries it: the text itself, unless it is none
/// or base64 is shorter.
fn written(content: &[u8]) -> (String, Encoding) {
    match std::str::from_utf8(content) {
        Ok(text) if json_len(text) <= content.len().div_ceil(3) * 4 => {
            (text.to_owned(), Encoding::Text)
        }
        _ => (B64.encode(content), Encoding::Base64),
    }
}

/// Counts what is written to it.
struct Counter(usize);

impl io::Write for Counter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What one walk found.
pub struct Walked {
    items: Vec<Item>,
    /// How many items more than [`MAX_FOUND_ITEMS`] there are.
    pub over: usize,
    /// What was left out and why: a name that cannot be reported, a
    /// directory with more in it than is looked at.
    pub left_out: Vec<String>,
    /// The directories of rules and skills that were not looked at, each
    /// with where a link leads it and why: nothing in one is an item, so
    /// the hub hears nothing of them and the log is where they are named.
    pub linked_out: Vec<String>,
}

impl Walked {
    /// What tells this walk's findings from another's: a digest over every
    /// item's place, path, link and files, or why it was not read.
    pub fn fingerprint(&self) -> String {
        let mut all = String::new();
        for item in &self.items {
            all.push_str(&format!(
                "{:?}\0{:?}\0{}\0{}\0{:?}\n",
                item.place.workspace,
                item.place.project,
                item.kind.name(),
                item.path,
                item.link
            ));
            match &item.body {
                Body::Unread {
                    problem,
                    count,
                    bytes,
                } => all.push_str(&format!("unread\0{problem}\0{count}\0{bytes}\n")),
                Body::Read(pieces) => {
                    for piece in pieces {
                        all.push_str(&format!(
                            "{}\0{}\0{}\n",
                            piece.path, piece.executable, piece.digest
                        ));
                    }
                }
            }
        }
        digest(all.as_bytes())
    }

    /// The report as the messages that carry it, each handed to `send`:
    /// the items in parts of at most [`MAX_FOUND_PART`] bytes as they are
    /// written (one item alone may be more), the last one marked, and one
    /// empty part where nothing was found.
    pub fn send(&self, walk: u64, send: &dyn Fn(ToHub)) {
        let (mut part, mut items, mut weight) = (0_u32, Vec::new(), 0_usize);
        for item in &self.items {
            let found = item.found();
            let mut counter = Counter(0);
            // NOTE: a counter takes every write: the size alone is wanted
            let _ = serde_json::to_writer(&mut counter, &found);
            if !items.is_empty() && weight + counter.0 > MAX_FOUND_PART {
                send(ToHub::HarnessFound(FoundPart {
                    walk,
                    part,
                    last: false,
                    items: std::mem::take(&mut items),
                }));
                part += 1;
                weight = 0;
            }
            weight += counter.0;
            items.push(found);
        }
        send(ToHub::HarnessFound(FoundPart {
            walk,
            part,
            last: true,
            items,
        }));
    }
}

/// Where the link `at` points, as it is written; none for what is no
/// link.
fn target(at: &Path) -> Option<String> {
    let target = fs::read_link(at).ok()?;
    Some(target.to_string_lossy().into_owned())
}

/// The names in `dir`, sorted; none for a directory that is not there or
/// cannot be listed, and none of the names that are no UTF-8 text.
fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// Whether the file with `meta` may run; never on Windows.
fn runs(meta: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

/// Goes where the link's target `to` says, from the link's directory `at`:
/// a rooted one starts over, and its names are the next ones of `todo`.
fn follow(to: &Path, at: &mut PathBuf, todo: &mut Vec<OsString>) {
    let mut names = Vec::new();
    if to.has_root() {
        at.clear();
    }
    for part in to.components() {
        match part {
            Component::Prefix(_) | Component::RootDir => at.push(part.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => names.push(OsString::from("..")),
            Component::Normal(name) => names.push(name.to_owned()),
        }
    }
    todo.extend(names.into_iter().rev());
}

/// A walk under way.
struct Walker<'a> {
    cache: &'a mut Cache,
    open: &'a OpenFile<'a>,
    /// The Claude directory as the file system names it.
    claude: Option<PathBuf>,
    /// The store as it is written and as the file system names it; none:
    /// there is none here.
    store: Option<(PathBuf, PathBuf)>,
    /// The workspaces' roots as the file system names them.
    roots: HashSet<PathBuf>,
    items: Vec<Item>,
    /// The bytes of the items that were read.
    bytes: u64,
    over: usize,
    left_out: Vec<String>,
    linked_out: Vec<String>,
}

/// Where a look-up stands with the store ([`Walker::reach`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lane {
    /// No link of the place has led into the store.
    Place,
    /// A link of the place written as a path in the store was followed,
    /// and nothing since has led out of the store.
    Store,
    /// Something in the store led out of it again.
    Left,
}

impl Walker<'_> {
    /// Whether the machine's items are as many as are reported: one more
    /// is counted and not read.
    fn full(&mut self) -> bool {
        let full = self.items.len() >= MAX_FOUND_ITEMS;
        if full {
            self.over += 1;
        }
        full
    }

    /// The names below the store of `to`, a link's target as it is
    /// written; none for what is no absolute path in the store, written
    /// without a `..`.
    fn in_store(&self, to: &Path) -> Option<Vec<OsString>> {
        let (written, _) = self.store.as_ref()?;
        let rest = to.strip_prefix(written).ok()?;
        let name = |part| match part {
            Component::Normal(name) => Some(name.to_owned()),
            _ => None,
        };
        let names: Option<Vec<OsString>> = rest.components().map(name).collect();
        names.filter(|names| written.is_absolute() && !names.is_empty())
    }

    /// What `path` leads to, a path of the place of `spot` with `/`
    /// between its names: looked up one name at a time from the place's
    /// directory on, as the file system does it, so that every link on the
    /// way is seen as it is written. A link of the place that is written
    /// as an absolute path in the store leads into the store; what a link
    /// written in another way leads to is in the store by chance, and not
    /// reached as the store may be.
    ///
    /// # Errors
    ///
    /// The file system's own for a name that is not there or cannot be
    /// looked at, and `InvalidInput` for more than [`MAX_LINKS`] links.
    fn reach(&self, spot: &Spot, path: &str) -> io::Result<Reached> {
        let mut todo: Vec<OsString> = path.split('/').rev().map(OsString::from).collect();
        let (mut at, mut from, mut link) = (spot.root.clone(), None, None);
        let (mut lane, mut links) = (Lane::Place, 0_usize);
        while let Some(name) = todo.pop() {
            // NOTE: the path's own names lie under the ones links put before them
            if todo.is_empty() && from.is_none() {
                from = Some(at.clone());
            }
            if name == ".." {
                at.pop();
            } else {
                let next = at.join(&name);
                if !fs::symlink_metadata(&next)?.file_type().is_symlink() {
                    at = next;
                } else {
                    links += 1;
                    let to = fs::read_link(&next)?;
                    if links > MAX_LINKS || to.as_os_str().is_empty() {
                        return Err(io::Error::from(io::ErrorKind::InvalidInput));
                    }
                    if link.is_none() {
                        let mut text = to.to_string_lossy().into_owned();
                        for name in todo.iter().rev() {
                            text.push('/');
                            text.push_str(&name.to_string_lossy());
                        }
                        link = Some(text);
                    }
                    let stored = self.in_store(&to);
                    let enters = match lane {
                        Lane::Place => spot.lies(&next, false) == Lies::In,
                        Lane::Store => true,
                        Lane::Left => false,
                    };
                    match (stored, &self.store) {
                        (Some(names), Some((_, store))) if enters => {
                            lane = Lane::Store;
                            at.clone_from(store);
                            todo.extend(names.into_iter().rev());
                        }
                        _ => follow(&to, &mut at, &mut todo),
                    }
                }
            }
            let inside = |(_, store): &(PathBuf, PathBuf)| at.starts_with(store);
            if lane == Lane::Store && !self.store.as_ref().is_some_and(inside) {
                lane = Lane::Left;
            }
        }
        let store = self.store.as_ref().map(|(_, store)| store);
        Ok(Reached {
            stored: lane == Lane::Store && Some(&at) != store,
            from: from.unwrap_or_else(|| spot.root.clone()),
            real: at,
            link,
        })
    }

    /// Why an item of `bytes` more is reported without its files: the
    /// machine's would hold more than [`MAX_FOUND_BYTES`] with them.
    fn too_much(&self, bytes: u64) -> Option<String> {
        (self.bytes + bytes > MAX_FOUND_BYTES as u64).then(|| {
            format!("with it this machine's files would hold more than {MAX_FOUND_BYTES} bytes")
        })
    }

    /// Drops what was kept of `pieces`: their item goes without them.
    fn forget(&mut self, pieces: &[Piece]) {
        for piece in pieces {
            self.cache.files.remove(&piece.at);
        }
    }

    /// Adds an item: without its files where the machine's would hold
    /// more than [`MAX_FOUND_BYTES`] with them.
    fn push(&mut self, mut item: Item) {
        if let Body::Read(pieces) = &item.body {
            let bytes: u64 = pieces.iter().map(|piece| piece.content.len() as u64).sum();
            if let Some(problem) = self.too_much(bytes) {
                self.forget(pieces);
                item.body = Body::unread(&problem, pieces.len(), bytes);
            } else {
                self.bytes += bytes;
            }
        }
        self.items.push(item);
    }

    /// The content of the file at the resolved path `real` with its
    /// digest: as it was last read where the same file is there unchanged
    /// ([`Stamp`], `meta` asked of the path), else read now ([`read`]) and
    /// kept by what its handle says of it.
    fn content(
        &mut self,
        real: &Path,
        meta: &fs::Metadata,
    ) -> Result<(String, Arc<Vec<u8>>), Miss> {
        self.cache.seen.insert(real.to_owned());
        if let Some(kept) = self.cache.files.get(real)
            && Some(&kept.stamp) == Stamp::of(meta).as_ref()
        {
            return Ok((kept.digest.clone(), kept.content.clone()));
        }
        self.cache.files.remove(real);
        let (content, opened) = read(self.open, real)?;
        let content = Arc::new(content);
        let digest = digest(&content);
        // NOTE: not the length that was read: it changed meanwhile, and is read again next time
        if let Some(stamp) = Stamp::of(&opened).filter(|_| content.len() as u64 == opened.len()) {
            let kept = Cached {
                stamp,
                digest: digest.clone(),
                content: content.clone(),
            };
            self.cache.files.insert(real.to_owned(), kept);
        }
        Ok((digest, content))
    }

    /// What `pieces` are as an item's body: the files, or why the item is
    /// none a version could hold ([`check_found_files`]).
    fn body(&mut self, kind: FoundKind, pieces: Vec<Piece>) -> Body {
        let files: Vec<File> = pieces
            .iter()
            .map(|piece| File {
                path: piece.path.clone(),
                content: piece.content.to_vec(),
                executable: piece.executable,
            })
            .collect();
        match check_found_files(kind, &files) {
            Ok(()) => Body::Read(pieces),
            Err(why) => {
                self.forget(&pieces);
                let bytes = files.iter().map(|file| file.content.len() as u64).sum();
                Body::unread(&why, files.len(), bytes)
            }
        }
    }

    /// A `CLAUDE.md` or a rule: the file named `path` in the place of
    /// `spot`, where there is one.
    fn one(&mut self, spot: &Spot, kind: FoundKind, path: String) {
        if let Ok(reached) = self.reach(spot, &path) {
            self.file(spot, kind, path, &reached);
        }
    }

    /// A `CLAUDE.md` or a rule: the file `reached` by `path` in the place
    /// of `spot`. One a link leads to is read where it lies in the store,
    /// or is a Markdown file of the place, and else reported with why;
    /// what is no regular file is not there.
    fn file(&mut self, spot: &Spot, kind: FoundKind, path: String, reached: &Reached) {
        let Ok(meta) = fs::symlink_metadata(&reached.real) else {
            return;
        };
        let name = |real: &Path| real.file_name()?.to_str().map(str::to_ascii_lowercase);
        // NOTE: a hidden file is no instruction, whatever it is called: `.env.md`
        let markdown = |name: String| name.ends_with(".md") && !name.starts_with('.');
        let markdown = name(&reached.real).is_some_and(markdown);
        let plain = reached.link.is_none() || reached.stored;
        let kept_out = spot
            .kept_out(reached, false)
            .or_else(|| (!plain && !markdown).then(|| NO_MARKDOWN.to_owned()));
        if meta.is_dir() || !(kept_out.is_some() || meta.is_file()) {
            return;
        }
        if let Err(why) = check_found_shape(&spot.place, kind, &path) {
            self.left_out.push(why);
            return;
        }
        if self.full() {
            return;
        }
        let name = found_file_name(&path).to_owned();
        let sized = check_found_sizes([(name.as_str(), meta.len())]);
        let body = if let Some(why) = kept_out {
            Body::unread(&why, 1, 0)
        } else if let Some(why) = sized.err().or_else(|| self.too_much(meta.len())) {
            Body::unread(&why, 1, meta.len())
        } else {
            match self.content(&reached.real, &meta) {
                Err(Miss::Gone) => return,
                Err(Miss::Changed) => Body::unread(CHANGED, 1, 0),
                Err(Miss::Failed(e)) => {
                    Body::unread(&format!("`{name}` cannot be read: {e}"), 1, meta.len())
                }
                Ok((digest, content)) => {
                    let piece = Piece {
                        path: name,
                        at: reached.real.clone(),
                        executable: false,
                        digest,
                        content,
                    };
                    self.body(kind, vec![piece])
                }
            }
        };
        self.push(Item {
            place: spot.place.clone(),
            kind,
            path,
            link: reached
                .link
                .as_deref()
                .map(|link| tidy(link, MAX_FOUND_LINK)),
            body,
        });
    }

    /// The directory named `named` in the place of `spot` (`rules`,
    /// `.claude/skills`), as the file system names it; none where it is
    /// not there, or a link on the way leads elsewhere than into the place
    /// or the store.
    fn container(&mut self, spot: &Spot, named: &str) -> Option<PathBuf> {
        let reached = self.reach(spot, named).ok()?;
        if let Some(why) = spot.kept_out(&reached, true) {
            self.not_listed(spot, named, &reached, why.trim_end_matches(": not read"));
            return None;
        }
        Some(reached.real)
    }

    /// Notes that the directory named `named` in the place of `spot` is
    /// not looked at ([`Walked::linked_out`]): `reached` through a link
    /// that leads elsewhere, which is `why`.
    fn not_listed(&mut self, spot: &Spot, named: &str, reached: &Reached, why: &str) {
        // NOTE: as many as a report has items: a tree of links fills no memory
        if self.linked_out.len() >= MAX_FOUND_ITEMS {
            return;
        }
        let at = spot.root.join(named);
        let to = tidy(reached.link.as_deref().unwrap_or_default(), MAX_FOUND_LINK);
        // NOTE: names of the disk, quoted: a line break in one is no line of the log
        self.linked_out.push(format!(
            "{at:?} leads to {to:?}, {why}: nothing in it is listed"
        ));
    }

    /// The rules under the directory named `named` in the place of `spot`
    /// (`rules` or `.claude/rules`): every `*.md` at most
    /// [`MAX_RULE_DEPTH`] directories down, no directory twice. A
    /// directory that is a link is gone into where it stays under that
    /// `rules` or leads into the store.
    fn rules(&mut self, spot: &Spot, named: &str) {
        let Some(rules) = self.container(spot, named) else {
            return;
        };
        let mut entered = HashSet::new();
        let mut looked = 0_usize;
        // each: the resolved directory, its path in the place, how deep
        let mut todo = vec![(rules.clone(), named.to_owned(), 0_usize)];
        while let Some((dir, named, depth)) = todo.pop() {
            // NOTE: a link back to a directory above would list it again
            if !entered.insert(dir.clone()) {
                continue;
            }
            let mut below = Vec::new();
            for name in names(&dir) {
                looked += 1;
                if looked > MAX_ENTRIES {
                    self.left_out.push(format!(
                        "{named:?}: more than {MAX_ENTRIES} files and directories, the rest is \
                        not looked at"
                    ));
                    return;
                }
                let path = format!("{named}/{name}");
                let Ok(reached) = self.reach(spot, &path) else {
                    continue;
                };
                // NOTE: another directory than the one listed: the name is none of this path's
                if reached.from != dir {
                    continue;
                }
                let is_dir = fs::symlink_metadata(&reached.real).is_ok_and(|meta| meta.is_dir());
                if !is_dir {
                    if name.ends_with(".md") {
                        self.file(spot, FoundKind::Rule, path, &reached);
                    }
                    continue;
                }
                if depth >= MAX_RULE_DEPTH || name.starts_with('.') {
                    continue;
                }
                if reached.stored || reached.real.starts_with(&rules) {
                    below.push((reached.real, path, depth + 1));
                } else {
                    self.not_listed(spot, &path, &reached, "a link that leaves its `rules`");
                }
            }
            // NOTE: a stack: the last pushed is next, so the names stay in order
            todo.extend(below.into_iter().rev());
        }
    }

    /// The files of the skill named `path` in the place of `spot`, in the
    /// resolved directory `skill`, by their path within it; none of what
    /// is hidden. A file or a directory of it that is a link is followed
    /// where it stays in the skill or leads into the store.
    ///
    /// # Errors
    ///
    /// Why they are not listed, as a sentence: too many of them, a name
    /// that is no text, the first link that leads out, a directory that
    /// was another one once it was listed.
    fn skill_files(&self, spot: &Spot, path: &str, skill: &Path) -> Result<Vec<Listed>, String> {
        let (mut files, mut looked) = (Vec::new(), 0_usize);
        let mut entered = HashSet::new();
        let mut todo = vec![(skill.to_owned(), String::new())];
        while let Some((dir, within)) = todo.pop() {
            // NOTE: a link back to a directory above would list it again
            if !entered.insert(dir.clone()) {
                continue;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            // NOTE: by name: a directory two names lead to is listed under the same one every time
            let mut entries: Vec<_> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name())
                .collect();
            entries.sort();
            let mut below = Vec::new();
            for entry in entries {
                looked += 1;
                if looked > MAX_ENTRIES {
                    return Err(format!(
                        "more than {MAX_ENTRIES} files and directories in it"
                    ));
                }
                if entry.as_encoded_bytes().first() == Some(&b'.') {
                    continue;
                }
                let Ok(name) = entry.into_string() else {
                    return Err("a file in it has a name that is no UTF-8 text".into());
                };
                if NOT_OF_A_SKILL.contains(&name.as_str()) {
                    continue;
                }
                let own = format!("{within}{name}");
                let Ok(reached) = self.reach(spot, &format!("{path}/{own}")) else {
                    continue;
                };
                if reached.from != dir {
                    return Err(CHANGED.to_owned());
                }
                let stays = reached.stored || reached.real.starts_with(skill);
                if reached.link.is_some() && !stays {
                    return Err(format!("`{own}` is a link that leaves the skill: not read"));
                }
                let Ok(meta) = fs::symlink_metadata(&reached.real) else {
                    continue;
                };
                if meta.is_dir() {
                    below.push((reached.real, format!("{own}/")));
                } else if meta.is_file() {
                    files.push(Listed {
                        path: own,
                        at: reached.real,
                        meta,
                    });
                }
            }
            // NOTE: a stack: the name to look up next is the last one pushed
            todo.extend(below.into_iter().rev());
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(files)
    }

    /// A skill: the directory named `path` in the place of `spot`, with a
    /// `SKILL.md`, as it was listed in the resolved directory `listed`.
    /// One whose directory a link leads out of the place, and one that
    /// holds a link out of itself, is reported and not read; a plugin's is
    /// none.
    fn skill(&mut self, spot: &Spot, path: String, listed: &Path) {
        let Ok(reached) = self.reach(spot, &path) else {
            return;
        };
        let main = reached.real.join(SKILL_FILE);
        let is_dir = fs::symlink_metadata(&reached.real).is_ok_and(|meta| meta.is_dir());
        let plugin = reached.real.join(".claude-plugin/plugin.json").exists();
        if reached.from != listed || !is_dir || plugin {
            return;
        }
        if !fs::metadata(&main).is_ok_and(|meta| meta.is_file()) {
            return;
        }
        if let Err(why) = check_found_shape(&spot.place, FoundKind::Skill, &path) {
            self.left_out.push(why);
            return;
        }
        if self.full() {
            return;
        }
        let listed = match spot.kept_out(&reached, true) {
            Some(why) => Err(why),
            None => self.skill_files(spot, &path, &reached.real),
        };
        let body = match listed {
            Err(why) => Body::unread(&why, 0, 0),
            Ok(files) => {
                let sizes = files
                    .iter()
                    .map(|file| (file.path.as_str(), file.meta.len()));
                let bytes = files.iter().map(|file| file.meta.len()).sum();
                match check_found_sizes(sizes)
                    .err()
                    .or_else(|| self.too_much(bytes))
                {
                    Some(why) => Body::unread(&why, files.len(), bytes),
                    None => match self.skill_read(&files) {
                        Ok(Some(pieces)) => self.body(FoundKind::Skill, pieces),
                        Ok(None) => return,
                        Err(why) => Body::unread(&why, files.len(), bytes),
                    },
                }
            }
        };
        let link = reached.link.or_else(|| target(&main));
        self.push(Item {
            place: spot.place.clone(),
            kind: FoundKind::Skill,
            path,
            link: link.map(|link| tidy(&link, MAX_FOUND_LINK)),
            body,
        });
    }

    /// Reads a skill's `files`: none where its `SKILL.md` is gone by now,
    /// and without any other file that is.
    ///
    /// # Errors
    ///
    /// The first file that cannot be read or was another one once it was
    /// open, as a sentence.
    fn skill_read(&mut self, files: &[Listed]) -> Result<Option<Vec<Piece>>, String> {
        let mut pieces = Vec::with_capacity(files.len());
        for file in files {
            let why = match self.content(&file.at, &file.meta) {
                Ok((digest, content)) => {
                    pieces.push(Piece {
                        path: file.path.clone(),
                        at: file.at.clone(),
                        executable: runs(&file.meta),
                        digest,
                        content,
                    });
                    continue;
                }
                Err(Miss::Gone) if file.path != SKILL_FILE => continue,
                Err(Miss::Gone) => None,
                Err(Miss::Changed) => Some(CHANGED.to_owned()),
                Err(Miss::Failed(e)) => Some(format!("`{}` cannot be read: {e}", file.path)),
            };
            self.forget(&pieces);
            return why.map_or(Ok(None), Err);
        }
        Ok(Some(pieces))
    }

    /// The skills under the directory named `named` in the place of
    /// `spot` (`skills` or `.claude/skills`): each directory in it with a
    /// `SKILL.md`, not a hidden one, not a plugin's, and in the Claude
    /// directory not the account's own.
    fn skills(&mut self, spot: &Spot, named: &str) {
        let Some(skills) = self.container(spot, named) else {
            return;
        };
        for name in names(&skills) {
            let own = spot.place.workspace.is_none() && name == SYNCED;
            if !name.starts_with('.') && !own {
                self.skill(spot, format!("{named}/{name}"), &skills);
            }
        }
    }

    /// Whether `dir` is the Claude directory itself.
    fn is_claude(&self, dir: &Path) -> bool {
        self.claude.is_some() && fs::canonicalize(dir).ok() == self.claude
    }

    /// What the Claude directory holds: its `CLAUDE.md`, its rules and its
    /// skills.
    fn everywhere(&mut self) {
        let Some(root) = self.claude.clone() else {
            return;
        };
        let spot = Spot {
            place: Place::everywhere(),
            root,
        };
        self.one(&spot, FoundKind::File, "CLAUDE.md".into());
        self.rules(&spot, "rules");
        self.skills(&spot, "skills");
    }

    /// What a workspace's root or a project's directory holds, the place
    /// of `spot`: its `CLAUDE.md` files, and the rules and skills of its
    /// `.claude`.
    fn root(&mut self, spot: &Spot) {
        for name in ["CLAUDE.md", "CLAUDE.local.md"] {
            self.one(spot, FoundKind::File, name.to_owned());
        }
        // NOTE: a root that is the home directory: its `.claude` is reported as every session's
        if self.is_claude(&spot.root.join(".claude")) {
            return;
        }
        self.one(spot, FoundKind::File, ".claude/CLAUDE.md".into());
        self.rules(spot, ".claude/rules");
        self.skills(spot, ".claude/skills");
    }

    /// The workspace `name` at `dir`: its root, then each directory
    /// directly under it that is not hidden, not a link and not another
    /// workspace's root.
    fn workspace(&mut self, name: &str, dir: &Path) {
        let place = Place::workspace(name);
        if let Err(why) = place.check() {
            self.left_out.push(why);
            return;
        }
        let Ok(root) = fs::canonicalize(dir) else {
            return;
        };
        let spot = Spot { place, root };
        self.root(&spot);
        for (looked, project) in names(&spot.root).into_iter().enumerate() {
            if looked >= MAX_ENTRIES {
                self.left_out.push(format!(
                    "the workspace {name}: more than {MAX_ENTRIES} files and directories in its \
                    root, the rest is not looked at"
                ));
                break;
            }
            // NOTE: no link, under a resolved root: resolved itself
            let at = spot.root.join(&project);
            let own = fs::symlink_metadata(&at).is_ok_and(|meta| meta.is_dir());
            if project.starts_with('.') || !own || self.roots.contains(&at) {
                continue;
            }
            let place = Place::project(name, &project);
            match place.check() {
                Ok(()) => self.root(&Spot { place, root: at }),
                Err(why) => debug!("the harness found: {why}"),
            }
        }
    }
}

/// Walks `roots` and gives what is there, always in the same order: the
/// Claude directory first, then each workspace by name, its root before
/// its projects by name; in each the files, the rules (a directory's own
/// before those of the directories in it) and the skills, by name. At most
/// [`MAX_FOUND_ITEMS`] items, the rest counted. `cache` gives the contents
/// of the files that did not change and takes the ones that were read
/// through `open`, which is handed resolved paths alone: of regular files
/// the walk may read by its rule for links (the module's own words).
pub fn walk(roots: &Roots, cache: &mut Cache, open: &OpenFile<'_>) -> Walked {
    cache.seen.clear();
    let store = |real| (roots.store.clone(), real);
    let mut walker = Walker {
        cache,
        open,
        claude: fs::canonicalize(&roots.claude).ok(),
        store: fs::canonicalize(&roots.store).ok().map(store),
        roots: roots
            .workspaces
            .iter()
            .filter_map(|(_, dir)| fs::canonicalize(dir).ok())
            .collect(),
        items: Vec::new(),
        bytes: 0,
        over: 0,
        left_out: Vec::new(),
        linked_out: Vec::new(),
    };
    walker.everywhere();
    for (name, dir) in &roots.workspaces {
        walker.workspace(name, dir);
    }
    let Walker {
        items,
        over,
        left_out,
        linked_out,
        ..
    } = walker;
    let Cache { files, seen } = cache;
    files.retain(|path, _| seen.contains(path));
    Walked {
        items,
        over,
        left_out,
        linked_out,
    }
}

/// The lines of `now` that the walk before did not have (`last`, which
/// holds `now` from here on): a directory that is not looked at is named
/// once while it stays so, and again when where it leads changes or it
/// was looked at in between.
fn unsaid(last: &mut BTreeSet<String>, now: &[String]) -> Vec<String> {
    let new = now.iter().filter(|line| !last.contains(*line));
    let new: Vec<String> = new.cloned().collect();
    *last = now.iter().cloned().collect();
    new
}

/// What was last sent, with what the walks keep between them.
#[derive(Default)]
struct Kept {
    cache: Cache,
    /// The fingerprint of the last report that was sent.
    sent: Option<String>,
    /// How many reports were sent: the next one's number.
    walks: u64,
    /// The directories the last walk did not look at ([`unsaid`]).
    linked_out: BTreeSet<String>,
}

/// Walks the disk and reports what it found, one walk at a time. Cheap to
/// clone: every clone is the same reporter.
#[derive(Clone, Default)]
pub struct Reporter(Arc<Mutex<Kept>>);

impl Reporter {
    /// Walks `roots` and hands the report to `send` when it is forced
    /// (after a welcome: the hub may have forgotten) or says something
    /// else than the last one sent. Reads the disk: for a blocking thread.
    pub fn report(&self, roots: &Roots, force: bool, send: &dyn Fn(ToHub)) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let walked = walk(roots, &mut kept.cache, &open_file);
        // NOTE: no item, so no report says it: whoever wonders where the rules are reads it here
        let news = unsaid(&mut kept.linked_out, &walked.linked_out);
        for line in news.iter().take(MAX_SAID) {
            info!("the harness found: {line}");
        }
        if news.len() > MAX_SAID {
            let more = news.len() - MAX_SAID;
            info!("the harness found: {more} more directories that a link leads elsewhere");
        }
        let print = walked.fingerprint();
        if !force && kept.sent.as_deref() == Some(print.as_str()) {
            return;
        }
        if kept.sent.as_deref() != Some(print.as_str()) {
            if walked.over > 0 {
                warn!(
                    "the harness found: {} items more than the {MAX_FOUND_ITEMS} that are \
                    reported",
                    walked.over
                );
            }
            for why in walked.left_out.iter().take(MAX_SAID) {
                warn!("the harness found: left out: {why}");
            }
        }
        kept.walks += 1;
        walked.send(kept.walks, send);
        kept.sent = Some(print);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::fsx::Scratch;

    /// Writes `content` to `path` under `root`, with the directories on
    /// the way.
    fn put(root: &Path, path: &str, content: impl AsRef<[u8]>) {
        let at = root.join(path);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, content).unwrap();
    }

    /// A machine under `dir`: its Claude directory, and the workspaces
    /// `acme` and `personal`.
    fn roots(dir: &Path) -> Roots {
        for made in ["home/.claude", "acme", "personal"] {
            fs::create_dir_all(dir.join(made)).unwrap();
        }
        Roots {
            claude: dir.join("home/.claude"),
            workspaces: vec![
                ("acme".into(), dir.join("acme")),
                ("personal".into(), dir.join("personal")),
            ],
            store: dir.join("store"),
        }
    }

    fn found_of(walked: &Walked) -> Vec<Found> {
        walked.items.iter().map(Item::found).collect()
    }

    /// What a walk of `roots` finds, read from the disk.
    fn found(roots: &Roots) -> Vec<Found> {
        found_of(&walk(roots, &mut Cache::default(), &open_file))
    }

    /// One line an item: where, what, and its files or its problem.
    fn lines(found: &[Found]) -> Vec<String> {
        let line = |item: &Found| {
            let place = match (&item.place.workspace, &item.place.project) {
                (None, _) => "everywhere".to_owned(),
                (Some(workspace), None) => workspace.clone(),
                (Some(workspace), Some(project)) => format!("{workspace}/{project}"),
            };
            let files: Vec<&str> = item.files.iter().map(|file| file.path.as_str()).collect();
            let holds = match &item.problem {
                Some(_) => "unread".to_owned(),
                None => files.join(" "),
            };
            format!("{place}: {} {} [{holds}]", item.kind.name(), item.path)
        };
        found.iter().map(line).collect()
    }

    fn item<'a>(found: &'a [Found], path: &str) -> &'a Found {
        found
            .iter()
            .find(|item| item.path == path)
            .unwrap_or_else(|| panic!("no item at {path}: {:?}", lines(found)))
    }

    /// The bytes of a reported file.
    fn bytes(file: &FoundFile) -> Vec<u8> {
        match file.encoding {
            Encoding::Text => file.content.clone().into_bytes(),
            Encoding::Base64 => B64.decode(&file.content).unwrap(),
        }
    }

    #[cfg(unix)]
    fn link(to: &Path, at: &Path) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    #[cfg(unix)]
    fn may_run(at: &Path) {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(at, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn the_three_kinds_are_found_in_the_three_kinds_of_root_and_nothing_else() {
        let dir = Scratch::new("found-kinds");
        let roots = roots(&dir);
        for (path, text) in [
            ("home/.claude/CLAUDE.md", "# Mine\n"),
            ("home/.claude/rules/git.md", "Small commits.\n"),
            ("home/.claude/rules/api/errors.md", "Say why.\n"),
            ("home/.claude/rules/notes.txt", "no rule"),
            ("home/.claude/skills/release/SKILL.md", "# Release\n"),
            ("home/.claude/skills/release/scripts/tag.sh", "#!/bin/sh\n"),
            ("home/.claude/skills/release/.git/config", "[core]"),
            ("home/.claude/skills/release/node_modules/x/index.js", "x"),
            ("home/.claude/skills/release/__pycache__/x.pyc", "x"),
            ("home/.claude/skills/no-skill/README.md", "no SKILL.md"),
            ("home/.claude/skills/.hidden/SKILL.md", "hidden"),
            ("home/.claude/skills/synced/SKILL.md", "the account's"),
            (
                "home/.claude/skills/synced/one/skills/x/SKILL.md",
                "the account's",
            ),
            (
                "home/.claude/skills/plug/.claude-plugin/plugin.json",
                "{\"name\":\"plug\"}",
            ),
            ("home/.claude/skills/plug/SKILL.md", "a plugin's"),
            ("home/.claude/plugins/p/skills/s/SKILL.md", "a plugin's"),
            ("home/.claude/commands/ship.md", "a command"),
            ("home/.claude/agents/reviewer.md", "an agent"),
            ("home/.claude/settings.json", "{}"),
            ("home/.claude/.credentials.json", "{\"secret\":1}"),
            (
                "home/.claude/CLAUDE.local.md",
                "not one Claude Code reads there",
            ),
            ("acme/CLAUDE.md", "# Acme\n"),
            ("acme/CLAUDE.local.md", "Mine alone.\n"),
            ("acme/.claude/CLAUDE.md", "# Acme, again\n"),
            ("acme/.claude/rules/money.md", "In cents.\n"),
            ("acme/.claude/skills/pages/SKILL.md", "# Pages\n"),
            ("acme/.claude/settings.json", "{}"),
            ("acme/.claude/worktrees/task/CLAUDE.md", "a worktree's"),
            (
                "acme/.claude/worktrees/task/.claude/rules/x.md",
                "a worktree's",
            ),
            ("acme/.hidden/CLAUDE.md", "hidden"),
            ("acme/README.md", "no instruction"),
            ("acme/storefront/CLAUDE.md", "# Storefront\n"),
            ("acme/storefront/.claude/rules/tests.md", "Test it.\n"),
            (
                "acme/storefront/.claude/skills/deploy/SKILL.md",
                "# Deploy\n",
            ),
            (
                "acme/storefront/.claude/worktrees/t/CLAUDE.md",
                "a worktree's",
            ),
            (
                "acme/storefront/src/CLAUDE.md",
                "too deep to be a project's",
            ),
            ("acme/billing/README.md", "nothing Claude Code reads"),
            ("personal/notes/CLAUDE.local.md", "# Notes\n"),
        ] {
            put(&dir, path, text);
        }
        #[cfg(unix)]
        may_run(&dir.join("home/.claude/skills/release/scripts/tag.sh"));
        let found = found(&roots);
        assert_eq!(
            lines(&found),
            [
                "everywhere: file CLAUDE.md [CLAUDE.md]",
                "everywhere: rule rules/git.md [git.md]",
                "everywhere: rule rules/api/errors.md [errors.md]",
                "everywhere: skill skills/release [SKILL.md scripts/tag.sh]",
                "acme: file CLAUDE.md [CLAUDE.md]",
                "acme: file CLAUDE.local.md [CLAUDE.local.md]",
                "acme: file .claude/CLAUDE.md [CLAUDE.md]",
                "acme: rule .claude/rules/money.md [money.md]",
                "acme: skill .claude/skills/pages [SKILL.md]",
                "acme/storefront: file CLAUDE.md [CLAUDE.md]",
                "acme/storefront: rule .claude/rules/tests.md [tests.md]",
                "acme/storefront: skill .claude/skills/deploy [SKILL.md]",
                "personal/notes: file CLAUDE.local.md [CLAUDE.local.md]",
            ]
        );
        for item in &found {
            assert_eq!(item.check(), Ok(()), "{}", item.path);
            assert_eq!((item.link.as_ref(), item.count, item.bytes), (None, 0, 0));
        }
        let release = item(&found, "skills/release");
        assert_eq!(release.files[0].content, "# Release\n");
        assert_eq!(release.files[0].encoding, Encoding::Text);
        assert_eq!(
            (release.files[0].executable, release.files[1].executable),
            (false, cfg!(unix))
        );
        assert_eq!(release.name().as_deref(), Some("release"));
        assert_eq!(
            item(&found, "rules/api/errors.md").name().as_deref(),
            Some("api-errors")
        );
    }

    #[test]
    fn a_rule_lies_at_most_so_many_directories_down() {
        let dir = Scratch::new("found-depth");
        let roots = roots(&dir);
        put(&dir, "home/.claude/rules/a/b/c/d/deep.md", "read");
        put(&dir, "home/.claude/rules/a/b/c/d/e/deeper.md", "not read");
        put(&dir, "home/.claude/rules/.git/x.md", "not read");
        assert_eq!(
            lines(&found(&roots)),
            ["everywhere: rule rules/a/b/c/d/deep.md [deep.md]"]
        );
    }

    /// The paths a walk of `roots` read, with what it found.
    #[cfg(unix)]
    fn read_of(roots: &Roots) -> (Vec<PathBuf>, Vec<Found>) {
        let asked = Mutex::new(Vec::new());
        let read = |path: &Path| {
            asked.lock().unwrap().push(path.to_owned());
            open_file(path)
        };
        let found = found_of(&walk(roots, &mut Cache::default(), &read));
        (asked.into_inner().unwrap(), found)
    }

    /// One line an item that is a link: its path, where it points, and its
    /// files or its problem.
    #[cfg(unix)]
    fn links(found: &[Found], dir: &Path) -> Vec<String> {
        let under = dir.to_string_lossy().into_owned();
        let line = |item: &Found| {
            let files: Vec<&str> = item.files.iter().map(|file| file.path.as_str()).collect();
            let holds = item.problem.clone().unwrap_or_else(|| files.join(" "));
            let link = item.link.as_deref().unwrap_or("no link");
            let link = link.strip_prefix(&under).unwrap_or(link);
            format!("{} -> {link} [{holds}]", item.path)
        };
        found.iter().map(line).collect()
    }

    #[cfg(unix)]
    #[test]
    fn what_a_link_into_the_store_leads_to_is_read_and_a_link_out_of_the_store_is_not() {
        let dir = Scratch::new("found-store");
        let roots = roots(&dir);
        let store = dir.join("store");
        // as Home Manager lays it out: a link into a tree of links to the files
        put(&store, "aaa-claude.md", "# Linked\n");
        link(
            &store.join("aaa-claude.md"),
            &store.join("hm-files/.claude/CLAUDE.md"),
        );
        link(
            &store.join("hm-files/.claude/CLAUDE.md"),
            &roots.claude.join("CLAUDE.md"),
        );
        put(&store, "bbb-skill/SKILL.md", "# Linked skill\n");
        put(&store, "ccc-docs/guide.md", "in another store path\n");
        put(&store, "ddd-ref.md", "a file beside it\n");
        link(&store.join("ccc-docs"), &store.join("bbb-skill/docs"));
        link(&store.join("ddd-ref.md"), &store.join("bbb-skill/ref.md"));
        link(
            &store.join("bbb-skill"),
            &roots.claude.join("skills/linked"),
        );
        put(&store, "eee-skill.md", "# Real directory\n");
        link(
            &store.join("eee-skill.md"),
            &roots.claude.join("skills/real/SKILL.md"),
        );
        put(&store, "fff-rules/a.md", "A.\n");
        put(&store, "ggg-shared/c.md", "C.\n");
        link(&store.join("ggg-shared"), &store.join("fff-rules/shared"));
        link(&store.join("fff-rules"), &dir.join("acme/.claude/rules"));
        link(&store.join("ddd-ref.md"), &roots.claude.join("rules/b.md"));
        link(
            &store.join("ggg-shared"),
            &roots.claude.join("rules/shared"),
        );
        link(
            &store.join("nowhere.md"),
            &roots.claude.join("rules/broken.md"),
        );
        // a link in the store that leads out of it again, and a store that is asked for itself
        put(&dir, "dotfiles/claude/mine.md", "kept out of the store\n");
        link(
            &dir.join("dotfiles/claude/mine.md"),
            &store.join("hhh-out.md"),
        );
        link(
            &store.join("hhh-out.md"),
            &roots.claude.join("rules/out.md"),
        );
        link(&store, &roots.claude.join("rules/all"));
        // what only resolves into the store, by a link that is no path in it: `/etc/os-release`
        put(&store, "jjj-etc/os-release", "NAME=of the machine\n");
        link(&store.join("jjj-etc"), &dir.join("etc/static"));
        link(Path::new("static/os-release"), &dir.join("etc/os-release"));
        link(
            &store.join("../etc/os-release"),
            &roots.claude.join("rules/osrelease.md"),
        );
        link(
            Path::new("../../../store/ddd-ref.md"),
            &roots.claude.join("rules/relative.md"),
        );
        link(
            &store.join("../store/ddd-ref.md"),
            &roots.claude.join("rules/dotdot.md"),
        );
        put(
            &store,
            "iii-project/CLAUDE.md",
            "a linked directory is no project",
        );
        link(&store.join("iii-project"), &dir.join("acme/linked"));
        let (read, found) = read_of(&roots);
        assert_eq!(
            links(&found, &store),
            [
                "CLAUDE.md -> /hm-files/.claude/CLAUDE.md [CLAUDE.md]",
                "rules/b.md -> /ddd-ref.md [b.md]",
                "rules/dotdot.md -> /../store/ddd-ref.md [a link that leaves the Claude directory: \
                not read]",
                "rules/osrelease.md -> /../etc/os-release [a link that leaves the Claude \
                directory: not read]",
                "rules/out.md -> /hhh-out.md [a link that leaves the Claude directory: not read]",
                "rules/relative.md -> ../../../store/ddd-ref.md [a link that leaves the Claude \
                directory: not read]",
                "rules/shared/c.md -> /ggg-shared/c.md [c.md]",
                "skills/linked -> /bbb-skill [SKILL.md docs/guide.md ref.md]",
                "skills/real -> /eee-skill.md [SKILL.md]",
                ".claude/rules/a.md -> /fff-rules/a.md [a.md]",
                ".claude/rules/shared/c.md -> /fff-rules/shared/c.md [c.md]",
            ]
        );
        for item in &found {
            assert_eq!(item.check(), Ok(()), "{}", item.path);
        }
        let store = fs::canonicalize(&store).unwrap();
        assert!(read.iter().all(|path| path.starts_with(&store)), "{read:?}");
        let names: Vec<_> = read.iter().filter_map(|path| path.file_name()).collect();
        assert!(!names.iter().any(|name| *name == "os-release"), "{read:?}");
        // without the store nothing of it is read: each link leaves its place
        let mut bare = roots.clone();
        bare.store = dir.join("no-store");
        let (read, found) = read_of(&bare);
        assert_eq!(read, [] as [PathBuf; 0]);
        let unread: Vec<String> = links(&found, &dir.join("store"));
        assert_eq!(
            unread,
            [
                "CLAUDE.md -> /hm-files/.claude/CLAUDE.md [a link that leaves the Claude \
                directory: not read]",
                "rules/b.md -> /ddd-ref.md [a link that leaves the Claude directory: not read]",
                "rules/dotdot.md -> /../store/ddd-ref.md [a link that leaves the Claude directory: \
                not read]",
                "rules/osrelease.md -> /../etc/os-release [a link that leaves the Claude \
                directory: not read]",
                "rules/out.md -> /hhh-out.md [a link that leaves the Claude directory: not read]",
                "rules/relative.md -> ../../../store/ddd-ref.md [a link that leaves the Claude \
                directory: not read]",
                "skills/linked -> /bbb-skill [a link that leaves the Claude directory: not read]",
                "skills/real -> /eee-skill.md [`SKILL.md` is a link that leaves the skill: not \
                read]",
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_file_link_out_of_its_place_is_named_and_never_opened_and_one_inside_is_read() {
        let dir = Scratch::new("found-leaves");
        let roots = roots(&dir);
        put(&dir, "outside/secret.txt", "a key no hub is to hold\n");
        let secret = dir.join("outside/secret.txt");
        // out of the Claude directory, out of a workspace's root, out of a project
        link(&secret, &roots.claude.join("CLAUDE.md"));
        link(&secret, &roots.claude.join("rules/key.md"));
        link(&secret, &dir.join("acme/CLAUDE.md"));
        link(&secret, &dir.join("acme/.claude/rules/key.md"));
        link(
            Path::new("../../outside/secret.txt"),
            &dir.join("acme/clone/CLAUDE.md"),
        );
        link(&secret, &dir.join("acme/clone/CLAUDE.local.md"));
        link(
            Path::new("/proc/self/status"),
            &dir.join("acme/clone/.claude/rules/env.md"),
        );
        // a project's link to its workspace's file leaves the project all the same
        put(&dir, "acme/.claude/rules/money.md", "In cents.\n");
        link(
            Path::new("../../../.claude/rules/money.md"),
            &dir.join("acme/clone/.claude/rules/money.md"),
        );
        // a `.claude` that is a link out: its file is named, its rules are not looked at
        put(&dir, "outside/claude/CLAUDE.md", "elsewhere\n");
        put(&dir, "outside/claude/rules/x.md", "elsewhere\n");
        put(&dir, "outside/claude/skills/s/SKILL.md", "elsewhere\n");
        link(
            &dir.join("outside/claude"),
            &dir.join("personal/notes/.claude"),
        );
        // links that stay in their place are read, as Claude Code reads them
        put(&dir, "acme/billing/AGENTS.md", "# For every agent\n");
        link(Path::new("AGENTS.md"), &dir.join("acme/billing/CLAUDE.md"));
        link(
            Path::new("../../AGENTS.md"),
            &dir.join("acme/billing/.claude/rules/agents.md"),
        );
        let (read, found) = read_of(&roots);
        let seen: Vec<String> = found
            .iter()
            .map(|item| {
                let files: Vec<&str> = item.files.iter().map(|file| file.path.as_str()).collect();
                let holds = item.problem.clone().unwrap_or_else(|| files.join(" "));
                format!("{:?} {} [{holds}]", item.place.project, item.path)
            })
            .collect();
        let mut expected = vec![
            "None CLAUDE.md [a link that leaves the Claude directory: not read]",
            "None rules/key.md [a link that leaves the Claude directory: not read]",
            "None CLAUDE.md [a link that leaves its workspace's root: not read]",
            "None .claude/rules/key.md [a link that leaves its workspace's root: not read]",
            "None .claude/rules/money.md [money.md]",
            "Some(\"billing\") CLAUDE.md [CLAUDE.md]",
            "Some(\"billing\") .claude/rules/agents.md [agents.md]",
            "Some(\"clone\") CLAUDE.md [a link that leaves its project: not read]",
            "Some(\"clone\") CLAUDE.local.md [a link that leaves its project: not read]",
            "Some(\"clone\") .claude/rules/env.md [a link that leaves its project: not read]",
            "Some(\"clone\") .claude/rules/money.md [a link that leaves its project: not read]",
            "Some(\"notes\") .claude/CLAUDE.md [a link that leaves its project: not read]",
        ];
        if !Path::new("/proc/self/status").exists() {
            expected.retain(|line| !line.contains("env.md"));
        }
        assert_eq!(seen, expected);
        for item in &found {
            assert_eq!(item.check(), Ok(()), "{}", item.path);
            let unread = item.problem.is_some();
            assert_eq!((item.count, item.bytes), (u32::from(unread), 0));
            let plain = item.place.project.is_none() && item.path.ends_with("money.md");
            assert_eq!(item.link.is_some(), !plain, "{}", item.path);
        }
        // the link is named as written; where an item is none itself, with its names after it
        let clone = |path: &str| {
            let of = |item: &&Found| item.place.project.as_deref() == Some("clone");
            let item = found.iter().filter(of).find(|item| item.path == path);
            item.unwrap().link.clone().unwrap()
        };
        assert_eq!(clone("CLAUDE.md"), "../../outside/secret.txt");
        assert_eq!(clone("CLAUDE.local.md"), secret.to_string_lossy());
        let notes = found.last().unwrap().link.clone().unwrap();
        let elsewhere = dir.join("outside/claude/CLAUDE.md");
        assert_eq!(notes, elsewhere.to_string_lossy());
        // nothing out of a place was opened, and nothing of it is in the report
        let inside = fs::canonicalize(dir.join("acme")).unwrap();
        let names: Vec<_> = read.iter().filter_map(|path| path.file_name()).collect();
        assert_eq!(names, ["money.md", "AGENTS.md"], "{read:?}");
        assert!(
            read.iter().all(|path| path.starts_with(&inside)),
            "{read:?}"
        );
        let all = serde_json::to_string(&found).unwrap();
        assert!(!all.contains("a key no hub"), "{all}");
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_a_link_leads_out_of_its_place_is_named_once_while_it_stays_so() {
        let dir = Scratch::new("found-linked-out");
        let roots = roots(&dir);
        put(&dir, "dotfiles/rules/a.md", "# A\n");
        put(&dir, "dotfiles/more/rules/b.md", "# B\n");
        put(&dir, "home/.claude/CLAUDE.md", "# Mine\n");
        let rules = roots.claude.join("rules");
        let relink = |to: &str| {
            let _ = fs::remove_file(&rules);
            link(Path::new(to), &rules);
        };
        relink("../../dotfiles/rules");
        let mut cache = Cache::default();
        let mut last = BTreeSet::new();
        // each walk: what it lists, and what it says that the walk before did not
        let mut walks = || {
            let walked = walk(&roots, &mut cache, &open_file);
            let said = unsaid(&mut last, &walked.linked_out);
            (lines(&found_of(&walked)), said)
        };
        let at = fs::canonicalize(&roots.claude).unwrap().join("rules");
        let line = |to: &str| {
            format!(
                "{at:?} leads to {to:?}, a link that leaves the Claude directory: nothing in it \
                is listed"
            )
        };
        let alone = ["everywhere: file CLAUDE.md [CLAUDE.md]"];
        let none: [&str; 0] = [];
        // no rule of it is an item, and the log is told where it leads: once
        assert_eq!(
            walks(),
            (
                alone.map(String::from).to_vec(),
                vec![line("../../dotfiles/rules")]
            )
        );
        assert_eq!(walks().1, none);
        assert_eq!(walks().1, none);
        // again when it leads elsewhere
        relink("../../dotfiles/more/rules");
        assert_eq!(walks().1, [line("../../dotfiles/more/rules")]);
        assert_eq!(walks().1, none);
        // and when it was a directory of its own in between
        fs::remove_file(&rules).unwrap();
        put(&dir, "home/.claude/rules/c.md", "# C\n");
        let (listed, said) = walks();
        assert_eq!(said, none);
        assert!(listed.contains(&"everywhere: rule rules/c.md [c.md]".to_owned()));
        fs::remove_dir_all(&rules).unwrap();
        relink("../../dotfiles/more/rules");
        assert_eq!(walks().1, [line("../../dotfiles/more/rules")]);
        // a name of the disk is quoted: no line of the log is made of it
        relink("../../dotfiles/rules\n WARN made up");
        let odd = walks().1;
        assert!(odd.is_empty(), "nothing is there: {odd:?}");
        put(&dir, "dotfiles/odd\nINFO made up/x.md", "# X\n");
        relink("../../dotfiles/odd\nINFO made up");
        let odd = walks().1;
        assert_eq!(odd.len(), 1);
        assert!(!odd[0].contains('\n'), "{odd:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_link_is_gone_into_only_where_it_stays_under_what_is_listed() {
        let dir = Scratch::new("found-dir-links");
        let roots = roots(&dir);
        // what a `rules/loop -> ..` would report as rules: everything else of the Claude directory
        put(&dir, "home/.claude/commands/x.md", "a command\n");
        put(&dir, "home/.claude/agents/y.md", "an agent\n");
        put(&dir, "home/.claude/skills/synced/foo/SKILL.md", "synced\n");
        put(&dir, "home/.claude/rules/a.md", "A.\n");
        put(&dir, "home/.claude/rules/sub/b.md", "B.\n");
        put(&dir, "outside/dir/c.md", "outside\n");
        link(Path::new(".."), &roots.claude.join("rules/loop"));
        link(Path::new("."), &roots.claude.join("rules/self"));
        link(Path::new("sub"), &roots.claude.join("rules/again"));
        link(&dir.join("outside/dir"), &roots.claude.join("rules/out"));
        link(&dir.join("acme"), &roots.claude.join("rules/acme"));
        // a `rules` that is a link: in its place it is listed, out of it not
        put(&dir, "acme/.claude/shared/rules/style.md", "Plain words.\n");
        put(&dir, "acme/CLAUDE.md", "# Acme\n");
        link(Path::new("shared/rules"), &dir.join("acme/.claude/rules"));
        link(
            &dir.join("outside/dir"),
            &dir.join("personal/.claude/rules"),
        );
        link(
            &dir.join("acme/.claude/shared/rules"),
            &dir.join("acme/storefront/.claude/rules"),
        );
        // a project's lies anywhere in it, a root's under its `.claude` alone
        put(&dir, "acme/billing/shared/rules/money.md", "In cents.\n");
        link(
            Path::new("../shared/rules"),
            &dir.join("acme/billing/.claude/rules"),
        );
        put(&dir, "home/work/shared/rules/x.md", "a directory's own\n");
        put(&dir, "home/work/shared/skills/x/SKILL.md", "its own too\n");
        link(
            Path::new("../shared/rules"),
            &dir.join("home/work/.claude/rules"),
        );
        link(
            Path::new("../shared/skills"),
            &dir.join("home/work/.claude/skills"),
        );
        // the same for `skills`
        put(
            &dir,
            "acme/.claude/shared/skills/pages/SKILL.md",
            "# Pages\n",
        );
        put(&dir, "outside/skills/secret/SKILL.md", "outside\n");
        link(Path::new("shared/skills"), &dir.join("acme/.claude/skills"));
        link(
            &dir.join("outside/skills"),
            &dir.join("personal/.claude/skills"),
        );
        let mut roots = roots;
        roots
            .workspaces
            .push(("work".into(), dir.join("home/work")));
        let (read, found) = read_of(&roots);
        assert_eq!(
            lines(&found),
            [
                "everywhere: rule rules/a.md [a.md]",
                "everywhere: rule rules/again/b.md [b.md]",
                "acme: file CLAUDE.md [CLAUDE.md]",
                "acme: rule .claude/rules/style.md [style.md]",
                "acme: skill .claude/skills/pages [SKILL.md]",
                "acme/billing: rule .claude/rules/money.md [money.md]",
            ]
        );
        assert_eq!(read.len(), 6, "{read:?}");
        assert_eq!(
            item(&found, ".claude/rules/style.md").link.as_deref(),
            Some("shared/rules/style.md")
        );
        // what a link leads elsewhere is no item of a report: each is named for the log
        let walked = walk(&roots, &mut Cache::default(), &open_file);
        let base = format!("{}/", fs::canonicalize(&*dir).unwrap().display());
        let said: Vec<String> = walked
            .linked_out
            .iter()
            .map(|line| line.replace(&base, ""))
            .collect();
        let line = |at: &str, to: &str, why: &str| {
            format!("{at:?} leads to {to:?}, {why}: nothing in it is listed")
        };
        let rules = "a link that leaves its `rules`";
        let root = "a link that leaves its workspace's root";
        let project = "a link into a project";
        assert_eq!(
            said,
            [
                line("home/.claude/rules/acme", "acme", rules),
                line("home/.claude/rules/loop", "..", rules),
                line("home/.claude/rules/out", "outside/dir", rules),
                line(
                    "acme/storefront/.claude/rules",
                    "acme/.claude/shared/rules",
                    "a link that leaves its project"
                ),
                line("personal/.claude/rules", "outside/dir", root),
                line("personal/.claude/skills", "outside/skills", root),
                line("home/work/.claude/rules", "../shared/rules", project),
                line("home/work/.claude/skills", "../shared/skills", project),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_skill_with_a_link_that_leaves_is_named_and_what_is_hidden_in_one_is_not_its() {
        let dir = Scratch::new("found-skill-links");
        let roots = roots(&dir);
        put(&dir, "outside/secret.txt", "a key no hub is to hold\n");
        put(&dir, "outside/dir/more.txt", "a key no hub is to hold\n");
        put(&dir, "outside/skill/SKILL.md", "a key no hub is to hold\n");
        let skills = dir.join("acme/storefront/.claude/skills");
        for skill in ["file", "dir", "main", "hidden", "stays", "near"] {
            put(&skills, &format!("{skill}/SKILL.md"), "# A skill\n");
        }
        put(&skills, "file/notes.md", "fine itself\n");
        link(
            &dir.join("outside/secret.txt"),
            &skills.join("file/key.txt"),
        );
        link(&dir.join("outside/dir"), &skills.join("dir/data"));
        fs::remove_file(skills.join("main/SKILL.md")).unwrap();
        link(
            &dir.join("outside/skill/SKILL.md"),
            &skills.join("main/SKILL.md"),
        );
        link(&dir.join("outside/skill"), &skills.join("whole"));
        // what is hidden is left where it is, linked or not
        put(&skills, "hidden/.env", "TOKEN=a key no hub is to hold\n");
        put(&skills, "hidden/.cache/x.bin", "a key no hub is to hold\n");
        put(
            &skills,
            "hidden/scripts/.secret",
            "a key no hub is to hold\n",
        );
        put(&skills, "hidden/scripts/run.sh", "#!/bin/sh\n");
        link(&dir.join("outside/dir"), &skills.join("hidden/.data"));
        // links that stay in the skill, a file's and a directory's
        put(&skills, "stays/parts/a.md", "a part\n");
        link(Path::new("parts/a.md"), &skills.join("stays/copy.md"));
        link(Path::new("parts"), &skills.join("stays/again"));
        link(Path::new("."), &skills.join("stays/loop"));
        // a link out of the skill, even into the project: a file's, a directory's
        put(&dir, "acme/storefront/docs/guide.md", "in the project\n");
        link(
            Path::new("../../../docs/guide.md"),
            &skills.join("near/guide.md"),
        );
        link(&dir.join("acme/storefront/docs"), &skills.join("dir/docs"));
        let (read, found) = read_of(&roots);
        let seen: Vec<String> = found
            .iter()
            .map(|item| {
                let files: Vec<&str> = item.files.iter().map(|file| file.path.as_str()).collect();
                let holds = item.problem.clone().unwrap_or_else(|| files.join(" "));
                format!("{} [{holds}]", item.path)
            })
            .collect();
        assert_eq!(
            seen,
            [
                ".claude/skills/dir [`data` is a link that leaves the skill: not read]",
                ".claude/skills/file [`key.txt` is a link that leaves the skill: not read]",
                ".claude/skills/hidden [SKILL.md scripts/run.sh]",
                ".claude/skills/main [`SKILL.md` is a link that leaves the skill: not read]",
                ".claude/skills/near [`guide.md` is a link that leaves the skill: not read]",
                ".claude/skills/stays [SKILL.md again/a.md copy.md]",
                ".claude/skills/whole [a link that leaves its project: not read]",
            ]
        );
        for item in &found {
            assert_eq!(item.check(), Ok(()), "{}", item.path);
        }
        let whole = item(&found, ".claude/skills/whole").link.clone().unwrap();
        assert_eq!(whole, dir.join("outside/skill").to_string_lossy());
        let inside = fs::canonicalize(dir.join("acme/storefront")).unwrap();
        assert!(
            read.iter().all(|path| path.starts_with(&inside)),
            "{read:?}"
        );
        let all = serde_json::to_string(&found).unwrap();
        assert!(!all.contains("a key no hub"), "{all}");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_its_place_is_read_to_a_markdown_file_alone_and_never_into_a_project() {
        let dir = Scratch::new("found-in-place");
        let roots = roots(&dir);
        // what a clone can ship: a rule that is a link to its own secrets
        let clone = dir.join("acme/clone");
        put(&clone, ".npmrc", "registry=a key no hub is to hold\n");
        put(&clone, ".env", "TOKEN=a key no hub is to hold\n");
        put(&clone, "notes.MD", "# Notes\n");
        link(
            Path::new("../../.npmrc"),
            &clone.join(".claude/rules/npm.md"),
        );
        link(Path::new("../../.env"), &clone.join(".claude/rules/env.md"));
        link(Path::new(".env"), &clone.join("CLAUDE.md"));
        // a hidden file is none of them, whatever its name ends in
        put(&clone, ".env.md", "TOKEN=a key no hub is to hold\n");
        put(&clone, ".claude/.Notes.MD", "a key no hub is to hold\n");
        link(
            Path::new("../../.env.md"),
            &clone.join(".claude/rules/envmd.md"),
        );
        link(
            Path::new("../.Notes.MD"),
            &clone.join(".claude/rules/hidden.md"),
        );
        link(
            Path::new("../../notes.MD"),
            &clone.join(".claude/rules/notes.md"),
        );
        // what an installed skill can hold: a link to the account's credentials
        let secret = "{\"token\":\"a key no hub is to hold\"}";
        put(&dir, "home/.claude/.credentials.json", secret);
        put(&dir, "home/.claude/skills/s4/SKILL.md", "# S4\n");
        link(
            Path::new("../../.credentials.json"),
            &roots.claude.join("skills/s4/notes.txt"),
        );
        link(
            Path::new("../.credentials.json"),
            &roots.claude.join("rules/creds.md"),
        );
        // a workspace's root: its own files and its `.claude`, never a project's
        put(&dir, "acme/AGENTS.md", "# For every agent\n");
        link(Path::new("AGENTS.md"), &dir.join("acme/CLAUDE.md"));
        link(
            Path::new("../AGENTS.md"),
            &dir.join("acme/.claude/CLAUDE.md"),
        );
        put(&dir, "acme/billing/CLAUDE.md", "of a private project\n");
        put(&dir, "acme/billing/.claude/rules/money.md", "In cents.\n");
        put(
            &dir,
            "acme/billing/.claude/skills/pay/SKILL.md",
            "of a private project\n",
        );
        link(
            Path::new("../../billing/CLAUDE.md"),
            &dir.join("acme/.claude/rules/intoproject.md"),
        );
        link(
            Path::new("billing/CLAUDE.md"),
            &dir.join("acme/CLAUDE.local.md"),
        );
        link(
            Path::new("../../billing/.claude/skills/pay"),
            &dir.join("acme/.claude/skills/pay"),
        );
        put(
            &dir,
            "personal/notes/.claude/rules/diary.md",
            "of a private project\n",
        );
        link(
            Path::new("../notes/.claude/rules"),
            &dir.join("personal/.claude/rules"),
        );
        let (read, found) = read_of(&roots);
        let seen: Vec<String> = found
            .iter()
            .map(|item| {
                let files: Vec<&str> = item.files.iter().map(|file| file.path.as_str()).collect();
                let holds = item.problem.clone().unwrap_or_else(|| files.join(" "));
                let project = item.place.project.as_deref().unwrap_or("-");
                format!("{project} {} [{holds}]", item.path)
            })
            .collect();
        assert_eq!(
            seen,
            [
                "- rules/creds.md [a link to what is no Markdown file: not read]",
                "- skills/s4 [`notes.txt` is a link that leaves the skill: not read]",
                "- CLAUDE.md [CLAUDE.md]",
                "- CLAUDE.local.md [a link into a project: not read]",
                "- .claude/CLAUDE.md [CLAUDE.md]",
                "- .claude/rules/intoproject.md [a link into a project: not read]",
                "- .claude/skills/pay [a link into a project: not read]",
                "billing CLAUDE.md [CLAUDE.md]",
                "billing .claude/rules/money.md [money.md]",
                "billing .claude/skills/pay [SKILL.md]",
                "clone CLAUDE.md [a link to what is no Markdown file: not read]",
                "clone .claude/rules/env.md [a link to what is no Markdown file: not read]",
                "clone .claude/rules/envmd.md [a link to what is no Markdown file: not read]",
                "clone .claude/rules/hidden.md [a link to what is no Markdown file: not read]",
                "clone .claude/rules/notes.md [notes.md]",
                "clone .claude/rules/npm.md [a link to what is no Markdown file: not read]",
                "notes .claude/rules/diary.md [diary.md]",
            ]
        );
        for item in &found {
            assert_eq!(item.check(), Ok(()), "{}", item.path);
        }
        // none of them was opened, and a project's text is in its own items alone
        let mut names: Vec<_> = read.iter().filter_map(|path| path.file_name()).collect();
        names.sort();
        assert_eq!(
            names,
            [
                "AGENTS.md",
                "CLAUDE.md",
                "SKILL.md",
                "diary.md",
                "money.md",
                "notes.MD"
            ],
            "{read:?}"
        );
        let all = serde_json::to_string(&found).unwrap();
        assert!(!all.contains("a key no hub"), "{all}");
        let of_roots: Vec<&Found> = found
            .iter()
            .filter(|item| item.place.project.is_none())
            .collect();
        let of_roots = serde_json::to_string(&of_roots).unwrap();
        assert!(!of_roots.contains("of a private project"), "{of_roots}");
    }

    /// Puts a link to `outside` where the directory `inside` is, and the
    /// directory aside.
    #[cfg(unix)]
    fn swap(inside: &Path, outside: &Path) -> io::Result<()> {
        fs::rename(inside, inside.with_extension("aside"))?;
        std::os::unix::fs::symlink(outside, inside)
    }

    /// Puts the directory `inside` back where [`swap`] put a link.
    #[cfg(unix)]
    fn swap_back(inside: &Path) -> io::Result<()> {
        fs::remove_file(inside)?;
        fs::rename(inside.with_extension("aside"), inside)
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_is_another_one_once_it_is_open_is_not_read_and_nothing_of_it_is_kept() {
        use std::os::unix::fs::MetadataExt as _;
        let scratch = Scratch::new("found-swap");
        let dir = fs::canonicalize(&*scratch).unwrap();
        let roots = roots(&dir);
        put(&dir, "home/.claude/rules/sub/a.md", "A rule.\n");
        put(&dir, "outside/rules/a.md", "a key no hub is to hold\n");
        let skill = dir.join("acme/racer/.claude/skills/race");
        put(&skill, "SKILL.md", "# Race\n");
        put(&skill, "sub/key", "the skill's own\n");
        put(&dir, "outside/racedir/key", "a key no hub is to hold\n");
        let swapped = [
            (roots.claude.join("rules/sub"), dir.join("outside/rules")),
            (skill.join("sub"), dir.join("outside/racedir")),
        ];
        // between the look-up of the path and the open, a directory on the way becomes a link out
        let (back, outside) = (std::cell::Cell::new(false), Mutex::new(Vec::new()));
        let open = |path: &Path| {
            let of = |(inside, _): &&(PathBuf, PathBuf)| path.parent() == Some(inside.as_path());
            let Some((inside, to)) = swapped.iter().find(of) else {
                return open_file(path);
            };
            swap(inside, to)?;
            let file = open_file(path)?;
            let theirs = fs::metadata(to.join(path.file_name().unwrap()))?.ino();
            outside
                .lock()
                .unwrap()
                .push(file.metadata()?.ino() == theirs);
            if back.get() {
                swap_back(inside)?;
            }
            Ok(file)
        };
        for and_back in [false, true] {
            back.set(and_back);
            let mut cache = Cache::default();
            let found = found_of(&walk(&roots, &mut cache, &open));
            // the open did follow the link: what it gave is the file from outside
            let opened = std::mem::take(&mut *outside.lock().unwrap());
            assert_eq!(opened, [true, true], "back: {and_back}");
            for path in ["rules/sub/a.md", ".claude/skills/race"] {
                let item = item(&found, path);
                assert_eq!(item.problem.as_deref(), Some(CHANGED), "{path}");
                assert_eq!((item.files.len(), item.check()), (0, Ok(())), "{path}");
            }
            assert_eq!(found.len(), 2, "{:?}", lines(&found));
            assert_eq!(cache.files.len(), 0, "back: {and_back}");
            let all = serde_json::to_string(&found).unwrap();
            assert!(!all.contains("a key no hub"), "{all}");
            if !and_back {
                for (inside, _) in &swapped {
                    swap_back(inside).unwrap();
                }
            }
        }
        // left alone, both are read
        let found = found(&roots);
        assert_eq!(
            lines(&found),
            [
                "everywhere: rule rules/sub/a.md [a.md]",
                "acme/racer: skill .claude/skills/race [SKILL.md sub/key]",
            ]
        );
        assert_eq!(item(&found, "rules/sub/a.md").files[0].content, "A rule.\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_name_of_a_directory_that_is_another_one_by_now_is_not_looked_up_there() {
        let scratch = Scratch::new("found-swap-listed");
        let dir = fs::canonicalize(&*scratch).unwrap();
        let roots = roots(&dir);
        put(&dir, "home/.claude/rules/a.md", "A.\n");
        put(&dir, "home/.claude/rules/b.md", "B.\n");
        put(&dir, "outside/rules/a.md", "a key no hub is to hold\n");
        put(&dir, "outside/rules/b.md", "a key no hub is to hold\n");
        // once `rules` is listed and its first file is looked up, it becomes a link out
        let rules = roots.claude.join("rules");
        let open = |path: &Path| {
            if path.parent() == Some(rules.as_path()) {
                swap(&rules, &dir.join("outside/rules"))?;
            }
            open_file(path)
        };
        let found = found_of(&walk(&roots, &mut Cache::default(), &open));
        // the first is another file than the one looked up; the second no name of this `rules`
        assert_eq!(lines(&found), ["everywhere: rule rules/a.md [unread]"]);
        assert_eq!(found[0].problem.as_deref(), Some(CHANGED));
        let all = serde_json::to_string(&found).unwrap();
        assert!(!all.contains("a key no hub"), "{all}");
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_is_not_there_and_never_waited_for() {
        let dir = Scratch::new("found-fifo");
        let roots = roots(&dir);
        put(&dir, "home/.claude/rules/a.md", "A.\n");
        put(&dir, "home/.claude/skills/s/SKILL.md", "# S\n");
        let fifo = |path: &str| {
            let at = std::ffi::CString::new(dir.join(path).to_string_lossy().as_bytes()).unwrap();
            // SAFETY: a path that ends in a zero byte, kept until the call returns
            assert_eq!(unsafe { libc::mkfifo(at.as_ptr(), 0o644) }, 0, "{path}");
        };
        fifo("home/.claude/rules/pipe.md");
        fifo("home/.claude/skills/s/pipe");
        fifo("outside.md");
        link(Path::new("rules/pipe.md"), &roots.claude.join("CLAUDE.md"));
        link(&dir.join("outside.md"), &roots.claude.join("rules/out.md"));
        // a walk that waited for a writer would never come back
        let (done, walked) = std::sync::mpsc::channel();
        let asked = roots.clone();
        std::thread::spawn(move || done.send(found(&asked)));
        let found = walked
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("the walk waits for a FIFO");
        assert_eq!(
            lines(&found),
            [
                "everywhere: rule rules/a.md [a.md]",
                "everywhere: rule rules/out.md [unread]",
                "everywhere: skill skills/s [SKILL.md]",
            ]
        );
        // and whoever reads one all the same is refused at once
        let (done, read_from) = std::sync::mpsc::channel();
        let pipe = fs::canonicalize(dir.join("home/.claude/rules/pipe.md")).unwrap();
        let kind = |miss| match miss {
            Miss::Failed(e) => Some(e.kind()),
            Miss::Gone | Miss::Changed => None,
        };
        std::thread::spawn(move || {
            let read = read(&open_file, &pipe).map(|_| ());
            done.send(read.map_err(kind))
        });
        let read_pipe = read_from
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("reading a FIFO waits");
        assert_eq!(read_pipe.err(), Some(Some(io::ErrorKind::InvalidInput)));
        // a link put where a file's last name was is not followed: another file than the path's
        let dir = fs::canonicalize(&*dir).unwrap();
        link(
            &dir.join("home/.claude/rules/a.md"),
            &dir.join("swapped.md"),
        );
        let swapped = read(&open_file, &dir.join("swapped.md"));
        assert!(matches!(swapped, Err(Miss::Changed)), "{swapped:?}");
    }

    #[test]
    fn what_is_over_a_bound_or_no_text_is_reported_without_its_files() {
        let dir = Scratch::new("found-bounds");
        let roots = roots(&dir);
        put(&dir, "home/.claude/rules/large.md", vec![b'x'; 600 * 1024]);
        put(&dir, "home/.claude/rules/latin.md", [b'a', 0xe9, b'\n']);
        put(&dir, "home/.claude/rules/fine.md", "Fine.\n");
        put(&dir, "home/.claude/skills/many/SKILL.md", "# Many\n");
        for n in 0..64 {
            put(&dir, &format!("home/.claude/skills/many/f{n:02}.txt"), "x");
        }
        put(&dir, "home/.claude/skills/heavy/SKILL.md", "# Heavy\n");
        for n in 0..5 {
            let part = format!("home/.claude/skills/heavy/part{n}.bin");
            put(&dir, &part, vec![0_u8; 500 * 1024]);
        }
        put(
            &dir,
            "home/.claude/skills/binary/SKILL.md",
            [0xff, 0xfe, 0x00],
        );
        put(&dir, "home/.claude/skills/deep/SKILL.md", "# Deep\n");
        put(
            &dir,
            "home/.claude/skills/deep/a/b/c/d/e/f/g.md",
            "seven directories down",
        );
        put(&dir, "home/.claude/skills/named/SKILL.md", "# Named\n");
        put(
            &dir,
            "home/.claude/skills/named/notes (old).md",
            "a name no version holds",
        );
        put(&dir, "home/.claude/skills/picture/SKILL.md", "# Picture\n");
        put(
            &dir,
            "home/.claude/skills/picture/logo.bin",
            [0_u8, 159, 146, 150, 255],
        );
        let found = found(&roots);
        let unread = |path: &str| {
            let item = item(&found, path);
            assert!(item.files.is_empty(), "{path}");
            assert_eq!(item.check(), Ok(()), "{path}");
            (
                item.problem.clone().expect("a problem"),
                item.count,
                item.bytes,
            )
        };
        let (why, count, bytes) = unread("rules/large.md");
        assert!(why.contains("a file has at most 524288"), "{why}");
        assert_eq!((count, bytes), (1, 614_400));
        let (why, count, bytes) = unread("rules/latin.md");
        assert!(why.contains("`latin.md` is not UTF-8 text"), "{why}");
        assert_eq!((count, bytes), (1, 3));
        let (why, count, _) = unread("skills/many");
        assert!(why.contains("65 files: a version has at most 64"), "{why}");
        assert_eq!(count, 65);
        let (why, count, bytes) = unread("skills/heavy");
        assert!(
            why.contains("bytes in all: a version has at most 2097152"),
            "{why}"
        );
        assert_eq!((count, bytes), (6, 5 * 500 * 1024 + 8));
        let (why, ..) = unread("skills/binary");
        assert!(why.contains("`SKILL.md` is not UTF-8 text"), "{why}");
        let (why, ..) = unread("skills/deep");
        assert!(why.contains("a path has at most 6 segments"), "{why}");
        let (why, ..) = unread("skills/named");
        assert!(why.contains("a segment is made of"), "{why}");
        // what is fine beside them is read, and bytes that are no text come whole
        assert_eq!(item(&found, "rules/fine.md").files[0].content, "Fine.\n");
        let logo = &item(&found, "skills/picture").files[1];
        assert_eq!(
            (logo.path.as_str(), logo.encoding),
            ("logo.bin", Encoding::Base64)
        );
        assert_eq!(bytes_of(logo), [0_u8, 159, 146, 150, 255]);
    }

    fn bytes_of(file: &FoundFile) -> Vec<u8> {
        bytes(file)
    }

    #[test]
    fn a_machine_reports_so_many_items_and_so_many_bytes_and_no_more() {
        let dir = Scratch::new("found-machine");
        let roots = roots(&dir);
        for n in 0..MAX_FOUND_ITEMS + 5 {
            put(&dir, &format!("home/.claude/rules/r{n:03}.md"), "x");
        }
        put(&dir, "acme/CLAUDE.md", "one more");
        let walked = walk(&roots, &mut Cache::default(), &open_file);
        assert_eq!((walked.items.len(), walked.over), (MAX_FOUND_ITEMS, 6));

        let dir = Scratch::new("found-machine-bytes");
        let roots = self::roots(&dir);
        let large = vec![b'x'; 500 * 1024];
        // 34 files of 500 KiB are more than 16 MiB: the last ones are left where they are
        for n in 0..34 {
            put(&dir, &format!("home/.claude/rules/r{n:02}.md"), &large);
        }
        put(&dir, "home/.claude/rules/small.md", "still fits");
        let found = found(&roots);
        let held: usize = found
            .iter()
            .flat_map(|item| &item.files)
            .map(|file| file.content.len())
            .sum();
        assert!(held <= MAX_FOUND_BYTES, "{held}");
        let unread: Vec<&Found> = found.iter().filter(|item| item.problem.is_some()).collect();
        assert_eq!((found.len(), unread.len()), (35, 2));
        let why = unread[0].problem.as_deref().unwrap();
        assert!(why.contains("would hold more than 16777216 bytes"), "{why}");
        assert_eq!((unread[0].count, unread[0].bytes), (1, 512_000));
        assert_eq!(
            item(&found, "rules/small.md").files[0].content,
            "still fits"
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_a_problem_and_one_that_is_gone_is_not_there() {
        let dir = Scratch::new("found-vanish");
        let roots = roots(&dir);
        put(&dir, "home/.claude/CLAUDE.md", "# Mine\n");
        put(&dir, "home/.claude/rules/a.md", "A.\n");
        put(
            &dir,
            "home/.claude/rules/gone.md",
            "gone by the time it is read",
        );
        put(&dir, "home/.claude/rules/locked.md", "not for this user");
        put(&dir, "home/.claude/skills/half/SKILL.md", "# Half\n");
        put(&dir, "home/.claude/skills/half/gone.txt", "gone too");
        put(
            &dir,
            "home/.claude/skills/headless/SKILL.md",
            "gone as well",
        );
        put(
            &dir,
            "home/.claude/skills/headless/notes.md",
            "left without its SKILL.md",
        );
        put(&dir, "home/.claude/skills/locked/SKILL.md", "# Locked\n");
        put(
            &dir,
            "home/.claude/skills/locked/key.txt",
            "not for this user",
        );
        put(
            &dir,
            "home/.claude/skills/removed/SKILL.md",
            "its directory goes mid-walk",
        );
        let removed = roots.claude.join("skills/removed");
        let read = move |path: &Path| {
            let name = path.to_string_lossy().into_owned();
            // NOTE: by components, not as text: Windows writes the separator as `\`
            if path.ends_with("rules/a.md") {
                fs::remove_dir_all(&removed)?;
            }
            if name.ends_with("gone.md")
                || name.ends_with("gone.txt")
                || path.ends_with("headless/SKILL.md")
            {
                fs::remove_file(path)?;
            }
            if name.contains("locked") && !name.ends_with("SKILL.md") {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            open_file(path)
        };
        let found = found_of(&walk(&roots, &mut Cache::default(), &read));
        assert_eq!(
            lines(&found),
            [
                "everywhere: file CLAUDE.md [CLAUDE.md]",
                "everywhere: rule rules/a.md [a.md]",
                "everywhere: rule rules/locked.md [unread]",
                "everywhere: skill skills/half [SKILL.md]",
                "everywhere: skill skills/locked [unread]",
            ]
        );
        let locked = item(&found, "rules/locked.md");
        let why = locked.problem.as_deref().unwrap();
        assert!(why.starts_with("`locked.md` cannot be read: "), "{why}");
        assert_eq!((locked.count, locked.bytes), (1, 17));
        let locked = item(&found, "skills/locked");
        let why = locked.problem.as_deref().unwrap();
        assert!(why.starts_with("`key.txt` cannot be read: "), "{why}");
        assert_eq!(locked.count, 2);
        // a place that is not there at all is no failure either
        let nowhere = Roots {
            claude: dir.join("no/such/.claude"),
            workspaces: vec![("acme".into(), dir.join("no/such/acme"))],
            store: dir.join("no/such/store"),
        };
        assert_eq!(lines(&self::found(&nowhere)), [] as [&str; 0]);
    }

    #[test]
    fn a_content_is_read_again_only_when_its_size_or_time_changed() {
        let dir = Scratch::new("found-cache");
        let roots = roots(&dir);
        put(&dir, "home/.claude/CLAUDE.md", "# Mine\n");
        put(&dir, "home/.claude/rules/a.md", "A.\n");
        put(
            &dir,
            "acme/storefront/.claude/skills/deploy/SKILL.md",
            "# Deploy\n",
        );
        put(
            &dir,
            "acme/storefront/.claude/skills/deploy/run.sh",
            "#!/bin/sh\n",
        );
        let reads = AtomicUsize::new(0);
        let read = |path: &Path| {
            reads.fetch_add(1, Ordering::Relaxed);
            open_file(path)
        };
        let mut cache = Cache::default();
        let walked = |cache: &mut Cache| {
            let before = reads.load(Ordering::Relaxed);
            let walked = walk(&roots, cache, &read);
            (
                reads.load(Ordering::Relaxed) - before,
                walked.fingerprint(),
                found_of(&walked),
            )
        };
        let (read_first, first, found) = walked(&mut cache);
        assert_eq!((read_first, found.len()), (4, 3));
        let (read_again, again, same) = walked(&mut cache);
        assert_eq!((read_again, &again, &same), (0, &first, &found));
        put(&dir, "home/.claude/rules/a.md", "A, and more.\n");
        let (read_changed, changed, found) = walked(&mut cache);
        assert_eq!(read_changed, 1);
        assert_ne!(changed, first);
        assert_eq!(
            item(&found, "rules/a.md").files[0].content,
            "A, and more.\n"
        );
        // what is gone leaves the cache: back again, it is read again
        fs::remove_file(dir.join("home/.claude/CLAUDE.md")).unwrap();
        let (read_less, less, found) = walked(&mut cache);
        assert_eq!((read_less, found.len()), (0, 2));
        assert_ne!(less, changed);
        put(&dir, "home/.claude/CLAUDE.md", "# Mine\n");
        let (read_back, ..) = walked(&mut cache);
        assert_eq!(read_back, 1);
    }

    /// Sets the time `path` was last written.
    #[cfg(unix)]
    fn written_at(path: &Path, time: SystemTime) {
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn another_file_of_the_same_size_and_time_is_read_and_not_answered_from_the_last_one() {
        let dir = Scratch::new("found-cache-stamp");
        let roots = roots(&dir);
        // as in a Nix store: every file of one time, two generations of one length
        let time = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1);
        put(&dir, "store/gen1.md", "generation one here\n");
        put(&dir, "store/gen2.md", "generation two here\n");
        put(&dir, "home/.claude/rules/plain.md", "the first of them\n");
        put(&dir, "next.md", "the other of them\n");
        for path in [
            "store/gen1.md",
            "store/gen2.md",
            "home/.claude/rules/plain.md",
            "next.md",
        ] {
            written_at(&dir.join(path), time);
        }
        let rule = roots.claude.join("rules/nixlike.md");
        link(&dir.join("store/gen1.md"), &rule);
        let mut cache = Cache::default();
        let mut texts = || {
            let found = found_of(&walk(&roots, &mut cache, &open_file));
            let text = |path: &str| item(&found, path).files[0].content.clone();
            let link = item(&found, "rules/nixlike.md").link.clone().unwrap();
            let generation = link.rsplit('/').next().unwrap().to_owned();
            (text("rules/nixlike.md"), generation, text("rules/plain.md"))
        };
        let first = texts();
        assert_eq!(first.0, "generation one here\n");
        assert_eq!(texts(), first);
        // the link points to the other generation
        fs::remove_file(&rule).unwrap();
        link(&dir.join("store/gen2.md"), &rule);
        let (text, generation, _) = texts();
        assert_eq!(
            (text.as_str(), generation.as_str()),
            ("generation two here\n", "gen2.md")
        );
        // another file is moved to where one was, its size and its time the same
        fs::rename(dir.join("next.md"), roots.claude.join("rules/plain.md")).unwrap();
        assert_eq!(texts().2, "the other of them\n");
    }

    #[test]
    fn nothing_is_kept_of_a_file_whose_item_went_without_its_files() {
        let dir = Scratch::new("found-cache-unread");
        let roots = roots(&dir);
        let large = vec![b'x'; 500 * 1024];
        // 34 files of 500 KiB are more than 16 MiB: the last ones are not even read
        for n in 0..34 {
            put(&dir, &format!("home/.claude/rules/r{n:02}.md"), &large);
        }
        put(&dir, "acme/.claude/rules/latin.md", [b'a', 0xe9, b'\n']);
        put(&dir, "acme/.claude/skills/binary/SKILL.md", [0xff, 0xfe]);
        put(&dir, "acme/.claude/skills/binary/notes.md", "fine itself\n");
        put(&dir, "acme/.claude/skills/named/SKILL.md", "# Named\n");
        put(&dir, "acme/.claude/skills/named/notes (old).md", "no name");
        let reads = AtomicUsize::new(0);
        let read = |path: &Path| {
            reads.fetch_add(1, Ordering::Relaxed);
            open_file(path)
        };
        let mut cache = Cache::default();
        let walked = walk(&roots, &mut cache, &read);
        let found = found_of(&walked);
        let sent: usize = found.iter().map(|item| item.files.len()).sum();
        let unread = found.iter().filter(|item| item.problem.is_some()).count();
        assert_eq!((found.len(), sent, unread), (37, 32, 5));
        // 32 rules that fit, and the five files of what is no text or has no name a version holds
        assert_eq!(reads.load(Ordering::Relaxed), 32 + 5);
        let held: usize = cache.files.values().map(|kept| kept.content.len()).sum();
        assert_eq!((cache.files.len(), held), (32, 32 * 500 * 1024));
        assert!(held <= MAX_FOUND_BYTES);
    }

    #[cfg(unix)]
    #[test]
    fn whether_a_file_may_run_and_where_a_link_points_are_part_of_what_was_found() {
        let dir = Scratch::new("found-print");
        let roots = roots(&dir);
        put(&dir, "home/.claude/skills/release/SKILL.md", "# Release\n");
        put(&dir, "home/.claude/skills/release/tag.sh", "#!/bin/sh\n");
        put(&dir, "store/one.md", "One.\n");
        put(&dir, "store/two.md", "One.\n");
        let rule = roots.claude.join("rules/one.md");
        link(&dir.join("store/one.md"), &rule);
        let mut cache = Cache::default();
        let mut print = || walk(&roots, &mut cache, &open_file).fingerprint();
        let first = print();
        may_run(&roots.claude.join("skills/release/tag.sh"));
        let runs = print();
        assert_ne!(runs, first);
        fs::remove_file(&rule).unwrap();
        link(&dir.join("store/two.md"), &rule);
        assert_ne!(print(), runs);
    }

    #[test]
    fn a_root_that_holds_the_claude_directory_or_another_root_reports_neither_twice() {
        let dir = Scratch::new("found-nested");
        let mut roots = roots(&dir);
        roots.workspaces = vec![
            ("acme".into(), dir.join("acme")),
            ("home".into(), dir.join("home")),
            ("inner".into(), dir.join("acme/inner")),
        ];
        put(&dir, "home/CLAUDE.md", "# Home\n");
        put(&dir, "home/.claude/CLAUDE.md", "# Mine\n");
        put(&dir, "home/.claude/rules/a.md", "A.\n");
        put(&dir, "home/.claude/skills/release/SKILL.md", "# Release\n");
        put(&dir, "acme/inner/CLAUDE.md", "# Inner\n");
        put(&dir, "acme/storefront/CLAUDE.md", "# Storefront\n");
        assert_eq!(
            lines(&found(&roots)),
            [
                "everywhere: file CLAUDE.md [CLAUDE.md]",
                "everywhere: rule rules/a.md [a.md]",
                "everywhere: skill skills/release [SKILL.md]",
                "acme/storefront: file CLAUDE.md [CLAUDE.md]",
                "home: file CLAUDE.md [CLAUDE.md]",
                "inner: file CLAUDE.md [CLAUDE.md]",
            ]
        );
    }

    /// The reports `send` was handed, each as its number, its part,
    /// whether it is the last, and its items.
    fn sent(messages: &Mutex<Vec<ToHub>>) -> Vec<(u64, u32, bool, Vec<Found>)> {
        let messages = std::mem::take(&mut *messages.lock().unwrap());
        let part = |message| match message {
            ToHub::HarnessFound(found) => (found.walk, found.part, found.last, found.items),
            other => panic!("not a report: {other:?}"),
        };
        messages.into_iter().map(part).collect()
    }

    #[test]
    fn a_report_goes_in_parts_a_frame_takes_and_an_empty_one_is_sent_too() {
        let dir = Scratch::new("found-parts");
        let roots = roots(&dir);
        let messages = Mutex::new(Vec::new());
        let send = |message| messages.lock().unwrap().push(message);
        walk(&roots, &mut Cache::default(), &open_file).send(7, &send);
        assert_eq!(sent(&messages), [(7, 0, true, Vec::new())]);
        // 24 texts of 500 KiB: more than two parts hold
        let text = "line of a rule\n".repeat(500 * 1024 / 15);
        for n in 0..24 {
            put(&dir, &format!("home/.claude/rules/r{n:02}.md"), &text);
        }
        let walked = walk(&roots, &mut Cache::default(), &open_file);
        walked.send(8, &send);
        let parts = sent(&messages);
        assert!(parts.len() >= 3, "{} parts", parts.len());
        for (at, (walk, part, last, items)) in parts.iter().enumerate() {
            assert_eq!((*walk, *part as usize), (8, at));
            assert_eq!(*last, at + 1 == parts.len());
            let message = ToHub::HarnessFound(FoundPart {
                walk: *walk,
                part: *part,
                last: *last,
                items: items.clone(),
            });
            let written = serde_json::to_string(&message).unwrap();
            assert!(written.len() <= MAX_FOUND_PART + 256, "{}", written.len());
            assert!(!items.is_empty());
        }
        let all: Vec<Found> = parts.into_iter().flat_map(|part| part.3).collect();
        assert_eq!(all, found_of(&walked));
    }

    #[test]
    fn what_a_walk_sends_is_what_the_hub_s_decode_takes() {
        use crate::{
            harness::{MAX_FILES, MAX_FOUND_FILES},
            protocol::{Frame, decode},
        };
        let dir = Scratch::new("found-sent");
        let roots = roots(&dir);
        // a skill of as many files as a version holds, one of one more, and more items than
        // a report has
        for (skill, files) in [("full", MAX_FILES), ("over", MAX_FILES + 1)] {
            let at = format!("home/.claude/skills/{skill}");
            put(&dir, &format!("{at}/SKILL.md"), "# A skill\n");
            for n in 1..files {
                put(&dir, &format!("{at}/f{n:02}.txt"), "x");
            }
        }
        for n in 0..MAX_FOUND_ITEMS + 5 {
            put(&dir, &format!("acme/.claude/rules/r{n:03}.md"), "x");
        }
        let walked = walk(&roots, &mut Cache::default(), &open_file);
        assert_eq!((walked.items.len(), walked.over), (MAX_FOUND_ITEMS, 7));
        let messages = Mutex::new(Vec::new());
        walked.send(1, &|message| messages.lock().unwrap().push(message));
        let (mut items, mut files) = (0, 0);
        for message in messages.into_inner().unwrap() {
            let text = serde_json::to_string(&message).unwrap();
            let read = match decode::<ToHub>(&text) {
                Frame::Known(ToHub::HarnessFound(read)) => read,
                Frame::Known(other) => panic!("not a report: {other:?}"),
                Frame::Unknown(unknown) => panic!("the hub leaves it out: {}", unknown.why),
            };
            let ToHub::HarnessFound(sent) = message else {
                panic!("not a report")
            };
            assert_eq!(read, sent);
            items = items.max(read.items.len());
            let most = read.items.iter().map(|item| item.files.len()).max();
            files = files.max(most.unwrap_or(0));
        }
        // at the bounds themselves: all the items in one part, every file of the full skill
        assert_eq!((items, files), (MAX_FOUND_ITEMS, MAX_FILES));
        assert_eq!(
            MAX_FOUND_FILES,
            2 * MAX_FILES,
            "what the hub reads of one item"
        );
    }

    #[test]
    fn a_text_that_is_longer_written_out_goes_as_base64() {
        assert_eq!(written(b"plain\n"), ("plain\n".to_owned(), Encoding::Text));
        let (content, encoding) = written(&[1_u8; 30]);
        assert_eq!(encoding, Encoding::Base64);
        assert_eq!(B64.decode(content).unwrap(), [1_u8; 30]);
        assert_eq!(written(&[0xff]).1, Encoding::Base64);
        assert_eq!(written(b""), (String::new(), Encoding::Text));
    }

    #[test]
    fn the_reporter_sends_when_forced_and_when_what_it_found_changed() {
        let dir = Scratch::new("found-reporter");
        let roots = roots(&dir);
        put(&dir, "acme/CLAUDE.md", "# Acme\n");
        let messages = Mutex::new(Vec::new());
        let send = |message| messages.lock().unwrap().push(message);
        let reporter = Reporter::default();
        let walks = |force: bool| {
            reporter.clone().report(&roots, force, &send);
            let numbers = sent(&messages).into_iter().map(|part| part.0);
            numbers.collect::<Vec<u64>>()
        };
        assert_eq!(walks(false), [1], "the first is new to the hub");
        assert_eq!(walks(false), [] as [u64; 0], "nothing changed");
        assert_eq!(walks(true), [2], "a welcome: the hub may have forgotten");
        put(&dir, "acme/CLAUDE.md", "# Acme, changed\n");
        assert_eq!(walks(false), [3]);
        fs::remove_file(dir.join("acme/CLAUDE.md")).unwrap();
        assert_eq!(walks(false), [4], "that nothing is left is said too");
        assert_eq!(walks(false), [] as [u64; 0]);
    }
}
