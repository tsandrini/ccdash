//! Trends for the analytics view: activity, prompts, turn lengths, cost,
//! lines changed and resource use, in day buckets of the viewer's time zone
//! (hour buckets for spans of two days or less, weeks from Monday for more
//! than a quarter). Each section past the overview has its own module.

mod context;
mod limits;
mod parallel;
mod permissions;
mod telemetry;
mod turns;
mod waiting;
mod worktrees;

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, named_params};
use serde::Serialize;
use serde_json::Value;
use tracing::{debug, info};

use crate::{
    TS,
    history::lanes,
    model::{Activity, RateLimits, Session},
    waits,
    workspace::{IN_SCOPE, Scope},
};

pub use self::{
    context::ContextHealth,
    limits::{LimitTracks, Limits, tracks as limit_tracks},
    parallel::Parallel,
    permissions::Permissions,
    telemetry::Telemetry,
    turns::Anatomy,
    waiting::Waiting,
    worktrees::WorktreeStats,
};

const DAY_MS: i64 = 86_400_000;
const HOUR_MS: i64 = 3_600_000;
const WEEK_MS: i64 = 7 * DAY_MS;
/// Spans up to this long get hour buckets.
const HOURLY_UP_TO_MS: i64 = 2 * DAY_MS + HOUR_MS;
/// Spans up to this long get day buckets, longer ones weeks from Monday:
/// a quarter is the most days a chart shows as columns of their own.
const DAILY_UP_TO_MS: i64 = 93 * DAY_MS;
/// 1970-01-05, the first Monday: weeks are counted from it.
const FIRST_MONDAY_MS: i64 = 4 * DAY_MS;
const MINUTE_MS: i64 = 60_000;
/// Upper bounds of the duration histogram bins; the last bin is open.
const BOUNDS_MS: [i64; 5] = [30_000, 120_000, 300_000, 900_000, 3_600_000];
/// A process sample stands for about this much time.
const PROC_SAMPLE_MS: i64 = 60_000;
const MEMORY_POINTS: i64 = 240;

#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Analytics {
    pub since: i64,
    pub until: i64,
    pub now: i64,
    /// An hour, a day or a week in ms; a week starts on Monday.
    pub bucket_ms: i64,
    pub buckets: Vec<Bucket>,
    /// Prompts by weekday (Monday first) and local hour.
    pub heatmap: [[u32; 24]; 7],
    pub bounds_ms: [i64; 5],
    /// How long Claude worked per prompt, binned by `bounds_ms`.
    pub turns: Histogram,
    /// How long a session waited on you before you answered: your-turn
    /// waits answered within the parking time, and permission prompts.
    pub responses: Histogram,
    pub models: Vec<ModelCost>,
    /// Per project, most working time first.
    pub projects: Vec<ProjectUse>,
    /// Per machine, most working time first; one row under a host filter.
    pub hosts: Vec<HostUse>,
    /// Memory of all session process trees together.
    pub memory: Vec<(i64, u64)>,
    pub sessions: usize,
    pub parallel: Parallel,
    /// Account-wide; neither the range nor the workspace applies.
    pub limits: Limits,
    /// What filled the turns: Claude, tools, permission waits.
    pub anatomy: Anatomy,
    pub context: ContextHealth,
    pub permissions: Permissions,
    pub waiting: Waiting,
    /// None until Claude Code has sent OpenTelemetry data at all.
    pub telemetry: Option<Telemetry>,
    /// The worktrees of the range, from the hub's log of them.
    pub worktrees: WorktreeStats,
}

