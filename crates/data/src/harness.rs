//! The harness on a database connection: Claude Code's instructions and
//! skills, every version of each. A change is a draft until it is
//! published; the published version of an entry that is not removed is
//! what the machines are to have ([`for_machine`]). The types and the
//! rules a name and a version's files are held to are the shared crate's,
//! given on here.
//!
//! Nothing that was decided is ever deleted: a replaced, rejected or
//! withdrawn version and a removed entry stay as the history, and what was
//! decided of an entry is written to its log ([`Event`]). Only a draft of
//! a session or a machine goes when the same one proposes again
//! ([`machines`]). A file's content is kept once, under
//! its digest, however many versions name it. Every function that takes a
//! [`Sight`] answers for an entry out of it as for one that is not there.
//!
//! A row with a kind, a scope, a state or an origin this version of the
//! code does not know (a later one wrote it, and the hub was rolled back)
//! is left out of what is read, and said once in the log. A version's
//! `applies` it does not know, or a missing one, is answered as unread
//! ([`Applies::Unread`]).

pub use ccdash_core::harness::*;

use std::{collections::HashMap, sync::Once};

use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use ccdash_core::knowledge::ymd;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::{TS, visibility::Sight};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS harness_entries (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    scope TEXT NOT NULL,
    workspace TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    removed_at INTEGER,
    removed_by_kind TEXT,
    removed_by TEXT,
    removed_by_id INTEGER,
    UNIQUE (kind, scope, workspace, name)
);
CREATE TABLE IF NOT EXISTS harness_versions (
    entry INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    state TEXT NOT NULL,
    base INTEGER,
    origin TEXT NOT NULL,
    origin_detail TEXT NOT NULL DEFAULT '',
    origin_token INTEGER,
    note TEXT NOT NULL DEFAULT '',
    bytes INTEGER NOT NULL,
    lines INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    decided_at INTEGER,
    decided_by_kind TEXT,
    decided_by TEXT,
    decided_by_id INTEGER,
    applies TEXT,
    found TEXT,
    merged TEXT,
    PRIMARY KEY (entry, version)
);
CREATE UNIQUE INDEX IF NOT EXISTS harness_versions_published
    ON harness_versions (entry) WHERE state = 'published';
CREATE INDEX IF NOT EXISTS harness_versions_waiting
    ON harness_versions (entry) WHERE state = 'draft';
CREATE TABLE IF NOT EXISTS harness_contents (
    digest TEXT PRIMARY KEY,
    content BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS harness_files (
    entry INTEGER NOT NULL,
    version INTEGER NOT NULL,
    path TEXT NOT NULL,
    digest TEXT NOT NULL REFERENCES harness_contents (digest),
    executable INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (entry, version, path),
    FOREIGN KEY (entry, version) REFERENCES harness_versions (entry, version) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS harness_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    entry INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    what TEXT NOT NULL,
    version INTEGER,
    from_version INTEGER,
    replaced INTEGER,
    was_over INTEGER NOT NULL DEFAULT 0,
    brought_back INTEGER NOT NULL DEFAULT 0,
    by_kind TEXT NOT NULL,
    by_detail TEXT NOT NULL DEFAULT '',
    by_token INTEGER
);
CREATE INDEX IF NOT EXISTS harness_log_entry ON harness_log (entry, id);
";

/// Columns `harness_versions` gained after its first release (see
/// `store::ADDED_COLUMNS`): `applies`, an [`Applies`] as JSON, filled
/// at every open where it is missing ([`fill_applies`]); `found`, where
/// an imported version came from ([`found::FoundFrom`] as JSON);
/// `merged`, what a draft was brought onto a later version from
/// ([`merging`]).
pub const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("harness_versions", "applies", "TEXT"),
    ("harness_versions", "found", "TEXT"),
    ("harness_versions", "merged", "TEXT"),
];

/// The most lines of an entry's log that are read, the newest.
pub const MAX_LOG: usize = 500;

/// How much of what is not decided the hub keeps, so that a caller that
/// may only write drafts cannot fill the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// The most drafts that wait on one entry.
    pub drafts: usize,
    /// The most entries that were never published and are not removed.
    pub unpublished: usize,
    /// The most bytes the drafts that wait hold, all of the hub's together.
    pub waiting_bytes: u64,
}

impl Bounds {
    /// The hub's own: [`MAX_DRAFTS`], [`MAX_UNPUBLISHED`] and
    /// [`MAX_WAITING_BYTES`].
    pub const HUB: Self = Self {
        drafts: MAX_DRAFTS,
        unpublished: MAX_UNPUBLISHED,
        waiting_bytes: MAX_WAITING_BYTES,
    };
}

/// One file of a version as the API carries it, in an answer and in a
/// request alike. `content` is the file's text when the file is UTF-8
/// (`encoding` is `text`, which a request may leave out), else its bytes
/// in base64 (`encoding` is `base64`). An answer has every file that is
/// UTF-8 as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessFile")]
#[serde(deny_unknown_fields)]
pub struct FileBody {
    /// Relative to the entry's own place, with `/`.
    pub path: String,
    pub content: String,
    #[serde(default)]
    pub encoding: Encoding,
    /// Written with the bit that lets it run.
    #[serde(default)]
    pub executable: bool,
    /// The SHA-256 of the file's bytes, in hex: two files with the same
    /// one are the same. Every answer has it; a request may carry it
    /// back, and it is not read there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub digest: Option<String>,
}

impl FileBody {
    /// `file` as the API carries it.
    pub fn of(file: Kept) -> Self {
        let (content, encoding) = match String::from_utf8(file.content) {
            Ok(text) => (text, Encoding::Text),
            Err(other) => (B64.encode(other.as_bytes()), Encoding::Base64),
        };
        Self {
            path: file.path,
            content,
            encoding,
            executable: file.executable,
            digest: Some(file.digest),
        }
    }

    /// The file it carries.
    ///
    /// # Errors
    ///
    /// A `content` said to be base64 that is none.
    pub fn file(self) -> Result<File, String> {
        let content = match self.encoding {
            Encoding::Text => self.content.into_bytes(),
            Encoding::Base64 => B64
                .decode(self.content.trim())
                .map_err(|_| format!("{:?}: its content is not base64", self.path))?,
        };
        Ok(File {
            path: self.path,
            content,
            executable: self.executable,
        })
    }
}

