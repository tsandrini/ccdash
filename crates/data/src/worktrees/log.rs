//! The worktrees over time: a row for every life of a worktree on a
//! machine, from when it was made (or first reported) to when a report no
//! longer listed it, with the most work it held and the sessions seen in
//! it. The machines report what they have now ([`super::Worktree`]); this
//! is what the hub remembers of it, for Analytics.
//!
//! A row is written when something about a worktree changes, not at every
//! report: reports come every half minute while a session works.

pub use ccdash_core::worktrees::log::Seen;

use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    actors::{Actor, ActorRecord},
    db::{
        Id, Json, Metadata,
        record::{insert, select},
    },
    hub::{
        machines::{self, MachineRecord},
        projects::{ProjectRecord, Spot},
        workspaces::{self, WorkspaceRecord},
    },
    record,
};

/// A worktree that is listed again this soon after it went missing from a
/// report is the same one (a scan that failed, a machine that restarted),
/// not a new one.
const SAME_WITHIN_MS: i64 = 10 * 60_000;

record! {
    /// One life of a worktree on one machine.
    #[derive(Debug, Clone)]
    pub struct WorktreeRecord in "worktree_log" [id] {
        pub id: Id<WorktreeRecord>,
        pub machine_id: Id<MachineRecord>,
        pub path: String,
        pub workspace_id: Id<WorkspaceRecord>,
        pub project_id: Option<Id<ProjectRecord>>,
        /// The directory of the workspace its repository is, where that is
        /// no project.
        pub directory: Option<String>,
        pub name: String,
        pub branch: Option<String>,
        pub first_at: i64,
        /// Whether `first_at` is when it was made, and not only when it was
        /// first reported.
        pub known_start: bool,
        /// When a report no longer listed it.
        pub gone_at: Option<i64>,
        pub made_by_id: Option<Id<ActorRecord>>,
        pub travels: bool,
        pub peak_files: u32,
        pub peak_ahead: u32,
        pub last_files: u32,
        pub last_ahead: u32,
        /// The sessions seen in it.
        pub sessions: Json<BTreeSet<String>>,
        pub created_at: i64,
        /// When something about it last changed.
        pub updated_at: i64,
        pub metadata: Metadata,
    }
}

/// Takes a machine's report at `ts` into the log: new worktrees start a
/// row, the ones no longer listed end theirs, and a listed one's row
/// follows what changed about it. One of a workspace that was deleted since
/// starts none.
pub fn record(conn: &Connection, host: &str, ts: i64, seen: &[Seen]) -> Result<()> {
    // NOTE: what a machine has at its first report was made before the log began
    let machine = machines::reserve(conn, host, ts)?;
    let first_report = conn.execute(
        "UPDATE machines SET worktrees_since = ?2, updated_at = ?2
            WHERE id = ?1 AND worktrees_since IS NULL",
        params![machine, ts],
    )? == 1;
    let mut open: HashMap<String, WorktreeRecord> =
        select::<WorktreeRecord>(conn, "WHERE machine_id = ?1 AND gone_at IS NULL", [machine])?
            .into_iter()
            .map(|row| (row.path.clone(), row))
            .collect();

    for w in seen {
        let Some(row) = open.remove(&w.path) else {
            start(conn, machine, ts, w, first_report)?;
            continue;
        };
        let mut sessions = row.sessions.0.clone();
        sessions.extend(w.sessions.iter().cloned());
        let peak_files = row.peak_files.max(w.files);
        let peak_ahead = row.peak_ahead.max(w.ahead);
        let same = row.branch == w.branch
            && row.travels == w.travels
            && row.peak_files == peak_files
            && row.peak_ahead == peak_ahead
            && row.last_files == w.files
            && row.last_ahead == w.ahead
            && row.sessions.0 == sessions;
        if same {
            continue;
        }
        conn.execute(
            "UPDATE worktree_log SET branch = ?2, travels = ?3, peak_files = ?4, peak_ahead = ?5,
                    last_files = ?6, last_ahead = ?7, sessions = ?8, updated_at = ?9
                WHERE id = ?1",
            params![
                row.id,
                w.branch,
                w.travels,
                peak_files,
                peak_ahead,
                w.files,
                w.ahead,
                Json(sessions),
                ts
            ],
        )?;
    }
    for row in open.into_values() {
        conn.execute(
            "UPDATE worktree_log SET gone_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![row.id, ts],
        )?;
    }
    Ok(())
}

/// A row for a worktree that had none open: a new one, or the one that
/// went missing a moment ago.
fn start(
    conn: &Connection,
    machine: Id<MachineRecord>,
    ts: i64,
    w: &Seen,
    first_report: bool,
) -> Result<()> {
    let back: Option<Id<WorktreeRecord>> = conn
        .query_row(
            "SELECT id FROM worktree_log
                WHERE machine_id = ?1 AND path = ?2 AND gone_at >= ?3 ORDER BY gone_at DESC LIMIT 1",
            params![machine, w.path, ts - SAME_WITHIN_MS],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = back {
        conn.execute(
            "UPDATE worktree_log SET gone_at = NULL, updated_at = ?2 WHERE id = ?1",
            params![id, ts],
        )?;
        return Ok(());
    }
    let Some(workspace_id) = workspaces::id_of(conn, &w.workspace)? else {
        return Ok(());
    };
    let spot = Spot::of(conn, workspace_id, w.project.as_deref())?;
    let made_by = w.made_by.clone().map(Actor::Session);
    let row = WorktreeRecord {
        id: Id::NEW,
        machine_id: machine,
        path: w.path.clone(),
        workspace_id,
        project_id: spot.project,
        directory: spot.directory,
        name: w.name.clone(),
        branch: w.branch.clone(),
        first_at: w.made_at.unwrap_or(ts).min(ts),
        known_start: w.made_at.is_some() || !first_report,
        gone_at: None,
        made_by_id: made_by.map(|by| by.id(conn, ts)).transpose()?,
        travels: w.travels,
        peak_files: w.files,
        peak_ahead: w.ahead,
        last_files: w.files,
        last_ahead: w.ahead,
        sessions: Json(w.sessions.iter().chain(&w.made_by).cloned().collect()),
        created_at: ts,
        updated_at: ts,
        metadata: Metadata::default(),
    };
    insert(conn, &row)?;
    Ok(())
}

#[cfg(test)]
mod tests;
