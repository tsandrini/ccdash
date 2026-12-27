//! Claude Code's instructions and skills as ccdash keeps them: what an
//! entry is and where it applies, the states of its versions, when Claude
//! Code has a version's text ([`Applies`]), and the rules a name and a
//! version's files are held to. No database here: the hub stores the
//! versions (the data layer's `harness`) and a collector writes the
//! published ones to disk, so both go by the same rules.
//!
//! An **instruction** is one Markdown file, what a section of `CLAUDE.md`
//! or a file under `.claude/rules/` is. A **skill** is a `SKILL.md` with
//! the files beside it, what a directory under `.claude/skills/` is. Both
//! are written on machines of every make, so a path is held to what all of
//! them keep ([`check_path`]).

mod found;
mod front;
mod merge;
mod wanted;

use std::collections::BTreeMap;

use ring::digest::{SHA256, digest as sha};
use serde::{Deserialize, Serialize};

pub use self::{found::*, merge::merge, wanted::*};
use crate::{TS, visibility::Sight};

/// The longest name of an entry, in characters.
pub const MAX_NAME: usize = 64;
/// The most files a version holds.
pub const MAX_FILES: usize = 64;
/// The largest file of a version, in bytes.
pub const MAX_FILE_BYTES: usize = 512 * 1024;
/// The largest version, all its files together, in bytes.
pub const MAX_VERSION_BYTES: usize = 2 * 1024 * 1024;
/// The longest path of a file, in characters.
pub const MAX_PATH: usize = 255;
/// The most segments a path has.
pub const MAX_SEGMENTS: usize = 6;
/// The longest note of a version, in characters.
pub const MAX_NOTE: usize = 200;
/// The most drafts that wait on one entry.
pub const MAX_DRAFTS: usize = 20;
/// The most entries that were never published and are not removed.
pub const MAX_UNPUBLISHED: usize = 100;
/// The most bytes the drafts that wait hold, all of the hub's together.
pub const MAX_WAITING_BYTES: u64 = 64 * 1024 * 1024;
/// The most globs of a `paths` a version is answered with ([`Applies`]).
pub const MAX_GLOBS: usize = 64;
/// The most bytes those globs have together.
pub const MAX_GLOBS_BYTES: usize = 4096;
/// The file every skill has, and is read by.
pub const SKILL_FILE: &str = "SKILL.md";

/// Names no entry takes: Claude Code keeps the account's own skills in a
/// directory `synced`.
const TAKEN: &[&str] = &["synced"];

/// What an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessKind")]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// One Markdown file Claude Code reads as its instructions.
    Instruction,
    /// A `SKILL.md` and the files beside it.
    Skill,
}

impl Kind {
    pub const ALL: [Self; 2] = [Self::Instruction, Self::Skill];

    /// The name the store and the API use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Instruction => "instruction",
            Self::Skill => "skill",
        }
    }

    /// The kind `name` names.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The file an entry `name` of this kind is read by: the instruction
    /// itself (`<name>.md`), or the skill's `SKILL.md`.
    pub fn main_file(self, name: &str) -> String {
        match self {
            Self::Instruction => format!("{name}.md"),
            Self::Skill => SKILL_FILE.to_owned(),
        }
    }
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Where an entry applies, and so which machines are to have it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessScope")]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum Scope {
    /// Every session on every machine.
    Everywhere,
    /// The sessions in one workspace, on the machines that have it.
    Workspace { workspace: String },
}

impl Scope {
    /// The scope of the workspace `name`.
    pub fn workspace(name: &str) -> Self {
        Self::Workspace {
            workspace: name.to_owned(),
        }
    }

