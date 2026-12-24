//! What lies on a machine's disk of the files Claude Code reads, as a
//! collector reports it and the hub keeps it: the `CLAUDE.md` files, the
//! rules and the skills of the machine's Claude directory, of each
//! workspace's root and of each project's directory.
//!
//! A collector walks those places and sends what it found, contents and
//! all (`ToHub::HarnessFound`). Both sides go by the bounds and the checks
//! here: a collector to report what is over a bound without its files, with
//! the reason ([`Found::problem`]), and the hub to refuse what a collector
//! should not have sent. Nothing here reads a disk or a database.

use std::{fmt, marker::PhantomData};

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, IgnoredAny, SeqAccess, Visitor},
};

use super::{
    Applies, File, Kind, MAX_FILE_BYTES, MAX_FILES, MAX_GLOBS, MAX_GLOBS_BYTES, MAX_VERSION_BYTES,
    SKILL_FILE, Scope, TAKEN, check_name, check_path, digest, distinct, front, unseen,
};
use crate::TS;

/// The most items one machine reports, and the hub keeps of one.
pub const MAX_FOUND_ITEMS: usize = 400;
/// The most bytes the files of one machine's items hold together; an item
/// past it is reported without its files.
pub const MAX_FOUND_BYTES: usize = 16 * 1024 * 1024;
/// The most a part of a report weighs as it is sent, unless one item alone
/// is more: a frame of the link takes 16 MiB, and an item is at most
/// [`MAX_VERSION_BYTES`] before it is written as text. The hub drops a
/// report with a part of more than twice this.
pub const MAX_FOUND_PART: usize = 4 * 1024 * 1024;
/// The most files one item is read with from the link: twice what a
/// version holds, so that an item a little over [`MAX_FILES`] is refused
/// by name ([`check_found_files`]) and one far over it ends the reading of
/// its message.
pub const MAX_FOUND_FILES: usize = 2 * MAX_FILES;
/// How many directories under `rules` a rule may lie in.
pub const MAX_RULE_DEPTH: usize = 4;
/// The longest path of an item, in characters.
pub const MAX_FOUND_PATH: usize = 512;
/// The longest target of a link that is reported, in characters.
pub const MAX_FOUND_LINK: usize = 1024;
/// The longest reason an item was not read, in characters.
pub const MAX_FOUND_PROBLEM: usize = 300;

/// The files a root may hold as its instructions, by where the root is:
/// the Claude directory, or a workspace's root and a project's directory.
const FILES_EVERYWHERE: &[&str] = &["CLAUDE.md"];
const FILES_IN_ROOT: &[&str] = &["CLAUDE.md", "CLAUDE.local.md", ".claude/CLAUDE.md"];

/// How a file's content is written in the API and on the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessEncoding")]
#[serde(rename_all = "snake_case")]
pub enum Encoding {
    /// `content` is the file's text.
    #[default]
    Text,
    /// `content` is the file's bytes in base64 (the standard alphabet,
    /// padded).
    Base64,
}

/// What a found item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessFoundKind")]
#[serde(rename_all = "snake_case")]
pub enum FoundKind {
    /// A `CLAUDE.md` (or `CLAUDE.local.md`): one file.
    File,
    /// A Markdown file under `rules`: one file.
    Rule,
    /// A directory under `skills` with a `SKILL.md`, and the files in it.
    Skill,
}

impl FoundKind {
    pub const ALL: [Self; 3] = [Self::File, Self::Rule, Self::Skill];

    /// The name the store and the API use.
    pub fn name(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Rule => "rule",
            Self::Skill => "skill",
        }
    }

    /// The kind `name` names.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The kind of the entry an item of this kind becomes: an instruction
    /// for a file and a rule, a skill for a skill.
    pub fn entry(self) -> Kind {
        match self {
            Self::File | Self::Rule => Kind::Instruction,
            Self::Skill => Kind::Skill,
        }
    }
}

/// Where a found item lies: in the machine's Claude directory (no
/// workspace), in a workspace's root, or in the directory of one of its
/// projects.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Place {
    /// None: the Claude directory, which every session on the machine has.
    #[serde(default)]
    pub workspace: Option<String>,
    /// A directory directly under the workspace's root; None: the root.
    #[serde(default)]
    pub project: Option<String>,
}