impl Analytics {
    /// Leaves out the details of the sessions in `hidden` and of the
    /// private projects out of `sight`: who, where and what was said. What
    /// ran outside every workspace is in a limited sight not at all. The
    /// totals (buckets, the heatmap, costs, models, machines) keep counting
    /// the private projects. A workspace out of `sight` is in no total:
    /// the scope the figures were made over leaves it out already
    /// (`Scope::workspaces`), and here its share of the limit goes, with what
    /// every workspace out of the scope shares.
    pub fn hide(
        &mut self,
        hidden: &std::collections::HashSet<String>,
        sight: &crate::visibility::Sight,
    ) {
        if sight.limited() {
            self.limits.shares.retain(|share| {
                !share.other
                    && share
                        .workspace
                        .as_deref()
                        .is_some_and(|ws| sight.sees_workspace(ws))
            });
        }
        self.projects.retain(|p| match &p.workspace {
            Some(ws) => sight.sees(ws, p.project.as_deref()),
            None => !sight.limited(),
        });
        self.context.sessions.retain(|s| !hidden.contains(&s.id));
        self.anatomy
            .slowest
            .retain(|c| !hidden.contains(&c.session));
        self.waiting.late.retain(|w| !hidden.contains(&w.session));
        let seen = |ws: &str, project: Option<&str>| sight.sees(ws, project);
        self.worktrees
            .repos
            .retain(|r| seen(&r.workspace, r.project.as_deref()));
        self.worktrees
            .oldest
            .retain(|w| seen(&w.workspace, w.project.as_deref()));
    }

    /// Leaves out every session the figures name (the fullest contexts,
    /// the slowest calls with what they ran, the waits left longest), for
    /// a viewer that reads the figures and not sessions. The totals keep
    /// counting them.
    pub fn leave_out_sessions(&mut self) {
        self.context.sessions.clear();
        self.anatomy.slowest.clear();
        self.waiting.late.clear();
    }

    /// Leaves out the open worktrees the figures list by name and path,
    /// for a viewer that does not read worktrees. The counts stay.
    pub fn leave_out_worktrees(&mut self) {
        self.worktrees.oldest.clear();
    }
}

#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Bucket {
    /// Local midnight (or the hour), as a timestamp.
    pub start: i64,
    pub working_ms: i64,
    pub permission_ms: i64,
    /// Waits on you; parked time is apart.
    pub your_turn_ms: i64,
    pub parked_ms: i64,
    /// Your-turn waits answered in the bucket, and their median.
    pub answers: u32,
    pub answer_p50_ms: Option<i64>,
    pub prompts: u32,
    pub cost_usd: f64,
    pub lines_added: i64,
    pub lines_removed: i64,
    pub cpu_secs: f64,
    pub peak_mem_bytes: u64,
    /// Finished turns started in the bucket, split by what filled them.
    pub turns: u32,
    pub turn_claude_ms: i64,
    pub turn_tools_ms: i64,
    pub turn_permission_ms: i64,
    pub compactions: u32,
    pub compactions_auto: u32,
    pub tokens_input: u64,
    pub tokens_output: u64,
    pub tokens_cache_read: u64,
    pub tokens_cache_write: u64,
    pub api_requests: u32,
    pub api_errors: u32,
    pub commits: u32,
    pub pull_requests: u32,
    pub active_user_secs: f64,
    pub active_cli_secs: f64,
}

#[derive(Debug, Default, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Histogram {
    pub counts: [u32; 6],
    pub median_ms: Option<i64>,
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ModelCost {
    pub model: String,
    pub cost_usd: f64,
    pub sessions: usize,
}

/// Totals of one project or one host.
#[derive(Debug, Default, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Tally {
    pub sessions: u32,
    pub working_ms: i64,
    pub permission_ms: i64,
    /// Waits on you; parked time is apart.
    pub your_turn_ms: i64,
    pub parked_ms: i64,
    pub prompts: u32,
    pub cost_usd: f64,
    pub lines_added: i64,
    pub lines_removed: i64,
    pub tools: u32,
    pub tool_failures: u32,
    pub compactions: u32,
    pub tokens: u64,
    pub cpu_secs: f64,
    pub peak_mem_bytes: u64,
}

/// What the sessions of one project came to: the project each counts
/// under, wherever it ran.
#[derive(Debug, Default, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ProjectUse {
    /// None for what ran outside every workspace.
    pub workspace: Option<String>,
    /// The project, or the directory of the workspace that is none; None
    /// for the workspace itself.
    pub project: Option<String>,
    /// Outside every workspace: the directory, a worktree's being its
    /// repository's. None where the hub does not know the session.
    pub cwd: Option<String>,
    #[serde(flatten)]
    pub tally: Tally,
}

#[derive(Debug, Default, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HostUse {
    pub host: String,
    #[serde(flatten)]
    pub tally: Tally,
    pub api_requests: u32,
    /// Your-turn waits answered in the range on this host, and their median.
    pub answers: u32,
    pub answer_p50_ms: Option<i64>,
}

