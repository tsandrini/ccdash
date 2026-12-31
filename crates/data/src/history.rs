//! Activity timeline, usage and cost over a time window, for the web UI charts.

use std::collections::{BTreeMap, HashMap};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, named_params, params};
use serde::Serialize;

use crate::{
    TS,
    model::{Activity, FIVE_HOUR, SEVEN_DAY, Session},
    samples::HOST,
    waits::{self, CLOSERS, Close, Edges, Wait},
    workspace::{IN_SCOPE, Scope},
};

#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct History {
    pub since: i64,
    pub until: i64,
    pub now: i64,
    pub bucket_ms: i64,
    pub lanes: Vec<Lane>,
    pub usage: Vec<UsagePoint>,
    pub cost_usd: f64,
    pub prompts: i64,
    /// Most used main-thread tools, by call count.
    pub tools: Vec<ToolCount>,
    /// Per machine, most working time first; one row under a host filter.
    pub hosts: Vec<HostTotals>,
}

impl History {
    /// Leaves out the lanes of the sessions in `hidden` (private projects
    /// out of the device's sight); the totals keep counting them.
    pub fn hide(&mut self, hidden: &std::collections::HashSet<String>) {
        self.lanes.retain(|lane| !hidden.contains(&lane.id));
    }
}

#[derive(Debug, Default, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HostTotals {
    pub host: String,
    pub sessions: u32,
    pub working_ms: i64,
    pub permission_ms: i64,
    /// Waits on you; parked time is apart.
    pub your_turn_ms: i64,
    pub parked_ms: i64,
    pub prompts: i64,
    pub cost_usd: f64,
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ToolCount {
    pub name: String,
    pub calls: i64,
    pub failed: i64,
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Lane {
    pub id: String,
    pub label: String,
    pub host: String,
    pub cwd: String,
    pub live: bool,
    /// Started by Claude; its finished time is not a wait on you.
    pub background: bool,
    /// `[from, to, activity]`; time spent gone is not drawn. Your-turn
    /// stretches are drawn by how they ended (see `waits`).
    pub segments: Vec<(i64, i64, Activity)>,
    /// Your-turn waits overlapping the range.
    pub waits: Vec<Wait>,
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct UsagePoint {
    pub ts: i64,
    pub five_hour: Option<f64>,
    pub seven_day: Option<f64>,
}

/// What an `activity` event says.
#[derive(Debug, Clone, Copy)]
pub struct Transition {
    pub from: Activity,
    pub to: Activity,
}

impl Transition {
    /// Its columns, for [`Self::read_at`].
    pub const COLUMNS: &str = "e.data ->> 'from', e.state";

    /// From the row's column `first` on.
    pub fn read_at(row: &rusqlite::Row<'_>, first: usize) -> rusqlite::Result<Self> {
        Ok(Self {
            from: row.get(first)?,
            to: row.get(first + 1)?,
        })
    }
}

struct Row {
    id: String,
    host: String,
    cwd: String,
    workspace: Option<String>,
    name: Option<String>,
    title: Option<String>,
    launched: bool,
    /// Another session started it.
    started: bool,
    started_at: i64,
    ended_at: Option<i64>,
}

/// Sessions shorter than this that never worked (e.g. the `--resume` picker)
/// are left out.
const TRIVIAL_MS: i64 = 30_000;

pub fn history(conn: &Connection, scope: &Scope, live: &[Session]) -> Result<History> {
    let lanes = lanes(conn, scope, live)?;
    let bucket_ms = ((scope.until - scope.since) / 288).max(60_000);
    let mut hosts: BTreeMap<String, HostTotals> = BTreeMap::new();
    fn host<'a>(hosts: &'a mut BTreeMap<String, HostTotals>, name: &str) -> &'a mut HostTotals {
        hosts.entry(name.to_owned()).or_insert_with(|| HostTotals {
            host: name.to_owned(),
            ..HostTotals::default()
        })
    }
    for lane in &lanes {
        let h = host(&mut hosts, &lane.host);
        h.sessions += 1;
        for &(from, to, activity) in &lane.segments {
            match activity {
                Activity::Working => h.working_ms += to - from,
                Activity::Permission => h.permission_ms += to - from,
                Activity::YourTurn => h.your_turn_ms += to - from,
                Activity::Parked => h.parked_ms += to - from,
                Activity::Idle | Activity::Gone => {}
            }
        }
    }
    let mut prompts = 0;
    for (name, n) in prompts_by_host(conn, scope)? {
        prompts += n;
        host(&mut hosts, &name).prompts += n;
    }
    let mut cost_usd = 0.0;
    for (name, usd) in cost_by_host(conn, scope)? {
        cost_usd += usd;
        host(&mut hosts, &name).cost_usd += usd;
    }
    let mut hosts: Vec<HostTotals> = hosts.into_values().collect();
    hosts.sort_by(|a, b| {
        (b.working_ms + b.permission_ms + b.your_turn_ms)
            .cmp(&(a.working_ms + a.permission_ms + a.your_turn_ms))
            .then_with(|| a.host.cmp(&b.host))
    });
    Ok(History {
        since: scope.since,
        until: scope.until,
        now: scope.now,
        bucket_ms,
        lanes,
        usage: usage(conn, scope, bucket_ms)?,
        cost_usd,
        prompts,
        tools: tools(conn, scope)?,
        hosts,
    })
}

