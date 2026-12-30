//! What the machines found on disk of the files Claude Code reads (the
//! shared crate's `harness::Found`), kept beside the hub's own entries: a
//! machine's report in the place of its last one ([`replace`]), what is
//! there with how each copy stands to the entries ([`list`], [`view`]),
//! and an entry made of a copy ([`import`]).
//!
//! One content of one item is a **copy** (`harness_found`), whichever
//! machines have it (`harness_found_on`); a copy no machine has any more
//! is deleted, and so is a content that neither a copy's file nor a
//! version's names (`harness_contents`, which both share). Unlike the
//! entries, nothing here is history: it says what lay on the disks when
//! they last reported.
//!
//! A collector is not trusted. Every item of a report is checked again
//! with the checks the collector made; what fails one is left out and
//! said in the log, the rest is kept. No report makes, changes or decides
//! a version of an entry: only [`import`] does, for a caller of the API.

use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::Result;
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{
    Applies, Bounds, ContentRecord, Draft, Encoding, File, FileBody, Found, FoundKind, Kept, Kind,
    MAX_FOUND_BYTES, MAX_FOUND_ITEMS, MAX_NOTE, NewEntry, Origin, Place, Publish, Refused,
    SKILL_FILE, Scope, State, as_entry, check_files, check_found_files, check_path, content_of,
    found_at_entry, found_digest, found_file_name, found_name, opens_with_frontmatter, tidy,
    unread_digest, with_paths,
};
use crate::{
    TS,
    db::{
        Id, Json, Record,
        record::{columns, insert},
    },
    hub::{
        machines::{self, MachineRecord},
        workspaces::{self, WorkspaceRecord},
    },
    record,
    visibility::Sight,
};

record! {
    /// A copy: something that lies where Claude Code reads it, on one
    /// machine or on several with the same content.
    #[derive(Debug, Clone)]
    pub struct CopyRecord in "harness_found" [id] {
        pub id: Id<CopyRecord>,
        /// When a machine first reported it.
        pub at: i64,
        /// The workspace it lies in; none in a machine's Claude directory.
        pub workspace_id: Option<Id<WorkspaceRecord>>,
        /// The project's directory it lies in.
        pub directory: Option<String>,
        pub kind: FoundKind,
        pub path: String,
        /// The digest of all its files.
        pub digest: String,
        /// Why it is not read whole.
        pub problem: Option<String>,
        pub files: u32,
        pub bytes: i64,
        /// The lines of its main file.
        pub lines: Option<u32>,
        pub applies: Json<Applies>,
        /// Whether its main file opens with a frontmatter.
        pub frontmatter: bool,
    }
}

record! {
    /// A machine that has a copy.
    #[derive(Debug, Clone)]
    pub struct FoundOnRecord in "harness_found_on" [id] {
        pub id: Id<FoundOnRecord>,
        pub machine_id: Id<MachineRecord>,
        pub found_id: Id<CopyRecord>,
        /// Where its path leads, when that is a link.
        pub link: Option<String>,
        pub created_at: i64,
        /// When the machine last reported it.
        pub updated_at: i64,
    }
}

record! {
    /// A file of a copy.
    #[derive(Debug, Clone)]
    pub struct FoundFileRecord in "harness_found_files" [id] {
        pub id: Id<FoundFileRecord>,
        pub at: i64,
        pub found_id: Id<CopyRecord>,
        pub path: String,
        pub content_id: Id<ContentRecord>,
        pub executable: bool,
    }
}

/// The files of a version or of a copy as two are compared: path, the
/// digest of the content, whether it may run.
type Files = BTreeSet<(String, String, bool)>;

/// The most refusals of one report that get a line of their own in the
/// log; the rest are counted.
const MAX_SAID: usize = 12;
/// The most items one import takes.
pub const MAX_IMPORT: usize = MAX_FOUND_ITEMS;

/// Whether a place is the whole hub's or a workspace's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessFoundScope")]
#[serde(rename_all = "snake_case")]
pub enum FoundScope {
    /// A machine's Claude directory.
    Everywhere,
    /// A workspace's root, or a project's directory in it.
    Workspace,
}

impl FoundScope {
    fn of(place: &Place) -> Self {
        match place.workspace {
            Some(_) => Self::Workspace,
            None => Self::Everywhere,
        }
    }
}

/// Where an imported version came from: the copy it was made of, and the
/// machines that had that copy then.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessFoundFrom")]
pub struct FoundFrom {
    /// By name.
    pub machines: Vec<String>,
    pub scope: FoundScope,
    pub workspace: Option<String>,
    pub project: Option<String>,
    pub kind: FoundKind,
    /// The item's path, relative to its root.
    pub path: String,
    /// What told the copy from another content of the same item
    /// ([`found_digest`]).
    pub digest: String,
}

impl FoundFrom {
    fn place(&self) -> Place {
        Place {
            workspace: self.workspace.clone(),
            project: self.project.clone(),
        }
    }

    /// Where the file lay, for a sentence to whoever has `sight`: a
    /// project is named only to who sees it.
    fn lay(&self, sight: &Sight) -> String {
        match (&self.workspace, &self.project) {
            (None, _) => "in the Claude directory".into(),
            (Some(_), None) => "at the workspace's root".into(),
            (Some(_), Some(project)) if self.place().seen_by(sight) => format!("in {project}"),
            (Some(_), Some(_)) => "in another project".into(),
        }
    }
}

/// What a kept `found` of a version stands for; none for none, and for
/// one this version of the code does not read.
pub(super) fn kept_from(kept: Option<String>) -> Option<FoundFrom> {
    kept.and_then(|json| serde_json::from_str(&json).ok())
}

impl super::Version {
    /// Takes out where the version came from, for a `sight` that does not
    /// see the project it lay in: an entry is its workspace's, a project
    /// may be private.
    pub fn hide_unseen(&mut self, sight: &Sight) {
        self.found.take_if(|from| !from.place().seen_by(sight));
    }
}

