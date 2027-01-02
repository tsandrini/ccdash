//! The projects of each workspace, as rows: a project is a listed row of
//! `projects`, made with the panel's New project, added there from a
//! directory that exists, or asked for by a session and approved by the
//! owner. A removed project keeps its row as a tombstone (`removed_at`),
//! with the notes its removal archived, so it can be restored.
//!
//! Every "is this a project" of the hub reads this table: the board, where
//! a session can start, where a claim or a note may go. Callers filter the
//! names by their [`Sight`](crate::visibility::Sight) as they do notes: a
//! tombstone keeps the project's `private.project` setting, so a removed
//! private project stays out of sight too.
//!
//! Everything that belongs to a project holds it by its id, so a rename is
//! one column. What ran in a directory of the workspace that is no project
//! holds that directory's name instead ([`Spot`]), until it becomes one.
//!
//! `project_requests` holds what sessions asked of the owner
//! (`project_request`): one pending request per `(workspace, name)`.

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, Params, params};
use serde::{Deserialize, Serialize};

use super::{
    machines::{self, MachineRecord},
    workspaces::{self, WorkspaceRecord},
};
use crate::{
    TS,
    actors::{Actor, ActorRecord},
    db::{
        Id, Json, Metadata, Record,
        record::{columns, first, insert, save, select},
    },
    model::ProjectAsk,
    record,
    sessions::{self, SessionRecord},
    text_enum,
};

text_enum! {
    /// How a row came to be.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Origin {
        /// New project in the panel made its directory.
        Created = "created",
        /// The panel added a directory that was there.
        Existing = "existing",
        /// A session's write or request.
        Session = "session",
        /// `ccdash import` wrote notes into it.
        Import = "import",
        /// It was a project before projects were rows.
        Migration = "migration",
    }
}

text_enum! {
    /// What a row is.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum State {
        Listed = "listed",
        /// A tombstone (`removed_at`).
        Removed = "removed",
        /// No project: a name something is kept under, such as the private
        /// mark of one that is only being made.
        Reserved = "reserved",
    }
}

record! {
    #[derive(Debug, Clone)]
    pub struct ProjectRecord in "projects" [id] {
        pub id: Id<ProjectRecord>,
        pub workspace_id: Id<WorkspaceRecord>,
        pub name: String,
        pub state: State,
        pub origin: Origin,
        pub created_at: i64,
        pub created_by_id: Option<Id<ActorRecord>>,
        pub updated_at: i64,
        /// Since when it is a tombstone.
        pub removed_at: Option<i64>,
        /// The slugs of the notes its removal archived.
        pub removed_notes: Option<Json<Vec<String>>>,
        pub metadata: Metadata,
    }
}

/// The name's row, whatever its state.
fn find(conn: &Connection, workspace: &str, name: &str) -> Result<Option<ProjectRecord>> {
    Ok(first(
        conn,
        "WHERE name = ?2 AND workspace_id = (SELECT id FROM workspaces WHERE identifier = ?1)",
        [workspace, name],
    )?)
}

/// The id the name `name` of `workspace` has, a removed project's too.
pub fn id_of(conn: &Connection, workspace: &str, name: &str) -> Result<Option<Id<ProjectRecord>>> {
    Ok(find(conn, workspace, name)?.map(|row| row.id))
}

/// [`id_of`], for a write that needs one.
///
/// # Errors
///
/// There is none.
pub fn held_by(conn: &Connection, workspace: &str, name: &str) -> Result<Id<ProjectRecord>> {
    id_of(conn, workspace, name)?.with_context(|| format!("no project {name} in {workspace}"))
}

/// Where in its workspace something stands: in a project, in a directory
/// of the workspace that is none, or in the workspace itself (neither).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spot {
    pub project: Option<Id<ProjectRecord>>,
    pub directory: Option<String>,
}