fn prompts_by_host(conn: &Connection, scope: &Scope) -> Result<Vec<(String, i64)>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT coalesce(m.name, ''), count(*)
            FROM events e JOIN sessions x ON x.id = e.session_id
                LEFT JOIN machines m ON m.id = coalesce(x.machine_id, e.machine_id)
            WHERE e.kind = 'prompt' AND e.at >= :since AND e.at < :until AND {IN_SCOPE}
            GROUP BY 1"
    ))?;
    let rows = stmt.query_map(
        named_params! {":since": scope.since, ":until": scope.until, ":workspaces": scope.workspaces_param(), ":hosts": scope.hosts_param()},
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// One lane per session active in the scope, ordered by first activity.
pub fn lanes(conn: &Connection, scope: &Scope, live: &[Session]) -> Result<Vec<Lane>> {
    let live: HashMap<&str, &Session> = live.iter().map(|s| (s.id.as_str(), s)).collect();
    let (since, until) = (scope.since, scope.until);
    let mut transitions = transitions_in(conn, scope)?;
    let mut closes = closes_in(conn, scope)?;
    let mut lanes = Vec::new();
    for row in sessions_overlapping(conn, scope)? {
        if !scope.covers(&row.host, row.workspace.as_deref()) {
            continue;
        }
        let current = live.get(row.id.as_str()).copied();
        let events = transitions.remove(&row.id).unwrap_or_default();
        let initial = match events.first() {
            Some((_, first)) => Some(first.from),
            None => match current {
                Some(s) if until >= scope.now => Some(s.activity),
                _ => match state_before(conn, &row.id, since)? {
                    Some(state) => Some(state),
                    None => state_after(conn, &row.id, until)?.or(current.map(|s| s.activity)),
                },
            },
        };
        let Some(initial) = initial else { continue };
        let end = match (current, row.ended_at) {
            (Some(_), _) => scope.now.min(until),
            (None, Some(ended)) => ended.min(until),
            (None, None) if state_after(conn, &row.id, until)?.is_some() => until,
            (None, None) => events.last().map_or(row.started_at, |(ts, _)| *ts),
        };
        let trivial = row.started_at >= since
            && row
                .ended_at
                .is_some_and(|ended| ended - row.started_at < TRIVIAL_MS)
            && initial != Activity::Working
            && !events.iter().any(|(_, t)| t.to == Activity::Working);
        let background = current.map_or(row.started && !row.launched, Session::is_agent);
        let mut segments = segments(row.started_at.max(since), end, initial, &events);
        if segments.is_empty() || trivial {
            continue;
        }
        let waits = if background {
            finished_is_idle(&mut segments);
            Vec::new()
        } else {
            let edges = Edges {
                conn,
                session: &row.id,
                since,
                until,
                live: current.is_some(),
                now: scope.now,
            };
            let closes = closes.remove(&row.id).unwrap_or_default();
            waits::settle(&mut segments, &closes, &edges)?
        };
        let label = current
            .and_then(|s| s.title.clone().or_else(|| s.name.clone()))
            .or(row.title)
            .or(row.name)
            .unwrap_or_else(|| row.id.chars().take(8).collect());
        lanes.push(Lane {
            id: row.id,
            label,
            host: row.host,
            cwd: row.cwd,
            live: current.is_some(),
            background,
            segments,
            waits,
        });
    }
    lanes.sort_by_key(|lane| lane.segments[0].0);
    Ok(lanes)
}

fn tools(conn: &Connection, scope: &Scope) -> Result<Vec<ToolCount>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT e.tool, count(*), coalesce(sum(NOT e.ok), 0)
            FROM events e JOIN sessions x ON x.id = e.session_id
            WHERE e.kind = 'tool' AND e.at >= :since AND e.at < :until AND {IN_SCOPE}
            GROUP BY e.tool ORDER BY 2 DESC, e.tool LIMIT 12"
    ))?;
    let rows = stmt.query_map(
        named_params! {":since": scope.since, ":until": scope.until, ":workspaces": scope.workspaces_param(), ":hosts": scope.hosts_param()},
        |r| {
            Ok(ToolCount {
                name: r.get(0)?,
                calls: r.get(1)?,
                failed: r.get(2)?,
            })
        },
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Splits `start..end` into spans of one activity; time spent gone is left out.
pub fn segments(
    start: i64,
    end: i64,
    initial: Activity,
    events: &[(i64, Transition)],
) -> Vec<(i64, i64, Activity)> {
    let mut out = Vec::new();
    let (mut from, mut state) = (start, initial);
    for (ts, transition) in events {
        if *ts > from && state != Activity::Gone {
            out.push((from, *ts, state));
        }
        from = from.max(*ts);
        state = transition.to;
    }
    if end > from && state != Activity::Gone {
        out.push((from, end, state));
    }
    out
}

/// Background sessions wait for their parent, not for you.
fn finished_is_idle(segments: &mut Vec<(i64, i64, Activity)>) {
    let mut merged: Vec<(i64, i64, Activity)> = Vec::with_capacity(segments.len());
    for &(from, to, activity) in segments.iter() {
        let activity = match activity {
            Activity::YourTurn | Activity::Parked => Activity::Idle,
            other => other,
        };
        match merged.last_mut() {
            Some(last) if last.2 == activity && last.1 == from => last.1 = to,
            _ => merged.push((from, to, activity)),
        }
    }
    *segments = merged;
}

fn sessions_overlapping(conn: &Connection, scope: &Scope) -> Result<Vec<Row>> {
    let mut stmt = conn.prepare_cached(
        "SELECT uuid, host, cwd, name, title, started_at, ended_at, launched,
                parent_id IS NOT NULL OR kind = 'background', workspace
            FROM sessions_named
            WHERE started_at < ?2 AND (ended_at IS NULL OR ended_at >= ?1)",
    )?;
    let rows = stmt.query_map(params![scope.since, scope.until], |r| {
        Ok(Row {
            id: r.get(0)?,
            host: r.get(1)?,
            cwd: r.get(2)?,
            workspace: r.get(9)?,
            name: r.get(3)?,
            title: r.get(4)?,
            launched: r.get(7)?,
            // NOTE: rows from before the parent was kept go by the kind
            started: r.get(8)?,
            started_at: r.get(5)?,
            ended_at: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn transitions_in(
    conn: &Connection,
    scope: &Scope,
) -> Result<HashMap<String, Vec<(i64, Transition)>>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT x.uuid, e.at, {} FROM events e JOIN sessions x ON x.id = e.session_id
            WHERE e.kind = 'activity' AND e.at >= ?1 AND e.at < ?2 ORDER BY e.at, e.id",
        Transition::COLUMNS
    ))?;
    let mut out: HashMap<String, Vec<(i64, Transition)>> = HashMap::new();
    let rows = stmt.query_map(params![scope.since, scope.until], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get(1)?,
            Transition::read_at(r, 2)?,
        ))
    })?;
    for row in rows {
        let (session, at, transition) = row?;
        out.entry(session).or_default().push((at, transition));
    }
    Ok(out)
}