    /// The name the store uses: `everywhere`, `workspace`.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Everywhere => "everywhere",
            Self::Workspace { .. } => "workspace",
        }
    }

    /// The workspace it names, if it names one.
    pub fn of_workspace(&self) -> Option<&str> {
        match self {
            Self::Everywhere => None,
            Self::Workspace { workspace } => Some(workspace),
        }
    }

    /// The scope the store keeps as `name` and `workspace` (empty for
    /// everywhere); none for what is no scope.
    pub fn stored(name: &str, workspace: &str) -> Option<Self> {
        match (name, workspace) {
            ("everywhere", "") => Some(Self::Everywhere),
            ("workspace", ws) if !ws.is_empty() => Some(Self::workspace(ws)),
            _ => None,
        }
    }

    /// Checks that the scope names something a workspace can be called.
    ///
    /// # Errors
    ///
    /// Why it does not: a workspace without a name, or with a `/` in it.
    pub fn check(&self) -> Result<(), String> {
        match self.of_workspace() {
            Some(ws) if ws.is_empty() || ws.contains('/') => {
                Err("a workspace is named, without a /".into())
            }
            _ => Ok(()),
        }
    }

    /// Whether a viewer with `sight` sees an entry of this scope: a
    /// workspace's when it sees the workspace, one for everywhere only
    /// when it is held to no workspace, since that entry is the whole
    /// hub's.
    pub fn seen_by(&self, sight: &Sight) -> bool {
        match self {
            Self::Everywhere => !sight.limited(),
            Self::Workspace { workspace } => sight.sees_workspace(workspace),
        }
    }

    /// Whether a machine that has `workspaces` is to have an entry of
    /// this scope.
    pub fn reaches(&self, workspaces: &[String]) -> bool {
        match self {
            Self::Everywhere => true,
            Self::Workspace { workspace } => workspaces.contains(workspace),
        }
    }
}

/// Where a version stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessState")]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Waits for the owner to publish or reject it.
    Draft,
    /// What the machines are to have.
    Published,
    /// Was published; a later version took its place.
    Replaced,
    /// A draft the owner turned down.
    Rejected,
    /// A draft that whoever made it took back.
    Withdrawn,
}

impl State {
    pub const ALL: [Self; 5] = [
        Self::Draft,
        Self::Published,
        Self::Replaced,
        Self::Rejected,
        Self::Withdrawn,
    ];

    /// The name the store and the API use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Published => "published",
            Self::Replaced => "replaced",
            Self::Rejected => "rejected",
            Self::Withdrawn => "withdrawn",
        }
    }

    /// The state `name` names.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.name() == name)
    }
}

/// Who or what a version came from, and who decided something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessOriginKind")]
#[serde(rename_all = "snake_case")]
pub enum OriginKind {
    /// Written or decided with a token of the hub's API, as the panel
    /// does; the detail is the token's label.
    Panel,
    /// Proposed by a Claude session; the detail is its id.
    Session,
    /// Found changed on a machine; the detail is the host.
    Machine,
    /// ccdash's own guidance, which comes with the hub.
    Builtin,
    /// Read in from files that were there before.
    Import,
}

impl OriginKind {
    pub const ALL: [Self; 5] = [
        Self::Panel,
        Self::Session,
        Self::Machine,
        Self::Builtin,
        Self::Import,
    ];

    /// The name the store and the API use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Panel => "panel",
            Self::Session => "session",
            Self::Machine => "machine",
            Self::Builtin => "builtin",
            Self::Import => "import",
        }
    }

    /// The origin `name` names.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

/// Where a version came from, or who decided something of an entry, with
/// what names it there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessOrigin")]
pub struct Origin {
    pub kind: OriginKind,
    /// A token's label, a session's id, a host: free text. Null where it
    /// is not told: a token's label, to a caller that may not read the
    /// devices.
    pub detail: Option<String>,
    /// The id of the token, for an origin of kind `panel`; null for the
    /// hub's own token, and for every other kind.
    pub token: Option<i64>,
}

impl Origin {
    /// An origin of `kind` named by `detail`, no token's.
    pub fn new(kind: OriginKind, detail: impl Into<String>) -> Self {
        Self {
            kind,
            detail: Some(detail.into()),
            token: None,
        }
    }

    /// The token of id `token` (none: the hub's own) and of that label.
    pub fn panel(token: Option<i64>, label: impl Into<String>) -> Self {
        Self {
            kind: OriginKind::Panel,
            detail: Some(label.into()),
            token,
        }
    }

    /// Whether `other` is the same one: the same token, whatever it is
    /// called by now; for another kind, the same detail.
    pub fn same(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.token == other.token
            && (self.kind == OriginKind::Panel || self.detail == other.detail)
    }

    /// Takes out what only a caller that may read the devices is told: a
    /// token's label.
    pub fn hide_label(&mut self) {
        if self.kind == OriginKind::Panel {
            self.detail = None;
        }
    }
}

/// One file of a version, as a machine is to have it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    /// Relative to the entry's own place, with `/` ([`check_path`]).
    pub path: String,
    pub content: Vec<u8>,
    /// Written with the bit that lets it run.
    pub executable: bool,
}