impl super::Entry {
    /// Takes out where its versions came from, as
    /// [`Version::hide_unseen`](super::Version::hide_unseen) does.
    pub fn hide_unseen(&mut self, sight: &Sight) {
        let versions = self.published.iter_mut().chain(&mut self.drafts);
        versions.for_each(|version| version.hide_unseen(sight));
    }
}

impl super::View {
    /// The view without where its versions came from, as
    /// [`Version::hide_unseen`](super::Version::hide_unseen) leaves it.
    #[must_use]
    pub fn hide_unseen(mut self, sight: &Sight) -> Self {
        self.entry.hide_unseen(sight);
        let versions = self.versions.iter_mut();
        versions.for_each(|version| version.hide_unseen(sight));
        for event in &mut self.log {
            event.found.take_if(|from| !from.place().seen_by(sight));
        }
        self
    }
}

impl super::Written {
    /// The answer without where its versions came from, as
    /// [`Version::hide_unseen`](super::Version::hide_unseen) leaves it.
    #[must_use]
    pub fn hide_unseen(mut self, sight: &Sight) -> Self {
        self.entry.hide_unseen(sight);
        self.version.hide_unseen(sight);
        self
    }
}

/// How a copy stands to the hub's entries. Which entry it belongs to, if
/// any, among those of its place's scope and of its kind (an instruction
/// for a file and a rule) that are not removed:
///
/// - A copy that lies where an entry is written ([`found_at_entry`]: in a
///   Claude directory or a workspace's root, a rule directly under `rules`
///   or a skill) belongs to the entry of its name, whoever made that one.
/// - Else, and so every `CLAUDE.md`, whatever lies in a project and a rule
///   in a directory under `rules`, it belongs to the entry that has a
///   version imported from its place, kind and path: any version, a
///   rejected or a replaced one too, and of several entries the one whose
///   such version is the newest. A name alone makes nothing of these an
///   entry's: three projects' `style.md` are three things.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessStanding")]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Standing {
    /// No entry it belongs to.
    Absent,
    /// The published version has the same files (path, content, whether
    /// each may run; a file's or a rule's one file as `<name>.md`), or was
    /// imported from exactly this copy.
    Same {
        entry: i64,
        name: String,
        version: u32,
    },
    /// Not the published version, but a draft that waits is the same in
    /// that way: `version` is the newest such.
    Waiting {
        entry: i64,
        name: String,
        version: u32,
    },
    /// Neither: `version` is the published one, or the newest draft where
    /// none is published, or the newest of all. A copy that was not read
    /// is compared with nothing and stands so to its entry.
    Differs {
        entry: i64,
        name: String,
        version: u32,
    },
}

/// One content of a found item, with the machines that have exactly it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessFoundCopy")]
pub struct FoundCopy {
    /// Names the copy for [`view`] and [`import`]; never given to another.
    pub id: i64,
    /// By name.
    pub machines: Vec<String>,
    /// When the last of them reported it (ms).
    pub seen_at: i64,
    /// Where it points, on the first of `machines` on which the item, or
    /// the `rules` or `skills` directory it lies in, is a symbolic link.
    pub link: Option<String>,
    /// Why its files were not read, in the machine's words.
    pub problem: Option<String>,
    pub files: u32,
    pub bytes: u64,
    /// The lines of its main file (the one file, or `SKILL.md`); null for
    /// a copy that was not read.
    pub lines: Option<u32>,
    /// When Claude Code has it, as its main file says; unread for a copy
    /// that was not read.
    pub applies: Applies,
    /// Whether its main file opens with a frontmatter of its own, closed
    /// or not, or with a byte-order mark: an import with `paths` for it is
    /// refused, whatever `applies` says ([`opens_with_frontmatter`]).
    /// False for a copy that was not read.
    pub frontmatter: bool,
    pub standing: Standing,
}

/// One thing found on the machines' disks: a `CLAUDE.md`, a rule or a
/// skill of one place, with every content the machines have of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessFound")]
pub struct FoundItem {
    pub scope: FoundScope,
    /// Null for a machine's Claude directory.
    pub workspace: Option<String>,
    /// A directory directly under the workspace's root; null for the root.
    pub project: Option<String>,
    pub kind: FoundKind,
    /// As a person names it, relative to its root.
    pub path: String,
    /// The name an entry of it would have; null for a file, and for a
    /// rule or a skill whose name no entry can have.
    pub name: Option<String>,
    /// One per content, the one on most machines first.
    pub copies: Vec<FoundCopy>,
}

/// One copy in full: the item it is a copy of, and its files as an entry
/// would hold them (a file's or a rule's one file as `<name>.md`, by the
/// entry it belongs to, else by its own name), with what a version of
/// them would be told ([`check_files`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessFoundView")]
pub struct FoundView {
    pub found: FoundItem,
    pub copy: FoundCopy,
    pub files: Vec<FileBody>,
    pub warnings: Vec<String>,
}

/// What a machine's report changed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Replaced {
    /// The scopes in which the machine has something else than before.
    pub scopes: BTreeSet<Scope>,
    /// How many items of the report are kept.
    pub kept: usize,
    /// How many were refused and left out.
    pub refused: usize,
}

/// One item of a report as it is kept.
struct Taken {
    place: Place,
    kind: FoundKind,
    path: String,
    digest: String,
    link: Option<String>,
    problem: Option<String>,
    count: u32,
    bytes: u64,
    files: Vec<File>,
}

/// The bytes of a reported file.
fn decoded(content: String, encoding: Encoding) -> Result<Vec<u8>, String> {
    match encoding {
        Encoding::Text => Ok(content.into_bytes()),
        Encoding::Base64 => B64
            .decode(content.trim())
            .map_err(|_| "its content is not base64".to_owned()),
    }
}

