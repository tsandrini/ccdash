//! What each machine is to have, how it stands there, and the proposals
//! that come from outside the panel: of a session, and of a machine on
//! which a file ccdash wrote was changed. A proposal is a draft like any
//! other, and nothing here publishes one.
//!
//! A session and a machine each have one draft waiting on an entry: the
//! next one takes the place of the last ([`supersede`]), so a file edited
//! ten times is one decision. All of them together are held below the
//! hub's own bounds ([`MAX_PROPOSED`], [`MAX_PROPOSED_ON_ONE`]), so that
//! the panel can always make a draft.

use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use super::{
    Body, Bounds, Draft, Entry, Event, File, FoundFile, Gone, Installed, Kept, Kind, MAX_ON,
    MAX_ON_WHY, NewEntry, On, OnState, Origin, OriginKind, Proposal, Refused, Scope, State,
    Version, Wanted, WantedFile, What, Written, create, decide, draft, entries, files_of,
    installed, known, log, merging, nested, place_of, published, tree, tree_of, written,
};
use crate::{TS, util::truncate, visibility::Sight};

/// The most drafts of sessions and machines that wait, all together.
pub const MAX_PROPOSED: u32 = 60;
/// The most of them that wait on one entry.
pub const MAX_PROPOSED_ON_ONE: u32 = 10;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS harness_on (
    host TEXT NOT NULL,
    entry INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    version INTEGER,
    state TEXT NOT NULL,
    why TEXT,
    refused TEXT,
    at INTEGER NOT NULL,
    PRIMARY KEY (host, entry)
);
";

/// How an entry stands on one machine, as that machine last said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessOn")]
pub struct OnMachine {
    pub host: String,
    /// The entry's id.
    pub entry: i64,
    /// The version that lies there; null where ccdash wrote none.
    pub version: Option<u32>,
    pub state: OnState,
    /// Why it is not written, in a sentence.
    pub why: Option<String>,
    /// Since when it stands so (ms).
    pub at: i64,
}

/// The conversation event a session's proposal leaves
/// (`conversation::Item::Proposal`), with what the item says.
pub fn event(made: &Written) -> serde_json::Value {
    let Written { entry, version, .. } = made;
    serde_json::json!({
        "entry": entry.id,
        "version": version.version,
        "kind": entry.kind.name(),
        "name": entry.name,
        "workspace": entry.scope.of_workspace(),
    })
}

/// A draft of a session's or a machine's that waits for the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposed {
    pub entry: i64,
    pub kind: Kind,
    pub scope: Scope,
    pub name: String,
    pub version: u32,
    pub origin: Origin,
    pub note: String,
    pub at: i64,
}

/// What became of the draft of a session, for that session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decided {
    /// The session's id.
    pub session: String,
    pub kind: Kind,
    pub name: String,
    pub version: u32,
    pub published: bool,
    /// What the owner said with a rejection.
    pub note: Option<String>,
}

impl Decided {
    /// What `written` decided of a session's draft; None for any other
    /// draft and any other deed.
    pub fn of(written: &Written) -> Option<Self> {
        let Version {
            version,
            state,
            origin,
            ..
        } = &written.version;
        let published = match state {
            State::Published => true,
            State::Rejected => false,
            _ => return None,
        };
        let session = origin
            .detail
            .clone()
            .filter(|_| origin.kind == OriginKind::Session)?;
        Some(Self {
            session,
            kind: written.entry.kind,
            name: written.entry.name.clone(),
            version: *version,
            published,
            note: None,
        })
    }
}

/// A draft of a session's that could not be merged with the version
/// published now, for that session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stuck {
    /// The session's id.
    pub session: String,
    pub kind: Kind,
    pub name: String,
    /// The draft, and why.
    pub why: merging::Behind,
    /// The version that is published.
    pub published: u32,
}

/// The drafts of sessions that are behind once `written` published a
/// version: what could be merged with it was ([`merging`]).
///
/// # Errors
///
/// The database's own.
pub fn stuck(conn: &Connection, written: &Written) -> Result<Vec<Stuck>> {
    let Written { entry, version, .. } = written;
    if version.state != State::Published {
        return Ok(Vec::new());
    }
    let mut all = Vec::new();
    for why in merging::behind(conn, entry)? {
        let mut drafts = entry.drafts.iter();
        let draft = drafts.find(|draft| draft.version == why.version);
        let origin = draft.map(|draft| &draft.origin);
        if let Some(session) = origin
            .filter(|origin| origin.kind == OriginKind::Session)
            .and_then(|origin| origin.detail.clone())
        {
            all.push(Stuck {
                session,
                kind: entry.kind,
                name: entry.name.clone(),
                why,
                published: version.version,
            });
        }
    }
    Ok(all)
}