impl Place {
    /// The Claude directory.
    pub fn everywhere() -> Self {
        Self::default()
    }

    /// The root of the workspace `name`.
    pub fn workspace(name: &str) -> Self {
        Self {
            workspace: Some(name.to_owned()),
            project: None,
        }
    }

    /// The directory `project` of the workspace `workspace`.
    pub fn project(workspace: &str, project: &str) -> Self {
        Self {
            workspace: Some(workspace.to_owned()),
            project: Some(project.to_owned()),
        }
    }

    /// The scope an entry made of something here has.
    pub fn scope(&self) -> Scope {
        match &self.workspace {
            Some(workspace) => Scope::workspace(workspace),
            None => Scope::Everywhere,
        }
    }

    /// Whether `sight` sees what lies here: as an entry of its scope, and
    /// in a project only when the project is in sight too.
    pub fn seen_by(&self, sight: &crate::visibility::Sight) -> bool {
        self.scope().seen_by(sight)
            && match (&self.workspace, &self.project) {
                (Some(workspace), Some(project)) => sight.sees(workspace, Some(project)),
                _ => true,
            }
    }

    /// Where a root's `rules` and `skills` are, before the item's own
    /// path: in the Claude directory itself, else under `.claude`.
    fn base(&self) -> &'static str {
        match self.workspace {
            Some(_) => ".claude/",
            None => "",
        }
    }

    /// Checks the names.
    ///
    /// # Errors
    ///
    /// A workspace that is no name, a project without a workspace, or a
    /// project that is no directory's name directly under a root.
    pub fn check(&self) -> Result<(), String> {
        self.scope().check()?;
        if self.workspace.as_deref().is_some_and(odd) {
            return Err("a workspace's name has a character that is not shown".into());
        }
        match (&self.workspace, &self.project) {
            (None, Some(_)) => Err("a project lies in a workspace".into()),
            (_, Some(project))
                if project.is_empty()
                    || project.starts_with('.')
                    || project.contains(['/', '\\'])
                    || project.chars().count() > MAX_FILE_NAME
                    || odd(project) =>
            {
                Err(format!(
                    "{project:?} is no directory directly under a workspace"
                ))
            }
            _ => Ok(()),
        }
    }
}

/// The longest name of one directory.
const MAX_FILE_NAME: usize = 255;

/// Whether `text` holds a character that is not shown: a control
/// character, or one a reader does not see ([`unseen`]).
fn odd(text: &str) -> bool {
    text.chars().any(|c| c.is_control() || unseen(c))
}

/// One file of a found item as the link carries it: `content` is the
/// file's text (`encoding` is `text`), or its bytes in base64.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundFile {
    /// Within the item, with `/`: a skill's `scripts/tag.sh`; of a file or
    /// a rule, its own name.
    pub path: String,
    pub content: String,
    #[serde(default)]
    pub encoding: Encoding,
    /// Whether it may run; never on Windows.
    #[serde(default)]
    pub executable: bool,
}

impl FoundFile {
    /// `file` as the link carries it: as text, or in base64 where it is
    /// none.
    pub fn of(file: &File) -> Self {
        let (content, encoding) = match std::str::from_utf8(&file.content) {
            Ok(text) => (text.to_owned(), Encoding::Text),
            Err(_) => (B64.encode(&file.content), Encoding::Base64),
        };
        Self {
            path: file.path.clone(),
            content,
            encoding,
            executable: file.executable,
        }
    }

    /// The file it carries.
    ///
    /// # Errors
    ///
    /// A content said to be base64 that is none.
    pub fn file(self) -> Result<File, String> {
        let content = match self.encoding {
            Encoding::Text => self.content.into_bytes(),
            Encoding::Base64 => B64
                .decode(self.content.trim())
                .map_err(|_| format!("the content of `{}` is not base64", self.path))?,
        };
        Ok(File {
            path: self.path,
            content,
            executable: self.executable,
        })
    }
}