/// Checks one item of a report and reads its files.
///
/// # Errors
///
/// Why the item is refused: what [`Found::check`] and
/// [`check_found_files`] say, a workspace the hub does not have, a
/// content that is no base64.
fn taken(found: Found, workspaces: &[String]) -> Result<Taken, String> {
    found.check()?;
    if let Some(workspace) = &found.place.workspace
        && !workspaces.contains(workspace)
    {
        return Err(format!("the hub has no workspace {workspace:?}"));
    }
    let Found {
        place,
        kind,
        path,
        link,
        problem,
        count,
        bytes,
        files,
    } = found;
    if let Some(problem) = problem {
        return Ok(Taken {
            digest: unread_digest(&problem, count, bytes),
            problem: Some(problem),
            files: Vec::new(),
            place,
            kind,
            path,
            link,
            count,
            bytes,
        });
    }
    // NOTE: a file's or a rule's one file is called as the item is, whatever was sent
    let own = (kind != FoundKind::Skill).then(|| found_file_name(&path).to_owned());
    let mut read = Vec::with_capacity(files.len());
    for file in files {
        let content = decoded(file.content, file.encoding)
            .map_err(|why| format!("`{}` of {path:?}: {why}", file.path))?;
        read.push(File {
            path: own.clone().unwrap_or(file.path),
            content,
            executable: file.executable,
        });
    }
    check_found_files(kind, &read).map_err(|why| format!("{path:?}: {why}"))?;
    Ok(Taken {
        digest: found_digest(&read),
        count: u32::try_from(read.len()).unwrap_or(u32::MAX),
        bytes: read.iter().map(|file| file.content.len() as u64).sum(),
        problem: None,
        files: read,
        place,
        kind,
        path,
        link,
    })
}

/// The items of `report` that are kept, in its order: each checked
/// ([`taken`]), the first of two at one path, at most [`MAX_FOUND_ITEMS`]
/// of them and [`MAX_FOUND_BYTES`] of files. What is refused is said in
/// the log, the first [`MAX_SAID`] each with a line; how many were.
fn checked(host: &str, report: Vec<Found>, workspaces: &[String]) -> (Vec<Taken>, usize) {
    let sent = report.len();
    let (mut kept, mut refused, mut bytes) = (Vec::new(), 0_usize, 0_u64);
    let mut paths = HashSet::new();
    let mut refuse = |why: String| {
        refused += 1;
        if refused <= MAX_SAID {
            tracing::warn!("the harness found on {host}: left out: {why}");
        }
    };
    for found in report {
        if kept.len() >= MAX_FOUND_ITEMS {
            refuse(format!(
                "{sent} items, and the hub keeps {MAX_FOUND_ITEMS} of a machine"
            ));
            continue;
        }
        let item = match taken(found, workspaces) {
            Ok(item) => item,
            Err(why) => {
                refuse(why);
                continue;
            }
        };
        let held = if item.problem.is_none() {
            item.bytes
        } else {
            0
        };
        if bytes + held > MAX_FOUND_BYTES as u64 {
            refuse(format!(
                "{:?}: with it the machine's files would hold more than {MAX_FOUND_BYTES} bytes",
                item.path
            ));
            continue;
        }
        if !paths.insert((item.place.clone(), item.kind, item.path.clone())) {
            refuse(format!("{:?} is there twice", item.path));
            continue;
        }
        bytes += held;
        kept.push(item);
    }
    if refused > MAX_SAID {
        tracing::warn!(
            "the harness found on {host}: {refused} of {sent} reported items are left out"
        );
    }
    (kept, refused)
}

/// The lines of the main file of an item's `files`, when Claude Code has
/// it ([`Applies::of`]), and whether it opens with a frontmatter
/// ([`opens_with_frontmatter`]).
fn main_of(kind: FoundKind, files: &[File]) -> (Option<u32>, Applies, bool) {
    let main = match kind {
        FoundKind::Skill => files.iter().find(|file| file.path == SKILL_FILE),
        FoundKind::File | FoundKind::Rule => files.first(),
    };
    let Some(main) = main else {
        return (None, Applies::Unread, false);
    };
    let text = String::from_utf8_lossy(&main.content);
    let lines = text.lines().count();
    // NOTE: read as the entry's main file is: under a name that stands for any
    let named = [File {
        path: kind.entry().main_file("found"),
        content: main.content.clone(),
        executable: false,
    }];
    (
        Some(u32::try_from(lines).unwrap_or(u32::MAX)),
        Applies::of(kind.entry(), "found", &named),
        opens_with_frontmatter(&text),
    )
}