impl File {
    /// A file of text, not executable.
    pub fn text(path: &str, text: &str) -> Self {
        Self {
            path: path.to_owned(),
            content: text.as_bytes().to_vec(),
            executable: false,
        }
    }
}

/// The SHA-256 of a file's content, in hex: what the hub keeps a content
/// under, and what a machine tells by whether it has it.
pub fn digest(content: &[u8]) -> String {
    sha(&SHA256, content)
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// One file of a version as the hub keeps it: with the digest of its
/// content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// Relative to the entry's own place, with `/` ([`check_path`]).
    pub path: String,
    /// The SHA-256 of `content`, in hex ([`digest`]).
    pub digest: String,
    pub content: Vec<u8>,
    /// Written with the bit that lets it run.
    pub executable: bool,
}

impl Kept {
    /// `file` with the digest of its content.
    pub fn of(file: File) -> Self {
        Self {
            digest: digest(&file.content),
            path: file.path,
            content: file.content,
            executable: file.executable,
        }
    }

    /// The file alone.
    pub fn file(self) -> File {
        File {
            path: self.path,
            content: self.content,
            executable: self.executable,
        }
    }
}

/// When Claude Code has the text of a version, read from the frontmatter
/// of its main file (an instruction's `<name>.md`, a skill's `SKILL.md`)
/// when the version is written. `always`: in every session the entry's
/// scope reaches; the file has no frontmatter, or one without a `paths`.
/// `paths`: only once Claude works with a file one of `globs` matches;
/// the globs stand as the file has them, neither expanded nor checked.
/// `unread`: not known here; the frontmatter has a line the hub does not
/// read, or a `paths` that is empty, in a form it is not sure of, with
/// a control character in a glob, or longer than it lists (64 globs,
/// 4 KiB).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessApplies")]
#[serde(tag = "when", rename_all = "snake_case")]
pub enum Applies {
    /// No frontmatter, or none with a `paths`.
    Always,
    /// A `paths` read beyond doubt: a list's items as written, one
    /// string's parts between its commas. At most [`MAX_GLOBS`] of them,
    /// of [`MAX_GLOBS_BYTES`] together.
    Paths { globs: Vec<String> },
    /// A frontmatter that is not read as far as to say, or a `paths`
    /// longer than is listed.
    Unread,
}

impl Applies {
    /// What the main file among `files` says of a version of the entry
    /// `name` ([`Kind::main_file`]); without one, or with one that is no
    /// UTF-8 text, nothing holds the version to some paths: always.
    ///
    /// The frontmatter is read as [`check_files`] reads it, no further
    /// than is sure. So a `paths` counts only where the whole block is
    /// read and no value of it is in doubt: Claude Code ignores a block
    /// YAML cannot read, and has the text in every session then. And a
    /// `paths` is listed only up to [`MAX_GLOBS`] and [`MAX_GLOBS_BYTES`]:
    /// every list of versions carries it, and whoever may only propose is
    /// not to make those lists large.
    ///
    /// # Examples
    ///
    /// ```ignore
    /// let rule = [File::text("web.md", "---\npaths: \"src/**/*.{ts,tsx}, docs/**\"\n---\nx\n")];
    /// let globs = vec!["src/**/*.{ts,tsx}".to_owned(), "docs/**".to_owned()];
    /// assert_eq!(Applies::of(Kind::Instruction, "web", &rule), Applies::Paths { globs });
    /// ```
    pub fn of(kind: Kind, name: &str, files: &[File]) -> Self {
        let main = kind.main_file(name);
        let text = files
            .iter()
            .find(|file| file.path == main)
            .and_then(|file| std::str::from_utf8(&file.content).ok());
        let Some(text) = text else {
            return Self::Always;
        };
        // NOTE: an instruction's `paths` as a table is the one refusal
        let Ok(front) = Front::of(kind, &main, text, &mut Vec::new()) else {
            return Self::Unread;
        };
        if front.fields.is_none() {
            return Self::Unread;
        }
        let Some(paths) = front.get("paths") else {
            return Self::Always;
        };
        if !front.sure {
            return Self::Unread;
        }
        let mut globs = Vec::new();
        match paths {
            front::Value::Empty => {}
            front::Value::One(front::Scalar {
                text: front::Text::Sure(line),
                ..
            }) => globs = globs_of(line),
            front::Value::One(_) => return Self::Unread,
            front::Value::List(items) => {
                for item in items {
                    match &item.text {
                        front::Text::Sure(glob) if glob.trim().is_empty() => {}
                        front::Text::Sure(glob) => globs.push(glob.clone()),
                        _ => return Self::Unread,
                    }
                }
            }
        }
        let bytes: usize = globs.iter().map(String::len).sum();
        // NOTE: no path anyone wrote on purpose, and JSON writes each one sixfold
        let odd = |glob: &String| glob.chars().any(char::is_control);
        // NOTE: whether an empty `paths` is every session or none is not documented
        if globs.is_empty()
            || globs.iter().any(odd)
            || globs.len() > MAX_GLOBS
            || bytes > MAX_GLOBS_BYTES
        {
            Self::Unread
        } else {
            Self::Paths { globs }
        }
    }
}