/// The per-project and per-host totals, filled side by side.
pub(crate) struct Uses {
    /// Every place a session counts under; the first is for the sessions
    /// the store does not have.
    projects: Vec<ProjectUse>,
    /// By session: which of `projects` it counts under.
    of_session: HashMap<String, usize>,
    hosts: BTreeMap<String, HostUse>,
}

impl Uses {
    /// Nothing yet, for the places the store has the sessions in.
    fn of(conn: &Connection) -> Result<Self> {
        type Place = (Option<String>, Option<String>, Option<String>);
        let mut projects = vec![ProjectUse::default()];
        let mut places: HashMap<Place, usize> = HashMap::new();
        let mut of_session = HashMap::new();
        let mut stmt =
            conn.prepare_cached("SELECT uuid, workspace, project, cwd FROM sessions_named")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let workspace: Option<String> = row.get(1)?;
            let place: Place = match workspace {
                // NOTE: a dot directory (`.claude/worktrees/…`) is the workspace itself
                Some(ws) => {
                    let project = row.get::<_, Option<String>>(2)?;
                    (Some(ws), project.filter(|p| !p.starts_with('.')), None)
                }
                None => {
                    let cwd = row.get::<_, String>(3)?;
                    (None, None, Some(crate::worktrees::base_path(&cwd)))
                }
            };
            let index = *places.entry(place).or_insert_with_key(|place| {
                let (workspace, project, cwd) = place.clone();
                projects.push(ProjectUse {
                    workspace,
                    project,
                    cwd,
                    tally: Tally::default(),
                });
                projects.len() - 1
            });
            of_session.insert(row.get(0)?, index);
        }
        Ok(Self {
            projects,
            of_session,
            hosts: BTreeMap::new(),
        })
    }

    /// Applies `add` to the tallies of the session's project and the host.
    fn each(&mut self, session: &str, host: &str, mut add: impl FnMut(&mut Tally)) {
        let index = self.of_session.get(session).copied().unwrap_or_default();
        add(&mut self.projects[index].tally);
        add(&mut self.host(host).tally);
    }

    fn host(&mut self, host: &str) -> &mut HostUse {
        self.hosts
            .entry(host.to_owned())
            .or_insert_with(|| HostUse {
                host: host.to_owned(),
                ..HostUse::default()
            })
    }
}

/// One recorded event of a session.
pub(crate) struct Ev {
    pub ts: i64,
    pub kind: String,
    pub data: Value,
}

/// A session's events in the scope, oldest first.
pub(crate) struct SessionEvents {
    pub id: String,
    pub host: String,
    pub cwd: String,
    pub label: String,
    pub events: Vec<Ev>,
}

/// Percentile of sorted values, nearest rank.
fn percentile(sorted: &[i64], pct: usize) -> Option<i64> {
    let last = sorted.len().checked_sub(1)?;
    sorted.get((sorted.len() * pct / 100).min(last)).copied()
}

/// Local calendar math for a fixed offset (`tz_min` minutes east of UTC).
struct Clock {
    offset_ms: i64,
    bucket_ms: i64,
    /// Where bucket 0 starts in local time: the first Monday for weeks.
    origin_ms: i64,
    first: i64,
    count: usize,
}

impl Clock {
    /// The buckets of `since..until` for a viewer `tz_min` east of UTC.
    fn spanning(since: i64, until: i64, tz_min: i64) -> Self {
        let span = until - since;
        let bucket_ms = if span <= HOURLY_UP_TO_MS {
            HOUR_MS
        } else if span <= DAILY_UP_TO_MS {
            DAY_MS
        } else {
            WEEK_MS
        };
        let mut clock = Self {
            offset_ms: tz_min * MINUTE_MS,
            bucket_ms,
            origin_ms: if bucket_ms == WEEK_MS {
                FIRST_MONDAY_MS
            } else {
                0
            },
            first: 0,
            count: 0,
        };
        clock.first = clock.bucket(since);
        clock.count = usize::try_from(clock.bucket(until - 1) - clock.first + 1).unwrap_or(1);
        clock
    }

