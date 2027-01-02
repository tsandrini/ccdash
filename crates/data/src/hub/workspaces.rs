//! The workspaces, as rows: one is made in the panel, renamed, archived and
//! deleted there. No file names them.
//!
//! A workspace has an identifier, which never changes, and a name, which is
//! any text. Everything holds it by the identifier (notes, projects,
//! settings, sessions, tokens, addresses, what Claude is told), so a rename
//! is one column.
//!
//! Its directory is recorded for each machine (`workspace_dirs`): what a
//! machine has at the same path is a workspace's only when a row says so. A
//! row whose directory is given up is closed (`until`), never deleted, so
//! what ran there keeps its workspace.
//!
//! What the rest of the hub reads is `workspace::Workspaces`, set from
//! these rows ([`kept`]) at the start and after every change.
//!
//! What goes with a workspace is what the schema deletes with it (`ON
//! DELETE CASCADE`). One with private projects keeps its row when it is
//! deleted (`removed_at`), with those projects' names, their
//! `private.project` setting and the directories it had (`left`): past
//! sessions of theirs stay out of sight. Such a row, and one for an identifier that only
//! notes are kept under, is no workspace to anyone ([`find`]) until one is
//! made with its identifier, which takes it over ([`add`]).

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::machines::{self, MachineRecord};
use crate::{
    TS,
    actors::{Actor, ActorRecord},
    db::{
        Id, Metadata, Record,
        record::{columns, first, insert, save, select},
    },
    record, text_enum,
    tokens::TokenRecord,
    visibility,
    workspace::{Held, Kept, Place, Reach, Workspaces, named_dir, windows_path},
};

text_enum! {
    /// How a row came to be.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Origin {
        /// New workspace in the panel made its directory.
        Created = "created",
        /// The panel took a directory that was there.
        Existing = "existing",
        /// It was named in the hub's configuration before workspaces were rows.
        Migration = "migration",
    }
}

record! {
    /// A workspace as stored.
    #[derive(Debug, Clone)]
    pub struct WorkspaceRecord in "workspaces" [id] {
        pub id: Id<WorkspaceRecord>,
        pub identifier: String,
        pub name: String,
        pub usual: String,
        pub origin: Origin,
        pub created_at: i64,
        pub created_by_id: Option<Id<ActorRecord>>,
        pub updated_at: i64,
        pub archived_at: Option<i64>,
        pub archived_by_id: Option<Id<ActorRecord>>,
        /// Since when it is none any more, only what holds its identifier.
        pub removed_at: Option<i64>,
        pub metadata: Metadata,
    }
}

text_enum! {
    /// How a workspace stands on a machine, as stored.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum DirState {
        Used = "used",
        ToMake = "to_make",
        LeftOut = "left_out",
        /// It was the workspace's when that was deleted: what lies in its
        /// private projects there still leads to them.
        Left = "left",
    }
}