/// The globs of a `paths` written as one string: its parts between the
/// commas that stand in no braces (`*.{ts,tsx}` is one glob), trimmed,
/// the empty ones left out.
fn globs_of(line: &str) -> Vec<String> {
    let mut globs = Vec::new();
    let (mut depth, mut start) = (0_usize, 0);
    for (at, c) in line.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                globs.push(&line[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    globs.push(&line[start..]);
    let parts = globs.into_iter().map(str::trim);
    parts
        .filter(|glob| !glob.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Checks the name of an entry: lower-case letters, digits, `.`, `_` and
/// `-`, a letter or a digit first, at most [`MAX_NAME`] characters.
///
/// # Errors
///
/// Why the name is refused, as a sentence for whoever chose it: it does
/// not fit the above, ends in a dot, is one Claude Code keeps for itself
/// (`synced`), or is a device's name on Windows.
///
/// # Examples
///
/// ```ignore
/// assert!(check_name("commit-messages").is_ok());
/// assert!(check_name("Commit Messages").is_err());
/// ```
pub fn check_name(name: &str) -> Result<(), String> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let fits = name.len() <= MAX_NAME
        && name.starts_with(plain)
        && name
            .chars()
            .all(|c| plain(c) || matches!(c, '.' | '_' | '-'));
    if !fits {
        return Err(format!(
            "{name:?} is no name: lower-case letters, digits, `.`, `_` and `-`, \
            a letter or a digit first, at most {MAX_NAME} characters"
        ));
    }
    if name.ends_with('.') {
        return Err(format!("{name:?} ends in a dot"));
    }
    if TAKEN.contains(&name) {
        return Err(format!(
            "`{name}` is taken: Claude Code keeps the account's own skills under that name"
        ));
    }
    if reserved(name) {
        return Err(format!("`{name}` is a device's name on Windows"));
    }
    Ok(())
}

/// Whether Windows takes `segment` for a device, whatever follows its
/// first dot (`nul`, `COM1.txt`).
fn reserved(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment).trim_end();
    let stem = stem.to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()))
}

/// Checks the path of one file: relative, its segments parted by `/`, at
/// most [`MAX_SEGMENTS`] of them and [`MAX_PATH`] characters, each segment
/// of letters, digits, `.`, `_`, `-` and spaces.
///
/// # Errors
///
/// Why the path is refused: too long or too deep, a segment that is
/// empty, `.` or `..`, has another character, starts or ends with a space,
/// ends in a dot, or is a device's name on Windows (a Windows machine
/// writes these files too).
pub fn check_path(path: &str) -> Result<(), String> {
    if path.is_empty() {
        return Err("a file has a path".into());
    }
    if path.chars().count() > MAX_PATH {
        return Err(format!(
            "{path:?}: a path has at most {MAX_PATH} characters"
        ));
    }
    let segments: Vec<&str> = path.split('/').collect();
    if segments.len() > MAX_SEGMENTS {
        return Err(format!(
            "{path:?}: a path has at most {MAX_SEGMENTS} segments"
        ));
    }
    for segment in segments {
        let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ');
        let why = if segment.is_empty() {
            "a path is relative, with one `/` between its segments"
        } else if segment == "." || segment == ".." {
            "`.` and `..` are no segments"
        } else if !segment.chars().all(allowed) {
            "a segment is made of letters, digits, `.`, `_`, `-` and spaces"
        } else if segment.starts_with(' ') || segment.ends_with(' ') {
            "a segment neither starts nor ends with a space"
        } else if segment.ends_with('.') {
            "a segment does not end in a dot"
        } else if reserved(segment) {
            "a segment is a device's name on Windows"
        } else {
            continue;
        };
        return Err(format!("{path:?}: {why}"));
    }
    Ok(())
}