/// One version of an entry, without its files' contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessVersion")]
pub struct Version {
    /// Counted from 1 within the entry.
    pub version: u32,
    pub state: State,
    /// The published version it was made from; null when there was none.
    pub base: Option<u32>,
    pub origin: Origin,
    /// One line on what it changes; may be empty.
    pub note: String,
    /// The size of all its files.
    pub bytes: u64,
    /// The lines of the instruction, or of the skill's `SKILL.md`.
    pub lines: u32,
    /// How many files it has.
    pub files: u32,
    /// When Claude Code has its text, as its main file said when the
    /// version was written.
    pub applies: Applies,
    /// Where it came from, when it was imported from a machine's disk.
    pub found: Option<found::FoundFrom>,
    /// The version the hub merged it onto, for a draft made from an
    /// earlier one: its files hold what its maker changed and what was
    /// published since. Null for the files as their maker wrote them.
    pub merged: Option<u32>,
    /// When its maker made it; a merge leaves that.
    pub created_at: i64,
    /// When it was published, rejected or withdrawn (ms); a replaced
    /// version keeps when it was published.
    pub decided_at: Option<i64>,
    /// Who published, rejected or withdrew it.
    pub decided_by: Option<Origin>,
}

/// One entry as the list has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessEntry")]
pub struct Entry {
    pub id: i64,
    pub kind: Kind,
    pub scope: Scope,
    pub name: String,
    pub created_at: i64,
    /// When a version of it was last written or decided, or it was
    /// removed (ms).
    pub updated_at: i64,
    /// When it was removed (ms); null while it is there. No machine is to
    /// have a removed entry, whatever `published` says.
    pub removed_at: Option<i64>,
    pub removed_by: Option<Origin>,
    /// The version the machines are to have: `decided_at` and
    /// `decided_by` say when and by whom it was published. Null for an
    /// entry never published; of a removed entry, what was published when
    /// it was removed.
    pub published: Option<Version>,
    /// The drafts that wait to be decided, the newest first.
    pub drafts: Vec<Version>,
}

/// What happened to an entry, as its log names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessWhat")]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// The entry was made, with its first draft.
    Made,
    /// A draft was added.
    Draft,
    /// A draft was added with the files of an earlier version.
    Restored,
    Published,
    Rejected,
    /// A draft was taken back by whoever made it.
    Withdrawn,
    /// The entry was removed.
    Removed,
}

impl What {
    pub const ALL: [Self; 7] = [
        Self::Made,
        Self::Draft,
        Self::Restored,
        Self::Published,
        Self::Rejected,
        Self::Withdrawn,
        Self::Removed,
    ];

    /// The name the store and the API use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Made => "made",
            Self::Draft => "draft",
            Self::Restored => "restored",
            Self::Published => "published",
            Self::Rejected => "rejected",
            Self::Withdrawn => "withdrawn",
            Self::Removed => "removed",
        }
    }

    /// What a stored name stands for.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|what| what.name() == name)
    }
}

/// One line of an entry's log: what happened to it, when and by whom. The
/// log is only ever added to, so it also tells what the entry's state no
/// longer does: that it was once removed, that a version was published
/// over another than it was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessEvent")]
pub struct Event {
    pub at: i64,
    pub what: What,
    /// The version made or decided; null for a removal.
    pub version: Option<u32>,
    /// Of `restored`: the version whose files the draft took.
    pub from: Option<u32>,
    /// Of `published`: the version it replaced; null when none was
    /// published before.
    pub replaced: Option<u32>,
    /// Of `published`: whether it replaced another version than it was
    /// made from, as its publisher said it should.
    pub over: bool,
    /// Of `published`: whether the entry was removed and is there again
    /// by it.
    pub back: bool,
    /// Of `made` and `draft`: where the version was imported from.
    pub found: Option<found::FoundFrom>,
    pub by: Origin,
}

impl Event {
    /// That `what` happened to `version` at `at`, by `by`.
    fn new(what: What, version: Option<u32>, by: &Origin, at: i64) -> Self {
        Self {
            at,
            what,
            version,
            from: None,
            replaced: None,
            over: false,
            back: false,
            found: None,
            by: by.clone(),
        }
    }
}

/// One entry in full: its history, and the files of one version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessView")]
pub struct View {
    pub entry: Entry,
    /// Every version, the newest first.
    pub versions: Vec<Version>,
    /// The version whose files follow: the one asked for, else the
    /// published one, else the newest draft, else the newest of all.
    pub shown: u32,
    pub files: Vec<FileBody>,
    /// What is worth saying of those files, as a write of them would
    /// answer it ([`Written::warnings`]): whoever decides on a draft
    /// reads it before, not after. Of a version the rules of today
    /// refuse, the refusal.
    pub warnings: Vec<String>,
    /// The drafts made from an earlier version than the published one
    /// that could not be merged with it, and why.
    pub behind: Vec<merging::Behind>,
    /// What happened to the entry, the newest first; of a long history
    /// the newest [`MAX_LOG`] lines.
    pub log: Vec<Event>,
}

/// What a write answers: the entry as it stands now, the version made or
/// decided, and what is worth saying of its files though they are
/// accepted (a skill without a `description:`, a text with characters a
/// reader does not see).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessWritten")]
pub struct Written {
    pub entry: Entry,
    pub version: Version,
    pub warnings: Vec<String>,
}

impl Version {
    /// Takes out what only a caller that may read the devices is told:
    /// the labels of the tokens it was made and decided with. Their ids
    /// stay.
    pub fn hide_labels(&mut self) {
        self.origin.hide_label();
        if let Some(by) = &mut self.decided_by {
            by.hide_label();
        }
    }
}

impl Entry {
    /// Takes out the labels of tokens, as [`Version::hide_labels`] does.
    pub fn hide_labels(&mut self) {
        if let Some(by) = &mut self.removed_by {
            by.hide_label();
        }
        let versions = self.published.iter_mut().chain(&mut self.drafts);
        versions.for_each(Version::hide_labels);
    }
}

impl View {
    /// Takes out the labels of tokens, as [`Version::hide_labels`] does.
    pub fn hide_labels(&mut self) {
        self.entry.hide_labels();
        self.versions.iter_mut().for_each(Version::hide_labels);
        self.log.iter_mut().for_each(|event| event.by.hide_label());
    }
}

impl Written {
    /// Takes out the labels of tokens, as [`Version::hide_labels`] does.
    pub fn hide_labels(&mut self) {
        self.entry.hide_labels();
        self.version.hide_labels();
    }
}

/// A published entry with its files: what a machine is to have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub kind: Kind,
    pub scope: Scope,
    pub name: String,
    pub version: u32,
    /// By path, each with the digest of its content.
    pub files: Vec<Kept>,
}