/// One thing a machine found: a `CLAUDE.md`, a rule or a skill, with its
/// files, or with why they were not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub place: Place,
    pub kind: FoundKind,
    /// As a person names it, relative to its root, with `/`: `CLAUDE.md`,
    /// `.claude/rules/api/errors.md`, `.claude/skills/release`; in the
    /// Claude directory `rules/errors.md`, `skills/release`.
    pub path: String,
    /// Where it points, when the item (a skill's directory, or its
    /// `SKILL.md`) or the `rules` or `skills` directory it lies in is a
    /// symbolic link.
    #[serde(default)]
    pub link: Option<String>,
    /// Why its files are not here, in a sentence: over a bound, not
    /// readable, a main file that is no UTF-8 text.
    #[serde(default)]
    pub problem: Option<String>,
    /// Of an item with a problem: how many files it has. Else not read:
    /// the hub counts `files`.
    #[serde(default)]
    pub count: u32,
    /// Of an item with a problem: the bytes of its files.
    #[serde(default)]
    pub bytes: u64,
    /// A file or a rule: the one file. A skill: every file under it. Read
    /// from the link up to [`MAX_FOUND_FILES`] of them.
    #[serde(default, deserialize_with = "found_files")]
    pub files: Vec<FoundFile>,
}

/// One part of what a machine found, as the link carries it
/// (`ToHub::HarnessFound`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundPart {
    /// Which of the machine's reports it is a part of.
    pub walk: u64,
    /// Which part, counted from 0.
    pub part: u32,
    /// Whether it is the report's last part.
    pub last: bool,
    /// Read from the link up to [`MAX_FOUND_ITEMS`] of them: a report has
    /// no more in all its parts.
    #[serde(deserialize_with = "found_items")]
    pub items: Vec<Found>,
}

/// Reads a list of at most `most` elements, named `what` where there are
/// more: the element past the bound ends the reading, and neither it nor
/// what comes after it is built.
///
/// # Errors
///
/// The deserializer's own, and its `invalid_length` for a longer list.
fn bounded<'de, D, T>(reader: D, most: usize, what: &'static str) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Bounded<T> {
        most: usize,
        what: &'static str,
        of: PhantomData<T>,
    }

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Bounded<T> {
        type Value = Vec<T>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "at most {} {}", self.most, self.what)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<T>, A::Error> {
            let mut all = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(self.most));
            while all.len() < self.most {
                match seq.next_element()? {
                    Some(one) => all.push(one),
                    None => return Ok(all),
                }
            }
            // NOTE: whether one more is there is asked without building it
            match seq.next_element::<IgnoredAny>()? {
                Some(_) => Err(de::Error::invalid_length(self.most + 1, &self)),
                None => Ok(all),
            }
        }
    }

    reader.deserialize_seq(Bounded {
        most,
        what,
        of: PhantomData,
    })
}

/// Reads the items of a report's part ([`FoundPart::items`]).
fn found_items<'de, D: Deserializer<'de>>(reader: D) -> Result<Vec<Found>, D::Error> {
    bounded(reader, MAX_FOUND_ITEMS, "items")
}

/// Reads the files of an item ([`Found::files`]).
pub(super) fn found_files<'de, D: Deserializer<'de>>(
    reader: D,
) -> Result<Vec<FoundFile>, D::Error> {
    bounded(reader, MAX_FOUND_FILES, "files")
}

impl Found {
    /// The name an entry made of this item would have: a rule's path
    /// under `rules` without its `.md`, each `/` a `-`; a skill's
    /// directory. None for a file, and for a name no entry can have
    /// ([`check_name`]): whoever imports it then names it.
    pub fn name(&self) -> Option<String> {
        found_name(&self.place, self.kind, &self.path)
    }