/// Events that can end a wait, per session, in order.
fn closes_in(conn: &Connection, scope: &Scope) -> Result<HashMap<String, Vec<Close>>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT x.uuid, e.kind, e.at, e.ms FROM events e JOIN sessions x ON x.id = e.session_id
            WHERE e.kind IN ({CLOSERS}) AND e.at >= ?1 AND e.at < ?2 ORDER BY e.at, e.id"
    ))?;
    let mut out: HashMap<String, Vec<Close>> = HashMap::new();
    let rows = stmt.query_map(params![scope.since, scope.until], |r| {
        Ok((
            r.get::<_, String>(0)?,
            Close::new(r.get(1)?, r.get(2)?, r.get(3)?),
        ))
    })?;
    for row in rows {
        let (session, close) = row?;
        out.entry(session).or_default().push(close);
    }
    Ok(out)
}

fn state_before(conn: &Connection, session: &str, since: i64) -> Result<Option<Activity>> {
    Ok(conn
        .prepare_cached(
            "SELECT e.state FROM events e JOIN sessions s ON s.id = e.session_id
                WHERE s.uuid = ?1 AND e.kind = 'activity' AND e.at < ?2
                ORDER BY e.at DESC, e.id DESC LIMIT 1",
        )?
        .query_row(params![session, since], |r| r.get(0))
        .optional()?)
}