    /// The local days of `since..until`, whatever its length.
    fn days(since: i64, until: i64, tz_min: i64) -> Self {
        let mut clock = Self {
            offset_ms: tz_min * MINUTE_MS,
            bucket_ms: DAY_MS,
            origin_ms: 0,
            first: 0,
            count: 0,
        };
        clock.first = clock.bucket(since);
        clock.count = usize::try_from(clock.bucket(until - 1) - clock.first + 1).unwrap_or(1);
        clock
    }

    fn bucket(&self, ts: i64) -> i64 {
        (ts + self.offset_ms - self.origin_ms).div_euclid(self.bucket_ms)
    }

    fn index(&self, ts: i64) -> usize {
        usize::try_from(self.bucket(ts) - self.first)
            .unwrap_or(0)
            .min(self.count.saturating_sub(1))
    }

    fn start(&self, bucket: i64) -> i64 {
        bucket * self.bucket_ms + self.origin_ms - self.offset_ms
    }

    /// `(weekday, hour)`, Monday = 0.
    fn slot(&self, ts: i64) -> (usize, usize) {
        let local = ts + self.offset_ms;
        // NOTE: 1970-01-01 was a Thursday
        let weekday = (local.div_euclid(DAY_MS) + 3).rem_euclid(7);
        let hour = local.rem_euclid(DAY_MS) / HOUR_MS;
        (weekday as usize, hour as usize)
    }
}

/// How long each part of a request took, for the log: a long span is the
/// one thing here that can be slow.
struct Phases {
    began: std::time::Instant,
    last: std::time::Instant,
    parts: Vec<(&'static str, u128)>,
}

impl Phases {
    /// A request slower than this is said at info level.
    const SLOW_MS: u128 = 2_000;

    fn start() -> Self {
        let now = std::time::Instant::now();
        Self {
            began: now,
            last: now,
            parts: Vec::new(),
        }
    }

    fn done(&mut self, part: &'static str) {
        let now = std::time::Instant::now();
        self.parts.push((part, (now - self.last).as_millis()));
        self.last = now;
    }

