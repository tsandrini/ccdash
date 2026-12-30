//! What travels between the machines: the owner's configuration, the units
//! (repositories, plain directories and worktrees under the workspace
//! root) with how each stands, each machine's last snapshot of one, what
//! the machines see on their disks, and the worktrees removed on one of
//! them that another still holds.
//!
//! A unit is told by its path, which is the same on every machine: what
//! outlives its row (a snapshot's ref, what a machine sees) goes by the
//! path as well.

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;

use super::{
    NewDir, Removal, SeenUnit, UnitKind, UnitOverride, WorkspaceConfig, WorkspaceSetup, conflicts,
    traffic, units::worktree_of, valid_unit,
};
use crate::{
    actors::{Actor, ActorRecord},
    db::{Id, Json, Metadata, record::insert},
    hub::machines::{self, MachineRecord},
    nested, record, text_enum,
};

record! {
    /// The configuration, once the owner changed one.
    #[derive(Debug, Clone)]
    pub struct ConfigRecord in "workspace_config" [id] {
        /// Always 1.
        pub id: Id<ConfigRecord>,
        pub config: Json<WorkspaceConfig>,
        /// Counts the writes.
        pub version: i64,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

text_enum! {
    /// How a unit stands on the hub.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Standing {
        /// It travels, where the configuration selects it.
        Included = "included",
        /// Too big to be taken in without the owner's word.
        Waiting = "waiting",
        /// The owner left it out.
        Ignored = "ignored",
        /// A machine says that it cannot travel.
        Unsyncable = "unsyncable",
        /// A worktree removed on a machine, while another has a copy.
        Removed = "removed",
    }
}

record! {
    /// A unit the hub decided about, told by its path.
    #[derive(Debug, Clone)]
    pub struct UnitRecord in "workspace_units" [id] {
        pub id: Id<UnitRecord>,
        /// Relative to the workspace root, with `/`.
        pub path: String,
        pub kind: UnitKind,
        pub state: Standing,
        pub size: i64,
        /// Counts the pushes.
        pub version: i64,
        pub created_at: i64,
        pub updated_at: i64,
        pub removed_at: Option<i64>,
        /// The machine it was removed on.
        pub removed_by_id: Option<Id<ActorRecord>>,
        pub metadata: Metadata,
    }
}

record! {
    /// A machine that still has a copy of a removed worktree.
    #[derive(Debug, Clone)]
    pub struct HolderRecord in "workspace_holders" [id] {
        pub id: Id<HolderRecord>,
        pub unit_id: Id<UnitRecord>,
        pub machine_id: Id<MachineRecord>,
        /// Why it keeps it; none until it answered.
        pub why: Option<String>,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

record! {
    /// A machine's last snapshot of a unit: `refs/sync/<host>` of the
    /// unit's repository, which is what counts.
    #[derive(Debug, Clone)]
    pub struct RefRecord in "workspace_refs" [id] {
        pub id: Id<RefRecord>,
        /// The unit's path.
        pub unit: String,
        pub machine_id: Id<MachineRecord>,
        pub commit_sha: String,
        pub created_at: i64,
        pub updated_at: i64,
    }
}

record! {
    /// A directory a machine last reported, whether it travels or not.
    #[derive(Debug, Clone)]
    pub struct SeenRecord in "workspace_seen" [id] {
        pub id: Id<SeenRecord>,
        pub machine_id: Id<MachineRecord>,
        /// Its path, as a unit's.
        pub unit: String,
        pub kind: UnitKind,
        pub size: i64,
        /// The bytes of what is left out there, by the directory's name.
        pub excluded: Option<Json<BTreeMap<String, u64>>>,
        /// Why it cannot travel.
        pub unsyncable: Option<String>,
        pub at: i64,
    }
}

/// What travels through this hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Travels {
    /// Repositories and plain directories (`workspace.enable`).
    pub units: bool,
    /// Worktrees, as units of their own (`worktrees.sync`); without
    /// `units` they are all that does.
    pub worktrees: bool,
}

#[cfg(any(test, feature = "testing"))]
impl Travels {
    /// The workspace sync without worktrees.
    pub const UNITS: Self = Self {
        units: true,
        worktrees: false,
    };
    /// The workspace sync with worktrees.
    pub const BOTH: Self = Self {
        units: true,
        worktrees: true,
    };
    /// Worktrees alone.
    pub const WORKTREES: Self = Self {
        units: false,
        worktrees: true,
    };
}

/// A unit as the hub has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitRow {
    pub unit: String,
    pub kind: UnitKind,
    pub state: Standing,
    pub size: u64,
    pub version: i64,
    pub at: i64,
}

/// The configuration and its version; the defaults (version 0) before
/// the first write.
///
/// # Errors
///
/// The database's own.
pub fn load_config(conn: &Connection) -> Result<(WorkspaceConfig, i64)> {
    let kept = conn
        .prepare_cached("SELECT config, version FROM workspace_config")?
        .query_row([], |r| {
            Ok((r.get::<_, Json<WorkspaceConfig>>(0)?.0, r.get(1)?))
        })
        .optional()?;
    Ok(kept.unwrap_or_default())
}

/// Stores the configuration; the new version.
///
/// # Errors
///
/// The database's own.
pub fn save_config(conn: &Connection, config: &WorkspaceConfig, now: i64) -> Result<i64> {
    Ok(conn.query_row(
        "INSERT INTO workspace_config (id, config, version, created_at, updated_at)
            VALUES (1, ?1, 1, ?2, ?2)
            ON CONFLICT (id) DO UPDATE SET config = excluded.config, version = version + 1,
                updated_at = excluded.updated_at
            RETURNING version",
        params![Json(config), now],
        |r| r.get(0),
    )?)
}

/// Every unit, by its path.
///
/// # Errors
///
/// The database's own.
pub fn units(conn: &Connection) -> Result<Vec<UnitRow>> {
    Ok(conn
        .prepare_cached(
            "SELECT path, kind, state, size, version, updated_at FROM workspace_units ORDER BY path",
        )?
        .query_map([], |r| {
            Ok(UnitRow {
                unit: r.get(0)?,
                kind: r.get(1)?,
                state: r.get(2)?,
                size: r.get::<_, i64>(3)?.try_into().unwrap_or(0),
                version: r.get(4)?,
                at: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Has the unit stand as `state` (none that is removed: [`left`] does
/// that), made where there is none; its size stays when none is given.
///
/// # Errors
///
/// The database's own.
pub fn put_unit(
    conn: &Connection,
    unit: &str,
    kind: UnitKind,
    state: Standing,
    size: Option<u64>,
    now: i64,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO workspace_units (path, kind, state, size, created_at, updated_at)
            VALUES (?1, ?2, ?3, COALESCE(?4, 0), ?5, ?5)
            ON CONFLICT (path) DO UPDATE SET kind = excluded.kind, state = excluded.state,
                size = COALESCE(?4, size), updated_at = excluded.updated_at,
                removed_at = NULL, removed_by_id = NULL",
    )?
    .execute(params![
        unit,
        kind,
        state,
        size.map(|s| i64::try_from(s).unwrap_or(0)),
        now
    ])?;
    Ok(())
}

/// The setup collectors run on: the configuration and the units that
/// travel (included, and the globs still select them).
///
/// # Errors
///
/// The database's own.
pub fn current(conn: &Connection) -> Result<WorkspaceSetup> {
    let (config, version) = load_config(conn)?;
    let units: BTreeMap<String, UnitKind> = units(conn)?
        .into_iter()
        .filter(|u| u.state == Standing::Included && config.selects(&u.unit))
        .map(|u| (u.unit, u.kind))
        .collect();
    // NOTE: the unit set changes with rows, not only with config writes
    let rows: i64 = conn.query_row(
        "SELECT COALESCE(SUM(version), 0) + COUNT(*) FROM workspace_units",
        [],
        |r| r.get(0),
    )?;
    Ok(WorkspaceSetup {
        version: version * 1_000_000 + rows,
        config,
        units,
        removed: removed(conn)?,
    })
}

/// The worktrees removed on one machine that another still holds a copy
/// of: who removed each and when, and the machines that hold one.
///
/// # Errors
///
/// The database's own.
pub fn removed(conn: &Connection) -> Result<BTreeMap<String, Removal>> {
    let mut out: BTreeMap<String, Removal> = conn
        .prepare_cached(
            "SELECT u.path, COALESCE(a.name, ''), u.removed_at FROM workspace_units u
                LEFT JOIN actors_named a ON a.id = u.removed_by_id WHERE u.state = 'removed'",
        )?
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                Removal {
                    by: r.get(1)?,
                    at: r.get(2)?,
                    holders: BTreeMap::new(),
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let mut stmt = conn.prepare_cached(
        "SELECT u.path, m.name, h.why FROM workspace_holders h
            JOIN workspace_units u ON u.id = h.unit_id JOIN machines m ON m.id = h.machine_id",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        if let Some(removal) = out.get_mut(&r.get::<_, String>(0)?) {
            removal.holders.insert(r.get(1)?, r.get(2)?);
        }
    }
    Ok(out)
}

/// What a machine says of a worktree unit that is going.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Leaving {
    /// Nothing of it is there: it was removed there, or its copy went.
    Gone,
    /// Its copy there stays, with why.
    Kept(String),
}

/// What `left` came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Left {
    /// The setup differs: a worktree was marked removed, or one of the
    /// machines holding a copy answered.
    pub changed: bool,
    /// Worktrees no machine holds any more: their rows are gone, their
    /// repositories are to go (`Repos::discard`).
    pub purged: Vec<String>,
}

/// Takes what `host` reports of worktrees that are going. One it says is
/// gone there while it travels is marked removed, by that host: it leaves
/// the setup, and every other machine of the hub with a chain in its
/// repository, or with a worktree at its place it offers, holds a copy
/// until it answers. Of one removed already, a host that says gone no
/// longer holds it and one that keeps its copy is noted with why. A
/// removed worktree nobody holds is forgotten.
///
/// # Errors
///
/// The database's own.
pub fn left(
    conn: &Connection,
    host: &str,
    reports: &[(String, Leaving)],
    now: i64,
) -> Result<Left> {
    let tx = nested::begin(conn)?;
    let machine = machines::reserve(&tx, host, now)?;
    let mut out = Left::default();
    for (path, said) in reports {
        if !valid_unit(path) || worktree_of(path).is_none() {
            continue;
        }
        let found: Option<(Id<UnitRecord>, Standing)> = tx
            .prepare_cached(
                "SELECT id, state FROM workspace_units WHERE path = ?1 AND kind = 'worktree'",
            )?
            .query_row([path], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        match (found, said) {
            (Some((unit, Standing::Included)), Leaving::Gone) => {
                tx.execute(
                    "UPDATE workspace_units SET state = 'removed', removed_by_id = ?2,
                            removed_at = ?3, updated_at = ?3 WHERE id = ?1",
                    params![unit, Actor::Machine(host.to_owned()).id(&tx, now)?, now],
                )?;
                // NOTE: a forgotten machine never answers: its chain is no copy
                tx.execute(
                    "INSERT INTO workspace_holders (unit_id, machine_id, created_at, updated_at)
                        SELECT ?1, m.id, ?4, ?4 FROM machines m
                            WHERE m.removed_at IS NULL AND m.id <> ?3 AND m.id IN (
                                SELECT machine_id FROM workspace_refs WHERE unit = ?2
                                UNION SELECT machine_id FROM workspace_seen
                                    WHERE unit = ?2 AND kind = 'worktree' AND unsyncable IS NULL)",
                    params![unit, path, machine, now],
                )?;
                out.changed = true;
            }
            (Some((unit, Standing::Removed)), Leaving::Gone) => {
                out.changed |= tx.execute(
                    "DELETE FROM workspace_holders WHERE unit_id = ?1 AND machine_id = ?2",
                    params![unit, machine],
                )? > 0;
            }
            (Some((unit, Standing::Removed)), Leaving::Kept(why)) => {
                out.changed |= tx.execute(
                    "INSERT INTO workspace_holders (unit_id, machine_id, why, created_at, updated_at)
                        VALUES (?1, ?2, ?3, ?4, ?4)
                        ON CONFLICT (unit_id, machine_id) DO UPDATE
                            SET why = excluded.why, updated_at = excluded.updated_at
                            WHERE why IS NOT excluded.why",
                    params![unit, machine, why, now],
                )? > 0;
            }
            _ => {}
        }
    }
    out.purged = forget_unheld(&tx, now)?;
    tx.commit()?;
    Ok(out)
}

/// What the paths of the units of `unit`'s worktrees begin with.
pub(super) fn worktrees_of(unit: &str) -> String {
    format!("{unit}/.claude/worktrees/")
}

/// Forgets the unit of a project removed everywhere, its worktrees' units
/// with it: their rows, refs, reports and open conflicts. The unit's
/// override (excluded) stays, so a copy left on a machine never travels.
///
/// # Errors
///
/// A path that is no project's unit, or the database's own.
pub fn forget_unit(conn: &Connection, unit: &str, now: i64) -> Result<()> {
    if !valid_unit(unit) || worktree_of(unit).is_some() {
        bail!("{unit} is no project's unit");
    }
    let tx = nested::begin(conn)?;
    let under = worktrees_of(unit);
    for (table, path) in [
        ("workspace_units", "path"),
        ("workspace_refs", "unit"),
        ("workspace_seen", "unit"),
    ] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE {path} = ?1 OR substr({path}, 1, length(?2)) = ?2"),
            params![unit, under],
        )?;
    }
    conflicts::settle(&tx, unit, "the project was removed", now)?;
    tx.commit()?;
    Ok(())
}

/// Forgets the removed worktrees no machine holds a copy of: their rows,
/// their refs, their open conflicts. Returns them.
fn forget_unheld(conn: &Connection, now: i64) -> Result<Vec<String>> {
    let unheld: Vec<String> = conn
        .prepare_cached(
            "SELECT path FROM workspace_units WHERE state = 'removed'
                AND id NOT IN (SELECT unit_id FROM workspace_holders) ORDER BY path",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for unit in &unheld {
        conn.execute("DELETE FROM workspace_units WHERE path = ?1", [unit])?;
        conn.execute("DELETE FROM workspace_refs WHERE unit = ?1", [unit])?;
        conflicts::settle(conn, unit, "the worktree was removed", now)?;
    }
    Ok(unheld)
}

/// Takes away what a machine that is forgotten was seen to have: it is in
/// no list of who has a directory any more
/// ([`machines::forget`](crate::hub::machines::forget)).
///
/// # Errors
///
/// The database's own.
pub fn forget_seen(conn: &Connection, machine: Id<MachineRecord>) -> Result<()> {
    conn.execute(
        "DELETE FROM workspace_seen WHERE machine_id = ?1",
        [machine],
    )?;
    Ok(())
}

/// `host` no longer holds a copy of any removed worktree (the machine
/// was forgotten): as [`left`] for each, with what that came to.
///
/// # Errors
///
/// The database's own.
pub fn forget_holder(conn: &Connection, host: &str, now: i64) -> Result<Left> {
    let tx = nested::begin(conn)?;
    let changed = tx.execute(
        "DELETE FROM workspace_holders WHERE machine_id = ?1",
        [machines::id_of(&tx, host)?],
    )? > 0;
    let purged = forget_unheld(&tx, now)?;
    tx.commit()?;
    Ok(Left { changed, purged })
}

/// Records what `host` sees at unit depth and decides about the new
/// directories: a selected one under the bundle's threshold is included,
/// a bigger one waits. Returns whether the included set changed.
///
/// A worktree a machine offers (no `unsyncable` on it) is decided the
/// same way where worktrees travel, and anew when its row dates from
/// before they did; a machine that does not sync worktrees says so of
/// each, which leaves the unit to the machines that do. Where worktrees
/// alone travel nothing else is recorded. A removed worktree stays
/// removed whatever is seen at its place, while a machine holds a copy of
/// it; and a worktree's row that no machine sees and nothing was pushed
/// for is dropped (one made and taken away before its first snapshot).
///
/// # Errors
///
/// The database's own.
pub fn seen(
    conn: &Connection,
    host: &str,
    list: &[SeenUnit],
    now: i64,
    travels: Travels,
) -> Result<bool> {
    let worktrees = travels.worktrees;
    let (config, _) = load_config(conn)?;
    let tx = nested::begin(conn)?;
    let machine = machines::reserve(&tx, host, now)?;
    let mut changed = false;
    tx.execute(
        "DELETE FROM workspace_seen WHERE machine_id = ?1",
        [machine],
    )?;
    for s in list {
        if !valid_unit(&s.unit) {
            continue;
        }
        let worktree = s.kind == UnitKind::Worktree;
        if (worktree && worktree_of(&s.unit).is_none()) || (!worktree && !travels.units) {
            continue;
        }
        let offered = worktree && s.unsyncable.is_none();
        let unsyncable = match &s.unsyncable {
            None if offered && !worktrees => Some("worktree sync is off on the hub".to_owned()),
            other => other.clone(),
        };
        let row: Option<(Standing, UnitKind)> = tx
            .prepare_cached("SELECT state, kind FROM workspace_units WHERE path = ?1")?
            .query_row([&s.unit], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let state = row.map(|(state, _)| state);
        let travels = matches!(
            row,
            Some((Standing::Included | Standing::Waiting, UnitKind::Worktree))
        );
        let cannot = unsyncable.is_some();
        let seen = SeenRecord {
            id: Id::NEW,
            machine_id: machine,
            unit: s.unit.clone(),
            kind: s.kind,
            size: i64::try_from(s.size).unwrap_or(0),
            excluded: (!s.excluded.is_empty()).then(|| Json(s.excluded.clone())),
            unsyncable,
            at: now,
        };
        insert(&tx, &seen)?;
        // NOTE: its name is held by the copies that are left (`left`)
        if state == Some(Standing::Removed) {
            continue;
        }
        if cannot {
            // NOTE: a worktree other machines sync stays theirs
            if worktree && travels && worktrees {
                continue;
            }
            // NOTE: never a unit; one that travelled leaves the setup
            if state != Some(Standing::Unsyncable) {
                put_unit(
                    &tx,
                    &s.unit,
                    s.kind,
                    Standing::Unsyncable,
                    Some(s.size),
                    now,
                )?;
                changed |= state == Some(Standing::Included);
            }
            continue;
        }
        // NOTE: an offered worktree is decided anew unless it travels
        // already or the owner ignored it
        let decided = if worktree {
            travels || state == Some(Standing::Ignored)
        } else {
            state.is_some()
        };
        if decided || !config.selects(&s.unit) {
            continue;
        }
        let state = if s.size <= config.auto_include_bytes(WorkspaceConfig::bundle_of(&s.unit)) {
            changed = true;
            Standing::Included
        } else {
            Standing::Waiting
        };
        put_unit(&tx, &s.unit, s.kind, state, Some(s.size), now)?;
    }
    let orphans: Vec<(Id<UnitRecord>, Standing)> = tx
        .prepare_cached(
            "SELECT id, state FROM workspace_units
                WHERE kind = 'worktree' AND state IN ('included', 'waiting', 'unsyncable')
                    AND path NOT IN (SELECT unit FROM workspace_seen)
                    AND path NOT IN (SELECT unit FROM workspace_refs)",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (unit, state) in orphans {
        tx.execute("DELETE FROM workspace_units WHERE id = ?1", [unit])?;
        changed |= state == Standing::Included;
    }
    tx.commit()?;
    Ok(changed)
}

/// Directories at unit depth the hub has not included: waiting ones,
/// ignored ones, and the ones the globs leave out.
///
/// # Errors
///
/// The database's own.
pub fn new_dirs(conn: &Connection, config: &WorkspaceConfig) -> Result<Vec<NewDir>> {
    let mut by_unit: BTreeMap<String, NewDir> = BTreeMap::new();
    let mut stmt = conn.prepare_cached(
        "SELECT m.name, s.unit, s.kind, s.size, s.at, u.state, s.unsyncable, a.name
            FROM workspace_seen s JOIN machines m ON m.id = s.machine_id
            LEFT JOIN workspace_units u ON u.path = s.unit
            LEFT JOIN actors_named a ON a.id = u.removed_by_id ORDER BY s.unit, m.name",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        let host: String = r.get(0)?;
        let unit: String = r.get(1)?;
        let state: Option<Standing> = r.get(5)?;
        let mut reason: Option<String> = r.get(6)?;
        if state == Some(Standing::Removed) && reason.is_none() {
            // NOTE: a worktree made anew at the place of one still held elsewhere
            let by: Option<String> = r.get(7)?;
            reason = Some(format!(
                "removed on {}: the copy another machine keeps holds its name",
                by.unwrap_or_default()
            ));
        }
        let state = match state {
            Some(Standing::Included) if config.selects(&unit) => continue,
            Some(Standing::Included) => "excluded".to_owned(),
            Some(other) => other.name().to_owned(),
            None if reason.is_some() => "unsyncable".to_owned(),
            None if config.selects(&unit) => "waiting".to_owned(),
            None => "excluded".to_owned(),
        };
        let (kind, at) = (r.get(2)?, r.get(4)?);
        let entry = by_unit.entry(unit.clone()).or_insert_with(|| NewDir {
            unit,
            kind,
            size: 0,
            hosts: Vec::new(),
            state,
            at,
            reason: None,
        });
        if entry.reason.is_none() {
            entry.reason = reason;
        }
        entry.size = entry.size.max(r.get::<_, i64>(3)?.try_into().unwrap_or(0));
        entry.hosts.push(host);
    }
    Ok(by_unit.into_values().collect())
}

/// What kind of unit the machines see at `unit`; a repository where none
/// does.
fn kind_seen(conn: &Connection, unit: &str) -> Result<UnitKind> {
    Ok(conn
        .prepare_cached("SELECT kind FROM workspace_seen WHERE unit = ?1 LIMIT 1")?
        .query_row([unit], |r| r.get(0))
        .optional()?
        .unwrap_or_default())
}

/// The owner's word on a unit. One the hub never saw gets a row, and a
/// removed worktree is no longer one: the copies that are left are the
/// unit's again (included) or plain worktrees (ignored).
fn set_standing(conn: &Connection, unit: &str, state: Standing, now: i64) -> Result<()> {
    put_unit(conn, unit, kind_seen(conn, unit)?, state, None, now)?;
    conn.execute(
        "DELETE FROM workspace_holders
            WHERE unit_id = (SELECT id FROM workspace_units WHERE path = ?1)",
        [unit],
    )?;
    Ok(())
}

/// Records the refs of a unit after a push: `host` → commit for every
/// `refs/sync/<host>`; the hosts whose ref moved, and the unit's version.
///
/// # Errors
///
/// The database's own.
pub fn set_refs(
    conn: &Connection,
    unit: &str,
    refs: &BTreeMap<String, String>,
    pusher: &str,
    bytes: u64,
    now: i64,
) -> Result<(Vec<String>, i64)> {
    let tx = nested::begin(conn)?;
    let mut moved = Vec::new();
    for (host, sha) in refs {
        let changed = tx
            .prepare_cached(
                "INSERT INTO workspace_refs (unit, machine_id, commit_sha, created_at, updated_at)
                    VALUES (?1, ?2, ?3, ?4, ?4)
                    ON CONFLICT (unit, machine_id) DO UPDATE
                        SET commit_sha = excluded.commit_sha, updated_at = excluded.updated_at
                        WHERE commit_sha <> excluded.commit_sha",
            )?
            .execute(params![unit, machines::reserve(&tx, host, now)?, sha, now])?;
        if changed > 0 {
            moved.push(host.clone());
        }
    }
    let kept: Vec<(i64, String)> = tx
        .prepare_cached(
            "SELECT r.id, m.name FROM workspace_refs r JOIN machines m ON m.id = r.machine_id
                WHERE r.unit = ?1",
        )?
        .query_map([unit], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, _) in kept.iter().filter(|(_, host)| !refs.contains_key(host)) {
        tx.execute("DELETE FROM workspace_refs WHERE id = ?1", [id])?;
    }
    let version: i64 = tx
        .prepare_cached(
            "INSERT INTO workspace_units (path, kind, state, version, created_at, updated_at)
                VALUES (?1, ?2, 'included', 1, ?3, ?3)
                ON CONFLICT (path) DO UPDATE SET version = version + 1, updated_at = excluded.updated_at
                RETURNING version",
        )?
        .query_row(params![unit, kind_seen(&tx, unit)?, now], |r| r.get(0))?;
    if !moved.is_empty() {
        traffic::add_push(&tx, unit, pusher, moved.len() > 1, bytes, now)?;
    }
    tx.commit()?;
    Ok((moved, version))
}

/// Every unit's `refs/sync/<host>` as the hub last recorded them.
///
/// # Errors
///
/// The database's own.
pub fn refs(conn: &Connection) -> Result<BTreeMap<String, BTreeMap<String, String>>> {
    let mut out: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut stmt = conn.prepare_cached(
        "SELECT r.unit, m.name, r.commit_sha FROM workspace_refs r JOIN machines m ON m.id = r.machine_id",
    )?;
    let mut rows = stmt.query([])?;
    while let Some(r) = rows.next()? {
        out.entry(r.get(0)?)
            .or_default()
            .insert(r.get(1)?, r.get(2)?);
    }
    Ok(out)
}

/// The machines that report directories or pushed a snapshot, by name:
/// one that was forgotten is none of them.
///
/// # Errors
///
/// The database's own.
pub fn hosts(conn: &Connection) -> Result<Vec<String>> {
    Ok(conn
        .prepare_cached(
            "SELECT name FROM machines WHERE removed_at IS NULL AND id IN (
                SELECT machine_id FROM workspace_seen UNION SELECT machine_id FROM workspace_refs)
                ORDER BY name",
        )?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// The panel's unit op body.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnitOp {
    /// `include`, `exclude`, `ignore`, `pause`, `resume`, `override`.
    pub op: String,
    /// For `override`: the unit's overrides, whole.
    #[serde(default)]
    pub value: Option<UnitOverride>,
}

/// Applies a unit op to the configuration and the unit table; whether the
/// setup changed.
///
/// # Errors
///
/// The database's own.
pub fn unit_op(
    conn: &Connection,
    unit: &str,
    op: &UnitOp,
    now: i64,
) -> Result<Result<bool, String>> {
    if !valid_unit(unit) {
        return Ok(Err(format!("bad unit {unit:?}")));
    }
    let (mut config, _) = load_config(conn)?;
    match op.op.as_str() {
        "include" => {
            config.units.entry(unit.to_owned()).or_default().include = Some(true);
            set_standing(conn, unit, Standing::Included, now)?;
        }
        "exclude" => {
            config.units.entry(unit.to_owned()).or_default().include = Some(false);
        }
        "ignore" => {
            set_standing(conn, unit, Standing::Ignored, now)?;
        }
        "pause" | "resume" => {
            config.units.entry(unit.to_owned()).or_default().paused = op.op == "pause";
        }
        "override" => {
            let Some(value) = &op.value else {
                return Ok(Err("override needs a value".into()));
            };
            if *value == UnitOverride::default() {
                config.units.remove(unit);
            } else {
                config.units.insert(unit.to_owned(), value.clone());
            }
        }
        "adopt" => return Ok(Ok(false)),
        other => return Ok(Err(format!("unknown op {other:?}"))),
    }
    save_config(conn, &config, now)?;
    Ok(Ok(true))
}

#[cfg(test)]
mod tests;