/// The id of the copy `item` is, made with its files where the hub has
/// none of that content yet.
fn copy_of(conn: &Connection, item: &Taken, now: i64) -> Result<i64> {
    let workspace = match &item.place.workspace {
        Some(name) => Some(workspaces::reserve(conn, name, now)?),
        None => None,
    };
    let directory = &item.place.project;
    let there: Option<i64> = conn
        .prepare_cached(
            "SELECT id FROM harness_found WHERE workspace_id IS ?1 AND directory IS ?2
                AND kind = ?3 AND path = ?4 AND digest = ?5",
        )?
        .query_row(
            params![
                workspace,
                directory,
                item.kind.name(),
                item.path,
                item.digest
            ],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = there {
        return Ok(id);
    }
    let (lines, applies, frontmatter) = main_of(item.kind, &item.files);
    let copy = CopyRecord {
        id: Id::NEW,
        at: now,
        workspace_id: workspace,
        directory: directory.clone(),
        kind: item.kind,
        path: item.path.clone(),
        digest: item.digest.clone(),
        problem: item.problem.clone(),
        files: item.count,
        bytes: i64::try_from(item.bytes).unwrap_or(i64::MAX),
        lines,
        applies: Json(applies),
        frontmatter,
    };
    let found_id = insert(conn, &copy)?;
    for file in &item.files {
        let file = FoundFileRecord {
            id: Id::NEW,
            at: now,
            found_id,
            path: file.path.clone(),
            content_id: content_of(conn, &file.content, now)?,
            executable: file.executable,
        };
        insert(conn, &file)?;
    }
    Ok(found_id.get())
}

/// Deletes the copies no machine has any more, and the contents that
/// neither a copy's file nor a version's names: a content a version names
/// stays, whoever else had it.
pub(super) fn drop_unheld(conn: &Connection) -> Result<()> {
    conn.execute(
        "DELETE FROM harness_found WHERE id NOT IN (SELECT found_id FROM harness_found_on)",
        [],
    )?;
    conn.execute(
        "DELETE FROM harness_contents
            WHERE id NOT IN (SELECT content_id FROM harness_files)
            AND id NOT IN (SELECT content_id FROM harness_found_files)",
        [],
    )?;
    Ok(())
}

/// What `machine` has by now, by copy, each with the scope it lies in.
fn held_on(
    conn: &Connection,
    machine: Id<MachineRecord>,
) -> Result<HashMap<i64, (FoundOnRecord, Scope)>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT w.identifier, {} FROM harness_found_on o JOIN harness_found f ON f.id = o.found_id
            LEFT JOIN workspaces w ON w.id = f.workspace_id WHERE o.machine_id = ?1",
        columns::<FoundOnRecord>("o")
    ))?;
    let rows = stmt.query_map([machine], |row| {
        let on = FoundOnRecord::read_at(row, 1)?;
        Ok((on.found_id.get(), (on, super::scope_in(row.get(0)?))))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Puts what `host` reported in the place of what it said before, in one
/// transaction: every item checked again ([`Found::check`],
/// [`check_found_files`], the bounds of a machine, `workspaces` as the
/// hub's own), what is refused left out with a line in the log. A copy
/// another machine has too stays that machine's; what `host` no longer
/// reports is gone, with the contents nothing names any more.
///
/// # Errors
///
/// The database's own.
pub fn replace(
    conn: &Connection,
    host: &str,
    report: Vec<Found>,
    workspaces: &[String],
    now: i64,
) -> Result<Replaced> {
    let (items, refused) = checked(host, report, workspaces);
    let tx = conn.unchecked_transaction()?;
    let machine = machines::reserve(&tx, host, now)?;
    let mut before = held_on(&tx, machine)?;
    let mut scopes = BTreeSet::new();
    for item in &items {
        let id = copy_of(&tx, item, now)?;
        let was = before.remove(&id);
        if was.as_ref().map(|(on, _)| &on.link) != Some(&item.link) {
            scopes.insert(item.place.scope());
        }
        tx.prepare_cached(
            "INSERT INTO harness_found_on (machine_id, found_id, link, created_at, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?4)
                ON CONFLICT (machine_id, found_id) DO UPDATE SET link = excluded.link,
                    updated_at = excluded.updated_at",
        )?
        .execute(params![machine, id, item.link, now])?;
    }
    for (on, scope) in before.into_values() {
        tx.execute("DELETE FROM harness_found_on WHERE id = ?1", [on.id])?;
        scopes.insert(scope);
    }
    drop_unheld(&tx)?;
    tx.commit()?;
    Ok(Replaced {
        scopes,
        kept: items.len(),
        refused,
    })
}

/// Takes away what `machine` reported ([`machines::forget`]). Runs in the
/// caller's transaction.
///
/// # Errors
///
/// The database's own.
pub(crate) fn forget(conn: &Connection, machine: Id<MachineRecord>) -> Result<()> {
    conn.execute(
        "DELETE FROM harness_found_on WHERE machine_id = ?1",
        [machine],
    )?;
    drop_unheld(conn)
}

/// A copy as it is kept, with the machines that have it.
struct Row {
    id: i64,
    place: Place,
    kind: FoundKind,
    path: String,
    digest: String,
    problem: Option<String>,
    files: u32,
    bytes: u64,
    lines: Option<u32>,
    applies: Applies,
    frontmatter: bool,
    /// By machine: its link there, and when it reported.
    on: Vec<(String, Option<String>, i64)>,
    /// Its files: path, the digest of the content, whether it may run.
    held: Vec<(String, String, bool)>,
}

/// The copies, by place, kind, path and id: all of them, or the ones of
/// the item the copy `of` belongs to.
fn rows(conn: &Connection, of: Option<i64>) -> Result<Vec<Row>> {
    let mut stmt = conn.prepare_cached(
        "SELECT f.id, w.identifier, f.directory, f.kind, f.path, f.digest, f.problem, f.files,
            f.bytes, f.lines, f.applies, f.frontmatter, m.name, o.link, o.updated_at
        FROM harness_found f JOIN harness_found_on o ON o.found_id = f.id
            JOIN machines m ON m.id = o.machine_id
            LEFT JOIN workspaces w ON w.id = f.workspace_id
        WHERE ?1 IS NULL OR EXISTS (SELECT 1 FROM harness_found a WHERE a.id = ?1
            AND a.workspace_id IS f.workspace_id AND a.directory IS f.directory
            AND a.kind = f.kind AND a.path = f.path)
        ORDER BY w.identifier, f.directory, f.kind, f.path, f.id, m.name",
    )?;
    let mut read = stmt.query([of])?;
    let mut rows: Vec<Row> = Vec::new();
    while let Some(row) = read.next()? {
        let id: i64 = row.get(0)?;
        let on = (row.get(12)?, row.get(13)?, row.get(14)?);
        if let Some(last) = rows.last_mut().filter(|last| last.id == id) {
            last.on.push(on);
            continue;
        }
        // NOTE: a kind a later version wrote is left out, as an entry's is
        let Some(kind) = FoundKind::parse(&row.get::<_, String>(3)?) else {
            continue;
        };
        rows.push(Row {
            id,
            place: Place {
                workspace: row.get(1)?,
                project: row.get(2)?,
            },
            kind,
            path: row.get(4)?,
            digest: row.get(5)?,
            problem: row.get(6)?,
            files: row.get(7)?,
            bytes: u64::try_from(row.get::<_, i64>(8)?).unwrap_or(0),
            lines: row.get(9)?,
            applies: super::kept_applies(row.get(10)?),
            frontmatter: row.get(11)?,
            on: vec![on],
            held: Vec::new(),
        });
    }
    let mut stmt = conn.prepare_cached(
        "SELECT h.found_id, h.path, c.digest, h.executable FROM harness_found_files h
            JOIN harness_contents c ON c.id = h.content_id
        WHERE ?1 IS NULL OR EXISTS (SELECT 1 FROM harness_found a, harness_found f
            WHERE a.id = ?1 AND f.id = h.found_id AND a.workspace_id IS f.workspace_id
            AND a.directory IS f.directory AND a.kind = f.kind AND a.path = f.path)",
    )?;
    let mut held: HashMap<i64, Vec<(String, String, bool)>> = HashMap::new();
    let mut read = stmt.query([of])?;
    while let Some(row) = read.next()? {
        let file = (row.get(1)?, row.get(2)?, row.get(3)?);
        held.entry(row.get(0)?).or_default().push(file);
    }
    for row in &mut rows {
        row.held = held.remove(&row.id).unwrap_or_default();
    }
    Ok(rows)
}

/// One version of an entry as a copy is compared with it.
struct Ver {
    number: u32,
    state: State,
    /// When it was made (ms).
    made_at: i64,
    files: Files,
    from: Option<FoundFrom>,
}

/// An entry that is not removed, with its versions, the newest first.
struct Held {
    id: i64,
    kind: Kind,
    scope: Scope,
    name: String,
    versions: Vec<Ver>,
}

/// The entries that are not removed, as the copies are compared with
/// them.
fn held(conn: &Connection) -> Result<Vec<Held>> {
    let mut stmt = conn.prepare_cached(
        "SELECT e.id, e.kind, w.identifier, e.name, v.version, v.state, v.found, v.created_at
        FROM harness_entries e JOIN harness_versions v ON v.entry_id = e.id
            LEFT JOIN workspaces w ON w.id = e.workspace_id
        WHERE e.removed_at IS NULL ORDER BY e.id, v.version DESC",
    )?;
    let mut read = stmt.query([])?;
    let mut entries: Vec<Held> = Vec::new();
    while let Some(row) = read.next()? {
        let id: i64 = row.get(0)?;
        let version = Ver {
            number: row.get(4)?,
            state: row.get(5)?,
            made_at: row.get(7)?,
            files: BTreeSet::new(),
            from: kept_from(row.get(6)?),
        };
        if let Some(last) = entries.last_mut().filter(|last| last.id == id) {
            last.versions.push(version);
            continue;
        }
        let (kind, scope) = super::place_of(row, 1)?;
        entries.push(Held {
            id,
            kind,
            scope,
            name: row.get(3)?,
            versions: vec![version],
        });
    }
    let mut stmt = conn.prepare_cached(
        "SELECT v.entry_id, v.version, f.path, c.digest, f.executable FROM harness_files f
        JOIN harness_versions v ON v.id = f.version_id JOIN harness_contents c ON c.id = f.content_id
        WHERE v.state IN ('published', 'draft')",
    )?;
    let mut files: HashMap<(i64, u32), Files> = HashMap::new();
    let mut read = stmt.query([])?;
    while let Some(row) = read.next()? {
        let file = (row.get(2)?, row.get(3)?, row.get(4)?);
        files
            .entry((row.get(0)?, row.get(1)?))
            .or_default()
            .insert(file);
    }
    for entry in &mut entries {
        for version in &mut entry.versions {
            version.files = files
                .remove(&(entry.id, version.number))
                .unwrap_or_default();
        }
    }
    Ok(entries)
}

/// The entry `row` belongs to among `entries` ([`Standing`]): where it
/// lies where an entry is written, the one of its scope, kind and name;
/// else the one of its scope and kind with the newest version that was
/// imported from its place, kind and path.
fn entry_of<'a>(entries: &'a [Held], row: &Row) -> Option<&'a Held> {
    let (kind, scope) = (row.kind.entry(), row.place.scope());
    let own = |entry: &&Held| entry.kind == kind && entry.scope == scope;
    if found_at_entry(&row.place, row.kind, &row.path)
        && let Some(name) = found_name(&row.place, row.kind, &row.path)
        && let Some(named) = entries.iter().filter(own).find(|entry| entry.name == name)
    {
        return Some(named);
    }
    let here = |version: &&Ver| {
        version.from.as_ref().is_some_and(|from| {
            from.place() == row.place && from.kind == row.kind && from.path == row.path
        })
    };
    // each: when its newest version from here was made, its number, the entry
    let imported = entries.iter().filter(own).filter_map(|entry| {
        let from_here = entry.versions.iter().filter(here);
        let newest = from_here.map(|version| (version.made_at, version.number));
        Some((newest.max()?, entry.id, entry))
    });
    imported
        .max_by_key(|(newest, id, _)| (*newest, *id))
        .map(|(.., entry)| entry)
}

