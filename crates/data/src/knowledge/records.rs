//! The tables the notes are in, and a [`Note`] put together from them.
//!
//! On the wire a note has `extra`: what only its kind has. In the database
//! that is columns of `notes`, the table `reports`, and `metadata` for what
//! nothing asks for; [`Said`] takes it apart, [`row_note`] puts it together.

use rusqlite::Row;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{LinkKind, Note, NoteKind, Priority, Status, Upsert};
use crate::{
    actors::ActorRecord,
    db::{Id, Json, Metadata, Record, record},
    hub::{machines::MachineRecord, projects::ProjectRecord, workspaces::WorkspaceRecord},
    record,
};

record! {
    /// A note as it is now.
    #[derive(Debug, Clone, PartialEq)]
    pub struct NoteRecord in "notes" [id] {
        pub id: Id<NoteRecord>,
        pub workspace_id: Id<WorkspaceRecord>,
        /// None for one of the whole workspace.
        pub project_id: Option<Id<ProjectRecord>>,
        pub slug: String,
        pub kind: NoteKind,
        pub title: String,
        pub summary: Option<String>,
        pub status: Status,
        pub stale_reason: Option<String>,
        /// An issue's; none where nobody gave it one.
        pub priority: Option<Priority>,
        /// The issue a progress entry is on.
        pub issue_id: Option<Id<NoteRecord>>,
        /// Counts the changes to what it says. With a new one the database
        /// puts the row as it was into `note_versions`.
        pub version: u32,
        pub created_at: i64,
        pub created_by_id: Option<Id<ActorRecord>>,
        /// When and by whom this version was written.
        pub updated_at: i64,
        pub updated_by_id: Option<Id<ActorRecord>>,
        pub verified_at: Option<i64>,
        pub recalls: u32,
        pub recalled_at: Option<i64>,
        /// When it was archived, an issue closed; none too for an issue that
        /// was done when it was imported.
        pub archived_at: Option<i64>,
        pub archived_by_id: Option<Id<ActorRecord>>,
        pub metadata: Metadata,
        pub body: String,
    }
}

impl NoteRecord {
    /// What `up` makes by its slug before its first version is written.
    pub(super) fn new(workspace: Id<WorkspaceRecord>, up: &Upsert, now: i64) -> Self {
        let created_at = up.created_at.unwrap_or(now);
        Self {
            id: Id::NEW,
            workspace_id: workspace,
            project_id: None,
            slug: up.slug.clone(),
            kind: up.kind,
            title: String::new(),
            summary: None,
            status: up.status,
            stale_reason: None,
            priority: None,
            issue_id: None,
            version: 0,
            created_at,
            created_by_id: None,
            updated_at: created_at,
            updated_by_id: None,
            verified_at: None,
            recalls: 0,
            recalled_at: None,
            archived_at: None,
            archived_by_id: None,
            metadata: Metadata::default(),
            body: String::new(),
        }
    }
}

record! {
    /// What a note said before it was changed.
    #[derive(Debug, Clone, PartialEq)]
    pub struct VersionRecord in "note_versions" [id] {
        pub id: Id<VersionRecord>,
        pub note_id: Id<NoteRecord>,
        pub version: u32,
        /// When this version was written.
        pub at: i64,
        pub written_by_id: Option<Id<ActorRecord>>,
        /// Where the note was then: a private project may be among them.
        pub project_id: Option<Id<ProjectRecord>>,
        pub title: String,
        pub summary: Option<String>,
        pub status: Status,
        pub priority: Option<Priority>,
        pub metadata: Metadata,
        pub body: String,
    }
}

record! {
    /// A link out of a note.
    #[derive(Debug, Clone, PartialEq)]
    pub struct LinkRecord in "note_links" [id] {
        pub id: Id<LinkRecord>,
        pub note_id: Id<NoteRecord>,
        /// Of the note it points to, in the same workspace; there may be no
        /// such note yet.
        pub slug: String,
        pub kind: LinkKind,
        /// Where in the body it stands.
        pub pos: i64,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

record! {
    /// What the hub knows of a report's file, under the id of its note.
    #[derive(Debug, Clone, PartialEq)]
    pub struct ReportRecord in "reports" [id] {
        pub id: Id<NoteRecord>,
        /// When the file was published last.
        pub published_at: i64,
        /// The day it was made (`YYYY-MM-DD`), where its publisher said so.
        pub made_on: Option<String>,
        pub bytes: i64,
        pub sha256: String,
        /// Where it was published from.
        pub machine_id: Option<Id<MachineRecord>>,
        /// Its path there.
        pub path: Option<String>,
        /// When the hub last put it into a newer design (`report rebuild`).
        pub rebuilt_at: Option<i64>,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

/// The facts of a report's file as `extra` of its note has them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportFile {
    pub published_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    pub bytes: i64,
    pub sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rebuilt_at: Option<i64>,
}

impl ReportFile {
    /// The file of a report's note; none for a note written by hand, which
    /// has none or not all there is to say of one.
    pub fn of(note: &Note) -> Option<Self> {
        serde_json::from_value(note.extra.clone())
            .ok()
            .filter(|_| note.kind == NoteKind::Report)
    }

