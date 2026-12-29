//! The sessions as rows: what refers to one goes by its row's id, and
//! everywhere else a session goes by the id Claude Code gave it, here its
//! `uuid`. What a session did is in the events ([`store`](crate::store)).

use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    db::{Id, Metadata, record::insert},
    hub::{
        machines::{self, MachineRecord},
        projects::{ProjectRecord, Spot},
        workspaces::{self, WorkspaceRecord},
    },
    model::Kind,
    record,
    state::StoreMsg,
    text_enum,
    util::now_ms,
    workspace::Workspaces,
};

record! {
    /// A session, or only the id of one.
    #[derive(Debug, Clone)]
    pub struct SessionRecord in "sessions" [id] {
        pub id: Id<SessionRecord>,
        /// Claude Code's id of it.
        pub uuid: String,
        /// Where it was opened last; none where nothing says so.
        pub machine_id: Option<Id<MachineRecord>>,
        pub cwd: Option<String>,
        pub name: Option<String>,
        pub title: Option<String>,
        pub kind: Option<Kind>,
        /// None, as the directory and the kind, for one the hub has not
        /// heard of, or whose time is over: something refers to it.
        pub started_at: Option<i64>,
        pub ended_at: Option<i64>,
        pub branch: Option<String>,
        /// Whether it was started from the panel.
        pub launched: bool,
        /// The session that started it.
        pub parent_id: Option<Id<SessionRecord>>,
        /// The session it goes on from as a copy.
        pub continues_id: Option<Id<SessionRecord>>,
        pub model: Option<String>,
        /// The model as the API calls it.
        pub model_id: Option<String>,
        pub effort: Option<String>,
        pub workspace_id: Option<Id<WorkspaceRecord>>,
        pub project_id: Option<Id<ProjectRecord>>,
        /// The directory of the workspace it ran in, when that is no
        /// project.
        pub directory: Option<String>,
        pub placed_by: Option<PlacedBy>,
        pub created_at: i64,
        pub updated_at: i64,
        pub metadata: Metadata,
    }
}

const UPSERT: &str = "
INSERT INTO sessions (uuid, machine_id, cwd, name, title, kind, started_at, ended_at, branch, launched,
    continues_id, model, effort, model_id, parent_id, workspace_id, project_id, directory, placed_by,
    created_at, updated_at)
VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?20)
ON CONFLICT (uuid) DO UPDATE SET
    cwd = excluded.cwd,
    name = COALESCE(excluded.name, name),
    title = COALESCE(excluded.title, title),
    kind = excluded.kind,
    machine_id = excluded.machine_id,
    started_at = COALESCE(started_at, excluded.started_at),
    ended_at = excluded.ended_at,
    branch = COALESCE(excluded.branch, branch),
    launched = MAX(launched, excluded.launched),
    continues_id = COALESCE(excluded.continues_id, continues_id),
    model = COALESCE(excluded.model, model),
    effort = COALESCE(excluded.effort, effort),
    model_id = COALESCE(excluded.model_id, model_id),
    parent_id = COALESCE(excluded.parent_id, parent_id),
    workspace_id = excluded.workspace_id,
    project_id = excluded.project_id,
    directory = excluded.directory,
    placed_by = excluded.placed_by,
    updated_at = excluded.updated_at
-- NOTE: a session is where it was opened last: the end of a copy it left behind is not its own
WHERE excluded.ended_at IS NULL OR started_at IS NULL OR machine_id IS excluded.machine_id
";

/// The row that holds the session `uuid`, one the hub has not heard of
/// too.
pub fn id_of(conn: &Connection, uuid: &str) -> Result<Option<Id<SessionRecord>>> {
    Ok(conn
        .prepare_cached("SELECT id FROM sessions WHERE uuid = ?1")?
        .query_row([uuid], |r| r.get(0))
        .optional()?)
}

/// [`id_of`], for a write about the session: one that has no row gets one,
/// which is no session until the hub hears of it ([`save`]).
pub fn reserve(conn: &Connection, uuid: &str, now: i64) -> Result<Id<SessionRecord>> {
    if let Some(id) = id_of(conn, uuid)? {
        return Ok(id);
    }
    let held = SessionRecord {
        id: Id::NEW,
        uuid: uuid.to_owned(),
        machine_id: None,
        cwd: None,
        name: None,
        title: None,
        kind: None,
        started_at: None,
        ended_at: None,
        branch: None,
        launched: false,
        parent_id: None,
        continues_id: None,
        model: None,
        model_id: None,
        effort: None,
        workspace_id: None,
        project_id: None,
        directory: None,
        placed_by: None,
        created_at: now,
        updated_at: now,
        metadata: Metadata::default(),
    };
    Ok(insert(conn, &held)?)
}

