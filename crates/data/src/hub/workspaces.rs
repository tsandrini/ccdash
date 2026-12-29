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
//! A deleted workspace leaves no row. Its private projects leave a trace
//! (`workspace_traces`) and keep their `private.project` setting: past
//! sessions of theirs stay out of sight.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail};
use rusqlite::{Connection, params};
use serde::Serialize;

use crate::{
    TS,
    db::{
        Id, Json, Record,
        record::{columns, first, insert, select},
    },
    record, text_enum, visibility,
    workspace::{Held, Kept, Place, Reach, Workspaces, named_dir, windows_path},
};

/// Tables that hold a workspace by its identifier in `workspace`, and are
/// emptied with it. The others with such a column are in `HISTORY` and
/// `ELSEWHERE`; a test finds the one that is in none.
const HELD: &[&str] = &[
    "notes",
    "projects",
    "project_requests",
    "project_removals",
    "project_renames",
    "project_aliases",
    "harness_entries",
    "harness_found",
    "session_messages",
    "worktree_log",
];

/// Tables that hold it too and stay when it is deleted: past sessions, and
/// the files that came with them.
#[cfg(test)]
const HISTORY: &[&str] = &["sessions", "attachments"];

/// Tables whose `workspace` is no workspace's name: a sync unit's is the
/// first component of its path, whatever a workspace is called.
#[cfg(test)]
const ELSEWHERE: &[&str] = &["workspace_units"];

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
        pub added_at: i64,
        pub added_by: String,
        pub origin: Origin,
        pub archived_at: Option<i64>,
        pub archived_by: Option<String>,
    }
}

text_enum! {
    /// How a workspace stands on a machine, as stored.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum DirState {
        Used = "used",
        ToMake = "to_make",
        LeftOut = "left_out",
    }
}

record! {
    /// A workspace on a machine, from `since` until `until`.
    #[derive(Debug, Clone)]
    pub struct DirRecord in "workspace_dirs" [id] {
        pub id: Id<DirRecord>,
        pub workspace_id: Id<WorkspaceRecord>,
        pub host: String,
        pub state: DirState,
        pub path: Option<String>,
        pub real_path: Option<String>,
        pub since: i64,
        pub seen_at: Option<i64>,
        pub until: Option<i64>,
    }
}

record! {
    /// Where a deleted workspace with private projects was.
    #[derive(Debug, Clone)]
    pub struct TraceRecord in "workspace_traces" [] {
        pub identifier: String,
        pub host: String,
        pub path: String,
        pub real_path: Option<String>,
        pub since: i64,
        pub until: i64,
        /// Its private projects.
        pub projects: Json<BTreeSet<String>>,
    }
}

record! {
    /// There while the configuration's workspaces are to be taken over.
    #[derive(Debug, Clone)]
    pub struct OwedRecord in "workspaces_owed" [] {
        pub since: i64,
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
            added_at: w.added_at,
            archived_at: w.archived_at,
        }
    }
}

/// Every workspace, archived ones too, in the order they were added.
pub fn all(conn: &Connection) -> Result<Vec<WorkspaceRow>> {
    let rows = select::<WorkspaceRecord>(conn, "ORDER BY id", [])?;
    Ok(rows.into_iter().map(WorkspaceRow::from).collect())
}

/// The workspace `id`, archived or not.
pub fn find(conn: &Connection, id: &str) -> Result<Option<WorkspaceRow>> {
    Ok(stored(conn, id)?.map(WorkspaceRow::from))
}

fn stored(conn: &Connection, id: &str) -> Result<Option<WorkspaceRecord>> {
    Ok(first(conn, "WHERE identifier = ?1", [id])?)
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
            DirState::LeftOut => Self::LeftOut,
        }
    }
}