/// What a write changed, for whoever tells of it: the panels that an
/// entry of `scope` is to be read again, and the machines when what they
/// are to have is no longer the same (a publish, the removal of an entry
/// that was published).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub scope: Scope,
    pub machines: bool,
    /// What it decided of a session's draft: that session is told.
    pub decided: Option<machines::Decided>,
    /// The sessions whose drafts clash with what it published: they are
    /// told as well.
    pub stuck: Vec<machines::Stuck>,
}

/// The most entries that are removed in one request.
pub const MAX_REMOVED: usize = 500;

/// A new entry, with what its first draft is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEntry {
    pub kind: Kind,
    pub scope: Scope,
    pub name: String,
    pub files: Vec<File>,
    pub note: String,
    pub origin: Origin,
}

/// What a draft of an entry is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    /// The published version it was made from; none when there was none,
    /// or when its writer knew of none.
    pub base: Option<u32>,
    pub files: Vec<File>,
    pub note: String,
    pub origin: Origin,
}

/// Which earlier version a draft is to take its files from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restore {
    pub version: u32,
    /// The draft's note; without one it says which version it restores.
    pub note: Option<String>,
    pub origin: Origin,
}

/// How a draft is to be published.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Publish {
    /// The version it is to replace, when that is another than the draft
    /// was made from.
    pub over: Option<u32>,
    /// That it is to bring back an entry which was removed after the
    /// draft was made.
    pub back: bool,
}

/// Why a write, or the read of one entry, is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// No such entry or version; an entry out of sight too.
    Missing(String),
    /// A name, a scope, a note or files that break a rule
    /// ([`check_name`], [`check_files`]).
    Invalid(String),
    /// Not as things stand: there is such an entry already, the version
    /// is no draft, the entry is removed already, a draft is another's to
    /// withdraw, more waits than the hub keeps ([`Bounds`]).
    Conflict(String),
    /// A publish that would replace another version than its caller
    /// knows of: `published` is the one published now.
    Stale {
        published: Option<u32>,
        message: String,
    },
    /// A publish of a draft made before its entry was removed, by a
    /// caller that did not say the entry is to be there again.
    Removed { removed_at: i64, message: String },
}

impl Refused {
    /// The refusal as a sentence.
    pub fn message(&self) -> &str {
        match self {
            Self::Missing(why) | Self::Invalid(why) | Self::Conflict(why) => why,
            Self::Stale { message, .. } | Self::Removed { message, .. } => message,
        }
    }

    fn no_entry() -> Self {
        Self::Missing("no such entry".into())
    }

    fn no_version() -> Self {
        Self::Missing("no such version".into())
    }
}

/// The value of a `Result<T, Refused>`, or the refusal as the answer of
/// the function around it.
macro_rules! accept {
    ($result:expr) => {
        match $result {
            Ok(value) => value,
            Err(refused) => return Ok(Err(refused)),
        }
    };
}

/// A version's columns, of `harness_versions v`, as [`version_of`] reads
/// them.
const VERSION_COLUMNS: &str = "v.version, v.state, v.base,
    v.origin, v.origin_detail, v.origin_token, v.note, v.bytes, v.lines,
    (SELECT count(*) FROM harness_files f WHERE f.entry = v.entry AND f.version = v.version),
    v.created_at, v.decided_at, v.decided_by_kind, v.decided_by, v.decided_by_id, v.applies, v.found,
    v.merged";

/// What a stored name stands for. None for one this version of the code
/// does not know, as a later one may have written: the row is then left
/// out, and that is said once in the log.
fn known<T>(what: &str, name: &str, parse: impl Fn(&str) -> Option<T>) -> Option<T> {
    static SAID: Once = Once::new();
    let parsed = parse(name);
    if parsed.is_none() {
        SAID.call_once(|| {
            tracing::warn!(
                what,
                name,
                "the harness holds a row this version of ccdash does not know: \
                such rows are left out"
            );
        });
    }
    parsed
}

/// Who the three columns from `at` of `row` name (a kind, a detail, a
/// token's id): `Some(None)` where no one is noted, None for a kind this
/// version does not know.
fn who_of(row: &Row<'_>, at: usize) -> rusqlite::Result<Option<Option<Origin>>> {
    let Some(kind) = row.get::<_, Option<String>>(at)? else {
        return Ok(Some(None));
    };
    let Some(kind) = known("origin", &kind, OriginKind::parse) else {
        return Ok(None);
    };
    Ok(Some(Some(Origin {
        kind,
        detail: Some(row.get::<_, Option<String>>(at + 1)?.unwrap_or_default()),
        token: row.get(at + 2)?,
    })))
}

/// The version whose [`VERSION_COLUMNS`] start at column `at` of `row`;
/// None for one this version of the code does not know ([`known`]).
fn version_of(row: &Row<'_>, at: usize) -> rusqlite::Result<Option<Version>> {
    let state = known("state", &row.get::<_, String>(at + 1)?, State::parse);
    let (Some(state), Some(Some(origin)), Some(decided_by)) =
        (state, who_of(row, at + 3)?, who_of(row, at + 12)?)
    else {
        return Ok(None);
    };
    Ok(Some(Version {
        version: row.get(at)?,
        state,
        base: row.get(at + 2)?,
        origin,
        note: row.get(at + 6)?,
        bytes: u64::try_from(row.get::<_, i64>(at + 7)?).unwrap_or(0),
        lines: row.get(at + 8)?,
        files: row.get(at + 9)?,
        applies: kept_applies(row.get(at + 15)?),
        found: found::kept_from(row.get(at + 16)?),
        merged: merging::onto(row.get(at + 17)?),
        created_at: row.get(at + 10)?,
        decided_at: row.get(at + 11)?,
        decided_by,
    }))
}

/// What a kept `applies` stands for. Unread for none (a row an older hub
/// wrote, which the next open fills) and for one this version of the code
/// does not know.
fn kept_applies(kept: Option<String>) -> Applies {
    let read = kept.and_then(|json| serde_json::from_str(&json).ok());
    read.unwrap_or(Applies::Unread)
}

/// The kind and the scope the columns from `at` of `row` name (a kind, a
/// scope, a workspace); None where this version knows one of them not.
fn place_of(row: &Row<'_>, at: usize) -> rusqlite::Result<Option<(Kind, Scope)>> {
    let kind = known("kind", &row.get::<_, String>(at)?, Kind::parse);
    let (scope, workspace): (String, String) = (row.get(at + 1)?, row.get(at + 2)?);
    let scope = known("scope", &scope, |name| Scope::stored(name, &workspace));
    Ok(kind.zip(scope))
}