    /// Checks what an item says of itself, before its files are looked
    /// at: its place, that its path is one its kind has there, and its
    /// link and problem as texts.
    ///
    /// # Errors
    ///
    /// The first thing that is off, as a sentence for the log: a path
    /// that is absolute, has a `..`, a backslash, an empty segment or a
    /// character that is not shown, or is none of its kind; a text that
    /// is too long or holds such a character; an item with a problem and
    /// files, or with neither.
    pub fn check(&self) -> Result<(), String> {
        self.place.check()?;
        check_found_shape(&self.place, self.kind, &self.path)?;
        for (what, text, max) in [
            ("link", &self.link, MAX_FOUND_LINK),
            ("problem", &self.problem, MAX_FOUND_PROBLEM),
        ] {
            let Some(text) = text else { continue };
            if text.is_empty() || text.chars().count() > max || odd(text) {
                return Err(format!(
                    "the {what} of {:?} is empty, longer than {max} characters or holds \
                    a character that is not shown",
                    self.path
                ));
            }
        }
        match (&self.problem, self.files.is_empty()) {
            (Some(_), false) => Err(format!("{:?} has a problem and files", self.path)),
            (None, true) => Err(format!("{:?} has neither files nor a problem", self.path)),
            _ => Ok(()),
        }
    }
}

/// Checks the path of a found item as a text: relative, its segments
/// parted by `/`.
///
/// # Errors
///
/// A path that is empty, longer than [`MAX_FOUND_PATH`] characters,
/// absolute, or has a backslash, an empty segment, a `.` or `..`, or a
/// character that is not shown.
pub fn check_found_path(path: &str) -> Result<(), String> {
    let why = if path.is_empty() || path.chars().count() > MAX_FOUND_PATH {
        "a path has between 1 and 512 characters"
    } else if path.starts_with('/') {
        "a path is relative to its root"
    } else if path.contains('\\') {
        "a path is written with `/`"
    } else if path
        .split('/')
        .any(|segment| matches!(segment, "" | "." | ".."))
    {
        "a path has no empty segment, no `.` and no `..`"
    } else if odd(path) {
        "a path holds no character that is not shown"
    } else {
        return Ok(());
    };
    Err(format!("{path:?}: {why}"))
}

/// Checks that `path` is one an item of `kind` has in `place`: a path as
/// a text ([`check_found_path`]), and one of the files a root may hold, a
/// Markdown file at most [`MAX_RULE_DEPTH`] directories under `rules`, or
/// a directory directly under `skills` that is not hidden and not the
/// account's own.
///
/// # Errors
///
/// Why it is none, as a sentence.
pub fn check_found_shape(place: &Place, kind: FoundKind, path: &str) -> Result<(), String> {
    check_found_path(path)?;
    match within(place, kind, path) {
        Some(_) => Ok(()),
        None => Err(format!("{path:?} is no {} of its place", kind.name())),
    }
}

/// What of `path` is the item's own, when `path` is one an item of `kind`
/// has in `place`: a file's whole path, a rule's path under `rules`, a
/// skill's directory name.
fn within<'a>(place: &Place, kind: FoundKind, path: &'a str) -> Option<&'a str> {
    let base = place.base();
    match kind {
        FoundKind::File => {
            let allowed = match place.workspace {
                Some(_) => FILES_IN_ROOT,
                None => FILES_EVERYWHERE,
            };
            allowed.contains(&path).then_some(path)
        }
        FoundKind::Rule => {
            let rule = path.strip_prefix(base)?.strip_prefix("rules/")?;
            let stem = rule.strip_suffix(".md")?;
            (!stem.is_empty()
                && !stem.ends_with('/')
                && rule.split('/').count() <= MAX_RULE_DEPTH + 1)
                .then_some(rule)
        }
        FoundKind::Skill => {
            let name = path.strip_prefix(base)?.strip_prefix("skills/")?;
            let own = !name.is_empty() && !name.contains('/') && !name.starts_with('.');
            // NOTE: the account's own bucket in the Claude directory is no skill
            let taken = place.workspace.is_none() && TAKEN.contains(&name);
            (own && !taken).then_some(name)
        }
    }
}

/// The name an entry made of the item of `kind` at `path` in `place`
/// would have ([`Found::name`]).
pub fn found_name(place: &Place, kind: FoundKind, path: &str) -> Option<String> {
    let own = within(place, kind, path)?;
    let name = match kind {
        FoundKind::File => return None,
        FoundKind::Rule => own.strip_suffix(".md")?.replace('/', "-"),
        FoundKind::Skill => own.to_owned(),
    };
    check_name(&name).is_ok().then_some(name)
}