/// How `row` stands to `entries` ([`Standing`]).
fn standing(entries: &[Held], row: &Row) -> Standing {
    let Some(entry) = entry_of(entries, row) else {
        return Standing::Absent;
    };
    let files: Files = match row.kind {
        FoundKind::Skill => row.held.iter().cloned().collect(),
        FoundKind::File | FoundKind::Rule => row
            .held
            .iter()
            .map(|(_, digest, runs)| {
                (
                    Kind::Instruction.main_file(&entry.name),
                    digest.clone(),
                    *runs,
                )
            })
            .collect(),
    };
    let read = row.problem.is_none();
    let same = |version: &&Ver| {
        version
            .from
            .as_ref()
            .is_some_and(|from| from.digest == row.digest)
            || (read && version.files == files)
    };
    let of = |state: State| entry.versions.iter().filter(move |v| v.state == state);
    let (id, name) = (entry.id, entry.name.clone());
    if let Some(published) = of(State::Published).find(same) {
        let version = published.number;
        return Standing::Same {
            entry: id,
            name,
            version,
        };
    }
    if let Some(draft) = of(State::Draft).find(same) {
        let version = draft.number;
        return Standing::Waiting {
            entry: id,
            name,
            version,
        };
    }
    let against = of(State::Published)
        .next()
        .or_else(|| of(State::Draft).next())
        .or(entry.versions.first());
    match against {
        Some(version) => Standing::Differs {
            entry: id,
            name,
            version: version.number,
        },
        None => Standing::Absent,
    }
}

