//! What of the workspaces travels and what stays home, worked out from
//! what the machines see ([`SeenRecord`](super::setup::SeenRecord)) and
//! the configuration, or one that is only proposed.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::Result;
use rusqlite::Connection;

use super::{
    Coverage, CoverageHost, CoverageUnit, Decision, GlobMatch, HomeDir, LeftOutName, Preview,
    UnitKind, UnitStatus, WorkspaceConfig, setup::Standing,
};
use crate::db::Json;

/// One row of `workspace_seen`, with what the host measured.
struct SeenRow {
    host: String,
    unit: String,
    kind: UnitKind,
    size: u64,
    excluded: BTreeMap<String, u64>,
    unsyncable: Option<String>,
    state: Option<Standing>,
}

fn seen_rows(conn: &Connection) -> Result<Vec<SeenRow>> {
    Ok(conn
        .prepare_cached(
            "SELECT m.name, s.unit, s.kind, s.size, s.excluded, s.unsyncable, u.state
                FROM workspace_seen s JOIN machines m ON m.id = s.machine_id
                LEFT JOIN workspace_units u ON u.path = s.unit ORDER BY s.unit, m.name",
        )?
        .query_map([], |r| {
            Ok(SeenRow {
                host: r.get(0)?,
                unit: r.get(1)?,
                kind: r.get(2)?,
                size: r.get::<_, i64>(3)?.try_into().unwrap_or(0),
                excluded: r
                    .get::<_, Option<Json<BTreeMap<String, u64>>>>(4)?
                    .map_or_else(BTreeMap::new, |bytes| bytes.0),
                unsyncable: r.get(5)?,
                state: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// What `config` decides for every directory the hub knows, folded over
/// the hosts that see it (the largest copy's sizes).
fn decide(rows: &[SeenRow], config: &WorkspaceConfig) -> Vec<CoverageUnit> {
    let mut by_unit: BTreeMap<String, CoverageUnit> = BTreeMap::new();
    for r in rows {
        let decision = config.explain(&r.unit);
        let selected = matches!(decision, Decision::Selected { .. } | Decision::ForcedIn);
        let status = match (&r.unsyncable, r.state) {
            (_, Some(Standing::Removed)) => "removed",
            (Some(_), _) => "unsyncable",
            (None, Some(Standing::Unsyncable)) => "unsyncable",
            (None, Some(Standing::Included)) if selected => "travels",
            (None, Some(Standing::Waiting)) if selected => "waiting",
            (None, Some(Standing::Ignored)) => "ignored",
            _ => "left_out",
        };
        let entry = by_unit
            .entry(r.unit.clone())
            .or_insert_with(|| CoverageUnit {
                unit: r.unit.clone(),
                kind: r.kind,
                hosts: Vec::new(),
                size: 0,
                excluded: BTreeMap::new(),
                status: status.to_owned(),
                decision: decision.clone(),
                reason: r.unsyncable.clone(),
            });
        entry.hosts.push(r.host.clone());
        entry.size = entry.size.max(r.size);
        for (name, bytes) in &r.excluded {
            let slot = entry.excluded.entry(name.clone()).or_insert(0);
            *slot = (*slot).max(*bytes);
        }
        if entry.reason.is_none() {
            entry.reason = r.unsyncable.clone();
        }
        if status == "unsyncable" {
            entry.status = status.to_owned();
        }
    }
    by_unit.into_values().collect()
}

/// What travels and what stays home, from what every host sees and what
/// the travelling units' collectors report as ignored directories, over
/// the units `seen` takes: the others are in no row and no total.
///
/// # Errors
///
/// The database's own.
pub fn coverage(
    conn: &Connection,
    config: &WorkspaceConfig,
    reports: &HashMap<String, HashMap<String, UnitStatus>>,
    hub_bytes: u64,
    seen: &dyn Fn(&str) -> bool,
) -> Result<Coverage> {
    let mut rows = seen_rows(conn)?;
    rows.retain(|r| seen(&r.unit));
    let units = decide(&rows, config);
    let travels: BTreeSet<&str> = units
        .iter()
        .filter(|u| u.status == "travels")
        .map(|u| u.unit.as_str())
        .collect();
    let mut hosts: BTreeMap<String, CoverageHost> = BTreeMap::new();
    for r in &rows {
        let h = hosts.entry(r.host.clone()).or_insert_with(|| CoverageHost {
            host: r.host.clone(),
            units: 0,
            bytes: 0,
            travels: 0,
        });
        h.units += 1;
        h.bytes += r.size + r.excluded.values().sum::<u64>();
        if travels.contains(r.unit.as_str()) {
            h.travels += r.size;
        }
    }
    let mut names: BTreeMap<String, LeftOutName> = BTreeMap::new();
    for u in &units {
        for (name, bytes) in &u.excluded {
            let n = names.entry(name.clone()).or_insert_with(|| LeftOutName {
                name: name.clone(),
                bytes: 0,
                units: 0,
            });
            n.bytes += bytes;
            n.units += 1;
        }
    }
    let mut names: Vec<LeftOutName> = names.into_values().collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.bytes));
    // gitignored directories inside travelling units, as reported live
    let mut home: BTreeMap<(String, String), HomeDir> = BTreeMap::new();
    for (host, units) in reports {
        for (unit, status) in units.iter().filter(|(unit, _)| seen(unit)) {
            for d in &status.ignored {
                let e = home
                    .entry((unit.clone(), d.path.clone()))
                    .or_insert_with(|| HomeDir {
                        unit: unit.clone(),
                        path: d.path.clone(),
                        bytes: 0,
                        files: 0,
                        hosts: Vec::new(),
                        carried: d.carried,
                    });
                e.bytes = e.bytes.max(d.bytes);
                e.files = e.files.max(d.files);
                if !e.hosts.contains(host) {
                    e.hosts.push(host.clone());
                }
                e.carried = e.carried || d.carried;
            }
        }
    }
    let mut home: Vec<HomeDir> = home.into_values().collect();
    home.sort_by_key(|h| std::cmp::Reverse(h.bytes));
    Ok(Coverage {
        hosts: hosts.into_values().collect(),
        units,
        names,
        home,
        hub_bytes,
    })
}

/// What a proposed configuration would decide for every directory the
/// hub knows, and how many units each glob matches.
///
/// # Errors
///
/// The database's own.
pub fn preview(
    conn: &Connection,
    config: &WorkspaceConfig,
    seen: &dyn Fn(&str) -> bool,
) -> Result<Preview> {
    let mut rows = seen_rows(conn)?;
    rows.retain(|r| seen(&r.unit));
    let units = decide(&rows, config);
    let ids: BTreeSet<&str> = units.iter().map(|u| u.unit.as_str()).collect();
    let count = |pattern: &str| -> u64 {
        ids.iter()
            .filter(|id| {
                crate::sync::glob(pattern, id)
                    || (!id.contains('/') && crate::sync::glob(pattern, &format!("{id}/")))
            })
            .count() as u64
    };
    let globs = config
        .include
        .iter()
        .map(|p| GlobMatch {
            pattern: p.clone(),
            exclude: false,
            matches: count(p),
        })
        .chain(config.exclude.iter().map(|p| GlobMatch {
            pattern: p.clone(),
            exclude: true,
            matches: count(p),
        }))
        .collect();
    Ok(Preview { units, globs })
}

#[cfg(test)]
mod tests;