    const KEYS: [&str; 7] = [
        "published_at",
        "date",
        "bytes",
        "sha256",
        "host",
        "path",
        "rebuilt_at",
    ];
}

/// What a write says in `extra`.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Said {
    pub priority: Option<Priority>,
    /// The slug of the issue.
    pub issue: Option<String>,
    pub file: Option<ReportFile>,
    /// What has no place of its own. A field of the wrong shape is among it:
    /// nobody reads it, and it is not lost.
    pub metadata: Metadata,
}

impl Said {
    /// Takes `extra` of a note of `kind` apart. What is null says nothing;
    /// neither do an issue's `closed_at` and `closed_by`: when it was closed
    /// is what the hub saw, not what a writer says.
    pub fn of(kind: NoteKind, extra: &Value) -> Self {
        let mut rest = extra.as_object().cloned().unwrap_or_default();
        rest.retain(|_, value| !value.is_null());
        let mut said = Self::default();
        let word = |value: Option<&Value>| value.and_then(Value::as_str).map(str::to_owned);
        match kind {
            NoteKind::Issue => {
                said.priority = word(rest.get("priority")).and_then(|p| Priority::parse(&p));
                if said.priority.is_some() {
                    rest.remove("priority");
                }
                rest.remove("closed_at");
                rest.remove("closed_by");
            }
            NoteKind::Progress => {
                said.issue = word(rest.get("issue")).filter(|slug| !slug.is_empty());
                if said.issue.is_some() {
                    rest.remove("issue");
                }
            }
            NoteKind::Report => {
                said.file = serde_json::from_value(Value::Object(rest.clone())).ok();
                if said.file.is_some() {
                    rest.retain(|key, _| !ReportFile::KEYS.contains(&key.as_str()));
                }
            }
            NoteKind::Memory | NoteKind::Doc => {}
        }
        said.metadata = Json(rest);
        said
    }
}

/// What `notes_named` has of a note beside its row.
const BESIDE: [&str; 13] = [
    "workspace",
    "project",
    "issue",
    "published_at",
    "made_on",
    "bytes",
    "sha256",
    "host",
    "path",
    "rebuilt_at",
    "created_by",
    "updated_by",
    "archived_by",
];

/// How many columns [`columns`] are: where one the caller adds stands.
pub(crate) const WIDTH: usize = NoteRecord::COLUMNS.len() + BESIDE.len();

/// The columns of `notes_named`, there under the name `alias`, that
/// [`row_note`] reads.
pub(crate) fn columns(alias: &str) -> String {
    let beside = BESIDE.map(|column| format!("{alias}.{column}"));
    format!(
        "{}, {}",
        record::columns::<NoteRecord>(alias),
        beside.join(", ")
    )
}

/// The note of a row that starts with [`columns`].
///
/// # Errors
///
/// A column holds what its type does not take.
pub(crate) fn row_note(r: &Row<'_>) -> rusqlite::Result<Note> {
    let row = NoteRecord::read_at(r, 0)?;
    let beside = NoteRecord::COLUMNS.len();
    let mut extra = row.metadata.0;
    let mut say = |key: &str, value: Option<Value>| {
        if let Some(value) = value {
            extra.insert(key.to_owned(), value);
        }
    };
    say("priority", row.priority.map(|p| p.name().into()));
    if row.kind == NoteKind::Issue {
        say("closed_at", row.archived_at.map(Value::from));
        let by: Option<String> = r.get(beside + 12)?;
        say("closed_by", by.map(Value::from));
    }
    say(
        "issue",
        r.get::<_, Option<String>>(beside + 2)?.map(Value::from),
    );
    if let Some(published_at) = r.get(beside + 3)? {
        let file = ReportFile {
            published_at,
            date: r.get(beside + 4)?,
            bytes: r.get(beside + 5)?,
            sha256: r.get(beside + 6)?,
            host: r.get(beside + 7)?,
            path: r.get(beside + 8)?,
            rebuilt_at: r.get(beside + 9)?,
        };
        if let Ok(Value::Object(file)) = serde_json::to_value(file) {
            extra.extend(file);
        }
    }
    Ok(Note {
        workspace: r.get(beside)?,
        slug: row.slug,
        kind: row.kind,
        project: r.get(beside + 1)?,
        title: row.title,
        summary: row.summary,
        status: row.status,
        stale_reason: row.stale_reason,
        version: row.version,
        created_at: row.created_at,
        updated_at: row.updated_at,
        created_by: r.get(beside + 10)?,
        updated_by: r.get(beside + 11)?,
        verified_at: row.verified_at,
        expires_at: None,
        recalls: row.recalls,
        recalled_at: row.recalled_at,
        extra: Value::Object(extra),
        body: row.body,
    })
}

#[cfg(test)]
mod tests;