/// Checks the files of a version of the entry `name`: every path
/// ([`check_path`]), the sizes, that no two paths are one on a file system
/// that ignores case, and what the kind asks for. An instruction is
/// exactly one file, `<name>.md`, of UTF-8 text; a `paths:` in its
/// frontmatter is a list or one string, no table. A skill has a `SKILL.md`
/// of UTF-8 text; a `name:` in its frontmatter is the entry's name.
///
/// A frontmatter is read no further than is sure (the `front` module):
/// nothing is refused upon a line whose meaning is in doubt.
///
/// Returns what is accepted and still worth saying, a sentence each: a
/// skill without a `description:`, a frontmatter that is never closed or
/// in a form that is not read, a plain value YAML reads as something else
/// than the text it is, an empty `paths:`, an instruction that says
/// nothing, a file of text with characters a reader does not see
/// ([`unseen`]).
///
/// # Errors
///
/// The first thing that is refused, as a sentence for whoever wrote the
/// version.
pub fn check_files(kind: Kind, name: &str, files: &[File]) -> Result<Vec<String>, String> {
    if files.is_empty() {
        return Err("a version has at least one file".into());
    }
    if files.len() > MAX_FILES {
        return Err(format!(
            "{} files: a version has at most {MAX_FILES}",
            files.len()
        ));
    }
    let mut total = 0;
    for file in files {
        check_path(&file.path)?;
        if file.content.len() > MAX_FILE_BYTES {
            return Err(format!(
                "`{}` has {} bytes: a file has at most {MAX_FILE_BYTES}",
                file.path,
                file.content.len()
            ));
        }
        total += file.content.len();
    }
    if total > MAX_VERSION_BYTES {
        return Err(format!(
            "{total} bytes in all: a version has at most {MAX_VERSION_BYTES}"
        ));
    }
    distinct(files)?;
    let mut warnings = match kind {
        Kind::Instruction => instruction(name, files)?,
        Kind::Skill => skill(name, files)?,
    };
    unseen_in(files, &mut warnings);
    Ok(warnings)
}

/// Refuses paths a file system that ignores case does not keep apart: the
/// same file twice, two spellings of one file or directory, a file where
/// another path has a directory.
fn distinct(files: &[File]) -> Result<(), String> {
    // lower-case path → as written, and whether it is a file
    let mut seen: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for file in files {
        let segments: Vec<&str> = file.path.split('/').collect();
        for depth in 1..=segments.len() {
            let written = segments[..depth].join("/");
            let is_file = depth == segments.len();
            match seen.get(&written.to_ascii_lowercase()) {
                None => {
                    seen.insert(written.to_ascii_lowercase(), (written, is_file));
                }
                Some((other, _)) if *other != written => {
                    return Err(format!("`{other}` and `{written}` differ only in case"));
                }
                Some((_, true)) if is_file => {
                    return Err(format!("`{written}` is there twice"));
                }
                Some((_, other_file)) if *other_file != is_file => {
                    return Err(format!("`{written}` is a file and a directory"));
                }
                Some(_) => {}
            }
        }
    }
    Ok(())
}

/// The text of `file`.
fn text_of(file: &File) -> Result<&str, String> {
    std::str::from_utf8(&file.content).map_err(|_| format!("`{}` is not UTF-8 text", file.path))
}

/// What the frontmatter of a file says, as far as it is read.
struct Front<'a> {
    /// Its keys when every line of the block is read, none of them when
    /// the text has no frontmatter; None for a block that is not read.
    fields: Option<Vec<front::Field<'a>>>,
    /// Whether every plain value of it is read as the text it is: no
    /// [`front::Text::Doubt`] among them.
    sure: bool,
    /// The text after it.
    body: &'a str,
}