/// `row` as the API answers it.
fn copy(entries: &[Held], row: &Row) -> FoundCopy {
    FoundCopy {
        id: row.id,
        machines: row.on.iter().map(|(host, ..)| host.clone()).collect(),
        seen_at: row.on.iter().map(|(.., at)| *at).max().unwrap_or(0),
        link: row.on.iter().find_map(|(_, link, _)| link.clone()),
        problem: row.problem.clone(),
        files: row.files,
        bytes: row.bytes,
        lines: row.lines,
        applies: row.applies.clone(),
        frontmatter: row.frontmatter,
        standing: standing(entries, row),
    }
}

/// The items `rows` are copies of, those in `sight`: each with its
/// copies, the one on most machines first.
fn items(entries: &[Held], rows: &[Row], sight: &Sight) -> Vec<FoundItem> {
    let mut items: Vec<FoundItem> = Vec::new();
    for row in rows.iter().filter(|row| row.place.seen_by(sight)) {
        let copy = copy(entries, row);
        let last = items.last_mut().filter(|item| {
            item.workspace == row.place.workspace
                && item.project == row.place.project
                && item.kind == row.kind
                && item.path == row.path
        });
        match last {
            Some(item) => item.copies.push(copy),
            None => items.push(FoundItem {
                scope: FoundScope::of(&row.place),
                workspace: row.place.workspace.clone(),
                project: row.place.project.clone(),
                kind: row.kind,
                path: row.path.clone(),
                name: found_name(&row.place, row.kind, &row.path),
                copies: vec![copy],
            }),
        }
    }
    for item in &mut items {
        // NOTE: a stable sort: among as many machines, the copy that came first
        item.copies
            .sort_by_key(|copy| std::cmp::Reverse(copy.machines.len()));
    }
    items
}

/// What the machines found, as far as `sight` sees it: by place (the
/// Claude directories first, then each workspace's root before its
/// projects), kind and path. An item of a workspace is seen as an entry
/// of that workspace is, one of a project only by who sees the project.
///
/// # Errors
///
/// The database's own.
pub fn list(conn: &Connection, sight: &Sight) -> Result<Vec<FoundItem>> {
    // NOTE: one snapshot: the copies and the entries they are compared with
    let tx = conn.unchecked_transaction()?;
    let rows = rows(&tx, None)?;
    Ok(items(&held(&tx)?, &rows, sight))
}

fn no_copy() -> Refused {
    Refused::Missing("no such found item".into())
}

/// The name a copy's files are held under when it is shown or imported
/// without one: the entry's it belongs to, else its own, else for a file
/// or a rule what its file is called.
fn shown_name(row: &Row, standing: &Standing) -> String {
    if let Standing::Same { name, .. }
    | Standing::Waiting { name, .. }
    | Standing::Differs { name, .. } = standing
    {
        return name.clone();
    }
    if let Some(name) = found_name(&row.place, row.kind, &row.path) {
        return name;
    }
    let file = found_file_name(&row.path);
    match row.kind {
        FoundKind::Skill => file.to_owned(),
        FoundKind::File | FoundKind::Rule if check_path(file).is_ok() => {
            file.strip_suffix(".md").unwrap_or(file).to_owned()
        }
        FoundKind::File | FoundKind::Rule => "instruction".to_owned(),
    }
}