impl Spot {
    /// What `name` stands for in `workspace`: the project called so, else
    /// the one that was, else a directory that is no project.
    pub fn of(
        conn: &Connection,
        workspace: Id<WorkspaceRecord>,
        name: Option<&str>,
    ) -> Result<Self> {
        let Some(name) = name else {
            return Ok(Self::default());
        };
        let project: Option<Id<ProjectRecord>> = conn
            .prepare_cached(
                "SELECT coalesce(
                    (SELECT id FROM projects WHERE workspace_id = ?1 AND name = ?2),
                    (SELECT project_id FROM project_aliases WHERE workspace_id = ?1 AND name = ?2))",
            )?
            .query_row(params![workspace, name], |r| r.get(0))?;
        Ok(Self {
            directory: project.is_none().then(|| name.to_owned()),
            project,
        })
    }
}

/// A row for `name`, which has none.
fn make(
    conn: &Connection,
    (workspace, name): (&str, &str),
    state: State,
    origin: Origin,
    by: &Actor,
    now: i64,
) -> Result<Id<ProjectRecord>> {
    let project = ProjectRecord {
        id: Id::NEW,
        workspace_id: workspaces::reserve(conn, workspace, now)?,
        name: name.to_owned(),
        state,
        origin,
        created_at: now,
        created_by_id: Some(by.id(conn, now)?),
        updated_at: now,
        removed_at: None,
        removed_notes: None,
        metadata: Metadata::default(),
    };
    let id = insert(conn, &project)?;
    take_in(conn, id, name, now)?;
    Ok(id)
}

/// [`id_of`], for a write that keeps something under the name: one that is
/// no project is held for it from now on.
pub fn reserve(
    conn: &Connection,
    workspace: &str,
    name: &str,
    now: i64,
) -> Result<Id<ProjectRecord>> {
    match id_of(conn, workspace, name)? {
        Some(id) => Ok(id),
        None => make(
            conn,
            (workspace, name),
            State::Reserved,
            Origin::Existing,
            &Actor::Hub,
            now,
        ),
    }
}

/// Whether the row is only a name, and nothing is kept under it.
fn is_unused(conn: &Connection, project: Id<ProjectRecord>) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM projects WHERE id = ?1 AND state = 'reserved')
            AND NOT EXISTS (SELECT 1 FROM settings WHERE project_id = ?1)
            AND NOT EXISTS (SELECT 1 FROM notes WHERE project_id = ?1)",
        [project],
        |r| r.get(0),
    )?)
}

/// Whether `name` cannot be given to another project of `workspace`: it is
/// one, was one that can be restored, or has notes or settings.
pub fn is_taken(conn: &Connection, workspace: &str, name: &str) -> Result<bool> {
    Ok(match id_of(conn, workspace, name)? {
        Some(id) => !is_unused(conn, id)?,
        None => false,
    })
}

/// Gives up a name nothing is kept under any more; a project stays.
pub fn release(conn: &Connection, project: Id<ProjectRecord>, now: i64) -> Result<()> {
    if !is_unused(conn, project)? {
        return Ok(());
    }
    for table in ["sessions", "worktree_log"] {
        conn.execute(
            &format!(
                "UPDATE {table} SET project_id = NULL,
                        directory = (SELECT name FROM projects WHERE id = ?1), updated_at = ?2
                    WHERE project_id = ?1"
            ),
            params![project, now],
        )?;
    }
    conn.execute("DELETE FROM projects WHERE id = ?1", [project])?;
    Ok(())
}

/// `project` is what its workspace's directory `name` is from now on: what
/// ran there while it was none is the project's.
fn take_in(conn: &Connection, project: Id<ProjectRecord>, name: &str, now: i64) -> Result<()> {
    for table in ["sessions", "worktree_log"] {
        conn.execute(
            &format!(
                "UPDATE {table} SET project_id = ?1, directory = NULL, updated_at = ?3
                    WHERE directory = ?2
                        AND workspace_id = (SELECT workspace_id FROM projects WHERE id = ?1)"
            ),
            params![project, name, now],
        )?;
    }
    Ok(())
}

/// How a name stands in a workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    /// A project.
    Listed,
    /// A project that was removed: its row is a tombstone.
    Removed,
    /// No project.
    None,
}