record! {
    /// A workspace on a machine, from `since` until `until`.
    #[derive(Debug, Clone)]
    pub struct DirRecord in "workspace_dirs" [id] {
        pub id: Id<DirRecord>,
        pub workspace_id: Id<WorkspaceRecord>,
        pub machine_id: Id<MachineRecord>,
        pub state: DirState,
        pub path: Option<String>,
        pub real_path: Option<String>,
        pub since: i64,
        pub until: Option<i64>,
        /// When the machine last said that it is there.
        pub seen_at: Option<i64>,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

record! {
    /// There while the configuration's workspaces are to be taken over.
    #[derive(Debug, Clone)]
    pub struct OwedRecord in "workspaces_owed" [id] {
        /// Always 1: there is one, or none.
        pub id: Id<OwedRecord>,
        pub at: i64,
    }
}

/// A workspace as the panel has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorkspaceRow {
    /// Its identifier: what everything holds it by. It never changes.
    pub id: String,
    /// What it is called.
    pub name: String,
    /// Where a machine is looked at first: `~/…` under its home, a relative
    /// path under its workspace root, or a path of its own.
    pub usual: String,
    /// When it was added (ms).
    pub added_at: i64,
    /// When it was archived (ms); none for an active one.
    pub archived_at: Option<i64>,
}

impl From<WorkspaceRecord> for WorkspaceRow {
    fn from(w: WorkspaceRecord) -> Self {
        Self {
            id: w.identifier,
            name: w.name,
            usual: w.usual,
            added_at: w.created_at,
            archived_at: w.archived_at,
        }
    }
}

/// Every workspace, archived ones too, in the order they were added.
pub fn all(conn: &Connection) -> Result<Vec<WorkspaceRow>> {
    let rows = select::<WorkspaceRecord>(conn, "WHERE removed_at IS NULL ORDER BY id", [])?;
    Ok(rows.into_iter().map(WorkspaceRow::from).collect())
}

/// The workspace `id`, archived or not.
pub fn find(conn: &Connection, id: &str) -> Result<Option<WorkspaceRow>> {
    Ok(stored(conn, id)?.map(WorkspaceRow::from))
}

fn stored(conn: &Connection, id: &str) -> Result<Option<WorkspaceRecord>> {
    let row = first(conn, "WHERE identifier = ?1 AND removed_at IS NULL", [id])?;
    Ok(row)
}

/// The row that holds `identifier`, a deleted workspace's too: what
/// belongs to it is kept by this.
pub fn id_of(conn: &Connection, identifier: &str) -> Result<Option<Id<WorkspaceRecord>>> {
    Ok(conn
        .prepare_cached("SELECT id FROM workspaces WHERE identifier = ?1")?
        .query_row([identifier], |r| r.get(0))
        .optional()?)
}

/// [`id_of`], for a write that keeps something under the identifier: one
/// that no workspace has is held for it from now on ([`unclaimed`]).
pub fn reserve(conn: &Connection, identifier: &str, now: i64) -> Result<Id<WorkspaceRecord>> {
    if let Some(id) = id_of(conn, identifier)? {
        return Ok(id);
    }
    let held = WorkspaceRecord {
        id: Id::NEW,
        identifier: identifier.to_owned(),
        name: identifier.to_owned(),
        usual: String::new(),
        origin: Origin::Existing,
        created_at: now,
        created_by_id: Some(Actor::Hub.id(conn, now)?),
        updated_at: now,
        archived_at: None,
        archived_by_id: None,
        removed_at: Some(now),
        metadata: Metadata::default(),
    };
    Ok(insert(conn, &held)?)
}

/// How a workspace stands on a machine, as it is recorded; a machine
/// without a record was not asked about yet, or had nothing there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// The directory `path` is the workspace.
    Used {
        path: String,
        /// Where `path` leads, when that is another path.
        real: Option<String>,
        /// When the machine last said that it is there (ms). None for one
        /// nobody has seen yet: it was taken over from the configuration,
        /// or the workspace sync is to bring it.
        seen_at: Option<i64>,
    },
    /// The machine is off: `path` is made when it connects, unless
    /// something is there.
    ToMake { path: String },
    /// The owner said that the workspace is not on it.
    LeftOut,
}

/// A machine's record of a workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    /// The workspace's identifier.
    pub workspace: String,
    pub host: String,
    pub standing: Standing,
}

impl From<DirRecord> for Standing {
    fn from(d: DirRecord) -> Self {
        let path = d.path.unwrap_or_default();
        match d.state {
            DirState::Used => Self::Used {
                path,
                real: d.real_path,
                seen_at: d.seen_at,
            },
            DirState::ToMake => Self::ToMake { path },
            DirState::LeftOut | DirState::Left => Self::LeftOut,
        }
    }
}

/// A record of a workspace on a machine, with what the two are called.
struct Dir {
    workspace: String,
    host: String,
    row: DirRecord,
}

