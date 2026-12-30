//! Brings the drafts that wait onto a version that was published after
//! they were made.
//!
//! Two sessions that change one skill at a time both start from the same
//! version. With the first one published, the other's draft would take
//! that change out again. So every publish merges the drafts that wait
//! ([`merge`]): the draft is replaced by one made from the new version,
//! by the same maker, with both changes in it, and is read again before
//! it is published. One that clashes stays as it is, behind, and the
//! panel says in which files ([`Behind`]).

use std::collections::BTreeSet;

use anyhow::Result;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use super::{
    Adding, Bounds, Entry, File, Kept, Kind, OriginKind, State, add, entries, files_of, machines,
    merge, tree_of, waiting,
};
use crate::{TS, nested};

/// What the column `merged` of a version holds, as JSON.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Merged {
    /// The version it was brought onto last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    onto: Option<u32>,
    /// The whole of each text a machine has of it ([`tree_of`]): it was
    /// proposed as that, and is written over with what became of it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    trees: BTreeSet<String>,
    /// What kept it from being brought onto a later one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stopped: Option<Stopped>,
}

/// Why a draft was not brought onto the version `on`: kept, so that a page
/// that shows it merges nothing.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Stopped {
    on: u32,
    #[serde(default)]
    clashes: Vec<String>,
    #[serde(default)]
    nothing_new: bool,
    #[serde(default)]
    refused: Option<String>,
}

/// What is kept of the version `version` of the entry `id`.
fn kept(conn: &Connection, id: i64, version: u32) -> Result<Merged> {
    let kept: Option<String> = conn
        .prepare_cached("SELECT merged FROM harness_versions WHERE entry_id = ?1 AND version = ?2")?
        .query_row(params![id, version], |row| row.get(0))?;
    Ok(kept
        .and_then(|kept| serde_json::from_str(&kept).ok())
        .unwrap_or_default())
}

fn keep(conn: &Connection, id: i64, version: u32, merged: &Merged, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE harness_versions SET merged = ?3, updated_at = ?4 WHERE entry_id = ?1 AND version = ?2",
        params![id, version, serde_json::to_string(merged)?, now],
    )?;
    Ok(())
}

/// The version a draft was brought onto, of the column's text.
pub(super) fn onto(kept: Option<String>) -> Option<u32> {
    let merged: Merged = serde_json::from_str(&kept?).ok()?;
    merged.onto
}

/// A draft that waits, made from an earlier version than the published
/// one, and why it could not be brought onto that one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessBehind")]
pub struct Behind {
    /// The draft's number.
    pub version: u32,
    /// The files in which both changed the same lines, by path.
    pub clashes: Vec<String>,
    /// Everything it changes is in the published version already.
    pub nothing_new: bool,
    /// Why else, in a sentence; null where the two above say it.
    pub refused: Option<String>,
}

/// A draft that was brought onto the published version: the number it has
/// now, and what is worth saying of its files.
pub(super) struct Brought {
    pub new: u32,
    pub warnings: Vec<String>,
}

fn plain(conn: &Connection, id: i64, version: u32) -> Result<Vec<File>> {
    let files = files_of(conn, id, version)?;
    Ok(files.into_iter().map(Kept::file).collect())
}