/// The files of the copy `id`, by path, as they were found.
fn files_of(conn: &Connection, id: i64) -> Result<Vec<Kept>> {
    let mut stmt = conn.prepare_cached(
        "SELECT f.path, c.digest, c.content, f.executable
            FROM harness_found_files f JOIN harness_contents c ON c.id = f.content_id
            WHERE f.found_id = ?1 ORDER BY f.path",
    )?;
    let rows = stmt.query_map([id], |row| {
        Ok(Kept {
            path: row.get(0)?,
            digest: row.get(1)?,
            content: row.get(2)?,
            executable: row.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The copy `id` in full ([`FoundView`]).
///
/// # Errors
///
/// As a refusal ([`Refused::Missing`]): no such copy in `sight`. As an
/// error: the database's own.
pub fn view(conn: &Connection, id: i64, sight: &Sight) -> Result<Result<FoundView, Refused>> {
    // NOTE: one snapshot for the reads
    let tx = conn.unchecked_transaction()?;
    let rows = rows(&tx, Some(id))?;
    let entries = held(&tx)?;
    let Some(row) = rows.iter().find(|row| row.id == id) else {
        return Ok(Err(no_copy()));
    };
    let (Some(found), Some(copy)) = (
        items(&entries, &rows, sight).pop(),
        row.place.seen_by(sight).then(|| copy(&entries, row)),
    ) else {
        return Ok(Err(no_copy()));
    };
    let name = shown_name(row, &copy.standing);
    let found_files: Vec<File> = files_of(&tx, id)?.into_iter().map(Kept::file).collect();
    let files = as_entry(row.kind, &name, found_files);
    let warnings = if files.is_empty() {
        Vec::new()
    } else {
        check_files(row.kind.entry(), &name, &files)
            .unwrap_or_else(|refused| vec![format!("as it is, no entry takes this: {refused}")])
    };
    let files = files.into_iter().map(|file| FileBody::of(Kept::of(file)));
    Ok(Ok(FoundView {
        found,
        copy,
        files: files.collect(),
        warnings,
    }))
}

/// One copy to make an entry's draft of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportItem {
    /// The copy's id.
    pub found: i64,
    /// The name of the entry to make; without one, the item's own. Not
    /// for a copy that belongs to an entry already.
    pub name: Option<String>,
    /// Globs to put before the text as its `paths` ([`with_paths`]).
    pub paths: Option<Vec<String>>,
    /// The published version the draft is to be published over, as the
    /// caller saw it: read only when the import publishes.
    pub over: Option<u32>,
}

/// What an import is to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    pub items: Vec<ImportItem>,
    /// Whether each draft is published at once, by the same caller.
    pub publish: bool,
    /// The drafts' note; without one each says where it came from.
    pub note: Option<String>,
    /// The caller: who made the drafts, and who published them.
    pub origin: Origin,
}

/// What came of one item of an import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    /// The copy's id, as asked.
    pub found: i64,
    /// The entry and the version made, and whether it is published.
    pub made: Option<(i64, u32, bool)>,
    /// Why nothing was made; beside `made`, why the draft that was made
    /// is not published.
    pub refused: Option<Refused>,
    /// The scope of the entry, when something was made.
    pub scope: Option<Scope>,
    /// The sessions whose drafts could not be merged with what it published.
    pub stuck: Vec<super::machines::Stuck>,
}

impl Imported {
    fn refused(found: i64, refused: Refused) -> Self {
        Self {
            found,
            made: None,
            refused: Some(refused),
            scope: None,
            stuck: Vec::new(),
        }
    }
}

/// Makes a draft of the copy `item` names, and publishes it when `import`
/// says so.
fn import_one(
    conn: &Connection,
    item: &ImportItem,
    import: &Import,
    bounds: &Bounds,
    sight: &Sight,
    now: i64,
) -> Result<Result<Imported, Refused>> {
    let rows = rows(conn, Some(item.found))?;
    let seen = |row: &&Row| row.id == item.found && row.place.seen_by(sight);
    let row = accept!(rows.iter().find(seen).ok_or_else(no_copy));
    if let Some(problem) = &row.problem {
        return Ok(Err(Refused::Invalid(format!(
            "it was not read on its machine: {problem}"
        ))));
    }
    let standing = standing(&held(conn)?, row);
    let belongs = match &standing {
        Standing::Absent => None,
        Standing::Same { name, version, .. } => {
            return Ok(Err(Refused::Conflict(format!(
                "version {version} of `{name}` holds exactly this already"
            ))));
        }
        Standing::Waiting { name, version, .. } => {
            return Ok(Err(Refused::Conflict(format!(
                "this waits as version {version} of `{name}` already: publish or reject that draft"
            ))));
        }
        Standing::Differs { entry, name, .. } => Some((*entry, name.clone())),
    };
    let name = match (&belongs, &item.name) {
        (Some((_, name)), Some(given)) if given != name => {
            return Ok(Err(Refused::Invalid(format!(
                "it belongs to `{name}` and becomes a draft of that: a name is for a new entry"
            ))));
        }
        (Some((_, name)), _) => name.clone(),
        (None, Some(given)) => given.clone(),
        (None, None) => accept!(found_name(&row.place, row.kind, &row.path).ok_or_else(|| {
            Refused::Invalid(format!(
                "`{}` needs a name to be kept under: lower-case letters, digits, `.`, `_` \
                    and `-`",
                row.path
            ))
        })),
    };
    let (kind, scope) = (row.kind.entry(), row.place.scope());
    // NOTE: from then on the file that lies there would be read as this entry's: two in one
    if belongs.is_none()
        && let Some(there) = lies_there(conn, row, kind, &scope, &name)?
    {
        let on: Vec<&str> = there.on.iter().map(|(host, ..)| host.as_str()).collect();
        return Ok(Err(Refused::Conflict(format!(
            "`{}` on {} lies where `{name}` is written, and this is not it: give this one \
            another name",
            there.path,
            on.join(", ")
        ))));
    }
    let found_files: Vec<File> = files_of(conn, row.id)?
        .into_iter()
        .map(Kept::file)
        .collect();
    let mut files = as_entry(row.kind, &name, found_files);
    if let Some(globs) = item.paths.as_deref().filter(|globs| !globs.is_empty()) {
        files = accept!(with_paths(kind, &name, files, globs).map_err(Refused::Invalid));
    }
    let published = match &belongs {
        Some((id, _)) => super::published(conn, *id)?,
        None => None,
    };
    // NOTE: a new entry of a removed one's name is a draft of that one (`create`)
    let removed = match &belongs {
        Some(_) => None,
        None => removed_versions(conn, kind, &scope, &name)?,
    };
    if let Some(versions) = &removed {
        // NOTE: brought back, the entry would be the file's it was imported from and this one's
        if let Some(other) = of_another(versions, row, &name) {
            return Ok(Err(Refused::Conflict(format!(
                "`{name}` was removed, and it was imported from `{}` {}: give this one another \
                name",
                other.path,
                other.lay(sight)
            ))));
        }
        let waits = |(_, draft, from): &&RemovedVersion| {
            *draft && from.as_ref().is_some_and(|from| from.digest == row.digest)
        };
        if let Some((version, ..)) = versions.iter().find(waits) {
            return Ok(Err(Refused::Conflict(format!(
                "this waits as version {version} of `{name}`, which was removed: publish that \
                draft to bring the entry back"
            ))));
        }
    }
    if import.publish {
        // NOTE: decided before anything is made: a refused publish leaves no draft behind
        if removed.is_some() {
            return Ok(Err(Refused::Conflict(format!(
                "`{name}` was removed: import it without publishing, and publish that draft to \
                bring the entry back"
            ))));
        }
        accept!(unseen_publish(&name, published, item.over));
    }
    let machines: Vec<String> = row.on.iter().map(|(host, ..)| host.clone()).collect();
    let note = match &import.note {
        Some(note) => note.clone(),
        // NOTE: the path within its place, never the place: a note is read by whoever
        // sees the entry, and a private project's name is not theirs (`FoundFrom` has it)
        None => tidy(
            &format!("imported from {}: {}", machines.join(", "), row.path),
            MAX_NOTE,
        ),
    };
    let origin = import.origin.clone();
    let written = match &belongs {
        Some((id, _)) => {
            let draft = Draft {
                base: published,
                files,
                note,
                origin,
            };
            super::draft(conn, *id, &draft, bounds, sight, now)?
        }
        None => {
            let new = NewEntry {
                kind,
                scope: scope.clone(),
                name,
                files,
                note,
                origin,
            };
            super::create(conn, &new, bounds, sight, now)?
        }
    };
    let written = accept!(written);
    let (id, version) = (written.entry.id, written.version.version);
    let from = FoundFrom {
        machines,
        scope: FoundScope::of(&row.place),
        workspace: row.place.workspace.clone(),
        project: row.place.project.clone(),
        kind: row.kind,
        path: row.path.clone(),
        digest: row.digest.clone(),
    };
    conn.execute(
        "UPDATE harness_versions SET found = ?3, updated_at = ?4 WHERE entry_id = ?1 AND version = ?2",
        params![id, version, serde_json::to_string(&from)?, now],
    )?;
    let mut imported = Imported {
        found: item.found,
        made: Some((id, version, false)),
        refused: None,
        scope: Some(scope),
        stuck: Vec::new(),
    };
    if import.publish {
        let how = Publish::default();
        match super::publish(conn, id, version, how, &import.origin, sight, now)? {
            Ok(written) => {
                imported.made = Some((id, version, true));
                imported.stuck = super::machines::stuck(conn, &written)?;
            }
            Err(refused) => imported.refused = Some(refused),
        }
    }
    Ok(Ok(imported))
}

/// The copy that lies on some machine where the entry of `kind` called
/// `name` in `scope` is written ([`found_at_entry`]) and is another item
/// than `row`: a new entry of that name would be taken for its.
fn lies_there(
    conn: &Connection,
    row: &Row,
    kind: Kind,
    scope: &Scope,
    name: &str,
) -> Result<Option<Row>> {
    let there = |other: &Row| {
        other.kind.entry() == kind
            && other.place.scope() == *scope
            && found_at_entry(&other.place, other.kind, &other.path)
            && found_name(&other.place, other.kind, &other.path).as_deref() == Some(name)
            && (&other.place, other.kind, &other.path) != (&row.place, row.kind, &row.path)
    };
    Ok(rows(conn, None)?.into_iter().find(there))
}

/// A version of a removed entry: its number, whether it is a draft that
/// waits, and where it was imported from.
type RemovedVersion = (u32, bool, Option<FoundFrom>);

/// The file the removed entry called `name` was imported from last, where
/// `row` is none of that entry's: neither the file that lies where the
/// entry is written nor one a version of it was imported from. None for
/// an entry no file was imported into.
fn of_another<'a>(versions: &'a [RemovedVersion], row: &Row, name: &str) -> Option<&'a FoundFrom> {
    let named = || found_name(&row.place, row.kind, &row.path);
    if found_at_entry(&row.place, row.kind, &row.path) && named().as_deref() == Some(name) {
        return None;
    }
    let here = |from: &FoundFrom| {
        from.place() == row.place && from.kind == row.kind && from.path == row.path
    };
    let mut from = versions.iter().filter_map(|(.., from)| from.as_ref());
    match from.clone().any(here) {
        true => None,
        false => from.next(),
    }
}