/// The records of workspaces on machines that `rest` picks (`d`, its
/// workspace `w` and its machine `m`).
fn dirs(conn: &Connection, rest: &str) -> Result<Vec<Dir>> {
    let sql = format!(
        "SELECT w.identifier, m.name, {} FROM workspace_dirs d
            JOIN workspaces w ON w.id = d.workspace_id JOIN machines m ON m.id = d.machine_id
            {rest}",
        columns::<DirRecord>("d")
    );
    Ok(conn
        .prepare_cached(&sql)?
        .query_map([], |r| {
            Ok(Dir {
                workspace: r.get(0)?,
                host: r.get(1)?,
                row: DirRecord::read_at(r, 2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// How every workspace stands on the machines now.
pub fn bound(conn: &Connection) -> Result<Vec<Bound>> {
    let now = dirs(conn, "WHERE d.until IS NULL ORDER BY w.id, m.name")?;
    Ok(now
        .into_iter()
        .map(|d| Bound {
            workspace: d.workspace,
            host: d.host,
            standing: d.row.into(),
        })
        .collect())
}

/// Records how the workspace `id` stands on `host` from `now` on; none
/// takes the record away, so the machine is asked about again. A directory
/// it had there is kept as one it had.
///
/// # Errors
///
/// There is no such workspace, or the store failed.
pub fn stand(
    conn: &Connection,
    id: &str,
    host: &str,
    standing: Option<&Standing>,
    now: i64,
) -> Result<()> {
    let Some(WorkspaceRecord { id: of, .. }) = stored(conn, id)? else {
        bail!("no workspace {id}");
    };
    let on = machines::reserve(conn, host, now)?;
    if let Some(Standing::Used {
        path,
        real,
        seen_at,
    }) = standing
    {
        let same = conn.execute(
            "UPDATE workspace_dirs SET real_path = COALESCE(?4, real_path),
                    seen_at = COALESCE(?5, seen_at), updated_at = ?7
                WHERE workspace_id = ?1 AND machine_id = ?2 AND until IS NULL AND state = ?6
                    AND path = ?3",
            params![of, on, path, real, seen_at, DirState::Used, now],
        )?;
        if same > 0 {
            return Ok(());
        }
    }
    // NOTE: taken away before the machine ever had it: nothing ran there
    conn.execute(
        "DELETE FROM workspace_dirs WHERE workspace_id = ?1 AND machine_id = ?2 AND until IS NULL
            AND (state <> ?3 OR (?4 AND seen_at IS NULL))",
        params![of, on, DirState::Used, standing.is_none()],
    )?;
    conn.execute(
        "UPDATE workspace_dirs SET until = ?3, updated_at = ?3
            WHERE workspace_id = ?1 AND machine_id = ?2 AND until IS NULL",
        params![of, on, now],
    )?;
    let Some(standing) = standing.cloned() else {
        return Ok(());
    };
    let (state, path, real_path, seen_at) = match standing {
        Standing::Used {
            path,
            real,
            seen_at,
        } => (DirState::Used, Some(path), real, seen_at),
        Standing::ToMake { path } => (DirState::ToMake, Some(path), None, None),
        Standing::LeftOut => (DirState::LeftOut, None, None, None),
    };
    let dir = DirRecord {
        id: Id::NEW,
        workspace_id: of,
        machine_id: on,
        state,
        path,
        real_path,
        since: now,
        until: None,
        seen_at,
        created_at: now,
        updated_at: now,
    };
    insert(conn, &dir)?;
    Ok(())
}

/// No workspace is on `machine` any more ([`machines::forget`]); those it
/// had there it had.
pub(super) fn displace(conn: &Connection, machine: Id<MachineRecord>, now: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM workspace_dirs WHERE machine_id = ?1 AND until IS NULL AND state <> ?2",
        params![machine, DirState::Used],
    )?;
    conn.execute(
        "UPDATE workspace_dirs SET until = ?2, updated_at = ?2
            WHERE machine_id = ?1 AND until IS NULL",
        params![machine, now],
    )?;
    Ok(())
}

impl From<Dir> for Held {
    fn from(d: Dir) -> Self {
        Self {
            host: Some(d.host),
            path: d.row.path.unwrap_or_default(),
            real: d.row.real_path,
            since: d.row.since,
            until: d.row.until,
        }
    }
}

/// The private projects of every workspace, by identifier.
fn private(conn: &Connection) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut stmt = conn.prepare_cached(
        "SELECT w.identifier, p.name FROM settings s
            JOIN projects p ON p.id = s.project_id JOIN workspaces w ON w.id = p.workspace_id
            WHERE s.key = ?1 AND s.value = 'true'",
    )?;
    let rows = stmt.query_map([visibility::SETTING], |r| Ok((r.get(0)?, r.get(1)?)))?;
    for row in rows {
        let (workspace, project) = row?;
        out.entry(workspace).or_default().insert(project);
    }
    Ok(out)
}

/// What the hub's table of workspaces is set to: every one with its
/// directories, those it had included, and what the deleted ones left.
pub fn kept(conn: &Connection) -> Result<Vec<Kept>> {
    let mut used: BTreeMap<String, Vec<Held>> = BTreeMap::new();
    for dir in dirs(conn, "WHERE d.state = 'used' ORDER BY d.id")? {
        used.entry(dir.workspace.clone())
            .or_default()
            .push(dir.into());
    }
    let bound = bound(conn)?;
    let mut kept: Vec<Kept> = all(conn)?
        .into_iter()
        .map(|w| Kept {
            dirs: used.remove(&w.id).unwrap_or_default(),
            left_out: bound
                .iter()
                .filter(|b| b.workspace == w.id && b.standing == Standing::LeftOut)
                .map(|b| b.host.clone())
                .collect(),
            id: w.id,
            name: w.name,
            usual: w.usual,
            reach: match w.archived_at {
                Some(_) => Reach::Archived,
                None => Reach::Active,
            },
        })
        .collect();
    let private = private(conn)?;
    for dir in dirs(conn, "WHERE d.state = 'left' ORDER BY d.id")? {
        let id = dir.workspace.clone();
        kept.push(Kept {
            name: id.clone(),
            reach: Reach::Trace(private.get(&id).cloned().unwrap_or_default()),
            dirs: vec![dir.into()],
            id,
            ..Kept::default()
        });
    }
    Ok(kept)
}

/// The workspace that is called `text`, or has it as its identifier, in
/// whatever case, but for `own`: two that differ in case alone are one to
/// whoever reads them.
pub fn taken(conn: &Connection, text: &str, own: Option<&str>) -> Result<Option<WorkspaceRow>> {
    let lower = text.to_lowercase();
    Ok(all(conn)?.into_iter().find(|w| {
        Some(w.id.as_str()) != own
            && (w.id.to_lowercase() == lower || w.name.to_lowercase() == lower)
    }))
}

/// How many notes the hub keeps under `name`: those of a workspace that
/// was taken out of the hub's configuration, back when it was named there.
pub fn notes_under(conn: &Connection, name: &str) -> Result<u32> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM notes_named WHERE workspace = ?1",
        [name],
        |r| r.get(0),
    )?)
}

/// Adds a workspace, on no machine yet ([`stand`]). What the hub still
/// keeps under the identifier is its own again.
///
/// # Errors
///
/// The identifier or the name is taken, or the store failed.
pub fn add(
    conn: &Connection,
    (id, name): (&str, &str),
    usual: &str,
    origin: Origin,
    by: &Actor,
    now: i64,
) -> Result<()> {
    for text in [id, name] {
        if let Some(taken) = taken(conn, text, None)? {
            bail!("there is a workspace {} already", taken.name);
        }
    }
    let workspace = WorkspaceRecord {
        id: id_of(conn, id)?.unwrap_or(Id::NEW),
        identifier: id.to_owned(),
        name: name.to_owned(),
        usual: usual.to_owned(),
        origin,
        created_at: now,
        created_by_id: Some(by.id(conn, now)?),
        updated_at: now,
        archived_at: None,
        archived_by_id: None,
        removed_at: None,
        metadata: Metadata::default(),
    };
    save(conn, &workspace)?;
    Ok(())
}

/// Calls the workspace `id` `name` from now on; its identifier stays.
///
/// # Errors
///
/// There is no such workspace, another one is called that, or the store
/// failed.
pub fn rename(conn: &Connection, id: &str, name: &str, now: i64) -> Result<()> {
    if let Some(taken) = taken(conn, name, Some(id))? {
        bail!("there is a workspace {} already", taken.name);
    }
    let renamed = conn.execute(
        "UPDATE workspaces SET name = ?2, updated_at = ?3
            WHERE identifier = ?1 AND removed_at IS NULL",
        params![id, name, now],
    )?;
    if renamed == 0 {
        bail!("no workspace {id}");
    }
    Ok(())
}

fn json(list: &[String]) -> String {
    serde_json::json!(list).to_string()
}

/// Archives the workspace `id`; false when no active one has it.
pub fn archive(conn: &Connection, id: &str, by: &Actor, now: i64) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE workspaces SET archived_at = ?2, archived_by_id = ?3, updated_at = ?2
            WHERE identifier = ?1 AND archived_at IS NULL AND removed_at IS NULL",
        params![id, now, by.id(conn, now)?],
    )? > 0)
}