/// What a machine with `workspaces` is told: every entry it is to have,
/// and the ones that were removed.
///
/// # Errors
///
/// The database's own.
pub fn wanted(conn: &Connection, workspaces: &[String]) -> Result<(Vec<Wanted>, Vec<Gone>)> {
    let tx = conn.unchecked_transaction()?;
    let mut ids = conn.prepare_cached(
        "SELECT id FROM harness_entries
            WHERE kind = ?1 AND scope = ?2 AND workspace = ?3 AND name = ?4",
    )?;
    let mut all = Vec::new();
    for one in installed(&tx, workspaces)? {
        let Installed {
            kind,
            scope,
            name,
            version,
            files,
        } = one;
        let workspace = scope.of_workspace().unwrap_or_default();
        let id = ids.query_row(params![kind.name(), scope.name(), workspace, name], |row| {
            row.get(0)
        })?;
        let files = files.into_iter().map(|file| WantedFile {
            path: file.path,
            digest: file.digest,
            executable: file.executable,
        });
        all.push(Wanted {
            id,
            kind,
            scope,
            name,
            version,
            files: files.collect(),
            refused: refused(&tx, id)?,
        });
    }
    // NOTE: one that was never published was never written
    let mut stmt = tx.prepare_cached(
        "SELECT e.kind, e.scope, e.workspace, e.name FROM harness_entries e
            WHERE e.removed_at IS NOT NULL AND EXISTS (SELECT 1 FROM harness_versions v
                WHERE v.entry = e.id AND v.state IN ('published', 'replaced'))",
    )?;
    let rows = stmt.query_map([], |row| Ok((place_of(row, 0)?, row.get::<_, String>(3)?)))?;
    let mut gone = Vec::new();
    for row in rows {
        if let (Some((kind, scope)), name) = row?
            && scope.reaches(workspaces)
        {
            gone.push(Gone { kind, scope, name });
        }
    }
    Ok((all, gone))
}