/// Brings the drafts of the entry that are behind the version `published`
/// onto it, all of them or the one numbered `only`: one more version by the
/// same maker, in the place of the old one, which keeps since when it
/// waits. Of one that cannot be merged is kept why.
pub(super) fn catch_up(
    conn: &Connection,
    id: i64,
    (kind, name): (Kind, &str),
    published: u32,
    only: Option<u32>,
    now: i64,
) -> Result<Vec<Brought>> {
    let mut brought = Vec::new();
    let mut drafts = waiting(conn, Some(id))?.remove(&id).unwrap_or_default();
    // NOTE: the oldest first, so that they stay in the order they were made
    drafts.reverse();
    drafts.retain(|draft| {
        draft.base != Some(published) && only.is_none_or(|only| only == draft.version)
    });
    if drafts.is_empty() {
        return Ok(brought);
    }
    let now_there = plain(conn, id, published)?;
    for draft in drafts {
        let mut merged = kept(conn, id, draft.version)?;
        if merged.stopped.as_ref().is_some_and(|it| it.on == published) {
            continue;
        }
        let mut stopped = Stopped {
            on: published,
            ..Stopped::default()
        };
        let own = plain(conn, id, draft.version)?;
        let files = match draft.base {
            None => {
                stopped.refused = Some("it was made before a version was published".into());
                None
            }
            Some(base) => match merge(&plain(conn, id, base)?, &now_there, &own) {
                Ok(files) if files == now_there => {
                    stopped.nothing_new = true;
                    None
                }
                Ok(files) => Some(files),
                Err(clashes) => {
                    stopped.clashes = clashes;
                    None
                }
            },
        };
        let made = match &files {
            Some(files) => {
                let adding = Adding {
                    id,
                    kind,
                    name,
                    base: Some(published),
                    files,
                    note: &draft.note,
                    origin: &draft.origin,
                };
                // NOTE: the one it replaces is still there while the new one is added
                let room = Bounds {
                    drafts: usize::MAX,
                    waiting_bytes: Bounds::HUB.waiting_bytes + draft.bytes,
                    ..Bounds::HUB
                };
                add(conn, &adding, &room, now)?
                    .map_err(|refused| stopped.refused = Some(refused.message().to_owned()))
                    .ok()
            }
            None => None,
        };
        let Some((new, warnings)) = made else {
            merged.stopped = Some(stopped);
            keep(conn, id, draft.version, &merged, now)?;
            continue;
        };
        if draft.origin.kind == OriginKind::Machine && merged.trees.is_empty() {
            merged.trees.insert(tree_of(&own));
        }
        merged.onto = Some(published);
        merged.stopped = None;
        keep(conn, id, new, &merged, now)?;
        conn.execute(
            "UPDATE harness_versions SET created_at = ?3, updated_at = ?5,
                found = (SELECT found FROM harness_versions WHERE entry_id = ?1 AND version = ?4)
                WHERE entry_id = ?1 AND version = ?2",
            params![id, new, draft.created_at, draft.version, now],
        )?;
        machines::supersede(conn, id, draft.version, new)?;
        brought.push(Brought { new, warnings });
    }
    Ok(brought)
}

/// Brings what waits in any entry onto its published version: the drafts an
/// older hub left behind, when the store opens. How many it did.
///
/// # Errors
///
/// The database's own.
pub fn catch_up_all(conn: &Connection, now: i64) -> Result<usize> {
    let tx = nested::begin(conn)?;
    let mut brought = 0;
    for entry in entries(&tx, None, true)? {
        if let Some(published) = &entry.published
            && !entry.drafts.is_empty()
        {
            let of = (entry.kind, entry.name.as_str());
            brought += catch_up(&tx, entry.id, of, published.version, None, now)?.len();
        }
    }
    tx.commit()?;
    Ok(brought)
}

/// The drafts of `entry` that are behind its published version, with why.
pub(super) fn behind(conn: &Connection, entry: &Entry) -> Result<Vec<Behind>> {
    let Some(published) = entry.published.as_ref().map(|version| version.version) else {
        return Ok(Vec::new());
    };
    let mut all = Vec::new();
    for draft in entry.drafts.iter().filter(|d| d.base != Some(published)) {
        let stopped = kept(conn, entry.id, draft.version)?.stopped;
        let stopped = stopped.filter(|it| it.on == published).unwrap_or_default();
        all.push(Behind {
            version: draft.version,
            clashes: stopped.clashes,
            nothing_new: stopped.nothing_new,
            refused: stopped.refused,
        });
    }
    Ok(all)
}

/// The texts machines have on their disks of which the versions of the
/// entry in one of `states` were made: with the time each was decided.
pub(super) fn trees(conn: &Connection, id: i64) -> Result<Vec<(State, Option<i64>, String)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT state, decided_at, merged FROM harness_versions
            WHERE entry_id = ?1 AND merged IS NOT NULL",
    )?;
    let rows = stmt.query_map([id], |row| {
        Ok((
            row.get::<_, State>(0)?,
            row.get::<_, Option<i64>>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut all = Vec::new();
    for row in rows {
        let (state, at, merged) = row?;
        let merged: Merged = serde_json::from_str(&merged).unwrap_or_default();
        all.extend(merged.trees.into_iter().map(|tree| (state, at, tree)));
    }
    Ok(all)
}

#[cfg(test)]
mod tests;