    fn log(&self, scope: &Scope) {
        let total = self.began.elapsed().as_millis();
        let days = (scope.until - scope.since) / DAY_MS;
        let parts: Vec<String> = self
            .parts
            .iter()
            .map(|(part, ms)| format!("{part} {ms}"))
            .collect();
        if total >= Self::SLOW_MS {
            info!(
                "analytics over {days} days took {total} ms ({})",
                parts.join(", ")
            );
        } else {
            debug!(
                "analytics over {days} days took {total} ms ({})",
                parts.join(", ")
            );
        }
    }
}

/// Everything the analytics view shows for `scope`. `limits` is the live
/// rate-limit reading.
pub fn analytics(
    conn: &Connection,
    scope: &Scope,
    tz_min: i64,
    live: &[Session],
    limits: Option<&RateLimits>,
) -> Result<Analytics> {
    let clock = Clock::spanning(scope.since, scope.until, tz_min);
    let bucket_ms = clock.bucket_ms;
    let mut phases = Phases::start();
    let mut buckets: Vec<Bucket> = (0..clock.count)
        .map(|i| Bucket {
            start: clock.start(clock.first + i as i64),
            ..Bucket::default()
        })
        .collect();
    let mut uses = Uses::of(conn)?;

    let lanes = lanes(conn, scope, live)?;
    phases.done("lanes");
    for lane in &lanes {
        uses.each(&lane.id, &lane.host, |t| t.sessions += 1);
        for &(from, to, activity) in &lane.segments {
            uses.each(&lane.id, &lane.host, |t| match activity {
                Activity::Working => t.working_ms += to - from,
                Activity::Permission => t.permission_ms += to - from,
                Activity::YourTurn => t.your_turn_ms += to - from,
                Activity::Parked => t.parked_ms += to - from,
                Activity::Idle | Activity::Gone => {}
            });
            split_buckets(&clock, from, to, |i, ms| {
                let bucket = &mut buckets[i];
                match activity {
                    Activity::Working => bucket.working_ms += ms,
                    Activity::Permission => bucket.permission_ms += ms,
                    Activity::YourTurn => bucket.your_turn_ms += ms,
                    Activity::Parked => bucket.parked_ms += ms,
                    Activity::Idle | Activity::Gone => {}
                }
            });
        }
    }
    let (waiting, responses) =
        waiting::waiting(&lanes, (scope.since, scope.until), &clock, &mut buckets);
    let mut answers_by_host: BTreeMap<&str, Vec<i64>> = BTreeMap::new();
    for lane in lanes.iter().filter(|l| !l.background) {
        for w in &lane.waits {
            if w.outcome == waits::Outcome::Answered && (scope.since..scope.until).contains(&w.end)
            {
                answers_by_host
                    .entry(&lane.host)
                    .or_default()
                    .push(w.end - w.start);
            }
        }
    }
    for (host, mut ms) in answers_by_host {
        ms.sort_unstable();
        let h = uses.host(host);
        h.answers = ms.len() as u32;
        h.answer_p50_ms = percentile(&ms, 50);
    }

    phases.done("waits");
    let mut heatmap = [[0; 24]; 7];
    let mut turn_lengths = Vec::new();
    let mut open: HashMap<String, i64> = HashMap::new();
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT e.session, e.ts, e.kind FROM event_facts e LEFT JOIN sessions x ON x.uuid = e.session
            WHERE e.ts >= :since AND e.ts < :until AND {IN_SCOPE}
                AND e.kind IN ('prompt', 'reply', 'error')
            ORDER BY e.ts, e.rowid"
    ))?;
    let rows = stmt.query_map(
        named_params! {":since": scope.since, ":until": scope.until, ":workspaces": scope.workspaces_param(), ":host": scope.host},
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        },
    )?;
    for row in rows {
        let (session, ts, kind) = row?;
        if kind == "prompt" {
            buckets[clock.index(ts)].prompts += 1;
            let (weekday, hour) = clock.slot(ts);
            heatmap[weekday][hour] += 1;
            open.insert(session, ts);
        } else if let Some(started) = open.remove(&session) {
            turn_lengths.push(ts - started);
        }
    }

    phases.done("prompts");
    let events = session_events(conn, scope, live)?;
    phases.done("events");
    for session in &events {
        for ev in &session.events {
            uses.each(&session.id, &session.host, |t| match ev.kind.as_str() {
                "prompt" => t.prompts += 1,
                "compact" => t.compactions += 1,
                "tool" => {
                    t.tools += 1;
                    if ev.data["ok"] == false {
                        t.tool_failures += 1;
                    }
                }
                _ => {}
            });
        }
    }
    let anatomy = turns::anatomy(&events, &clock, &mut buckets);
    phases.done("turns");
    let context = context::context(conn, scope, &events, &clock, &mut buckets)?;
    phases.done("context");
    let telemetry = telemetry::telemetry(conn, scope, &clock, &mut buckets, &mut uses)?;
    phases.done("telemetry");
    let permissions = permissions::permissions(&events);
    phases.done("permissions");
    let models = sample_deltas(conn, scope, &clock, &mut buckets, &mut uses)?;
    phases.done("samples");
    let memory = resources(conn, scope, &clock, &mut buckets, &mut uses)?;
    phases.done("resources");

    let busiest = |a: &Tally, b: &Tally| {
        (b.working_ms + b.permission_ms + b.your_turn_ms)
            .cmp(&(a.working_ms + a.permission_ms + a.your_turn_ms))
            .then_with(|| b.cost_usd.total_cmp(&a.cost_usd))
    };
    let mut projects = uses.projects;
    projects.retain(|p| p.tally != Tally::default());
    projects.sort_by(|a, b| busiest(&a.tally, &b.tally));
    let mut hosts: Vec<HostUse> = uses.hosts.into_values().collect();
    hosts.sort_by(|a, b| busiest(&a.tally, &b.tally));
    let parallel = parallel::parallel(&lanes, scope.since, scope.until);
    phases.done("parallel");
    let limits = limits::limits(conn, scope, tz_min, limits)?;
    phases.done("limits");
    let worktrees = worktrees::worktrees(conn, scope, &clock)?;
    phases.done("worktrees");
    phases.log(scope);
    Ok(Analytics {
        since: scope.since,
        until: scope.until,
        now: scope.now,
        bucket_ms,
        buckets,
        heatmap,
        bounds_ms: BOUNDS_MS,
        turns: histogram(turn_lengths),
        responses: histogram(responses),
        models,
        projects,
        hosts,
        memory,
        sessions: lanes.len(),
        parallel,
        limits,
        anatomy,
        context,
        permissions,
        waiting,
        telemetry,
        worktrees,
    })
}