/// The whole of each version of the entry `id` that a machine may write
/// over where it lies there changed ([`tree`]): the ones rejected since the
/// published one was, and a machine's own change that was published and
/// replaced since (a machine that slept through both still has it).
fn refused(conn: &Connection, id: i64) -> Result<Vec<String>> {
    let mut stmt = conn.prepare_cached(
        "SELECT v.version, f.path, f.digest FROM harness_versions v
            JOIN harness_files f ON f.entry = v.entry AND f.version = v.version
            WHERE v.entry = ?1 AND ((v.state = 'rejected' AND v.decided_at >=
                (SELECT p.decided_at FROM harness_versions p
                    WHERE p.entry = ?1 AND p.state = 'published'))
                OR (v.state = 'replaced' AND v.origin = 'machine'))",
    )?;
    let rows = stmt.query_map([id], |row| {
        Ok((row.get::<_, u32>(0)?, row.get(1)?, row.get(2)?))
    })?;
    let mut versions: HashMap<u32, Vec<(String, String)>> = HashMap::new();
    for row in rows {
        let (version, path, digest) = row?;
        versions.entry(version).or_default().push((path, digest));
    }
    let mut trees: BTreeSet<String> = versions
        .values()
        .map(|files| {
            tree(
                files
                    .iter()
                    .map(|(path, digest)| (path.as_str(), digest.as_str())),
            )
        })
        .collect();
    // NOTE: a change that was merged is on its machine as it was before that
    let since: Option<i64> = conn
        .query_row(
            "SELECT decided_at FROM harness_versions WHERE entry = ?1 AND state = 'published'",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    for (state, at, tree) in merging::trees(conn, id)? {
        let settled = match state {
            State::Published | State::Replaced => true,
            State::Rejected => at >= since,
            _ => false,
        };
        if settled {
            trees.insert(tree);
        }
    }
    Ok(trees.into_iter().collect())
}

/// The files of the version `version` of the entry `id`, for a machine
/// with `workspaces`: only of what it is to have now.
///
/// # Errors
///
/// The database's own.
pub fn body(
    conn: &Connection,
    workspaces: &[String],
    id: i64,
    version: u32,
) -> Result<Option<Body>> {
    let entry = entries(conn, Some(id), false)?.pop();
    let Some(entry) = entry.filter(|entry| {
        entry.removed_at.is_none()
            && entry.scope.reaches(workspaces)
            && entry
                .published
                .as_ref()
                .is_some_and(|p| p.version == version)
    }) else {
        return Ok(None);
    };
    let files = files_of(conn, entry.id, version)?;
    let files = files.into_iter().map(|file| FoundFile::of(&file.file()));
    Ok(Some(Body {
        id,
        version,
        files: files.collect(),
    }))
}

/// Keeps how the entries stand on `host`, in the place of what it said
/// before. Whether anything of it is another now.
///
/// # Errors
///
/// The database's own.
pub fn stands(conn: &Connection, host: &str, on: &[On], now: i64) -> Result<bool> {
    let tx = conn.unchecked_transaction()?;
    type Before = (Option<u32>, String, Option<String>, i64, Option<String>);
    let before: HashMap<i64, Before> = tx
        .prepare_cached(
            "SELECT entry, version, state, why, at, refused FROM harness_on WHERE host = ?1",
        )?
        .query_map([host], |row| {
            Ok((
                row.get(0)?,
                (
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ),
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    tx.execute("DELETE FROM harness_on WHERE host = ?1", [host])?;
    let mut changed = false;
    let mut kept = 0;
    for one in on.iter().take(MAX_ON) {
        let why = one.why.as_deref().map(|why| truncate(why, MAX_ON_WHY));
        let state = one.state.name();
        let same = before
            .get(&one.id)
            .filter(|(version, was, because, ..)| {
                (*version, was.as_str(), because) == (one.version, state, &why)
            })
            .map(|(.., at, _)| *at);
        // NOTE: a change is sent before it is said that there is one ([`refuse`])
        let refused = before
            .get(&one.id)
            .and_then(|(.., refused)| refused.as_deref())
            .filter(|_| one.state == OnState::Changed);
        // NOTE: an entry the hub does not have is none of its machines'
        kept += tx
            .prepare_cached(
                "INSERT OR REPLACE INTO harness_on (host, entry, version, state, why, at, refused)
                    SELECT ?1, id, ?3, ?4, ?5, ?6, ?7 FROM harness_entries WHERE id = ?2",
            )?
            .execute(params![
                host,
                one.id,
                one.version,
                state,
                why,
                same.unwrap_or(now),
                refused
            ])?;
        changed |= same.is_none();
    }
    changed |= kept != before.len();
    tx.commit()?;
    Ok(changed)
}

/// Keeps why the hub did not take what `host` changed of the entry `id` as
/// a draft, or, with none, that it did: the owner reads it where the
/// machine says that the change waits for them ([`machines`]). Whether it
/// is another now.
///
/// # Errors
///
/// The database's own.
pub fn refuse(conn: &Connection, host: &str, id: i64, why: Option<&str>) -> Result<bool> {
    let why = why.map(|why| truncate(why, MAX_ON_WHY));
    let changed = conn.execute(
        "UPDATE harness_on SET refused = ?3 WHERE host = ?1 AND entry = ?2 AND refused IS NOT ?3",
        params![host, id, why],
    )?;
    Ok(changed > 0)
}

/// How the entries in `sight` stand on the machines, by entry, then host.
///
/// # Errors
///
/// The database's own.
pub fn machines(conn: &Connection, sight: &Sight) -> Result<Vec<OnMachine>> {
    let mut stmt = conn.prepare_cached(
        "SELECT o.host, o.entry, o.version, o.state, o.why, o.at, e.kind, e.scope, e.workspace,
            o.refused
            FROM harness_on o JOIN harness_entries e ON e.id = o.entry
            WHERE e.removed_at IS NULL ORDER BY o.entry, o.host",
    )?;
    let rows = stmt.query_map([], |row| {
        let state = known(
            "state on a machine",
            &row.get::<_, String>(3)?,
            OnState::parse,
        );
        let (Some(state), Some((_, scope))) = (state, place_of(row, 6)?) else {
            return Ok(None);
        };
        let on = OnMachine {
            host: row.get(0)?,
            entry: row.get(1)?,
            version: row.get(2)?,
            state,
            why: match row.get::<_, Option<String>>(9)? {
                Some(refused) => Some(format!(
                    "It was changed there, and the hub cannot keep the change as a draft: \
                        {refused}. It stays on that machine as it is"
                )),
                None => row.get(4)?,
            },
            at: row.get(5)?,
        };
        Ok(Some((scope, on)))
    })?;
    let mut all = Vec::new();
    for row in rows {
        if let Some((scope, on)) = row?
            && scope.seen_by(sight)
        {
            all.push(on);
        }
    }
    Ok(all)
}

/// The entries ccdash wrote on `host`: what a session there finds on disk
/// and is not to edit.
///
/// # Errors
///
/// The database's own.
pub fn written_on(conn: &Connection, host: &str) -> Result<Vec<(Kind, Scope, String)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT e.kind, e.scope, e.workspace, e.name FROM harness_on o
            JOIN harness_entries e ON e.id = o.entry
            WHERE o.host = ?1 AND o.version IS NOT NULL AND e.removed_at IS NULL
            ORDER BY e.scope DESC, e.kind, e.name",
    )?;
    let rows = stmt.query_map([host], |row| {
        Ok((place_of(row, 0)?, row.get::<_, String>(3)?))
    })?;
    let mut all = Vec::new();
    for row in rows {
        if let (Some((kind, scope)), name) = row? {
            all.push((kind, scope, name));
        }
    }
    Ok(all)
}

/// Takes away what `host` said: the machine is forgotten.
///
/// # Errors
///
/// The database's own.
pub fn forget(conn: &Connection, host: &str) -> Result<()> {
    conn.execute("DELETE FROM harness_on WHERE host = ?1", [host])?;
    Ok(())
}

/// The drafts of sessions and machines that wait, the oldest first.
///
/// # Errors
///
/// The database's own.
pub fn proposed(conn: &Connection) -> Result<Vec<Proposed>> {
    let mut all: Vec<Proposed> = entries(conn, None, false)?
        .into_iter()
        .flat_map(|entry| {
            let Entry {
                id,
                kind,
                scope,
                name,
                drafts,
                ..
            } = entry;
            let from_outside = |draft: &Version| {
                matches!(draft.origin.kind, OriginKind::Session | OriginKind::Machine)
            };
            drafts
                .into_iter()
                .filter(from_outside)
                .map(move |draft| Proposed {
                    entry: id,
                    kind,
                    scope: scope.clone(),
                    name: name.clone(),
                    version: draft.version,
                    origin: draft.origin,
                    note: draft.note,
                    at: draft.created_at,
                })
        })
        .collect();
    all.sort_by_key(|one| (one.at, one.entry, one.version));
    Ok(all)
}

/// Whether one more draft from outside the panel is one too many, on the
/// entry `id` or altogether; `replacing` is one that goes for it.
fn full(conn: &Connection, id: Option<i64>, replacing: bool) -> Result<Result<(), Refused>> {
    let (all, here): (u32, u32) = conn.query_row(
        "SELECT count(*), coalesce(sum(entry = ?1), 0) FROM harness_versions
            WHERE state = 'draft' AND origin IN ('session', 'machine')",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if !replacing && (all >= MAX_PROPOSED || here >= MAX_PROPOSED_ON_ONE) {
        return Ok(Err(Refused::Conflict(
            "too many proposals wait for the owner: some have to be published or rejected first"
                .into(),
        )));
    }
    Ok(Ok(()))
}

/// Takes the draft `old` of the entry `id` away for `new`, which its maker
/// made in its place. The number `old` is given to no other version, so
/// whoever still looks at it publishes nothing else under it; the log's
/// line of it goes on as the line of `new`.
pub(super) fn supersede(conn: &Connection, id: i64, old: u32, new: u32) -> Result<()> {
    conn.execute(
        "DELETE FROM harness_log WHERE entry = ?1 AND version = ?2 AND what = 'draft'",
        params![id, new],
    )?;
    conn.execute(
        "UPDATE harness_log SET version = ?3, at = (SELECT created_at FROM harness_versions
            WHERE entry = ?1 AND version = ?3) WHERE entry = ?1 AND version = ?2",
        params![id, old, new],
    )?;
    conn.execute(
        "UPDATE harness_log SET from_version = ?3 WHERE entry = ?1 AND from_version = ?2",
        params![id, old, new],
    )?;
    conn.execute(
        "DELETE FROM harness_files WHERE entry = ?1 AND version = ?2",
        params![id, old],
    )?;
    conn.execute(
        "DELETE FROM harness_versions WHERE entry = ?1 AND version = ?2 AND state = 'draft'",
        params![id, old],
    )?;
    super::found::drop_unheld(conn)
}

/// Adds `made` as a draft of the entry `id`, in the place of the one its
/// maker has waiting there.
fn add_for(
    conn: &Connection,
    entry: &Entry,
    made: &Draft,
    now: i64,
) -> Result<Result<Written, Refused>> {
    let own = entry
        .drafts
        .iter()
        .find(|draft| draft.origin.same(&made.origin))
        .map(|draft| draft.version);
    if let Err(refused) = full(conn, Some(entry.id), own.is_some())? {
        return Ok(Err(refused));
    }
    // NOTE: the one it replaces is still there while the new one is added
    let bounds = Bounds {
        drafts: Bounds::HUB.drafts + usize::from(own.is_some()),
        ..Bounds::HUB
    };
    let sight = Sight::everything();
    let new = match draft(conn, entry.id, made, &bounds, &sight, now)? {
        Ok(new) => new,
        Err(refused) => return Ok(Err(refused)),
    };
    let Some(own) = own else {
        return Ok(Ok(new));
    };
    supersede(conn, entry.id, own, new.version.version)?;
    let warnings = new.warnings;
    Ok(Ok(written(conn, entry.id, new.version.version, warnings)?))
}

/// Makes a draft of what `host` has in the place of files ccdash wrote
/// there. None where it says nothing new: the published version reads so,
/// a draft with it waits (also one it was merged into), or the owner
/// turned it down.
///
/// # Errors
///
/// As a refusal: no such entry for a machine with `workspaces`
/// ([`Refused::Missing`]), files that break a rule
/// ([`Refused::Invalid`]), more waiting than the hub keeps
/// ([`Refused::Conflict`]). As an error: the database's own.
pub fn changed(
    conn: &Connection,
    host: &str,
    workspaces: &[String],
    body: Body,
    now: i64,
) -> Result<Result<Option<Written>, Refused>> {
    let tx = nested::begin(conn)?;
    let Some(entry) = entries(&tx, Some(body.id), true)?
        .pop()
        .filter(|entry| entry.removed_at.is_none() && entry.scope.reaches(workspaces))
    else {
        return Ok(Err(Refused::no_entry()));
    };
    // NOTE: a hub that is behind its machines (a backup) has no such version
    let ever: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM harness_versions WHERE entry = ?1 AND version = ?2
            AND state IN ('published', 'replaced'))",
        params![entry.id, body.version],
        |row| row.get(0),
    )?;
    let base = if ever {
        Some(body.version)
    } else {
        published(&tx, entry.id)?
    };
    let files = match body.read(entry.kind) {
        Ok(files) => files,
        Err(why) => return Ok(Err(Refused::Invalid(why))),
    };
    let tree = tree_of(&files);
    let known = entry.published.iter().chain(&entry.drafts);
    for version in known.map(|version| version.version) {
        let files = files_of(&tx, entry.id, version)?;
        if super::tree(files.iter().map(|f| (f.path.as_str(), f.digest.as_str()))) == tree {
            return Ok(Ok(None));
        }
    }
    let merged = merging::trees(&tx, entry.id)?;
    let waits = |(state, _, of): &(State, _, String)| *state == State::Draft && *of == tree;
    if merged.iter().any(waits) || refused(&tx, entry.id)?.contains(&tree) {
        return Ok(Ok(None));
    }
    let made = Draft {
        base,
        files,
        note: format!("changed on {host}"),
        origin: Origin::new(OriginKind::Machine, host),
    };
    let written = match add_for(&tx, &entry, &made, now)? {
        Ok(written) => written,
        Err(refused) => return Ok(Err(refused)),
    };
    tx.commit()?;
    Ok(Ok(Some(written)))
}