/// Whether the item of `kind` at `path` in `place` lies where an entry is
/// written: in a Claude directory or at a workspace's root, a rule
/// directly under `rules` or a skill. Such an item is the file of the
/// entry of its scope, kind and name ([`found_name`]); any other (a
/// `CLAUDE.md`, whatever lies in a project, a rule in a directory under
/// `rules`) is an entry's only once it was imported as one.
pub fn found_at_entry(place: &Place, kind: FoundKind, path: &str) -> bool {
    let own = within(place, kind, path);
    place.project.is_none()
        && match kind {
            FoundKind::File => false,
            FoundKind::Rule => own.is_some_and(|rule| !rule.contains('/')),
            FoundKind::Skill => own.is_some(),
        }
}

/// The name of the one file a found file or rule is: the last segment of
/// its path.
pub fn found_file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Checks the sizes of an item's files, each given by its path within the
/// item and its bytes, against the limits of a version: [`MAX_FILES`],
/// [`MAX_FILE_BYTES`], [`MAX_VERSION_BYTES`].
///
/// # Errors
///
/// The first limit that is passed, as a sentence.
pub fn check_found_sizes<'a>(
    sizes: impl IntoIterator<Item = (&'a str, u64)>,
) -> Result<(), String> {
    let (mut count, mut total) = (0_usize, 0_u64);
    for (path, bytes) in sizes {
        count += 1;
        total += bytes;
        if bytes > MAX_FILE_BYTES as u64 {
            return Err(format!(
                "`{path}` has {bytes} bytes: a file has at most {MAX_FILE_BYTES}"
            ));
        }
    }
    if count > MAX_FILES {
        return Err(format!("{count} files: a version has at most {MAX_FILES}"));
    }
    if total > MAX_VERSION_BYTES as u64 {
        return Err(format!(
            "{total} bytes in all: a version has at most {MAX_VERSION_BYTES}"
        ));
    }
    Ok(())
}

/// Checks the files of a found item of `kind`: their sizes
/// ([`check_found_sizes`]); a file or a rule is one file of UTF-8 text; a
/// skill has a `SKILL.md` of UTF-8 text, every path of it is one a version
/// may have ([`check_path`]), and no two are one where case is ignored.
///
/// # Errors
///
/// The first thing that is off, as a sentence: what a collector reports
/// as the item's problem, and what the hub refuses an item for.
pub fn check_found_files(kind: FoundKind, files: &[File]) -> Result<(), String> {
    let sizes = files
        .iter()
        .map(|file| (file.path.as_str(), file.content.len() as u64));
    check_found_sizes(sizes)?;
    let main = match kind {
        FoundKind::Skill => {
            for file in files {
                check_path(&file.path)?;
            }
            distinct(files)?;
            files.iter().find(|file| file.path == SKILL_FILE)
        }
        FoundKind::File | FoundKind::Rule => match files {
            [file] => Some(file),
            _ => return Err(format!("a {} is one file", kind.name())),
        },
    };
    let Some(main) = main else {
        return Err(format!("a skill has a `{SKILL_FILE}`"));
    };
    if std::str::from_utf8(&main.content).is_err() {
        return Err(format!("`{}` is not UTF-8 text", main.path));
    }
    Ok(())
}

/// What tells one content of a found item from another: the SHA-256, in
/// hex, over its files by path, each with whether it may run and the
/// digest of its content. Two machines that have the same files under an
/// item have the same one.
pub fn found_digest(files: &[File]) -> String {
    let mut lines: Vec<String> = files
        .iter()
        .map(|file| {
            let runs = if file.executable { 'x' } else { '-' };
            format!("{}\0{runs}\0{}\n", file.path, digest(&file.content))
        })
        .collect();
    lines.sort_unstable();
    digest(lines.concat().as_bytes())
}

/// The same for an item that was not read: over why, and what it counted.
pub fn unread_digest(problem: &str, count: u32, bytes: u64) -> String {
    digest(format!("unread\0{problem}\0{count}\0{bytes}").as_bytes())
}