impl<'a> Front<'a> {
    /// What the key `key` holds, when the block is read and has it.
    fn get(&self, key: &str) -> Option<&front::Value<'a>> {
        let field = self.fields.as_ref()?.iter().find(|f| f.key == key)?;
        Some(&field.value)
    }

    /// Reads the frontmatter of the file `path` of an entry of `kind`.
    /// What is accepted and worth saying goes to `warnings`: a block that
    /// is not closed or not read, a plain value YAML reads otherwise.
    ///
    /// # Errors
    ///
    /// An instruction whose `paths:` holds a table.
    fn of(
        kind: Kind,
        path: &str,
        text: &'a str,
        warnings: &mut Vec<String>,
    ) -> Result<Self, String> {
        let unchecked = match kind {
            Kind::Instruction => "`paths` could not be checked",
            Kind::Skill => "`name` and `description` could not be checked",
        };
        let unread = |body| Self {
            fields: None,
            sure: false,
            body,
        };
        if text
            .strip_prefix('\u{feff}')
            .is_some_and(|rest| rest.starts_with("---"))
        {
            warnings.push(format!(
                "`{path}` starts with a byte-order mark: whether Claude Code reads the \
                frontmatter after it is not known here, so {unchecked}"
            ));
            return Ok(unread(text));
        }
        let (block, line, body) = match front::fence(text) {
            front::Fence::Found { block, line, body } => (block, line, body),
            found => {
                if found == front::Fence::Open {
                    warnings.push(format!(
                        "the frontmatter of `{path}` is not closed by a `---`: it is read as text"
                    ));
                }
                return Ok(Self {
                    fields: Some(Vec::new()),
                    sure: true,
                    body: text,
                });
            }
        };
        let fields = match front::read(block, line) {
            Ok(fields) => fields,
            Err(at) if kind == Kind::Instruction && at.table && at.under == Some("paths") => {
                return Err(format!(
                    "`paths:` in the frontmatter of `{path}` is a list or one string, \
                    not a table (line {})",
                    at.line
                ));
            }
            Err(at) => {
                warnings.push(format!(
                    "line {} of `{path}`: the frontmatter has a form that is not read here, \
                    so {unchecked}",
                    at.line
                ));
                return Ok(unread(body));
            }
        };
        let scoped = kind == Kind::Instruction && fields.iter().any(|f| f.key == "paths");
        let mut sure = true;
        for field in &fields {
            let scalars = match &field.value {
                front::Value::Empty => &[][..],
                front::Value::One(scalar) => std::slice::from_ref(scalar),
                front::Value::List(items) => items,
            };
            for scalar in scalars {
                let front::Text::Doubt(why) = &scalar.text else {
                    continue;
                };
                sure = false;
                let then = if scoped {
                    ". Claude Code's documentation says that a frontmatter YAML cannot read \
                    is ignored: the rule would then load for every session"
                } else {
                    ""
                };
                warnings.push(format!(
                    "line {} of `{path}`: `{}` under `{}:` is not read as that text ({why}): \
                    put it in quotes{then}",
                    scalar.line, scalar.written, field.key
                ));
            }
        }
        Ok(Self {
            fields: Some(fields),
            sure,
            body,
        })
    }
}

fn instruction(name: &str, files: &[File]) -> Result<Vec<String>, String> {
    let wanted = Kind::Instruction.main_file(name);
    let [file] = files else {
        return Err(format!("an instruction is one file, `{wanted}`"));
    };
    if file.path != wanted {
        return Err(format!(
            "an instruction's file is named after it: `{wanted}`, not `{}`",
            file.path
        ));
    }
    let text = text_of(file)?;
    let mut warnings = Vec::new();
    let front = Front::of(Kind::Instruction, &file.path, text, &mut warnings)?;
    let blank = |one: &front::Scalar<'_>| matches!(&one.text, front::Text::Sure(text) if text.trim().is_empty());
    let empty = front.get("paths").is_some_and(|paths| match paths {
        front::Value::Empty => true,
        front::Value::One(one) => blank(one),
        front::Value::List(items) => items.iter().all(blank),
    });
    if empty {
        warnings.push(format!(
            "`paths:` in `{}` is empty: whether the rule then loads for every session or \
            for none is not known here",
            file.path
        ));
    }
    if front.body.trim().is_empty() {
        warnings.push("the instruction says nothing".into());
    }
    Ok(warnings)
}