/// Makes a draft of what the session `session` of `workspace` proposes: a
/// new entry, or a change to one. A change is made to the session's own
/// draft where one waits, else to the published version. A draft of its own
/// that is behind the published version is withdrawn for it, which the
/// answer's warnings say.
///
/// # Errors
///
/// As a refusal: an entry that was removed or is not there to be changed,
/// or a change that does not fit ([`Proposal::apply`]), files that break a
/// rule, more waiting than the hub keeps. As an error: the database's own.
pub fn propose(
    conn: &Connection,
    session: &str,
    workspace: &str,
    proposal: &Proposal,
    now: i64,
) -> Result<Result<Written, Refused>> {
    let tx = nested::begin(conn)?;
    let scope = if proposal.everywhere {
        Scope::Everywhere
    } else {
        Scope::workspace(workspace)
    };
    let id: Option<i64> = tx
        .query_row(
            "SELECT id FROM harness_entries
                WHERE kind = ?1 AND scope = ?2 AND workspace = ?3 AND name = ?4",
            params![
                proposal.kind.name(),
                scope.name(),
                scope.of_workspace().unwrap_or_default(),
                proposal.name
            ],
            |row| row.get(0),
        )
        .optional()?;
    let entry = match id {
        Some(id) => entries(&tx, Some(id), true)?.pop(),
        None => None,
    };
    let origin = Origin::new(OriginKind::Session, session);
    let place = match &scope {
        Scope::Everywhere => "for everywhere".to_owned(),
        Scope::Workspace { workspace } => format!("in {workspace}"),
    };
    let what = match proposal.kind {
        Kind::Instruction => "instruction",
        Kind::Skill => "skill",
    };
    let name = &proposal.name;
    let Some(entry) = entry else {
        if !proposal.edits.is_empty() || !proposal.remove.is_empty() {
            return Ok(Err(Refused::Missing(format!(
                "ccdash keeps no {what} `{name}` {place}, so there is nothing to change: \
                a new one is proposed whole, with `files`"
            ))));
        }
        let files = match proposal.apply(&[]) {
            Ok(files) => files,
            Err(why) => return Ok(Err(Refused::Invalid(why))),
        };
        if let Err(refused) = full(&tx, None, false)? {
            return Ok(Err(refused));
        }
        let new = NewEntry {
            kind: proposal.kind,
            scope,
            name: name.clone(),
            files,
            note: proposal.why.clone(),
            origin,
        };
        let sight = Sight::everything();
        let made = create(&tx, &new, &Bounds::HUB, &sight, now)?;
        if made.is_ok() {
            tx.commit()?;
        }
        return Ok(made);
    };
    if entry.removed_at.is_some() {
        return Ok(Err(Refused::Conflict(format!(
            "the owner removed the {what} `{name}` {place}: ask them before you propose it again"
        ))));
    }
    let now_there = published(&tx, entry.id)?;
    let mut own = entry.drafts.iter().find(|draft| draft.origin.same(&origin));
    // NOTE: one that is behind could not be merged with what was published since: the session
    // starts again from what its machine has now, and that one stays in the history
    let given_up = own.filter(|own| now_there.is_some() && own.base != now_there);
    if given_up.is_some() {
        own = None;
    }
    // NOTE: without either, only drafts of others wait: a change to the newest of them
    let from = own.or(entry.published.as_ref()).or(entry.drafts.first());
    let base = match own {
        Some(own) => own.base,
        None => now_there,
    };
    let files: Vec<File> = match from {
        Some(from) => files_of(&tx, entry.id, from.version)?
            .into_iter()
            .map(Kept::file)
            .collect(),
        None => Vec::new(),
    };
    let files = match proposal.apply(&files) {
        Ok(files) => files,
        Err(why) => return Ok(Err(Refused::Invalid(why))),
    };
    let made = Draft {
        base,
        files,
        note: proposal.why.clone(),
        origin,
    };
    let Some(old) = given_up else {
        let made = add_for(&tx, &entry, &made, now)?;
        if made.is_ok() {
            tx.commit()?;
        }
        return Ok(made);
    };
    let nothing_new = merging::behind(&tx, &entry)?
        .iter()
        .any(|why| why.version == old.version && why.nothing_new);
    decide(
        &tx,
        entry.id,
        old.version,
        State::Withdrawn,
        &made.origin,
        now,
    )?;
    let event = Event::new(What::Withdrawn, Some(old.version), &made.origin, now);
    log(&tx, entry.id, &event)?;
    let mut entry = entry.clone();
    entry.drafts.retain(|draft| draft.version != old.version);
    let mut written = match add_for(&tx, &entry, &made, now)? {
        Ok(written) => written,
        Err(refused) => return Ok(Err(refused)),
    };
    if !nothing_new {
        written.warnings.push(format!(
            "your version {} waited, and could not be merged with version {} that was published \
            since: it is withdrawn, and what it changed is NOT in this one. If it is still wanted, \
            propose it again on what the file says now",
            old.version,
            now_there.unwrap_or_default()
        ));
    }
    tx.commit()?;
    Ok(Ok(written))
}

#[cfg(test)]
mod tests;