/// The events the sections read, grouped by session; labels prefer the
/// live title.
fn session_events(
    conn: &Connection,
    scope: &Scope,
    live: &[Session],
) -> Result<Vec<SessionEvents>> {
    let titles: HashMap<&str, &str> = live
        .iter()
        .filter_map(|s| Some((s.id.as_str(), s.title.as_deref().or(s.name.as_deref())?)))
        .collect();
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT e.session, coalesce(x.cwd, '?'), coalesce(x.title, x.name), e.ts, e.kind, e.data,
                coalesce(x.host, e.host)
            FROM event_facts e LEFT JOIN sessions_named x ON x.uuid = e.session
            WHERE e.ts >= :since AND e.ts < :until AND {IN_SCOPE}
                AND e.kind IN ('prompt', 'task_notification', 'agent_message', 'reply', 'error',
                    'tool', 'permission', 'activity', 'compact', 'denied')
            ORDER BY e.session, e.ts, e.rowid"
    ))?;
    let rows = stmt.query_map(
        named_params! {":since": scope.since, ":until": scope.until, ":workspaces": scope.workspaces_param(), ":host": scope.host},
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
            ))
        },
    )?;
    let mut out: Vec<SessionEvents> = Vec::new();
    for row in rows {
        let (id, cwd, title, ts, kind, data, host) = row?;
        let ev = Ev {
            ts,
            kind,
            data: serde_json::from_str(&data).unwrap_or(Value::Null),
        };
        match out.last_mut() {
            Some(last) if last.id == id => last.events.push(ev),
            _ => out.push(SessionEvents {
                label: titles
                    .get(id.as_str())
                    .map(|t| (*t).to_owned())
                    .or(title)
                    .unwrap_or_else(|| id.chars().take(8).collect()),
                id,
                host,
                cwd,
                events: vec![ev],
            }),
        }
    }
    Ok(out)
}

/// Calls `add(bucket index, ms)` for each bucket `from..to` overlaps.
fn split_buckets(clock: &Clock, from: i64, to: i64, mut add: impl FnMut(usize, i64)) {
    let mut at = from;
    while at < to {
        let end = clock.start(clock.bucket(at) + 1).min(to);
        add(clock.index(at), end - at);
        at = end;
    }
}

fn histogram(mut values: Vec<i64>) -> Histogram {
    let mut counts = [0; 6];
    for v in &values {
        counts[BOUNDS_MS.iter().take_while(|b| v >= b).count()] += 1;
    }
    values.sort_unstable();
    Histogram {
        counts,
        median_ms: values.get(values.len() / 2).copied(),
    }
}

