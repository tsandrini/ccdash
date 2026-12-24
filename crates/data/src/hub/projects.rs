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
//! `project_requests` holds what sessions asked of the owner
//! (`project_request`): one pending request per `(workspace, name)`.

use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{TS, model::ProjectAsk};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS projects (
    workspace TEXT NOT NULL,
    name TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    added_by TEXT NOT NULL,
    origin TEXT NOT NULL,
    removed_at INTEGER,
    removed_notes TEXT,
    PRIMARY KEY (workspace, name)
);
CREATE TABLE IF NOT EXISTS project_requests (
    id TEXT PRIMARY KEY,
    workspace TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    session TEXT NOT NULL,
    host TEXT NOT NULL,
    also TEXT NOT NULL DEFAULT '[]',
    why TEXT,
    at INTEGER NOT NULL,
    state TEXT NOT NULL,
    answered_by TEXT,
    answered_at INTEGER
);
CREATE UNIQUE INDEX IF NOT EXISTS project_requests_pending
    ON project_requests (workspace, name) WHERE state = 'pending';
";

/// How a row came to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// New project in the panel made its directory.
    Created,
    /// The panel added a directory that was there.
    Existing,
    /// A session's write or request.
    Session,
    /// `ccdash import` wrote notes into it.
    Import,
    /// It was a project before projects were rows.
    Migration,
}

impl Origin {
    pub fn name(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Existing => "existing",
            Self::Session => "session",
            Self::Import => "import",
            Self::Migration => "migration",
        }
    }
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
    /// No row.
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
    let removed: Option<Option<i64>> = conn
        .prepare_cached("SELECT removed_at FROM projects WHERE workspace = ?1 AND name = ?2")?
        .query_row(params![workspace, name], |r| r.get(0))
        .optional()?;
    Ok(match removed {
        Some(None) => Standing::Listed,
        Some(Some(_)) => Standing::Removed,
        None => Standing::None,
    })
}