/// [`reserve`] for a session that may be none.
pub fn reserve_any(
    conn: &Connection,
    uuid: Option<&str>,
    now: i64,
) -> Result<Option<Id<SessionRecord>>> {
    uuid.map(|uuid| reserve(conn, uuid, now)).transpose()
}

/// Keeps what `host` told of a session ([`StoreMsg::Session`]; nothing of
/// any other message).
pub(crate) fn save(conn: &Connection, host: &str, said: &StoreMsg, now: i64) -> Result<()> {
    let StoreMsg::Session {
        id,
        cwd,
        name,
        title,
        kind,
        started_at,
        ended_at,
        branch,
        launched,
        workspace,
        project,
        pinned,
        continues,
        parent,
        model,
        model_id,
        effort,
    } = said
    else {
        return Ok(());
    };
    let place = Place::to_store(conn, id, workspace.as_deref(), project, *pinned)?;
    conn.prepare_cached(UPSERT)?.execute(params![
        id,
        // NOTE: a transcript that came from no known machine is replayed under an empty name
        machines::reserve_any(conn, host, now)?,
        cwd,
        name,
        title,
        kind,
        started_at,
        ended_at,
        branch,
        launched,
        reserve_any(conn, continues.as_deref(), now)?,
        model,
        effort,
        model_id,
        reserve_any(conn, parent.as_deref(), now)?,
        place.workspace,
        place.spot.project,
        place.spot.directory,
        place.by,
        now,
    ])?;
    Ok(())
}

/// Notes that the session `uuid` goes on from `from` as a copy, unless it
/// is known which one it does. Gives when it started, if that was new.
pub fn link(conn: &Connection, uuid: &str, from: &str, now: i64) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "UPDATE sessions SET continues_id = ?2, updated_at = ?3
                WHERE uuid = ?1 AND continues_id IS NULL RETURNING started_at",
            params![uuid, reserve(conn, from, now)?, now],
            |r| r.get(0),
        )
        .optional()?)
}

/// Leaves of the sessions that were over before `cutoff` only what is
/// referred to: a session goes with the last of its numbers, not before.
/// Returns how many went.
pub(crate) fn expire(conn: &Connection, cutoff: i64, now: i64) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE sessions SET machine_id = NULL, cwd = NULL, name = NULL, title = NULL, kind = NULL,
                started_at = NULL, ended_at = NULL, branch = NULL, launched = 0, parent_id = NULL,
                continues_id = NULL, model = NULL, model_id = NULL, effort = NULL,
                workspace_id = NULL, project_id = NULL, directory = NULL, placed_by = NULL,
                metadata = '{}', updated_at = ?2
            WHERE started_at < ?1
                AND (ended_at < ?1
                    OR (ended_at IS NULL
                        AND NOT EXISTS (SELECT 1 FROM events e WHERE e.session_id = sessions.id)))",
        [cutoff, now],
    )?)
}

/// Deletes the rows that are only an id nothing refers to any more.
pub(crate) fn release(conn: &Connection) -> Result<()> {
    let referring: Vec<(String, String)> = conn
        .prepare(
            "SELECT m.name, f.\"from\" FROM sqlite_master m, pragma_foreign_key_list(m.name) f
                WHERE m.type = 'table' AND f.\"table\" = 'sessions' ORDER BY m.name, f.\"from\"",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut sql = "DELETE FROM sessions WHERE started_at IS NULL".to_owned();
    for (table, column) in referring {
        sql += &format!(" AND NOT EXISTS (SELECT 1 FROM {table} r WHERE r.{column} = sessions.id)");
    }
    conn.execute(&sql, [])?;
    Ok(())
}

text_enum! {
    /// What decided where in its workspace a session counts.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum PlacedBy {
        /// The directory it started in.
        Directory = "directory",
        /// Someone: the launch, a claim, the panel. The directory no
        /// longer counts then.
        Pinned = "pinned",
    }
}

/// Where a session counts, as its row has it. Outside every workspace all
/// of it is empty.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) workspace: Option<Id<WorkspaceRecord>>,
    spot: Spot,
    by: Option<PlacedBy>,
}

impl Place {
    /// Where the row of `session` has it; none without a row.
    pub(crate) fn stored(conn: &Connection, session: &str) -> Result<Option<Self>> {
        Ok(conn
            .prepare_cached(
                "SELECT workspace_id, project_id, directory, placed_by FROM sessions WHERE uuid = ?1",
            )?
            .query_row([session], |r| {
                Ok(Self {
                    workspace: r.get(0)?,
                    spot: Spot {
                        project: r.get(1)?,
                        directory: r.get(2)?,
                    },
                    by: r.get(3)?,
                })
            })
            .optional()?)
    }