/// Cost and lines from the statusline's running totals: each sample adds
/// its increase over the session's previous one.
fn sample_deltas(
    conn: &Connection,
    scope: &Scope,
    clock: &Clock,
    buckets: &mut [Bucket],
    uses: &mut Uses,
) -> Result<Vec<ModelCost>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT s.session, s.ts, s.cost_usd, s.lines_added, s.lines_removed,
                coalesce(s.model, 'unknown'), coalesce(x.started_at, 0) >= :since,
                coalesce(x.host, s.host)
            FROM samples s LEFT JOIN sessions_named x ON x.uuid = s.session
            WHERE s.ts >= :since AND s.ts < :until AND {IN_SCOPE}
            ORDER BY s.session, s.ts"
    ))?;
    let params = named_params! {":since": scope.since, ":until": scope.until, ":workspaces": scope.workspaces_param(), ":host": scope.host};
    let rows = stmt.query_map(params, |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, Option<f64>>(2)?,
            r.get::<_, Option<i64>>(3)?,
            r.get::<_, Option<i64>>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, bool>(6)?,
            r.get::<_, String>(7)?,
        ))
    })?;
    let mut prev: Option<(String, Totals)> = None;
    let mut models: BTreeMap<String, (f64, HashSet<String>)> = BTreeMap::new();
    for row in rows {
        let (session, ts, cost, added, removed, model, started_in_range, host) = row?;
        let now = Totals {
            cost,
            added: added.map(|n| n as f64),
            removed: removed.map(|n| n as f64),
        };
        let then = match &prev {
            Some((id, totals)) if *id == session => *totals,
            // NOTE: a session started in range counts from zero
            _ if started_in_range => Totals {
                cost: Some(0.0),
                added: Some(0.0),
                removed: Some(0.0),
            },
            _ => now,
        };
        let bucket = &mut buckets[clock.index(ts)];
        let cost_delta = increase(now.cost, then.cost);
        let added_delta = increase(now.added, then.added) as i64;
        let removed_delta = increase(now.removed, then.removed) as i64;
        bucket.cost_usd += cost_delta;
        bucket.lines_added += added_delta;
        bucket.lines_removed += removed_delta;
        uses.each(&session, &host, |t| {
            t.cost_usd += cost_delta;
            t.lines_added += added_delta;
            t.lines_removed += removed_delta;
        });
        let entry = models.entry(model).or_default();
        entry.0 += cost_delta;
        entry.1.insert(session.clone());
        prev = Some((
            session,
            Totals {
                cost: now.cost.or(then.cost),
                added: now.added.or(then.added),
                removed: now.removed.or(then.removed),
            },
        ));
    }
    let mut models: Vec<ModelCost> = models
        .into_iter()
        .map(|(model, (cost_usd, sessions))| ModelCost {
            model,
            cost_usd,
            sessions: sessions.len(),
        })
        .collect();
    models.sort_by(|a, b| b.cost_usd.total_cmp(&a.cost_usd));
    Ok(models)
}

/// Statusline running totals of one session.
#[derive(Clone, Copy)]
struct Totals {
    cost: Option<f64>,
    added: Option<f64>,
    removed: Option<f64>,
}

fn increase(now: Option<f64>, then: Option<f64>) -> f64 {
    match (now, then) {
        (Some(now), Some(then)) => (now - then).max(0.0),
        _ => 0.0,
    }
}

/// CPU and memory per bucket and project; returns memory over time.
fn resources(
    conn: &Connection,
    scope: &Scope,
    clock: &Clock,
    buckets: &mut [Bucket],
    uses: &mut Uses,
) -> Result<Vec<(i64, u64)>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT p.ts, p.cpu_pct, p.mem_bytes, p.session, coalesce(m.name, p.host)
            FROM proc_samples p LEFT JOIN sessions x ON x.uuid = p.session
                LEFT JOIN machines m ON m.id = x.machine_id
            WHERE p.ts >= :since AND p.ts < :until AND {IN_SCOPE} ORDER BY p.ts"
    ))?;
    let params = named_params! {":since": scope.since, ":until": scope.until, ":workspaces": scope.workspaces_param(), ":host": scope.host};
    let rows = stmt.query_map(params, |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, f64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut per_minute: BTreeMap<i64, u64> = BTreeMap::new();
    for row in rows {
        let (ts, cpu_pct, rss, session, host) = row?;
        let rss = u64::try_from(rss).unwrap_or(0);
        let cpu_secs = cpu_pct / 100.0 * (PROC_SAMPLE_MS / 1000) as f64;
        buckets[clock.index(ts)].cpu_secs += cpu_secs;
        *per_minute.entry(ts / MINUTE_MS).or_default() += rss;
        uses.each(&session, &host, |t| {
            t.cpu_secs += cpu_secs;
            t.peak_mem_bytes = t.peak_mem_bytes.max(rss);
        });
    }
    for (&minute, &rss) in &per_minute {
        let bucket = &mut buckets[clock.index(minute * MINUTE_MS)];
        bucket.peak_mem_bytes = bucket.peak_mem_bytes.max(rss);
    }
    let bucket = ((scope.until - scope.since) / MEMORY_POINTS).max(MINUTE_MS);
    let mut buckets: BTreeMap<i64, (u64, u64)> = BTreeMap::new();
    for (&minute, &rss) in &per_minute {
        let entry = buckets
            .entry(minute * MINUTE_MS / bucket * bucket)
            .or_default();
        entry.0 += rss;
        entry.1 += 1;
    }
    Ok(buckets
        .into_iter()
        .map(|(ts, (sum, n))| (ts, sum / n.max(1)))
        .collect())
}

#[cfg(test)]
mod tests;