/// The projects of `workspace`, by name. Unfiltered: the caller leaves out
/// what its sight does not see.
pub fn listed(conn: &Connection, workspace: &str) -> Result<Vec<String>> {
    Ok(conn
        .prepare_cached(
            "SELECT name FROM projects WHERE workspace = ?1 AND removed_at IS NULL ORDER BY name",
        )?
        .query_map([workspace], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The slugs a removal archived, as its tombstone keeps them.
fn kept_slugs(conn: &Connection, workspace: &str, name: &str) -> Result<Vec<String>> {
    let kept: Option<Option<String>> = conn
        .prepare_cached("SELECT removed_notes FROM projects WHERE workspace = ?1 AND name = ?2")?
        .query_row(params![workspace, name], |r| r.get(0))
        .optional()?;
    Ok(kept
        .flatten()
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default())
}

/// How many of `slugs` are still archived notes of the project.
fn still_archived(conn: &Connection, workspace: &str, name: &str, slugs: &[String]) -> Result<u32> {
    Ok(conn.query_row(
        "SELECT count(*) FROM notes WHERE workspace = ?1 AND project = ?2 AND status = 'archived'
            AND slug IN (SELECT value FROM json_each(?3))",
        params![workspace, name, serde_json::to_string(slugs)?],
        |r| r.get(0),
    )?)
}

/// The removed projects of `workspace`, the latest removal first.
/// Unfiltered, like [`listed`].
pub fn removed(conn: &Connection, workspace: &str) -> Result<Vec<Tombstone>> {
    let rows: Vec<(String, i64)> = conn
        .prepare_cached(
            "SELECT name, removed_at FROM projects WHERE workspace = ?1 AND removed_at IS NOT NULL
                ORDER BY removed_at DESC, name",
        )?
        .query_map([workspace], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter()
        .map(|(name, removed_at)| {
            let slugs = kept_slugs(conn, workspace, &name)?;
            Ok(Tombstone {
                notes: still_archived(conn, workspace, &name, &slugs)?,
                name,
                removed_at,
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

/// Lists `name` as a project of `workspace`; false when it has a row
/// already. A tombstone is left as it is: only [`restore`] brings a removed
/// project back.
pub fn add(
    conn: &Connection,
    workspace: &str,
    name: &str,
    by: &str,
    origin: Origin,
    now: i64,
) -> Result<bool> {
    let added = conn.execute(
        "INSERT OR IGNORE INTO projects (workspace, name, added_at, added_by, origin)
            VALUES (?1, ?2, ?3, ?4, ?5)",
        params![workspace, name, now, by, origin.name()],
    )?;
    Ok(added > 0)
}

/// Turns the project's row into a tombstone that keeps `archived`, the
/// slugs its removal archived. A name without a row gets the tombstone all
/// the same: what was removed can be restored.
pub fn remove(
    conn: &Connection,
    workspace: &str,
    name: &str,
    archived: &[String],
    now: i64,
) -> Result<()> {
    let kept = (!archived.is_empty())
        .then(|| serde_json::to_string(archived))
        .transpose()?;
    conn.execute(
        "INSERT INTO projects (workspace, name, added_at, added_by, origin, removed_at, removed_notes)
            VALUES (?1, ?2, ?3, 'panel', 'existing', ?3, ?4)
            ON CONFLICT (workspace, name) DO UPDATE SET removed_at = ?3, removed_notes = ?4",
        params![workspace, name, now, kept],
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
    by: &str,
    now: i64,
) -> Result<usize> {
    if standing(conn, workspace, name)? != Standing::Removed {
        bail!("{name} is not a removed project of {workspace}");
    }
    let slugs = kept_slugs(conn, workspace, name)?;
    let back = if with_notes && !slugs.is_empty() {
        conn.execute(
            "UPDATE notes SET status = 'active', stale_reason = NULL, updated_at = ?3,
                updated_by = ?4, version = version + 1
                WHERE workspace = ?1 AND project = ?2 AND status = 'archived'
                AND slug IN (SELECT value FROM json_each(?5))",
            params![workspace, name, now, by, serde_json::to_string(&slugs)?],
        )?
    } else {
        0
    };
    conn.execute(
        "UPDATE projects SET removed_at = NULL, removed_notes = NULL
            WHERE workspace = ?1 AND name = ?2",
        params![workspace, name],
    )?;
    Ok(back)
}

/// Moves the row of `from` to `to` (a rename). The caller has checked that
/// `to` has no row, listed or tombstone.
pub fn rename(conn: &Connection, workspace: &str, from: &str, to: &str) -> Result<()> {
    conn.execute(
        "UPDATE projects SET name = ?3 WHERE workspace = ?1 AND name = ?2",
        params![workspace, from, to],
    )?;
    conn.execute(
        "UPDATE project_requests SET name = ?3 WHERE workspace = ?1 AND name = ?2 AND state = 'pending'",
        params![workspace, from, to],
    )?;
    Ok(())
}

/// The rows for what was a project before projects were rows (the store's
/// rewrite 6): what the board listed (live notes, or an issue closed within
/// `done_ms`), and every project with settings of its own. A project with
/// nothing but retired notes becomes a tombstone, so it can be restored.
/// Returns how many are listed and how many are tombstones.
pub fn migrate(conn: &Connection, now: i64, done_ms: i64) -> Result<(usize, usize)> {
    let mut listed = conn.execute(
        "INSERT OR IGNORE INTO projects (workspace, name, added_at, added_by, origin)
            SELECT DISTINCT workspace, project, ?1, 'migration', 'migration' FROM notes
            WHERE project IS NOT NULL AND project != '' AND (
                status IN ('active', 'stale')
                OR (kind = 'issue' AND status = 'archived' AND COALESCE(
                    json_extract(extra, '$.closed_at'),
                    CASE WHEN version = 1 AND updated_by = 'import' THEN 0 ELSE updated_at END
                ) >= ?2))",
        params![now, now - done_ms],
    )?;
    let scoped: Vec<String> = conn
        .prepare("SELECT DISTINCT scope_id FROM settings WHERE scope = 'project'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in scoped {
        if let Some((workspace, name)) = id.split_once('/')
            && add(conn, workspace, name, "migration", Origin::Migration, now)?
        {
            listed += 1;
        }
    }
    let tombstones = conn.execute(
        "INSERT OR IGNORE INTO projects (workspace, name, added_at, added_by, origin, removed_at)
            SELECT workspace, project, ?1, 'migration', 'migration', max(updated_at) FROM notes
            WHERE project IS NOT NULL AND project != '' GROUP BY workspace, project",
        [now],
    )?;
    Ok((listed, tombstones))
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
    by: &str,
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

/// How a request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestState {
    Pending,
    Approved,
    Refused,
    /// Its session ended before the owner answered.
    Withdrawn,
}

impl RequestState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Refused => "refused",
            Self::Withdrawn => "withdrawn",
        }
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

fn request_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Request> {
    let kind: String = r.get(3)?;
    let also: String = r.get(6)?;
    Ok(Request {
        id: r.get(0)?,
        workspace: r.get(1)?,
        name: r.get(2)?,
        kind: ProjectAsk::parse(&kind).unwrap_or(ProjectAsk::Add),
        session: r.get(4)?,
        host: r.get(5)?,
        also: serde_json::from_str(&also).unwrap_or_default(),
        why: r.get(7)?,
        at: r.get(8)?,
    })
}

const REQUEST_COLUMNS: &str = "id, workspace, name, kind, session, host, also, why, at";

/// Every request the owner has not answered, the oldest first.
pub fn requests_pending(conn: &Connection) -> Result<Vec<Request>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {REQUEST_COLUMNS} FROM project_requests WHERE state = 'pending' ORDER BY at, id"
        ))?
        .query_map([], request_row)?
        .collect::<rusqlite::Result<_>>()?)
}

/// The request `asked` makes, or the pending one for the same name, which
/// its session then joins: one request per `(workspace, name)`.
pub fn request_open(conn: &Connection, asked: &Request) -> Result<Request> {
    let pending: Option<Request> = conn
        .prepare_cached(&format!(
            "SELECT {REQUEST_COLUMNS} FROM project_requests
                WHERE workspace = ?1 AND name = ?2 AND state = 'pending'"
        ))?
        .query_row(params![asked.workspace, asked.name], request_row)
        .optional()?;
    let Some(mut open) = pending else {
        conn.execute(
            "INSERT INTO project_requests (id, workspace, name, kind, session, host, also, why, at, state)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, '[]', ?7, ?8, 'pending')",
            params![
                asked.id,
                asked.workspace,
                asked.name,
                asked.kind.name(),
                asked.session,
                asked.host,
                asked.why,
                asked.at
            ],
        )?;
        return Ok(Request {
            also: Vec::new(),
            ..asked.clone()
        });
    };
    let joins = (asked.session.clone(), asked.host.clone());
    if open.session != asked.session && !open.also.contains(&joins) {
        open.also.push(joins);
        request_sessions(conn, &open)?;
    }
    Ok(open)
}

/// Writes who holds `request` (`session`, `host`, `also`) as it is now.
pub fn request_sessions(conn: &Connection, request: &Request) -> Result<()> {
    conn.execute(
        "UPDATE project_requests SET session = ?2, host = ?3, also = ?4 WHERE id = ?1",
        params![
            request.id,
            request.session,
            request.host,
            serde_json::to_string(&request.also)?
        ],
    )?;
    Ok(())
}

/// Closes a pending request as `state`; false when it was closed already.
pub fn request_close(
    conn: &Connection,
    id: &str,
    state: RequestState,
    by: Option<&str>,
    now: i64,
) -> Result<bool> {
    let closed = conn.execute(
        "UPDATE project_requests SET state = ?2, answered_by = ?3, answered_at = ?4
            WHERE id = ?1 AND state = 'pending'",
        params![id, state.name(), by, now],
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