/// The drafts that wait, by their entry, the newest first: of the entry
/// `only`, or of all.
fn waiting(conn: &Connection, only: Option<i64>) -> Result<HashMap<i64, Vec<Version>>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT v.entry, {VERSION_COLUMNS} FROM harness_versions v
            WHERE v.state = 'draft' AND (?1 IS NULL OR v.entry = ?1)
            ORDER BY v.entry, v.version DESC"
    ))?;
    let rows = stmt.query_map([only], |row| {
        Ok((row.get::<_, i64>(0)?, version_of(row, 1)?))
    })?;
    let mut drafts: HashMap<i64, Vec<Version>> = HashMap::new();
    for row in rows {
        if let (entry, Some(draft)) = row? {
            drafts.entry(entry).or_default().push(draft);
        }
    }
    Ok(drafts)
}

/// The entries, each with its published version and the drafts that
/// wait: the one of id `only`, or all of them. Without `removed`, a
/// removed entry is among them only while a draft waits on it. By kind,
/// then where they apply, then name.
fn entries(conn: &Connection, only: Option<i64>, removed: bool) -> Result<Vec<Entry>> {
    let mut drafts = waiting(conn, only)?;
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT e.id, e.kind, e.scope, e.workspace, e.name, e.created_at, e.updated_at,
            e.removed_at, e.removed_by_kind, e.removed_by, e.removed_by_id,
            {VERSION_COLUMNS}
        FROM harness_entries e
        LEFT JOIN harness_versions v ON v.entry = e.id AND v.state = 'published'
        WHERE (?1 IS NULL OR e.id = ?1)
            AND (?2 OR e.removed_at IS NULL OR EXISTS (SELECT 1 FROM harness_versions d
                WHERE d.entry = e.id AND d.state = 'draft'))
        ORDER BY e.kind, e.scope, e.workspace, e.name"
    ))?;
    let rows = stmt.query_map(params![only, removed], |row| {
        let published = match row.get::<_, Option<u32>>(11)? {
            Some(_) => version_of(row, 11)?.map(Some),
            None => Some(None),
        };
        let (Some((kind, scope)), Some(removed_by), Some(published)) =
            (place_of(row, 1)?, who_of(row, 8)?, published)
        else {
            return Ok(None);
        };
        Ok(Some(Entry {
            id: row.get(0)?,
            kind,
            scope,
            name: row.get(4)?,
            created_at: row.get(5)?,
            updated_at: row.get(6)?,
            removed_at: row.get(7)?,
            removed_by,
            published,
            drafts: Vec::new(),
        }))
    })?;
    let mut entries = Vec::new();
    for row in rows {
        if let Some(mut entry) = row? {
            entry.drafts = drafts.remove(&entry.id).unwrap_or_default();
            entries.push(entry);
        }
    }
    Ok(entries)
}

/// The entry of id `id`, removed or not, when `sight` sees it.
fn seen_entry(conn: &Connection, id: i64, sight: &Sight) -> Result<Result<Entry, Refused>> {
    Ok(entries(conn, Some(id), true)?
        .pop()
        .filter(|entry| entry.scope.seen_by(sight))
        .ok_or_else(Refused::no_entry))
}

/// Every version of the entry `id`, the newest first.
fn versions(conn: &Connection, id: i64) -> Result<Vec<Version>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {VERSION_COLUMNS} FROM harness_versions v
            WHERE v.entry = ?1 ORDER BY v.version DESC"
    ))?;
    let rows = stmt.query_map([id], |row| version_of(row, 0))?;
    let read = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(read.into_iter().flatten().collect())
}

/// One version of the entry `id`.
fn version(conn: &Connection, id: i64, version: u32) -> Result<Option<Version>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {VERSION_COLUMNS} FROM harness_versions v WHERE v.entry = ?1 AND v.version = ?2"
    ))?;
    let read = stmt
        .query_row(params![id, version], |row| version_of(row, 0))
        .optional()?;
    Ok(read.flatten())
}

/// The draft `number` of the entry `id`, to be decided as `deed` names
/// it (`published`, `rejected`, `withdrawn`).
fn a_draft(
    conn: &Connection,
    id: i64,
    number: u32,
    deed: &str,
) -> Result<Result<Version, Refused>> {
    let found = accept!(version(conn, id, number)?.ok_or_else(Refused::no_version));
    if found.state != State::Draft {
        return Ok(Err(Refused::Conflict(format!(
            "version {number} is {}: only a draft is {deed}",
            found.state.name()
        ))));
    }
    Ok(Ok(found))
}