/// The versions of the removed entry of `kind` called `name` in `scope`,
/// the newest first; none where no such entry was removed.
fn removed_versions(
    conn: &Connection,
    kind: Kind,
    scope: &Scope,
    name: &str,
) -> Result<Option<Vec<RemovedVersion>>> {
    let Some((id, Some(_))) = super::entry_at(conn, kind, scope, name)? else {
        return Ok(None);
    };
    let mut stmt = conn.prepare_cached(
        "SELECT version, state = 'draft', found FROM harness_versions WHERE entry_id = ?1
            ORDER BY version DESC",
    )?;
    let versions = stmt.query_map([id], |row| {
        Ok((row.get(0)?, row.get(1)?, kept_from(row.get(2)?)))
    })?;
    Ok(Some(versions.collect::<rusqlite::Result<_>>()?))
}

/// Refuses an import that publishes at once over a published version of
/// the entry `name` its caller did not name (`over`): what is `published`
/// now is replaced only by who saw it. Where nothing is published there
/// is nothing to have seen.
fn unseen_publish(name: &str, published: Option<u32>, over: Option<u32>) -> Result<(), Refused> {
    let Some(current) = published.filter(|current| over != Some(*current)) else {
        return Ok(());
    };
    let message = match over {
        Some(over) => format!(
            "it was to be published over version {over} of `{name}`, and version {current} is \
            published now"
        ),
        None => {
            format!("version {current} of `{name}` is published: name it as `over` to replace it")
        }
    };
    Err(Refused::Stale { published, message })
}

/// Makes a draft of each copy `import` names, as the entry's it belongs
/// to ([`Standing`]) or as a new entry's (of the place's scope, the
/// kind's, and the item's name or the given one), and publishes it at
/// once when the import says so. The draft holds the found files as an
/// entry holds them, is made from the published version, by the import's
/// caller, and says where it came from ([`FoundFrom`]).
///
/// Each item is decided by itself, in a transaction of its own: one that
/// is refused stops no other and leaves nothing behind, and a draft is
/// never kept without where it came from. Whatever can refuse a publish
/// is looked at before the draft is made; a publish refused all the same
/// once it is leaves the draft, and the item says both what was made and
/// why it is not published.
///
/// An item is refused as [`Refused::Missing`] for a copy that is not
/// there or out of `sight`; as [`Refused::Invalid`] for a copy that was
/// not read, a missing or a wrong name, `paths` for a text with a
/// frontmatter, files the rules refuse; as [`Refused::Conflict`] for a
/// copy an entry holds or a draft waits with already, a name that is
/// taken, a new entry's name that another file has by lying where the
/// entry is written ([`found_at_entry`]) or by a removed entry of that
/// name having been imported from it, a publish onto a removed entry,
/// more waiting than `bounds` keep; as [`Refused::Stale`] for a publish
/// over another version than the item's `over`.
///
/// # Errors
///
/// The database's own.
pub fn import(
    conn: &Connection,
    import: &Import,
    bounds: &Bounds,
    sight: &Sight,
    now: i64,
) -> Result<Vec<Imported>> {
    let mut done = Vec::with_capacity(import.items.len());
    for item in &import.items {
        // NOTE: all of an item or nothing: its draft, where that came from, its publish
        let tx = crate::nested::begin(conn)?;
        done.push(match import_one(&tx, item, import, bounds, sight, now)? {
            Ok(imported) => {
                tx.commit()?;
                imported
            }
            Err(refused) => Imported::refused(item.found, refused),
        });
    }
    Ok(done)
}

#[cfg(test)]
mod tests;