/// Brings the archived workspace `id` back; false when none is.
pub fn restore(conn: &Connection, id: &str, now: i64) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE workspaces SET archived_at = NULL, archived_by_id = NULL, updated_at = ?2
            WHERE identifier = ?1 AND archived_at IS NOT NULL AND removed_at IS NULL",
        params![id, now],
    )? > 0)
}

/// Goes through every list of workspaces: the tokens' limits and the
/// settings that name some, and writes the ones `change` changed.
fn each_list(conn: &Connection, change: impl Fn(&mut Vec<String>), now: i64) -> Result<()> {
    let changed = |list: &str| -> Option<String> {
        let mut names: Vec<String> = serde_json::from_str(list).ok()?;
        let before = names.clone();
        change(&mut names);
        (names != before).then(|| self::json(&names))
    };
    let tokens: Vec<(Id<TokenRecord>, String)> = conn
        .prepare("SELECT id, workspaces FROM tokens WHERE workspaces IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, json) in tokens {
        if let Some(json) = changed(&json) {
            conn.execute(
                "UPDATE tokens SET workspaces = ?2, updated_at = ?3 WHERE id = ?1",
                params![id, json, now],
            )?;
        }
    }
    let keys = crate::settings::definitions().filter(|def| def.workspaces);
    for key in keys.map(|def| def.key) {
        let rows: Vec<(i64, String)> = conn
            .prepare("SELECT id, value FROM settings WHERE key = ?1")?
            .query_map([key], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, json) in rows {
            if let Some(json) = changed(&json) {
                conn.execute(
                    "UPDATE settings SET value = ?2 WHERE id = ?1",
                    params![id, json],
                )?;
            }
        }
    }
    Ok(())
}