/// The files of one version, by path.
fn files_of(conn: &Connection, id: i64, version: u32) -> Result<Vec<Kept>> {
    let mut stmt = conn.prepare_cached(
        "SELECT f.path, f.digest, c.content, f.executable
            FROM harness_files f JOIN harness_contents c ON c.digest = f.digest
            WHERE f.entry = ?1 AND f.version = ?2 ORDER BY f.path",
    )?;
    let rows = stmt.query_map(params![id, version], |row| {
        Ok(Kept {
            path: row.get(0)?,
            digest: row.get(1)?,
            content: row.get(2)?,
            executable: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The number of the published version of the entry `id`, if it has one.
fn published(conn: &Connection, id: i64) -> Result<Option<u32>> {
    Ok(conn
        .query_row(
            "SELECT version FROM harness_versions WHERE entry = ?1 AND state = 'published'",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

/// Writes one line to the log of the entry `id`.
fn log(conn: &Connection, id: i64, event: &Event) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO harness_log (entry, at, what, version, from_version, replaced,
            was_over, brought_back, by_kind, by_detail, by_token)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )?
    .execute(params![
        id,
        event.at,
        event.what.name(),
        event.version,
        event.from,
        event.replaced,
        event.over,
        event.back,
        event.by.kind.name(),
        event.by.detail.as_deref().unwrap_or_default(),
        event.by.token
    ])?;
    Ok(())
}

/// The log of the entry `id`, the newest first, at most [`MAX_LOG`]
/// lines of it.
fn log_of(conn: &Connection, id: i64) -> Result<Vec<Event>> {
    let mut stmt = conn.prepare_cached(
        "SELECT l.at, l.what, l.version, l.from_version, l.replaced, l.was_over, l.brought_back,
            l.by_kind, l.by_detail, l.by_token, (SELECT v.found FROM harness_versions v
                WHERE v.entry = l.entry AND v.version = l.version AND l.what IN ('made', 'draft'))
            FROM harness_log l WHERE l.entry = ?1 ORDER BY l.id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![id, i64::try_from(MAX_LOG)?], |row| {
        let what = known("log line", &row.get::<_, String>(1)?, What::parse);
        let (Some(what), Some(Some(by))) = (what, who_of(row, 7)?) else {
            return Ok(None);
        };
        Ok(Some(Event {
            at: row.get(0)?,
            what,
            version: row.get(2)?,
            from: row.get(3)?,
            replaced: row.get(4)?,
            over: row.get(5)?,
            back: row.get(6)?,
            found: found::kept_from(row.get(10)?),
            by,
        }))
    })?;
    let read = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(read.into_iter().flatten().collect())
}

/// A size as a person reads it.
fn size(bytes: u64) -> String {
    match bytes {
        mebi if mebi >= 1 << 20 => format!("{} MiB", mebi >> 20),
        kibi if kibi >= 1 << 10 => format!("{} KiB", kibi >> 10),
        few => format!("{few} bytes"),
    }
}

/// What a draft is added to, and what it is made of.
struct Adding<'a> {
    id: i64,
    kind: Kind,
    name: &'a str,
    base: Option<u32>,
    files: &'a [File],
    note: &'a str,
    origin: &'a Origin,
}

/// Adds a draft to an entry: the files and the note are checked, the
/// drafts that wait are held to `bounds`, the version is numbered after
/// the entry's last, when Claude Code has it is read from its main file
/// ([`Applies::of`]), and each content the hub does not have yet is kept
/// under its digest. Its number, and the warnings of its files.
fn add(
    conn: &Connection,
    adding: &Adding<'_>,
    bounds: &Bounds,
    now: i64,
) -> Result<Result<(u32, Vec<String>), Refused>> {
    let Adding {
        id,
        kind,
        name,
        files,
        ..
    } = *adding;
    let warnings = accept!(check_files(kind, name, files).map_err(Refused::Invalid));
    let note = accept!(check_note(adding.note).map_err(Refused::Invalid));
    let bytes: usize = files.iter().map(|file| file.content.len()).sum();
    let (drafts, waiting): (i64, i64) = conn.query_row(
        "SELECT (SELECT count(*) FROM harness_versions WHERE entry = ?1 AND state = 'draft'),
            (SELECT coalesce(sum(bytes), 0) FROM (SELECT DISTINCT f.digest,
                length(c.content) AS bytes FROM harness_versions v
                JOIN harness_files f ON f.entry = v.entry AND f.version = v.version
                JOIN harness_contents c ON c.digest = f.digest WHERE v.state = 'draft'))",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let (drafts, waiting) = (usize::try_from(drafts)?, u64::try_from(waiting)?);
    if drafts >= bounds.drafts {
        return Ok(Err(Refused::Conflict(format!(
            "`{name}` has {drafts} drafts waiting, and an entry keeps no more: \
            some have to be published, rejected or withdrawn first"
        ))));
    }
    // NOTE: how much waits is the whole hub's: not said to a caller that may see a part of it
    if waiting + u64::try_from(bytes)? > bounds.waiting_bytes {
        return Ok(Err(Refused::Conflict(format!(
            "with this one, the drafts that wait in the hub would hold more than the {} \
            it keeps: some have to be published, rejected or withdrawn first",
            size(bounds.waiting_bytes)
        ))));
    }
    let number: u32 = conn.query_row(
        "SELECT coalesce(max(version), 0) + 1 FROM harness_versions WHERE entry = ?1",
        [id],
        |row| row.get(0),
    )?;
    let main = kind.main_file(name);
    let lines = files
        .iter()
        .find(|file| file.path == main)
        .map_or(0, |file| {
            String::from_utf8_lossy(&file.content).lines().count()
        });
    let applies = serde_json::to_string(&Applies::of(kind, name, files))?;
    let origin = adding.origin;
    conn.execute(
        "INSERT INTO harness_versions (entry, version, state, base, origin, origin_detail,
            origin_token, note, bytes, lines, created_at, applies)
            VALUES (?1, ?2, 'draft', ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            id,
            number,
            adding.base,
            origin.kind.name(),
            origin.detail.as_deref().unwrap_or_default(),
            origin.token,
            note,
            i64::try_from(bytes)?,
            i64::try_from(lines)?,
            now,
            applies
        ],
    )?;
    let mut keep = conn.prepare_cached(
        "INSERT OR IGNORE INTO harness_contents (digest, content) VALUES (?1, ?2)",
    )?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO harness_files (entry, version, path, digest, executable)
            VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for file in files {
        let digest = digest(&file.content);
        keep.execute(params![digest, file.content])?;
        insert.execute(params![id, number, file.path, digest, file.executable])?;
    }
    conn.execute(
        "UPDATE harness_entries SET updated_at = ?2 WHERE id = ?1",
        params![id, now],
    )?;
    Ok(Ok((number, warnings)))
}

/// Gives every version without an `applies` its own, read from the main
/// file it has ([`Applies::of`]): the versions written before the column
/// was there, and those an older hub wrote since. One of a kind this
/// version of the code does not know stays without. How many it filled.
///
/// # Errors
///
/// The database's own.
pub fn fill_applies(conn: &Connection) -> Result<usize> {
    let mut stmt = conn.prepare(
        "SELECT v.entry, v.version, e.kind, e.name FROM harness_versions v
            JOIN harness_entries e ON e.id = v.entry WHERE v.applies IS NULL",
    )?;
    let without: Vec<(i64, u32, String, String)> = stmt
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut update =
        conn.prepare("UPDATE harness_versions SET applies = ?3 WHERE entry = ?1 AND version = ?2")?;
    let mut filled = 0;
    for (id, version, kind, name) in without {
        let Some(kind) = Kind::parse(&kind) else {
            continue;
        };
        let files = files_of(conn, id, version)?;
        let files: Vec<File> = files.into_iter().map(Kept::file).collect();
        let applies = serde_json::to_string(&Applies::of(kind, &name, &files))?;
        filled += update.execute(params![id, version, applies])?;
    }
    Ok(filled)
}

/// The answer of a write that made or decided `number` of the entry `id`.
fn written(conn: &Connection, id: i64, number: u32, warnings: Vec<String>) -> Result<Written> {
    let entry = entries(conn, Some(id), true)?.pop();
    match (entry, version(conn, id, number)?) {
        (Some(entry), Some(version)) => Ok(Written {
            entry,
            version,
            warnings,
        }),
        _ => anyhow::bail!("version {number} of the harness entry {id} vanished"),
    }
}

/// Makes an entry with its first draft. Until a version of it is
/// published, no machine is to have it. Where an entry of that kind,
/// scope and name was removed, this goes on with its history instead: the
/// draft is made from what was published when it was removed, and
/// publishing it brings the entry back.
///
/// # Errors
///
/// As a refusal: a name, a note or files that break a rule
/// ([`Refused::Invalid`]), a scope out of `sight` ([`Refused::Missing`]),
/// an entry of that kind, scope and name that is there already, or more
/// waiting than `bounds` keep ([`Refused::Conflict`]). As an error: the
/// database's own.
pub fn create(
    conn: &Connection,
    new: &NewEntry,
    bounds: &Bounds,
    sight: &Sight,
    now: i64,
) -> Result<Result<Written, Refused>> {
    accept!(
        check_name(&new.name)
            .and_then(|()| new.scope.check())
            .map_err(Refused::Invalid)
    );
    if !new.scope.seen_by(sight) {
        return Ok(Err(Refused::Missing("no such workspace".into())));
    }
    let tx = nested::begin(conn)?;
    let workspace = new.scope.of_workspace().unwrap_or_default();
    let there: Option<(i64, Option<i64>)> = tx
        .query_row(
            "SELECT id, removed_at FROM harness_entries
                WHERE kind = ?1 AND scope = ?2 AND workspace = ?3 AND name = ?4",
            params![new.kind.name(), new.scope.name(), workspace, new.name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (id, what) = match there {
        Some((_, None)) => {
            let place = match new.scope.of_workspace() {
                Some(workspace) => format!("in {workspace}"),
                None => "for everywhere".into(),
            };
            return Ok(Err(Refused::Conflict(format!(
                "there is {} `{}` {place} already",
                match new.kind {
                    Kind::Instruction => "an instruction",
                    Kind::Skill => "a skill",
                },
                new.name
            ))));
        }
        Some((id, Some(_))) => (id, What::Draft),
        None => {
            let unpublished: i64 = tx.query_row(
                "SELECT count(*) FROM harness_entries e WHERE e.removed_at IS NULL
                    AND NOT EXISTS (SELECT 1 FROM harness_versions v WHERE v.entry = e.id
                        AND v.state IN ('published', 'replaced'))",
                [],
                |row| row.get(0),
            )?;
            if usize::try_from(unpublished)? >= bounds.unpublished {
                return Ok(Err(Refused::Conflict(format!(
                    "{unpublished} instructions and skills wait that were never published, \
                    and the hub keeps no more of them: some have to be published or removed first"
                ))));
            }
            tx.execute(
                "INSERT INTO harness_entries (kind, scope, workspace, name, created_at, updated_at)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                params![new.kind.name(), new.scope.name(), workspace, new.name, now],
            )?;
            (tx.last_insert_rowid(), What::Made)
        }
    };
    let adding = Adding {
        id,
        kind: new.kind,
        name: &new.name,
        base: published(&tx, id)?,
        files: &new.files,
        note: &new.note,
        origin: &new.origin,
    };
    let (number, warnings) = accept!(add(&tx, &adding, bounds, now)?);
    log(&tx, id, &Event::new(what, Some(number), &new.origin, now))?;
    let written = written(&tx, id, number, warnings)?;
    tx.commit()?;
    Ok(Ok(written))
}

/// Adds a draft to the entry `id`. Drafts wait side by side, as many as
/// `bounds` keep; none of them changes what the machines have.
///
/// # Errors
///
/// As a refusal: no such entry in `sight` ([`Refused::Missing`]); a note
/// or files that break a rule, or a `base` that is no version of the
/// entry that was ever published ([`Refused::Invalid`]); more waiting
/// than `bounds` keep ([`Refused::Conflict`]). As an error: the
/// database's own.
pub fn draft(
    conn: &Connection,
    id: i64,
    draft: &Draft,
    bounds: &Bounds,
    sight: &Sight,
    now: i64,
) -> Result<Result<Written, Refused>> {
    let tx = nested::begin(conn)?;
    let entry = accept!(seen_entry(&tx, id, sight)?);
    if let Some(base) = draft.base {
        let was_published: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM harness_versions WHERE entry = ?1 AND version = ?2
                AND state IN ('published', 'replaced'))",
            params![id, base],
            |row| row.get(0),
        )?;
        if !was_published {
            return Ok(Err(Refused::Invalid(format!(
                "version {base} of `{}` was never published: a draft is made from a published version",
                entry.name
            ))));
        }
    }
    let adding = Adding {
        id,
        kind: entry.kind,
        name: &entry.name,
        base: draft.base,
        files: &draft.files,
        note: &draft.note,
        origin: &draft.origin,
    };
    let (mut number, mut warnings) = accept!(add(&tx, &adding, bounds, now)?);
    let event = Event::new(What::Draft, Some(number), &draft.origin, now);
    log(&tx, id, &event)?;
    if let Some(published) = published(&tx, id)?.filter(|_| draft.base.is_some()) {
        let of = (entry.kind, entry.name.as_str());
        let brought = merging::catch_up(&tx, id, of, published, Some(number), now)?;
        if let Some(brought) = brought.into_iter().next() {
            (number, warnings) = (brought.new, brought.warnings);
        }
    }
    let written = written(&tx, id, number, warnings)?;
    tx.commit()?;
    Ok(Ok(written))
}

/// Makes a draft with the files of an earlier version, whatever became of
/// that one, on the version published now. It is a draft like any other,
/// read against what is published before it is published itself: no way
/// around the rule of [`publish`], since whoever may write can send the
/// same files as a draft.
///
/// # Errors
///
/// As a refusal: no such entry in `sight`, or no such version of it
/// ([`Refused::Missing`]); a note that breaks a rule, or files that the
/// rules of today refuse ([`Refused::Invalid`]); more waiting than
/// `bounds` keep ([`Refused::Conflict`]). As an error: the database's own.
pub fn restore(
    conn: &Connection,
    id: i64,
    from: &Restore,
    bounds: &Bounds,
    sight: &Sight,
    now: i64,
) -> Result<Result<Written, Refused>> {
    let tx = conn.unchecked_transaction()?;
    let entry = accept!(seen_entry(&tx, id, sight)?);
    if version(&tx, id, from.version)?.is_none() {
        return Ok(Err(Refused::no_version()));
    }
    let files: Vec<File> = files_of(&tx, id, from.version)?
        .into_iter()
        .map(Kept::file)
        .collect();
    let note = match &from.note {
        Some(note) => note.clone(),
        None => format!("restored from version {}", from.version),
    };
    let adding = Adding {
        id,
        kind: entry.kind,
        name: &entry.name,
        base: published(&tx, id)?,
        files: &files,
        note: &note,
        origin: &from.origin,
    };
    let (number, warnings) = accept!(add(&tx, &adding, bounds, now)?);
    let event = Event {
        from: Some(from.version),
        ..Event::new(What::Restored, Some(number), &from.origin, now)
    };
    log(&tx, id, &event)?;
    let written = written(&tx, id, number, warnings)?;
    tx.commit()?;
    Ok(Ok(written))
}

/// Publishes a draft: from now on it is what the machines are to have.
/// The version published before is replaced, a removed entry is there
/// again, and the other drafts are merged with what is published now
/// ([`merging`]) as far as they do not clash with it.
///
/// Without `how.over`, the draft must have been made from the version
/// that is published now (from none, when none is). With it, the caller
/// names the version it means to replace, and that one must be the
/// published one at this moment.
///
/// A removal is a decision of its own: a draft made before its entry was
/// removed is published only with `how.back`. One made after it says by
/// itself that the entry is to be there again.
///
/// # Errors
///
/// As a refusal: no such entry in `sight`, or no such version
/// ([`Refused::Missing`]); a version that is no draft
/// ([`Refused::Conflict`]); an entry removed after the draft was made,
/// without `how.back` ([`Refused::Removed`]); another version published
/// than the draft was made from, or than `how.over` names
/// ([`Refused::Stale`], with the one published now); files that the rules
/// of today refuse ([`Refused::Invalid`]). As an error: the database's
/// own.
pub fn publish(
    conn: &Connection,
    id: i64,
    number: u32,
    how: Publish,
    by: &Origin,
    sight: &Sight,
    now: i64,
) -> Result<Result<Written, Refused>> {
    let tx = nested::begin(conn)?;
    let entry = accept!(seen_entry(&tx, id, sight)?);
    let draft = accept!(a_draft(&tx, id, number, "published")?);
    if let Some(removed_at) = entry.removed_at
        && draft.created_at <= removed_at
        && !how.back
    {
        return Ok(Err(Refused::Removed {
            removed_at,
            message: format!(
                "`{}` was removed on {}, after version {number} was made: publish it with \
                `back` to bring the entry back",
                entry.name,
                ymd(removed_at)
            ),
        }));
    }
    // NOTE: read by its state alone, not through a row this version may not know
    let current = published(&tx, id)?;
    if how.over.or(draft.base) != current {
        let meant = match (how.over, draft.base) {
            (Some(over), _) => format!("was to be published over version {over}"),
            (None, Some(base)) => format!("was made from version {base}"),
            (None, None) => "was made from nothing".into(),
        };
        let message = match current {
            Some(current) => format!(
                "version {number} {meant}, and version {current} is published now: \
                publish it over version {current} to replace that"
            ),
            None => format!("version {number} {meant}, and nothing is published now"),
        };
        return Ok(Err(Refused::Stale {
            published: current,
            message,
        }));
    }
    let files: Vec<File> = files_of(&tx, id, number)?
        .into_iter()
        .map(Kept::file)
        .collect();
    let warnings = accept!(check_files(entry.kind, &entry.name, &files).map_err(Refused::Invalid));
    // NOTE: one published version an entry: the index refuses a second
    tx.execute(
        "UPDATE harness_versions SET state = 'replaced' WHERE entry = ?1 AND state = 'published'",
        [id],
    )?;
    decide(&tx, id, number, State::Published, by, now)?;
    tx.execute(
        "UPDATE harness_entries SET removed_at = NULL, removed_by_kind = NULL,
            removed_by = NULL, removed_by_id = NULL WHERE id = ?1",
        [id],
    )?;
    let event = Event {
        replaced: current,
        over: draft.base != current,
        back: entry.removed_at.is_some(),
        ..Event::new(What::Published, Some(number), by, now)
    };
    log(&tx, id, &event)?;
    merging::catch_up(&tx, id, (entry.kind, &entry.name), number, None, now)?;
    let written = written(&tx, id, number, warnings)?;
    tx.commit()?;
    Ok(Ok(written))
}

/// Writes that the draft `number` of the entry `id` is `state` from now
/// on, by `by`.
fn decide(
    conn: &Connection,
    id: i64,
    number: u32,
    state: State,
    by: &Origin,
    now: i64,
) -> Result<()> {
    conn.execute(
        "UPDATE harness_versions SET state = ?3, decided_at = ?4, decided_by_kind = ?5,
            decided_by = ?6, decided_by_id = ?7 WHERE entry = ?1 AND version = ?2",
        params![
            id,
            number,
            state.name(),
            now,
            by.kind.name(),
            by.detail.as_deref().unwrap_or_default(),
            by.token
        ],
    )?;
    conn.execute(
        "UPDATE harness_entries SET updated_at = ?2 WHERE id = ?1",
        params![id, now],
    )?;
    Ok(())
}

/// Rejects a draft: it stays in the history, as rejected.
///
/// # Errors
///
/// As a refusal: no such entry in `sight`, or no such version
/// ([`Refused::Missing`]); a version that is no draft
/// ([`Refused::Conflict`]). As an error: the database's own.
pub fn reject(
    conn: &Connection,
    id: i64,
    number: u32,
    by: &Origin,
    sight: &Sight,
    now: i64,
) -> Result<Result<Written, Refused>> {
    let tx = conn.unchecked_transaction()?;
    accept!(seen_entry(&tx, id, sight)?);
    accept!(a_draft(&tx, id, number, "rejected")?);
    decide(&tx, id, number, State::Rejected, by, now)?;
    let event = Event::new(What::Rejected, Some(number), by, now);
    log(&tx, id, &event)?;
    let written = written(&tx, id, number, Vec::new())?;
    tx.commit()?;
    Ok(Ok(written))
}

/// Takes a draft back: it stays in the history, as withdrawn. Only
/// whoever made a draft withdraws it ([`Origin::same`]); who may publish
/// rejects another's instead.
///
/// # Errors
///
/// As a refusal: no such entry in `sight`, or no such version
/// ([`Refused::Missing`]); a version that is no draft, or one that
/// another made ([`Refused::Conflict`]). As an error: the database's own.
pub fn withdraw(
    conn: &Connection,
    id: i64,
    number: u32,
    by: &Origin,
    sight: &Sight,
    now: i64,
) -> Result<Result<Written, Refused>> {
    let tx = conn.unchecked_transaction()?;
    let entry = accept!(seen_entry(&tx, id, sight)?);
    let draft = accept!(a_draft(&tx, id, number, "withdrawn")?);
    if !draft.origin.same(by) {
        return Ok(Err(Refused::Conflict(format!(
            "version {number} of `{}` is another's draft: only whoever made a draft \
            withdraws it, and who may publish rejects it",
            entry.name
        ))));
    }
    decide(&tx, id, number, State::Withdrawn, by, now)?;
    let event = Event::new(What::Withdrawn, Some(number), by, now);
    log(&tx, id, &event)?;
    let written = written(&tx, id, number, Vec::new())?;
    tx.commit()?;
    Ok(Ok(written))
}

/// Removes an entry: it is marked, its history stays, and no machine is
/// to have it any more. [`create`] under the same kind, scope and name
/// goes on with that history. A draft that waited on it waits on, and is
/// published only by a caller that says the entry is to be back
/// ([`publish`]).
///
/// # Errors
///
/// As a refusal: no such entry in `sight` ([`Refused::Missing`]); one
/// that is removed already ([`Refused::Conflict`]). As an error: the
/// database's own.
pub fn remove(
    conn: &Connection,
    id: i64,
    by: &Origin,
    sight: &Sight,
    now: i64,
) -> Result<Result<Entry, Refused>> {
    let tx = nested::begin(conn)?;
    let entry = accept!(seen_entry(&tx, id, sight)?);
    if entry.removed_at.is_some() {
        return Ok(Err(Refused::Conflict(format!(
            "`{}` is removed already",
            entry.name
        ))));
    }
    tx.execute(
        "UPDATE harness_entries SET removed_at = ?2, updated_at = ?2, removed_by_kind = ?3,
            removed_by = ?4, removed_by_id = ?5 WHERE id = ?1",
        params![
            id,
            now,
            by.kind.name(),
            by.detail.as_deref().unwrap_or_default(),
            by.token
        ],
    )?;
    log(&tx, id, &Event::new(What::Removed, None, by, now))?;
    let removed = accept!(seen_entry(&tx, id, sight)?);
    tx.commit()?;
    Ok(Ok(removed))
}

/// Removes several entries ([`remove`]), all of them or none; one that is
/// removed already is passed over. The ones it removed.
///
/// # Errors
///
/// As a refusal: an entry that is not in `sight` ([`Refused::Missing`]);
/// more than [`MAX_REMOVED`] ([`Refused::Invalid`]). As an error: the
/// database's own.
pub fn remove_all(
    conn: &Connection,
    ids: &[i64],
    by: &Origin,
    sight: &Sight,
    now: i64,
) -> Result<Result<Vec<Entry>, Refused>> {
    if ids.len() > MAX_REMOVED {
        return Ok(Err(Refused::Invalid(format!(
            "{} entries at once: at most {MAX_REMOVED} are removed in one request",
            ids.len()
        ))));
    }
    let tx = nested::begin(conn)?;
    let mut removed = Vec::new();
    for id in ids {
        match remove(&tx, *id, by, sight, now)? {
            Ok(entry) => removed.push(entry),
            Err(Refused::Conflict(_)) => {}
            Err(refused) => return Ok(Err(refused)),
        }
    }
    tx.commit()?;
    Ok(Ok(removed))
}

/// The entries `sight` sees, for the panel's list: each with its
/// published version and the drafts that wait. Of the removed ones, only
/// those a draft waits on, and all of them with `removed`.
pub fn list(conn: &Connection, removed: bool, sight: &Sight) -> Result<Vec<Entry>> {
    // NOTE: one snapshot: the entries and their drafts
    let tx = conn.unchecked_transaction()?;
    let mut all = entries(&tx, None, removed)?;
    all.retain(|entry| entry.scope.seen_by(sight));
    Ok(all)
}

/// One entry in full: its versions, its log, and the files of `number`,
/// or without one of the published version, else of the newest draft,
/// else of the newest version there is, with what is worth saying of
/// those files.
///
/// # Errors
///
/// As a refusal ([`Refused::Missing`]): no such entry in `sight`, or no
/// such version of it. As an error: the database's own.
pub fn view(
    conn: &Connection,
    id: i64,
    number: Option<u32>,
    sight: &Sight,
) -> Result<Result<View, Refused>> {
    // NOTE: one snapshot for the reads
    let tx = conn.unchecked_transaction()?;
    let entry = accept!(seen_entry(&tx, id, sight)?);
    let versions = versions(&tx, id)?;
    let newest = |state: State| versions.iter().find(|version| version.state == state);
    let shown = match number {
        Some(number) => versions.iter().find(|version| version.version == number),
        None => newest(State::Published)
            .or_else(|| newest(State::Draft))
            .or(versions.first()),
    };
    let shown = accept!(shown.map(|v| v.version).ok_or_else(Refused::no_version));
    let files = files_of(&tx, id, shown)?;
    let plain: Vec<File> = files.iter().cloned().map(Kept::file).collect();
    let warnings = check_files(entry.kind, &entry.name, &plain).unwrap_or_else(|refused| {
        vec![format!("the rules of today refuse this version: {refused}")]
    });
    Ok(Ok(View {
        behind: merging::behind(&tx, &entry)?,
        entry,
        log: log_of(&tx, id)?,
        versions,
        shown,
        files: files.into_iter().map(FileBody::of).collect(),
        warnings,
    }))
}

/// What a machine that has `workspaces` is to have: every published
/// entry that is not removed, for everywhere or for one of those
/// workspaces, with its files and the digest of each.
pub fn for_machine(conn: &Connection, workspaces: &[String]) -> Result<Vec<Installed>> {
    // NOTE: one snapshot: the entries and each one's files
    let tx = conn.unchecked_transaction()?;
    installed(&tx, workspaces)
}

/// [`for_machine`] in the transaction the caller has open.
fn installed(tx: &Connection, workspaces: &[String]) -> Result<Vec<Installed>> {
    // NOTE: by the state alone: who made or published a version is not read here
    let mut stmt = tx.prepare_cached(
        "SELECT e.id, e.kind, e.scope, e.workspace, e.name, v.version
            FROM harness_entries e
            JOIN harness_versions v ON v.entry = e.id AND v.state = 'published'
            WHERE e.removed_at IS NULL
            ORDER BY e.kind, e.scope, e.workspace, e.name",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            place_of(row, 1)?,
            row.get::<_, String>(4)?,
            row.get::<_, u32>(5)?,
        ))
    })?;
    let mut installed = Vec::new();
    for row in rows {
        let (id, Some((kind, scope)), name, version) = row? else {
            continue;
        };
        if !scope.reaches(workspaces) {
            continue;
        }
        installed.push(Installed {
            files: files_of(tx, id, version)?,
            kind,
            scope,
            name,
            version,
        });
    }
    Ok(installed)
}

pub mod found;
pub mod machines;
pub mod merging;
mod nested;
#[cfg(test)]
mod tests;