fn skill(name: &str, files: &[File]) -> Result<Vec<String>, String> {
    let Some(file) = files.iter().find(|file| file.path == SKILL_FILE) else {
        return Err(format!("a skill has a `{SKILL_FILE}`"));
    };
    let text = text_of(file)?;
    let mut warnings = Vec::new();
    let front = Front::of(Kind::Skill, &file.path, text, &mut warnings)?;
    // NOTE: refused only where the name is read beyond doubt, and the block with it
    if front.sure
        && let Some(front::Value::One(given)) = front.get("name")
        && let front::Text::Sure(given) = &given.text
        && given != name
    {
        return Err(format!(
            "`name:` in `{SKILL_FILE}` is {given:?}, and the entry is `{name}`"
        ));
    }
    let described = match front.get("description") {
        None | Some(front::Value::Empty) => false,
        Some(front::Value::One(one)) => {
            !matches!(&one.text, front::Text::Sure(text) if text.trim().is_empty())
        }
        Some(front::Value::List(_)) => true,
    };
    if front.fields.is_some() && !described {
        warnings.push(format!(
            "`{SKILL_FILE}` has no `description:`: Claude Code decides from it when to load the skill"
        ));
    }
    Ok(warnings)
}

/// Unicode's format characters (general category Cf, as of Unicode 16):
/// the marks that turn the direction of a text, the joiners and spaces of
/// no width, the soft hyphen, the tags. First and last of each range.
const FORMAT: &[(u32, u32)] = &[
    (0x00ad, 0x00ad),
    (0x0600, 0x0605),
    (0x061c, 0x061c),
    (0x06dd, 0x06dd),
    (0x070f, 0x070f),
    (0x0890, 0x0891),
    (0x08e2, 0x08e2),
    (0x180e, 0x180e),
    (0x200b, 0x200f),
    (0x202a, 0x202e),
    (0x2060, 0x2064),
    (0x2066, 0x206f),
    (0xfeff, 0xfeff),
    (0xfff9, 0xfffb),
    (0x110bd, 0x110bd),
    (0x110cd, 0x110cd),
    (0x13430, 0x1343f),
    (0x1bca0, 0x1bca3),
    (0x1d173, 0x1d17a),
    // NOTE: the whole tag block, its unassigned places too
    (0xe0000, 0xe007f),
];

/// Whether `c` is a character a reader does not see: one of Unicode's
/// format characters (the marks that turn the direction of a text, the
/// joiners and spaces of no width) or of its tag block (U+E0000 to
/// U+E007F).
///
/// # Examples
///
/// ```ignore
/// assert!(unseen('\u{200b}') && unseen('\u{202e}'));
/// assert!(!unseen('a') && !unseen(' '));
/// ```
pub fn unseen(c: char) -> bool {
    let c = u32::from(c);
    FORMAT
        .iter()
        .any(|(first, last)| (*first..=*last).contains(&c))
}

/// A warning for each file of text that holds characters a reader does
/// not see ([`unseen`]): how many, and where the first is. A byte-order
/// mark at the head of a file is none of them.
fn unseen_in(files: &[File], warnings: &mut Vec<String>) {
    for file in files {
        let Ok(text) = std::str::from_utf8(&file.content) else {
            continue;
        };
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let (mut count, mut first) = (0, None);
        for (n, line) in text.split('\n').enumerate() {
            for c in line.chars().filter(|c| unseen(*c)) {
                count += 1;
                first.get_or_insert((n + 1, c));
            }
        }
        if let Some((line, c)) = first {
            warnings.push(format!(
                "`{}` holds {count} {} a reader does not see, the first on line {line} \
                (U+{:04X}): what a diff shows of it is not all there is",
                file.path,
                if count == 1 {
                    "character"
                } else {
                    "characters"
                },
                u32::from(c)
            ));
        }
    }
}

/// A version's note as it is kept: one line, trimmed.
///
/// # Errors
///
/// A note of several lines, of more than [`MAX_NOTE`] characters, or with
/// a character a reader does not see ([`unseen`]).
pub fn check_note(note: &str) -> Result<String, String> {
    let note = note.trim();
    if note.chars().any(char::is_control) {
        return Err("a version's note is one line".into());
    }
    if let Some(c) = note.chars().find(|c| unseen(*c)) {
        return Err(format!(
            "a version's note holds a character a reader does not see (U+{:04X})",
            u32::from(c)
        ));
    }
    if note.chars().count() > MAX_NOTE {
        return Err(format!(
            "a version's note has at most {MAX_NOTE} characters"
        ));
    }
    Ok(note.to_owned())
}

#[cfg(test)]
mod tests;