/// The state a session left at its first transition after `until`, for
/// sessions that did not change state inside the window.
fn state_after(conn: &Connection, session: &str, until: i64) -> Result<Option<Activity>> {
    Ok(conn
        .prepare_cached(
            "SELECT e.data ->> 'from' FROM events e JOIN sessions s ON s.id = e.session_id
                WHERE s.uuid = ?1 AND e.kind = 'activity' AND e.at >= ?2
                ORDER BY e.at, e.id LIMIT 1",
        )?
        .query_row(params![session, until], |r| r.get(0))
        .optional()?)
}

/// Rate limits are account-wide, so the workspace does not apply.
fn usage(conn: &Connection, scope: &Scope, bucket_ms: i64) -> Result<Vec<UsagePoint>> {
    let mut stmt = conn.prepare_cached(
        "SELECT (at / ?3) * ?3 AS bucket, max(used_pct) FILTER (WHERE key = ?4),
                max(used_pct) FILTER (WHERE key = ?5)
            FROM limit_readings WHERE at >= ?1 AND at < ?2 AND key IN (?4, ?5)
            GROUP BY bucket ORDER BY bucket",
    )?;
    let keys = (FIVE_HOUR, SEVEN_DAY);
    let of = params![scope.since, scope.until, bucket_ms, keys.0, keys.1];
    let rows = stmt.query_map(of, |r| {
        Ok(UsagePoint {
            ts: r.get(0)?,
            five_hour: r.get(1)?,
            seven_day: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// API-equivalent cost accrued in the scope, per host; the statusline
/// reports a running total per session.
fn cost_by_host(conn: &Connection, scope: &Scope) -> Result<BTreeMap<String, f64>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT min(s.cost_usd), max(s.cost_usd), coalesce(x.started_at, 0), {HOST}
            FROM samples s JOIN sessions x ON x.id = s.session_id
            WHERE s.at >= :since AND s.at < :until AND s.cost_usd IS NOT NULL AND {IN_SCOPE}
            GROUP BY s.session_id"
    ))?;
    let rows = stmt.query_map(
        named_params! {":since": scope.since, ":until": scope.until, ":workspaces": scope.workspaces_param(), ":hosts": scope.hosts_param()},
        |r| {
            Ok((
                r.get::<_, f64>(0)?,
                r.get::<_, f64>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        },
    )?;
    let mut totals = BTreeMap::new();
    for row in rows {
        let (min, max, started_at, host) = row?;
        *totals.entry(host).or_insert(0.0) += if started_at >= scope.since {
            max
        } else {
            max - min
        };
    }
    Ok(totals)
}

#[cfg(test)]
mod tests;