/// What the hub keeps of a workspace: what an archive puts away and a
/// deletion deletes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorkspaceStakes {
    /// The projects listed in it, private ones too.
    pub projects: u32,
    /// Its notes by kind (`memory`, `issue`, `progress`, `doc`, `report`),
    /// archived ones too.
    pub notes: BTreeMap<String, u32>,
    /// Instructions and skills kept for it.
    pub harness: u32,
    /// Its own settings and its projects'.
    pub settings: u32,
    /// Past sessions placed in it. A deletion keeps their history.
    pub sessions: u32,
    /// The devices and keys held to some workspaces, this one among them.
    pub tokens: Vec<String>,
}

/// The live tokens held to some workspaces, `id` among them: id and
/// label, the oldest first.
pub fn tokens_of(conn: &Connection, id: &str) -> Result<Vec<(i64, String)>> {
    Ok(conn
        .prepare(
            "SELECT id, label FROM tokens WHERE revoked_at IS NULL AND workspaces IS NOT NULL
                AND ?1 IN (SELECT value FROM json_each(tokens.workspaces)) ORDER BY id",
        )?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// What the hub keeps of the workspace `id`.
pub fn stakes(conn: &Connection, id: &str) -> Result<WorkspaceStakes> {
    let count = |sql: &str| conn.query_row(sql, [id], |r| r.get::<_, u32>(0));
    let notes = conn
        .prepare("SELECT kind, COUNT(*) FROM notes_named WHERE workspace = ?1 GROUP BY kind")?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(WorkspaceStakes {
        projects: count(
            "SELECT COUNT(*) FROM projects p JOIN workspaces w ON w.id = p.workspace_id
                WHERE w.identifier = ?1 AND p.state = 'listed'",
        )?,
        notes,
        harness: count(
            "SELECT COUNT(*) FROM harness_entries e JOIN workspaces w ON w.id = e.workspace_id
                WHERE w.identifier = ?1 AND e.removed_at IS NULL",
        )?,
        settings: count(
            "SELECT COUNT(*) FROM settings s LEFT JOIN projects p ON p.id = s.project_id
                JOIN workspaces w ON w.id = coalesce(s.workspace_id, p.workspace_id)
                WHERE w.identifier = ?1",
        )?,
        sessions: count("SELECT COUNT(*) FROM sessions_named WHERE workspace = ?1")?,
        tokens: tokens_of(conn, id)?
            .into_iter()
            .map(|(_, label)| label)
            .collect(),
    })
}

/// The tables whose rows go with a workspace's row, as their foreign keys
/// say.
fn going_with(conn: &Connection) -> Result<Vec<String>> {
    Ok(conn
        .prepare(
            "SELECT m.name FROM sqlite_master m, pragma_foreign_key_list(m.name) f
                WHERE m.type = 'table' AND f.\"table\" = 'workspaces' AND f.on_delete = 'CASCADE'
                ORDER BY m.name",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Deletes the workspace `id` and what the hub keeps of it: its notes,
/// projects, settings, harness entries and messages, at once. No machine
/// is touched, and removals of its projects' directories that wait for one
/// are called off. Past sessions stay, as ones outside every workspace.
///
/// The names of its private projects stay, with the sessions in them, their
/// mark and their former names, and so do its row and the directories it
/// had: they lead to what is to stay out of sight.
///
/// The files of its reports are the caller's to delete.
///
/// # Errors
///
/// There is no such workspace, or the store failed; nothing has changed.
pub fn delete(conn: &Connection, id: &str, now: i64) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let Some(WorkspaceRecord { id: of, .. }) = stored(&tx, id)? else {
        bail!("no workspace {id}");
    };
    let private: Vec<i64> = tx
        .prepare(
            "SELECT p.id FROM projects p JOIN settings s ON s.project_id = p.id
                WHERE p.workspace_id = ?1 AND s.key = ?2 AND s.value = 'true'",
        )?
        .query_map(params![of, visibility::SETTING], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let stay = serde_json::json!(private).to_string();
    // NOTE: before their projects go: a session of none of the private ones is outside from now on
    tx.execute(
        "UPDATE sessions SET workspace_id = NULL, project_id = NULL, directory = NULL,
                placed_by = NULL, updated_at = ?3
            WHERE workspace_id = ?1
                AND (project_id IS NULL OR project_id NOT IN (SELECT value FROM json_each(?2)))",
        params![of, stay, now],
    )?;
    tx.execute(
        "UPDATE attachments SET workspace_id = NULL, updated_at = ?2
            WHERE workspace_id = ?1 AND (session_id IS NULL
                OR session_id NOT IN (SELECT id FROM sessions WHERE workspace_id = ?1))",
        params![of, now],
    )?;
    each_list(&tx, |names| names.retain(|n| n != id), now)?;
    crate::settings::forget_workspace(&tx, id)?;
    if private.is_empty() {
        tx.execute("DELETE FROM workspaces WHERE id = ?1", [of])?;
        tx.commit()?;
        return Ok(());
    }
    tx.execute(
        "DELETE FROM projects WHERE workspace_id = ?1
            AND id NOT IN (SELECT value FROM json_each(?2))",
        params![of, stay],
    )?;
    // NOTE: a private project's old name leads to it from its old transcripts
    let own = ["projects", "project_aliases", "workspace_dirs"];
    for table in going_with(&tx)?
        .iter()
        .filter(|t| !own.contains(&t.as_str()))
    {
        tx.execute(
            &format!("DELETE FROM {table} WHERE workspace_id = ?1"),
            [of],
        )?;
    }
    tx.execute(
        "DELETE FROM settings WHERE project_id IN (SELECT value FROM json_each(?1))
            AND NOT (key = ?2 AND value = 'true')",
        params![stay, visibility::SETTING],
    )?;
    for table in ["project_removals", "project_renames"] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE project_id IN (SELECT value FROM json_each(?1))"),
            [&stay],
        )?;
    }
    tx.execute(
        "UPDATE projects SET state = 'reserved', removed_at = NULL, removed_notes = NULL,
                updated_at = ?2
            WHERE workspace_id = ?1",
        params![of, now],
    )?;
    tx.execute(
        "DELETE FROM workspace_dirs WHERE workspace_id = ?1 AND state NOT IN ('used', 'left')",
        [of],
    )?;
    tx.execute(
        "UPDATE workspace_dirs SET state = 'left', until = coalesce(until, ?2), updated_at = ?2
            WHERE workspace_id = ?1",
        params![of, now],
    )?;
    tx.execute(
        "UPDATE workspaces SET removed_at = ?2, updated_at = ?2 WHERE id = ?1",
        params![of, now],
    )?;
    tx.commit()?;
    Ok(())
}

/// The identifiers notes are kept under that no workspace has, archived
/// ones counted: a workspace made with such a one has them again.
pub fn unclaimed(conn: &Connection) -> Result<Vec<String>> {
    Ok(conn
        .prepare(
            "SELECT identifier FROM workspaces w WHERE removed_at IS NOT NULL
                AND EXISTS (SELECT 1 FROM notes WHERE workspace_id = w.id) ORDER BY identifier",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Makes the directories `dirs` of the hub's configuration rows, once: on
/// a database from before workspaces were rows. On each of `machines` the
/// directory that counted as the workspace's until now is recorded, until
/// the machine says whether it is there ([`Standing::Used`]).
///
/// None where nothing is owed: a new hub starts with no workspace, and one
/// that was migrated never reads the configuration again. Without any
/// `dirs` it stays owed, so a list that was taken out too early can be put
/// back.
pub fn migrate(
    conn: &Connection,
    dirs: &[String],
    machines: &[(String, Place)],
    now: i64,
) -> Result<Option<Vec<String>>> {
    if dirs.is_empty() {
        return Ok(None);
    }
    let tx = conn.unchecked_transaction()?;
    if tx.execute("DELETE FROM workspaces_owed", [])? == 0 {
        return Ok(None);
    }
    // NOTE: several entries could name one workspace, each a path of some machine
    let mut made: Vec<(String, Vec<String>)> = Vec::new();
    for text in dirs {
        match named_dir(text) {
            Ok((name, dir)) => match made.iter_mut().find(|(known, _)| *known == name) {
                Some((_, dirs)) if dirs.contains(&dir) => {}
                Some((_, dirs)) => dirs.push(dir),
                None => made.push((name, vec![dir])),
            },
            Err(e) => tracing::warn!("workspaces: {e}, left out"),
        }
    }
    let known = Workspaces::default();
    for (host, place) in machines {
        known.place(host, place.clone());
    }
    let mut ids = Vec::new();
    for (id, dirs) in made {
        if let Some(taken) = taken(&tx, &id, None)? {
            tracing::warn!(
                "workspaces: {id} is left out, there is {} already",
                taken.name
            );
            continue;
        }
        add(
            &tx,
            (&id, &id),
            &dirs[0],
            Origin::Migration,
            &Actor::Hub,
            now,
        )?;
        for (host, _) in machines {
            if let Some(path) = likely(&known, host, &dirs) {
                let used = Standing::Used {
                    path,
                    real: None,
                    seen_at: None,
                };
                stand(&tx, &id, host, Some(&used), now)?;
            }
        }
        ids.push(id);
    }
    tx.commit()?;
    Ok(Some(ids))
}

/// Which of a workspace's `dirs`, each the path of some machine, is
/// `host`'s: one under its home before one of its kind of system.
fn likely(known: &Workspaces, host: &str, dirs: &[String]) -> Option<String> {
    let home = known.home_on(host);
    let paths = || dirs.iter().filter_map(|dir| known.resolve_on(host, dir));
    let own = |path: &String| {
        home.as_deref().is_some_and(|home| {
            known
                .entry_on(host, path)
                .is_ok_and(|e| e.starts_with("~/"))
                && !home.is_empty()
        })
    };
    let alike = |path: &String| {
        home.as_deref()
            .is_none_or(|home| windows_path(home) == windows_path(path))
    };
    paths().find(own).or_else(|| paths().find(alike))
}

#[cfg(test)]
mod tests;