/// The files of a found item as the entry `name` would hold them: a
/// skill's as they are, a file's or a rule's one file as `<name>.md`.
pub fn as_entry(kind: FoundKind, name: &str, files: Vec<File>) -> Vec<File> {
    match kind {
        FoundKind::Skill => files,
        FoundKind::File | FoundKind::Rule => files
            .into_iter()
            .take(1)
            .map(|file| File {
                path: Kind::Instruction.main_file(name),
                ..file
            })
            .collect(),
    }
}

/// `text` as a collector reports it in a sentence or as a link's target:
/// characters that are not shown replaced, and cut to `max` characters.
pub fn tidy(text: &str, max: usize) -> String {
    let shown = |c: char| {
        if c.is_control() || unseen(c) {
            '\u{fffd}'
        } else {
            c
        }
    };
    if text.chars().count() <= max {
        return text.chars().map(shown).collect();
    }
    let mut cut: String = text
        .chars()
        .take(max.saturating_sub(1))
        .map(shown)
        .collect();
    cut.push('…');
    cut
}

/// Whether `text`, an item's main file, opens with what no `paths` are put
/// before ([`with_paths`]): a frontmatter of its own as Claude Code finds
/// one, closed or not, or a byte-order mark.
pub fn opens_with_frontmatter(text: &str) -> bool {
    text.starts_with('\u{feff}') || front::fence(text) != front::Fence::Absent
}

/// Puts a frontmatter with `globs` as its `paths` before the main file of
/// `files` (of an entry `name` of `kind`), for a text that has none: the
/// entry then applies to those paths alone ([`Applies::Paths`]).
///
/// # Errors
///
/// As a sentence for whoever asked: no glob, more or longer ones than a
/// version is answered with ([`MAX_GLOBS`], [`MAX_GLOBS_BYTES`]), an empty
/// one or one with a blank at an end or a character that is not shown; a
/// main file that is missing, no UTF-8 text, or opens with a frontmatter
/// of its own or a byte-order mark; globs the hub would not read back
/// beyond doubt.
pub fn with_paths(
    kind: Kind,
    name: &str,
    mut files: Vec<File>,
    globs: &[String],
) -> Result<Vec<File>, String> {
    let bytes: usize = globs.iter().map(String::len).sum();
    if globs.is_empty() {
        return Err("`paths` names at least one glob".into());
    }
    if globs.len() > MAX_GLOBS || bytes > MAX_GLOBS_BYTES {
        return Err(format!(
            "`paths` has at most {MAX_GLOBS} globs, of {MAX_GLOBS_BYTES} bytes together"
        ));
    }
    if let Some(glob) = globs
        .iter()
        .find(|glob| glob.is_empty() || glob.trim() != glob.as_str() || odd(glob))
    {
        return Err(format!(
            "{glob:?} is no glob: not empty, no blank at an end, no character that is not shown"
        ));
    }
    let main = kind.main_file(name);
    let Some(file) = files.iter_mut().find(|file| file.path == main) else {
        return Err(format!("there is no `{main}` to put the paths in"));
    };
    let Ok(text) = std::str::from_utf8(&file.content) else {
        return Err(format!("`{main}` is not UTF-8 text"));
    };
    if opens_with_frontmatter(text) {
        return Err(format!(
            "`{main}` has a frontmatter of its own: edit its paths after the import"
        ));
    }
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut with = format!("---{end}paths:{end}");
    for glob in globs {
        let quoted = glob.replace('\\', "\\\\").replace('"', "\\\"");
        with.push_str(&format!("  - \"{quoted}\"{end}"));
    }
    with.push_str(&format!("---{end}{end}{text}"));
    file.content = with.into_bytes();
    let wanted = Applies::Paths {
        globs: globs.to_vec(),
    };
    if Applies::of(kind, name, &files) != wanted {
        return Err(
            "these paths cannot be written so that they are read back for sure: \
            edit them after the import"
                .into(),
        );
    }
    Ok(files)
}

#[cfg(test)]
mod tests;