/// A removed project, as the board's Removed section and a restore show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Tombstone {
    pub name: String,
    pub removed_at: i64,
    /// The notes its removal archived that are still archived: what a
    /// restore with its notes brings back.
    pub notes: u32,
}

/// How `name` stands in `workspace`.
pub fn standing(conn: &Connection, workspace: &str, name: &str) -> Result<Standing> {
    Ok(match find(conn, workspace, name)? {
        Some(ProjectRecord {
            state: State::Listed,
            ..
        }) => Standing::Listed,
        Some(ProjectRecord {
            state: State::Removed,
            ..
        }) => Standing::Removed,
        _ => Standing::None,
    })
}

/// The projects of `workspace`, by name. Unfiltered: the caller leaves out
/// what its sight does not see.
pub fn listed(conn: &Connection, workspace: &str) -> Result<Vec<String>> {
    Ok(conn
        .prepare_cached(
            "SELECT p.name FROM projects p JOIN workspaces w ON w.id = p.workspace_id
                WHERE w.identifier = ?1 AND p.state = 'listed' ORDER BY p.name",
        )?
        .query_map([workspace], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// How many of `slugs` are still archived notes of the project.
fn still_archived(conn: &Connection, project: Id<ProjectRecord>, slugs: &[String]) -> Result<u32> {
    Ok(conn.query_row(
        "SELECT count(*) FROM notes WHERE project_id = ?1 AND status = 'archived'
            AND slug IN (SELECT value FROM json_each(?2))",
        params![project, serde_json::to_string(slugs)?],
        |r| r.get(0),
    )?)
}

/// The removed projects of `workspace`, the latest removal first.
/// Unfiltered, like [`listed`].
pub fn removed(conn: &Connection, workspace: &str) -> Result<Vec<Tombstone>> {
    let rows = select::<ProjectRecord>(
        conn,
        "WHERE workspace_id = (SELECT id FROM workspaces WHERE identifier = ?1)
            AND state = 'removed' ORDER BY removed_at DESC, name",
        [workspace],
    )?;
    rows.into_iter()
        .map(|row| {
            let slugs = row.removed_notes.unwrap_or_default();
            Ok(Tombstone {
                notes: still_archived(conn, row.id, &slugs)?,
                removed_at: row.removed_at.unwrap_or_default(),
                name: row.name,
            })
        })
        .collect()
}

/// One removed project; none when the name is no tombstone.
pub fn tombstone(conn: &Connection, workspace: &str, name: &str) -> Result<Option<Tombstone>> {
    Ok(removed(conn, workspace)?
        .into_iter()
        .find(|t| t.name == name))
}

/// Lists `name` as a project of `workspace`, with the sessions that ran in
/// that directory; false when it is one already, or was. A tombstone is
/// left as it is: only [`restore`] brings a removed project back.
pub fn add(
    conn: &Connection,
    workspace: &str,
    name: &str,
    by: &Actor,
    origin: Origin,
    now: i64,
) -> Result<bool> {
    let Some(mut row) = find(conn, workspace, name)? else {
        make(conn, (workspace, name), State::Listed, origin, by, now)?;
        return Ok(true);
    };
    if row.state != State::Reserved {
        return Ok(false);
    }
    row.state = State::Listed;
    row.origin = origin;
    row.created_at = now;
    row.created_by_id = Some(by.id(conn, now)?);
    row.updated_at = now;
    save(conn, &row)?;
    Ok(true)
}

/// Turns the project's row into a tombstone that keeps `archived`, the
/// slugs its removal archived. A name without a row gets the tombstone all
/// the same: what was removed can be restored.
pub fn remove(
    conn: &Connection,
    workspace: &str,
    name: &str,
    archived: &[String],
    by: &Actor,
    now: i64,
) -> Result<()> {
    let kept = (!archived.is_empty())
        .then(|| serde_json::to_string(archived))
        .transpose()?;
    add(conn, workspace, name, by, Origin::Existing, now)?;
    conn.execute(
        "UPDATE projects SET state = 'removed', removed_at = ?2, removed_notes = ?3, updated_at = ?2
            WHERE id = ?1",
        params![held_by(conn, workspace, name)?, now, kept],
    )?;
    Ok(())
}

/// Brings a removed project back, with the notes its removal archived when
/// `with_notes`: those of them that are still archived (one archived again
/// since, for another reason, is not told apart and comes back too; one
/// moved, deleted or reopened since stays as it is). Returns how many notes
/// came back; an error when the name is no tombstone. Run it in a
/// transaction.
pub fn restore(
    conn: &Connection,
    workspace: &str,
    name: &str,
    with_notes: bool,
    by: &Actor,
    now: i64,
) -> Result<usize> {
    let Some(row) = find(conn, workspace, name)?.filter(|row| row.state == State::Removed) else {
        bail!("{name} is not a removed project of {workspace}");
    };
    let slugs = row.removed_notes.unwrap_or_default().0;
    let back = if with_notes && !slugs.is_empty() {
        conn.execute(
            "UPDATE notes SET status = 'active', stale_reason = NULL, archived_at = NULL,
                archived_by_id = NULL, updated_at = ?2, updated_by_id = ?3, version = version + 1
                WHERE project_id = ?1 AND status = 'archived'
                AND slug IN (SELECT value FROM json_each(?4))",
            params![
                row.id,
                now,
                by.id(conn, now)?,
                serde_json::to_string(&slugs)?
            ],
        )?
    } else {
        0
    };
    conn.execute(
        "UPDATE projects SET state = 'listed', removed_at = NULL, removed_notes = NULL,
                updated_at = ?2
            WHERE id = ?1",
        params![row.id, now],
    )?;
    Ok(back)
}

/// Calls the project `from` `to`, and what is asked of it with it. The
/// caller has checked that `to` is not taken ([`is_taken`]).
///
/// # Errors
///
/// There is no project `from`, something is `to`, or the store failed.
pub fn rename(
    conn: &Connection,
    workspace: &str,
    from: &str,
    to: &str,
    now: i64,
) -> Result<Id<ProjectRecord>> {
    let project = held_by(conn, workspace, from)?;
    if let Some(reserved) = id_of(conn, workspace, to)? {
        release(conn, reserved, now)?;
    }
    conn.execute(
        "UPDATE projects SET name = ?2, updated_at = ?3 WHERE id = ?1",
        params![project, to, now],
    )?;
    conn.execute(
        "UPDATE project_requests SET name = ?3, updated_at = ?4
            WHERE name = ?2 AND state = 'pending'
                AND workspace_id = (SELECT workspace_id FROM projects WHERE id = ?1)",
        params![project, from, to, now],
    )?;
    take_in(conn, project, to, now)?;
    crate::settings::rename_project(conn, workspace, from, to)?;
    Ok(project)
}

// --- what a session is told -------------------------------------------------

/// Why nothing of a session's goes to `name`: a directory of the workspace
/// that is no project in ccdash. `what` is what it wanted to file ("note",
/// "report").
pub fn unlisted(name: &str, what: &str) -> String {
    format!(
        "{name} is not a project in ccdash. Ask the owner with `project_request`, or pass an \
            empty `project` for a workspace-wide {what}."
    )
}

/// The same for a project the owner removed.
pub fn was_removed(name: &str, what: &str) -> String {
    format!(
        "{name} was removed from ccdash by the owner. Ask them to restore it with \
            `project_request`, or pass an empty `project` for a workspace-wide {what}."
    )
}

/// The same for a name that is no directory of the workspace on any host.
pub fn no_directory(name: &str, workspace: &str) -> String {
    format!(
        "{name:?} is not a project of {workspace}: no such directory under the workspace on any \
            host. `project_request` asks the owner to make it as a new project."
    )
}

/// What a session hears that asks for a name it cannot have: a private
/// project out of its sight, which is said to be taken and no more.
pub fn taken(name: &str, workspace: &str) -> String {
    format!("{name:?} cannot be asked for: the name is taken in {workspace}")
}

/// Whether a session's `what` ("note", "report") may stand under `project`:
/// under a project, always; under a directory of the workspace that is
/// none (`is_dir`), only where the owner lets Claude add projects (`adds`),
/// and the write lists it then (true). A removed project is never brought
/// back by a write.
///
/// # Errors
///
/// What the session is told when it may not, as the error's text.
#[allow(clippy::too_many_arguments)]
pub fn place_write(
    conn: &Connection,
    workspace: &str,
    project: &str,
    is_dir: bool,
    adds: bool,
    by: &Actor,
    what: &str,
    at: i64,
) -> Result<bool> {
    match standing(conn, workspace, project)? {
        Standing::Listed => Ok(false),
        Standing::Removed => bail!(was_removed(project, what)),
        Standing::None if !is_dir => bail!(no_directory(project, workspace)),
        Standing::None if adds => add(conn, workspace, project, by, Origin::Session, at),
        Standing::None => bail!(unlisted(project, what)),
    }
}

// --- requests ---------------------------------------------------------------

text_enum! {
    /// How a request stands.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum RequestState {
        Pending = "pending",
        Approved = "approved",
        Refused = "refused",
        /// Its session ended before the owner answered.
        Withdrawn = "withdrawn",
    }
}

record! {
    #[derive(Debug, Clone)]
    pub struct RequestRecord in "project_requests" [id] {
        pub id: Id<RequestRecord>,
        /// What the prompt that shows it is called by ([`ask_id`]).
        pub key: String,
        pub workspace_id: Id<WorkspaceRecord>,
        pub name: String,
        pub kind: ProjectAsk,
        pub session_id: Id<SessionRecord>,
        pub machine_id: Id<MachineRecord>,
        pub also: Json<Vec<(String, String)>>,
        pub why: Option<String>,
        pub state: RequestState,
        pub answered_at: Option<i64>,
        pub answered_by_id: Option<Id<ActorRecord>>,
        pub created_at: i64,
        pub updated_at: i64,
        pub metadata: Metadata,
    }
}

/// What a session asked of the owner about a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub id: String,
    pub workspace: String,
    pub name: String,
    pub kind: ProjectAsk,
    /// The session whose card shows it: the first that asked, or the next
    /// one still running.
    pub session: String,
    pub host: String,
    /// The other sessions that asked for the same, each on its machine.
    pub also: Vec<(String, String)>,
    pub why: Option<String>,
    pub at: i64,
}

/// The requests that `rest` picks (`r`, its workspace `w`, its session `s`
/// and its machine `m`).
fn requests(conn: &Connection, rest: &str, params: impl Params) -> Result<Vec<Request>> {
    let sql = format!(
        "SELECT w.identifier, s.uuid, m.name, {} FROM project_requests r
            JOIN workspaces w ON w.id = r.workspace_id JOIN sessions s ON s.id = r.session_id
            JOIN machines m ON m.id = r.machine_id
            {rest}",
        columns::<RequestRecord>("r")
    );
    Ok(conn
        .prepare_cached(&sql)?
        .query_map(params, |r| {
            let request = RequestRecord::read_at(r, 3)?;
            Ok(Request {
                id: request.key,
                workspace: r.get(0)?,
                name: request.name,
                kind: request.kind,
                session: r.get(1)?,
                host: r.get(2)?,
                also: request.also.0,
                why: request.why,
                at: request.created_at,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Every request the owner has not answered, the oldest first.
pub fn requests_pending(conn: &Connection) -> Result<Vec<Request>> {
    requests(
        conn,
        "WHERE r.state = 'pending' ORDER BY r.created_at, r.id",
        [],
    )
}

/// The request `asked` makes, or the pending one for the same name, which
/// its session then joins: one request per `(workspace, name)`.
pub fn request_open(conn: &Connection, asked: &Request) -> Result<Request> {
    let pending = requests(
        conn,
        "WHERE w.identifier = ?1 AND r.name = ?2 AND r.state = 'pending'",
        [&asked.workspace, &asked.name],
    )?;
    let Some(mut open) = pending.into_iter().next() else {
        let new = Request {
            also: Vec::new(),
            ..asked.clone()
        };
        let request = RequestRecord {
            id: Id::NEW,
            key: new.id.clone(),
            workspace_id: workspaces::reserve(conn, &new.workspace, new.at)?,
            name: new.name.clone(),
            kind: new.kind,
            session_id: sessions::reserve(conn, &new.session, new.at)?,
            machine_id: machines::reserve(conn, &new.host, new.at)?,
            also: Json::default(),
            why: new.why.clone(),
            state: RequestState::Pending,
            answered_at: None,
            answered_by_id: None,
            created_at: new.at,
            updated_at: new.at,
            metadata: Metadata::default(),
        };
        insert(conn, &request)?;
        return Ok(new);
    };
    let joins = (asked.session.clone(), asked.host.clone());
    if open.session != asked.session && !open.also.contains(&joins) {
        open.also.push(joins);
        request_sessions(conn, &open, asked.at)?;
    }
    Ok(open)
}

/// Writes who holds `request` (`session`, `host`, `also`) as it is now.
pub fn request_sessions(conn: &Connection, request: &Request, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE project_requests SET session_id = ?2, machine_id = ?3, also = ?4, updated_at = ?5
            WHERE key = ?1",
        params![
            request.id,
            sessions::reserve(conn, &request.session, now)?,
            machines::reserve(conn, &request.host, now)?,
            Json(&request.also),
            now
        ],
    )?;
    Ok(())
}

/// Closes a pending request as `state`; false when it was closed already.
pub fn request_close(
    conn: &Connection,
    id: &str,
    state: RequestState,
    by: Option<&Actor>,
    now: i64,
) -> Result<bool> {
    let closed = conn.execute(
        "UPDATE project_requests SET state = ?2, answered_by_id = ?3, answered_at = ?4,
                updated_at = ?4
            WHERE key = ?1 AND state = 'pending'",
        params![id, state, by.map(|by| by.id(conn, now)).transpose()?, now],
    )?;
    Ok(closed > 0)
}

/// A pending request as the panel shows it, on its session and on the
/// Projects page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ProjectRequest {
    pub id: String,
    /// The prompt on its session that answers it
    /// (`POST /sessions/{session}/asks/{ask}`).
    pub ask: String,
    pub workspace: String,
    pub name: String,
    pub kind: ProjectAsk,
    pub session: String,
    pub host: String,
    pub why: Option<String>,
    pub at: i64,
    /// When the project was removed (a restore).
    pub removed_at: Option<i64>,
    /// The notes a restore brings back.
    pub notes: u32,
}

/// The id of the prompt that request `id` shows as on its session.
pub fn ask_id(id: &str) -> String {
    format!("{ASK_PREFIX}{id}")
}

/// The request behind the prompt `ask`, when the hub holds it.
pub fn request_of_ask(ask: &str) -> Option<&str> {
    ask.strip_prefix(ASK_PREFIX)
}

/// What the id of a prompt the hub holds starts with; a hook's prompt has
/// the collector's number.
const ASK_PREFIX: &str = "hub-";

/// `request` as it is shown, with what its tombstone says for a restore.
pub fn request_view(conn: &Connection, request: &Request) -> Result<ProjectRequest> {
    let tombstone = match request.kind {
        ProjectAsk::Restore => tombstone(conn, &request.workspace, &request.name)?,
        ProjectAsk::Add | ProjectAsk::Create => None,
    };
    Ok(ProjectRequest {
        id: request.id.clone(),
        ask: ask_id(&request.id),
        workspace: request.workspace.clone(),
        name: request.name.clone(),
        kind: request.kind,
        session: request.session.clone(),
        host: request.host.clone(),
        why: request.why.clone(),
        at: request.at,
        removed_at: tombstone.as_ref().map(|t| t.removed_at),
        notes: tombstone.map_or(0, |t| t.notes),
    })
}

#[cfg(test)]
mod tests;