/// The records of workspaces on machines that `rest` picks (`d`, and its
/// workspace `w`), each with its workspace's identifier.
fn dirs(conn: &Connection, rest: &str) -> Result<Vec<(String, DirRecord)>> {
    let sql = format!(
        "SELECT w.identifier, {} FROM workspace_dirs d JOIN workspaces w ON w.id = d.workspace_id
            {rest}",
        columns::<DirRecord>("d")
    );
    Ok(conn
        .prepare_cached(&sql)?
        .query_map([], |r| Ok((r.get(0)?, DirRecord::read_at(r, 1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// How every workspace stands on the machines now.
pub fn bound(conn: &Connection) -> Result<Vec<Bound>> {
    let now = dirs(conn, "WHERE d.until IS NULL ORDER BY w.id, d.host")?;
    Ok(now
        .into_iter()
        .map(|(workspace, d)| Bound {
            workspace,
            host: d.host.clone(),
            standing: d.into(),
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
    if let Some(Standing::Used {
        path,
        real,
        seen_at,
    }) = standing
    {
        let same = conn.execute(
            "UPDATE workspace_dirs SET real_path = COALESCE(?4, real_path),
                    seen_at = COALESCE(?5, seen_at)
                WHERE workspace_id = ?1 AND host = ?2 AND until IS NULL AND state = ?6
                    AND path = ?3",
            params![of, host, path, real, seen_at, DirState::Used],
        )?;
        if same > 0 {
            return Ok(());
        }
    }
    // NOTE: taken away before the machine ever had it: nothing ran there
    conn.execute(
        "DELETE FROM workspace_dirs WHERE workspace_id = ?1 AND host = ?2 AND until IS NULL
            AND (state <> ?3 OR (?4 AND seen_at IS NULL))",
        params![of, host, DirState::Used, standing.is_none()],
    )?;
    conn.execute(
        "UPDATE workspace_dirs SET until = ?3
            WHERE workspace_id = ?1 AND host = ?2 AND until IS NULL",
        params![of, host, now],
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
        host: host.to_owned(),
        state,
        path,
        real_path,
        since: now,
        seen_at,
        until: None,
    };
    insert(conn, &dir)?;
    Ok(())
}

/// The machine `host` is forgotten: no workspace is on it any more, and
/// those it had there it had.
pub fn forget_host(conn: &Connection, host: &str, now: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM workspace_dirs WHERE host = ?1 AND until IS NULL AND state <> ?2",
        params![host, DirState::Used],
    )?;
    conn.execute(
        "UPDATE workspace_dirs SET until = ?2 WHERE host = ?1 AND until IS NULL",
        params![host, now],
    )?;
    Ok(())
}

/// The directories of workspaces, those they had included, by identifier.
fn held(conn: &Connection) -> Result<BTreeMap<String, Vec<Held>>> {
    let mut out: BTreeMap<String, Vec<Held>> = BTreeMap::new();
    for (id, d) in dirs(conn, "WHERE d.state = 'used' ORDER BY d.id")? {
        out.entry(id).or_default().push(Held {
            host: Some(d.host),
            path: d.path.unwrap_or_default(),
            real: d.real_path,
            since: d.since,
            until: d.until,
        });
    }
    Ok(out)
}

/// What the hub's table of workspaces is set to: every row with its
/// directories, and the traces of the deleted ones.
pub fn kept(conn: &Connection) -> Result<Vec<Kept>> {
    let mut dirs = held(conn)?;
    let bound = bound(conn)?;
    let mut kept: Vec<Kept> = all(conn)?
        .into_iter()
        .map(|w| Kept {
            dirs: dirs.remove(&w.id).unwrap_or_default(),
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
    for trace in select::<TraceRecord>(conn, "ORDER BY rowid", [])? {
        kept.push(Kept {
            name: trace.identifier.clone(),
            id: trace.identifier,
            reach: Reach::Trace(trace.projects.0),
            dirs: vec![Held {
                host: Some(trace.host),
                path: trace.path,
                real: trace.real_path,
                since: trace.since,
                until: Some(trace.until),
            }],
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
        "SELECT COUNT(*) FROM notes WHERE workspace = ?1",
        [name],
        |r| r.get(0),
    )?)
}

/// Adds a workspace, on no machine yet ([`stand`]). What the hub keeps under
/// the identifier is its own again.
///
/// # Errors
///
/// The identifier or the name is taken, or the store failed.
pub fn add(
    conn: &Connection,
    (id, name): (&str, &str),
    usual: &str,
    origin: Origin,
    by: &str,
    now: i64,
) -> Result<()> {
    for text in [id, name] {
        if let Some(taken) = taken(conn, text, None)? {
            bail!("there is a workspace {} already", taken.name);
        }
    }
    let workspace = WorkspaceRecord {
        id: Id::NEW,
        identifier: id.to_owned(),
        name: name.to_owned(),
        usual: usual.to_owned(),
        added_at: now,
        added_by: by.to_owned(),
        origin,
        archived_at: None,
        archived_by: None,
    };
    insert(conn, &workspace)?;
    Ok(())
}

/// Calls the workspace `id` `name` from now on; its identifier stays.
///
/// # Errors
///
/// There is no such workspace, another one is called that, or the store
/// failed.
pub fn rename(conn: &Connection, id: &str, name: &str) -> Result<()> {
    if let Some(taken) = taken(conn, name, Some(id))? {
        bail!("there is a workspace {} already", taken.name);
    }
    let renamed = conn.execute(
        "UPDATE workspaces SET name = ?2 WHERE identifier = ?1",
        params![id, name],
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
pub fn archive(conn: &Connection, id: &str, by: &str, now: i64) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE workspaces SET archived_at = ?2, archived_by = ?3
            WHERE identifier = ?1 AND archived_at IS NULL",
        params![id, now, by],
    )? > 0)
}

/// Brings the archived workspace `id` back; false when none is.
pub fn restore(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE workspaces SET archived_at = NULL, archived_by = NULL
            WHERE identifier = ?1 AND archived_at IS NOT NULL",
        [id],
    )? > 0)
}

/// Goes through every list of workspaces: the tokens' limits and the
/// settings that name some, and writes the ones `change` changed.
fn each_list(conn: &Connection, change: impl Fn(&mut Vec<String>)) -> Result<()> {
    let changed = |list: &str| -> Option<String> {
        let mut names: Vec<String> = serde_json::from_str(list).ok()?;
        let before = names.clone();
        change(&mut names);
        (names != before).then(|| self::json(&names))
    };
    let tokens: Vec<(i64, String)> = conn
        .prepare("SELECT id, workspaces FROM ui_tokens WHERE workspaces IS NOT NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, json) in tokens {
        if let Some(json) = changed(&json) {
            conn.execute(
                "UPDATE ui_tokens SET workspaces = ?2 WHERE id = ?1",
                params![id, json],
            )?;
        }
    }
    let keys = crate::settings::definitions().filter(|def| def.workspaces);
    for key in keys.map(|def| def.key) {
        let rows: Vec<(String, String, String)> = conn
            .prepare("SELECT scope, scope_id, value FROM settings WHERE key = ?1")?
            .query_map([key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (scope, id, json) in rows {
            if let Some(json) = changed(&json) {
                conn.execute(
                    "UPDATE settings SET value = ?4 WHERE key = ?1 AND scope = ?2 AND scope_id = ?3",
                    params![key, scope, id, json],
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
            "SELECT id, label FROM ui_tokens WHERE revoked_at IS NULL AND workspaces IS NOT NULL
                AND ?1 IN (SELECT value FROM json_each(ui_tokens.workspaces)) ORDER BY id",
        )?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// What the hub keeps of the workspace `id`.
pub fn stakes(conn: &Connection, id: &str) -> Result<WorkspaceStakes> {
    let count = |sql: &str| conn.query_row(sql, [id], |r| r.get::<_, u32>(0));
    let notes = conn
        .prepare("SELECT kind, COUNT(*) FROM notes WHERE workspace = ?1 GROUP BY kind")?
        .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(WorkspaceStakes {
        projects: count(
            "SELECT COUNT(*) FROM projects WHERE workspace = ?1 AND removed_at IS NULL",
        )?,
        notes,
        harness: count(
            "SELECT COUNT(*) FROM harness_entries WHERE workspace = ?1 AND removed_at IS NULL",
        )?,
        settings: count(
            "SELECT COUNT(*) FROM settings WHERE (scope = 'workspace' AND scope_id = ?1)
                OR (scope = 'project' AND substr(scope_id, 1, length(?1) + 1) = ?1 || '/')",
        )?,
        sessions: count("SELECT COUNT(*) FROM sessions WHERE workspace = ?1")?,
        tokens: tokens_of(conn, id)?
            .into_iter()
            .map(|(_, label)| label)
            .collect(),
    })
}

/// Deletes the workspace `id` and what the hub keeps of it: its notes,
/// projects, settings, harness entries and messages, at once. No machine
/// is touched, and removals of its projects' directories that wait for one
/// are called off. Past sessions stay, as ones outside every workspace;
/// those of its private projects keep their place, and with the trace and
/// the setting that stay, their privacy.
///
/// The files of its reports are the caller's to delete.
///
/// # Errors
///
/// There is no such workspace, or the store failed; nothing has changed.
pub fn delete(conn: &Connection, id: &str, now: i64) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    if find(&tx, id)?.is_none() {
        bail!("no workspace {id}");
    }
    let private: Vec<String> = tx
        .prepare(
            "SELECT substr(scope_id, length(?1) + 2) FROM settings
                WHERE scope = 'project' AND key = ?2 AND value = 'true'
                    AND substr(scope_id, 1, length(?1) + 1) = ?1 || '/'",
        )?
        .query_map(params![id, visibility::SETTING], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !private.is_empty() {
        for dir in held(&tx)?.remove(id).unwrap_or_default() {
            let trace = TraceRecord {
                identifier: id.to_owned(),
                host: dir.host.unwrap_or_default(),
                path: dir.path,
                real_path: dir.real,
                since: dir.since,
                until: dir.until.unwrap_or(now),
                projects: Json(private.iter().cloned().collect()),
            };
            insert(&tx, &trace)?;
        }
    }
    // NOTE: a private project's old name leads to it from its old transcripts
    let private_json = json(&private);
    tx.execute(
        "DELETE FROM project_aliases WHERE workspace = ?1
            AND new NOT IN (SELECT value FROM json_each(?2))",
        params![id, private_json],
    )?;
    for table in HELD.iter().filter(|t| **t != "project_aliases") {
        tx.execute(&format!("DELETE FROM {table} WHERE workspace = ?1"), [id])?;
    }
    tx.execute(
        "DELETE FROM settings WHERE (scope = 'workspace' AND scope_id = ?1)
            OR (scope = 'project' AND substr(scope_id, 1, length(?1) + 1) = ?1 || '/'
                AND NOT (key = ?2 AND value = 'true'))",
        params![id, visibility::SETTING],
    )?;
    tx.execute(
        "UPDATE sessions SET workspace = '', place = NULL WHERE workspace = ?1
            AND (place IS NULL OR place NOT IN (SELECT value FROM json_each(?2)))",
        params![id, private_json],
    )?;
    tx.execute(
        "UPDATE attachments SET workspace = NULL WHERE workspace = ?1
            AND (session IS NULL OR session NOT IN (SELECT id FROM sessions WHERE workspace = ?1))",
        [id],
    )?;
    each_list(&tx, |names| names.retain(|n| n != id))?;
    tx.execute(
        "DELETE FROM workspace_dirs
            WHERE workspace_id = (SELECT id FROM workspaces WHERE identifier = ?1)",
        [id],
    )?;
    tx.execute("DELETE FROM workspaces WHERE identifier = ?1", [id])?;
    tx.commit()?;
    Ok(())
}

/// Places the past sessions that stand in no workspace again, now that
/// `workspaces` has more directories: each by whose its directory was when
/// it began. How many found their place.
pub fn place_again(conn: &Connection, workspaces: &Workspaces) -> Result<usize> {
    type Row = (String, String, String, i64, Option<String>);
    let rows: Vec<Row> = conn
        .prepare("SELECT id, host, cwd, started_at, project FROM sessions WHERE workspace = ''")?
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let tx = conn.unchecked_transaction()?;
    let mut placed = 0;
    for (id, host, cwd, started_at, pinned) in rows {
        if let Some((workspace, dir)) = workspaces.locate_at(&host, &cwd, started_at) {
            placed += tx.execute(
                "UPDATE sessions SET workspace = ?2, place = ?3 WHERE id = ?1",
                params![id, workspace, pinned.or(dir)],
            )?;
        }
    }
    tx.commit()?;
    Ok(placed)
}

/// The identifiers notes are kept under that no workspace has, archived
/// ones counted: a workspace made with such a one has them again.
pub fn unclaimed(conn: &Connection) -> Result<Vec<String>> {
    Ok(conn
        .prepare(
            "SELECT DISTINCT workspace FROM notes
                WHERE workspace NOT IN (SELECT identifier FROM workspaces) ORDER BY workspace",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Notes that the workspaces of this database are still named in the hub's
/// configuration: it is from before they were rows.
pub(crate) fn owe(conn: &Connection, now: i64) -> Result<()> {
    insert(conn, &OwedRecord { since: now })?;
    Ok(())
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
        add(&tx, (&id, &id), &dirs[0], Origin::Migration, "ccdash", now)?;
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