    /// In `workspace`, in what `name` stands for there.
    pub(crate) fn of(
        conn: &Connection,
        workspace: Id<WorkspaceRecord>,
        name: Option<&str>,
        pinned: bool,
    ) -> Result<Self> {
        Ok(Self {
            workspace: Some(workspace),
            spot: Spot::of(conn, workspace, name)?,
            by: Some(match pinned {
                true => PlacedBy::Pinned,
                false => PlacedBy::Directory,
            }),
        })
    }

    /// What is kept of `session` when it says it is in `workspace` and
    /// `project`: a stored workspace stays, and so does what the session
    /// counts under there, unless a project was given to it.
    fn to_store(
        conn: &Connection,
        session: &str,
        workspace: Option<&str>,
        project: &Option<String>,
        pinned: bool,
    ) -> Result<Self> {
        let stored = Self::stored(conn, session)?.unwrap_or_default();
        let workspace = match (stored.workspace, workspace) {
            (Some(_), _) if !pinned => return Ok(stored),
            (Some(is), _) => Some(is),
            // NOTE: an identifier no row holds is a workspace deleted this moment
            (None, Some(said)) => workspaces::id_of(conn, said)?,
            (None, None) => None,
        };
        match workspace {
            Some(workspace) => Self::of(conn, workspace, project.as_deref(), pinned),
            None => Ok(Self::default()),
        }
    }

    pub(crate) fn write(&self, conn: &Connection, session: &str, now: i64) -> Result<()> {
        conn.prepare_cached(
            "UPDATE sessions SET workspace_id = ?2, project_id = ?3, directory = ?4, placed_by = ?5,
                    updated_at = ?6
                WHERE uuid = ?1",
        )?
        .execute(params![
            session,
            self.workspace,
            self.spot.project,
            self.spot.directory,
            self.by,
            now
        ])?;
        Ok(())
    }
}

/// Places the past sessions that stand in no workspace, each by whose its
/// directory was when it began: at the hub's start, and when `workspaces`
/// has more directories. Returns how many found their place.
pub fn place_sessions(conn: &Connection, workspaces: &Workspaces) -> Result<usize> {
    let rows: Vec<(String, String, String, i64)> = conn
        .prepare(
            "SELECT uuid, host, cwd, started_at FROM sessions_named
                WHERE workspace_id IS NULL",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let tx = conn.unchecked_transaction()?;
    let mut placed = 0;
    for (id, host, cwd, started_at) in &rows {
        if let Some((workspace, directory)) = workspaces.locate_at(host, cwd, *started_at)
            && let Some(workspace) = workspaces::id_of(&tx, &workspace)?
        {
            Place::of(&tx, workspace, directory.as_deref(), false)?.write(&tx, id, now_ms())?;
            placed += 1;
        }
    }
    tx.commit()?;
    Ok(placed)
}

/// The background sessions of `host` that never ended: the jobs a hub
/// restart must not lose while they sleep.
pub fn open_background(conn: &Connection, host: &str) -> Result<HashSet<String>> {
    conn.prepare_cached(
        "SELECT uuid FROM sessions WHERE machine_id = ?1 AND kind = 'background'
            AND ended_at IS NULL",
    )?
    .query_map([machines::id_of(conn, host)?], |r| r.get(0))?
    .collect::<rusqlite::Result<_>>()
    .map_err(Into::into)
}

/// Stores the session `uuid`, held or not there yet, as one the hub has
/// heard of; `set` is what else its row has, as `UPDATE … SET` takes it.
#[cfg(any(test, feature = "testing"))]
pub fn put(conn: &Connection, uuid: &str, host: &str, cwd: &str, started_at: i64, set: &str) {
    let machine = machines::reserve(conn, host, started_at).expect("a machine");
    conn.execute(
        "INSERT INTO sessions (uuid, machine_id, cwd, kind, started_at, created_at, updated_at)
            VALUES (?1, ?2, ?3, 'interactive', ?4, ?4, ?4)
            ON CONFLICT (uuid) DO UPDATE SET machine_id = excluded.machine_id, cwd = excluded.cwd,
                kind = excluded.kind, started_at = excluded.started_at, updated_at = excluded.updated_at
                WHERE started_at IS NULL",
        params![uuid, machine, cwd, started_at],
    )
    .expect("a session's row");
    if !set.is_empty() {
        conn.execute(
            &format!("UPDATE sessions SET {set} WHERE uuid = ?1"),
            [uuid],
        )
        .expect("what else the row has");
    }
}

#[cfg(test)]
mod tests;
