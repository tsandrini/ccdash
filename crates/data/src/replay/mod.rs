//! Sessions the hub did not see, or saw from the middle on, out of their
//! transcripts.
//!
//! A transcript is read back as the hooks Claude Code ran while it was
//! written ([`hooks`]) and goes through the hub's own reducer, so the store
//! gets the events a live session leaves, each at its own time: the chat,
//! the steps, the subagents, the tokens, and with them History and
//! Analytics. What no transcript has stays unknown: permission prompts and
//! how long they waited, CPU and memory, limits, pictures.
//!
//! The catalog's indexer runs [`Replay::pass`] after its own. A session is
//! looked at once, when its transcripts have been quiet for a day (its
//! hooks may still be on their way from a machine that was offline), and
//! written in one transaction with its mark in `replayed`. It is placed
//! where the list of past sessions had it, so nobody sees more than before.

mod hooks;

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet, hash_map::Entry},
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use rusqlite::{Connection, Transaction, params};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{info, warn};

use self::hooks::{Cost, Read, Told, What};
use crate::{
    catalog::{self, Catalog},
    db::{Id, record::insert},
    event::Event,
    model::Activity,
    record, sessions,
    state::{Effects, State, StoreMsg},
    store::{self, Store},
    util::{now_ms, parse_rfc3339},
    wire::{Envelope, Source},
    workspace::Workspaces,
};

record! {
    /// A session whose transcripts were read for what the store does not
    /// have of it, so that no pass does it again. By its uuid: one that is
    /// past its age has no row any more, and stays replayed.
    #[derive(Debug, Clone)]
    pub struct ReplayedRecord in "replayed" [id] {
        pub id: Id<ReplayedRecord>,
        pub at: i64,
        pub session_uuid: String,
        /// The rows that came of it.
        pub events: i64,
        /// Up to when the transcripts were read.
        pub until: i64,
    }
}

/// Sessions whose lines are held at once.
const RELATIVES: usize = 12;
const QUIET_MS: i64 = 24 * 3_600_000;
/// A transcript that has just arrived, or a hub that has just started,
/// waits this long: the hooks of the same session may be right behind.
const SETTLED: Duration = Duration::from_secs(9 * 60);
/// What was written this shortly before the hub's first event is the same.
const SAME_MS: i64 = 10_000;
/// A turn that goes silent for this long was broken off: the process went
/// away. Before a prompt it takes less than before what a long command says.
const BROKEN_OFF_MS: i64 = 60 * 60_000;
const BROKEN_OFF_PROMPT_MS: i64 = 10 * 60_000;
/// A start the hub saw this shortly after the first line is the same.
const SAME_START_MS: i64 = 60_000;
/// Why a session of which only the transcript is known ended.
const ENDS: &str = "its transcript ends here";
const RESUMED: &str = "resume";
/// How deep under `subagents/` their files are (`workflows/<run>/`).
const SUBAGENT_DIRS: u32 = 3;

/// The events only a hook writes: a session with one was seen from there on.
const HOOKED: &str = "'prompt', 'message', 'reply', 'tool', 'denied', 'permission', 'answered',
    'subagent', 'compact', 'error', 'task', 'task_notification', 'agent_message', 'interrupted',
    'agent_start', 'agent_told', 'agent_tool'";

/// Brings the sessions the hub did not see into its store.
pub struct Replay {
    store: Store,
    workspaces: Workspaces,
    tool_output_bytes: usize,
    quiet_ms: i64,
    settled: Duration,
    /// When each session that is due was first found so.
    since: HashMap<String, Instant>,
    /// What could not be read: not tried again until the hub restarts.
    failed: HashSet<String>,
    /// The lines of the sessions looked at last: relatives come in a row.
    lines: HashMap<String, Arc<Lines>>,
}

/// What a pass brought in.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Brought {
    pub sessions: usize,
    pub events: usize,
}

/// A transcript that was not looked at yet.
#[derive(Debug, Clone)]
struct Due {
    id: String,
    /// The newest first: a session resumed in another directory has a file
    /// in each.
    files: Vec<(i64, String)>,
    host: String,
    title: Option<String>,
    first_at: i64,
    last_at: i64,
}

/// The session a copy goes on from, and what it had cost by then.
type Origin = (String, Option<Cost>);

/// What the store has of a session already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stored {
    /// Its row.
    known: bool,
    /// Its first event, its first from a hook, and its first start.
    first: Option<i64>,
    hooked: Option<i64>,
    started: Option<i64>,
    /// It has the status line's totals.
    totals: bool,
}

impl Replay {
    /// `tool_output_bytes`: of a tool's output kept with its event.
    pub fn new(store: Store, workspaces: Workspaces, tool_output_bytes: usize) -> Self {
        Self {
            store,
            workspaces,
            tool_output_bytes,
            quiet_ms: QUIET_MS,
            settled: SETTLED,
            since: HashMap::new(),
            failed: HashSet::new(),
            lines: HashMap::new(),
        }
    }

    /// One that waits for nothing.
    #[cfg(any(test, feature = "testing"))]
    pub fn at_once(mut self) -> Self {
        (self.quiet_ms, self.settled) = (0, Duration::ZERO);
        self
    }

    /// Looks at every transcript that is due, the oldest first. `tree` is
    /// the sync's file tree.
    ///
    /// # Errors
    ///
    /// The catalog cannot be read; a transcript that cannot is left out.
    pub fn pass(&mut self, catalog: &Catalog, tree: &Path) -> Result<Brought> {
        let start = Instant::now();
        let conn = catalog.reader()?;
        let mut due = self.due(&conn, now_ms())?;
        let ids: HashSet<&str> = due.iter().map(|d| d.id.as_str()).collect();
        self.since.retain(|id, _| ids.contains(id.as_str()));
        due.retain(|d| {
            let since = self.since.entry(d.id.clone()).or_insert_with(Instant::now);
            since.elapsed() >= self.settled && !self.failed.contains(&d.id)
        });
        let mut brought = Brought::default();
        for due in due {
            if self.lines.len() > RELATIVES {
                self.lines.clear();
            }
            match self.one(&conn, tree, &due) {
                Ok(events) => {
                    brought.sessions += usize::from(events > 0);
                    brought.events += events;
                }
                Err(e) => {
                    warn!("replay: {}: {e:#}", due.id);
                    self.failed.insert(due.id);
                }
            }
        }
        self.lines.clear();
        if brought.sessions > 0 {
            info!(
                "replay: {} sessions out of their transcripts, {} rows in {:.1} s",
                brought.sessions,
                brought.events,
                start.elapsed().as_secs_f32()
            );
        }
        Ok(brought)
    }

    /// The sessions no pass has looked at whose transcripts are quiet.
    fn due(&self, conn: &Connection, now: i64) -> Result<Vec<Due>> {
        let mut stmt = conn.prepare(
            "SELECT c.id, c.n, c.path, coalesce(c.host, ''),
                    coalesce(c.custom_title, c.ai_title, c.summary), c.first_at, c.last_at
                FROM catalog c LEFT JOIN store.replayed r ON r.session_uuid = c.id
                WHERE r.id IS NULL AND c.first_at IS NOT NULL AND c.last_at IS NOT NULL
                ORDER BY c.last_at DESC, c.size DESC",
        )?;
        let mut rows = stmt.query([])?;
        let mut all: HashMap<String, Due> = HashMap::new();
        while let Some(r) = rows.next()? {
            let (id, file): (String, _) = (r.get(0)?, (r.get(1)?, r.get(2)?));
            let first_at = r.get(5)?;
            match all.entry(id) {
                Entry::Occupied(mut known) => {
                    let due = known.get_mut();
                    due.files.push(file);
                    due.first_at = due.first_at.min(first_at);
                }
                Entry::Vacant(slot) => {
                    let id = slot.key().clone();
                    slot.insert(Due {
                        id,
                        files: vec![file],
                        host: r.get(3)?,
                        title: r.get(4)?,
                        first_at,
                        last_at: r.get(6)?,
                    });
                }
            }
        }
        // NOTE: what is past its age would be dropped again right away
        let oldest = self.store.cutoff(now).unwrap_or(i64::MIN);
        let quiet = oldest..=now - self.quiet_ms;
        let mut out: Vec<Due> = all.into_values().collect();
        out.retain(|d| quiet.contains(&d.last_at));
        out.sort_by(|a, b| (a.first_at, a.last_at, &a.id).cmp(&(b.first_at, b.last_at, &b.id)));
        Ok(out)
    }

    /// Brings in what the store lacks of one session; how many rows.
    fn one(&mut self, conn: &Connection, tree: &Path, due: &Due) -> Result<usize> {
        let stored = stored(conn, "store.", &due.id)?;
        let until = stored.hooked.map_or(i64::MAX, |at| at - SAME_MS);
        let missing = first_text(conn, due)?.is_some_and(|at| at < until);
        let noted = noted_relatives(conn, due)?;
        if stored.hooked.is_some() && !missing && noted.is_empty() {
            return self.write(due, stored, Vec::new(), None);
        }
        let (mut skip, from) = self.copied(conn, tree, due, noted)?;
        let mut told = Vec::new();
        for (n, (_, path)) in due.files.iter().enumerate() {
            let file = tree.join(path);
            let read = Read {
                session: &due.id,
                agent: None,
                skip: &skip,
                until,
                title: due.title.as_deref(),
                spent_before: from.as_ref().and_then(|(_, spent)| *spent),
            };
            let mut of = hooks::read(&file, read)?;
            if stored.known && !of.iter().any(says_something) {
                of.clear();
            }
            if let Some(first) = of.iter().map(|t| t.at).min() {
                for (id, kind, file) in subagents(&file) {
                    let agent = Some((id.as_str(), kind.as_str()));
                    let run = hooks::read(&file, Read { agent, ..read })?;
                    // NOTE: a copy has the files of the subagents before it too
                    if run.first().is_some_and(|t| t.at >= first) {
                        of.extend(run);
                    }
                }
            }
            told.extend(of);
            if n + 1 < due.files.len() {
                skip.extend(Lines::read(&file, &due.id, None)?.lines.into_keys());
            }
        }
        // NOTE: stable: what one file says at one time stays in its order
        told.sort_by_key(|t| t.at);
        let mut started = false;
        told.retain(|t| !is_event(t, "SessionStart") || !std::mem::replace(&mut started, true));
        let mut rows = self.events(due, told);
        if stored.known {
            rows.retain(|msg| fits(msg, stored));
        } else {
            self.place(conn, due, &mut rows)?;
        }
        self.write(due, stored, rows, from.map(|(id, _)| id))
    }

    /// Puts the session's row where the list of past sessions has it: by
    /// the directories the workspaces had then and the projects' names now.
    fn place(&self, conn: &Connection, due: &Due, rows: &mut [StoreMsg]) -> Result<()> {
        let past = catalog::find(conn, &self.workspaces, &HashSet::new(), &due.id)?;
        let (ws, project) = past.map(|p| (p.workspace, p.project)).unwrap_or_default();
        for msg in rows {
            if let StoreMsg::Session {
                workspace: in_workspace,
                project: in_project,
                pinned,
                ..
            } = msg
            {
                in_workspace.clone_from(&ws);
                in_project.clone_from(&project);
                *pinned = false;
            }
        }
        Ok(())
    }

    /// What the reducer makes of `told`.
    fn events(&self, due: &Due, told: Vec<Told>) -> Vec<StoreMsg> {
        let mut state = State::new(due.host.clone(), Vec::new(), self.workspaces.clone())
            .with_tool_output_bytes(self.tool_output_bytes);
        let mut fx = Effects::default();
        // The last hook, and when the session was last heard of.
        let mut last: Option<Envelope> = None;
        let mut heard = 0;
        for Told { at, what } in told {
            let hook = match &what {
                What::Said(env) => env.payload["hook_event_name"].as_str(),
                _ => None,
            };
            let working = state
                .session(&due.id)
                .is_some_and(|s| s.activity == Activity::Working);
            let silent = match hook {
                Some("UserPromptSubmit") => BROKEN_OFF_PROMPT_MS,
                _ => BROKEN_OFF_MS,
            };
            if let Some(last) = &last
                && (hook.is_some() || matches!(what, What::Interrupted))
            {
                if working && at - heard > silent {
                    state.apply(&edge(last, heard, "SessionEnd", ENDS), &mut fx);
                    state.apply(&edge(last, at, "SessionStart", RESUMED), &mut fx);
                }
                heard = at;
            }
            state.tick(at, &mut fx);
            match what {
                What::Said(env) => {
                    state.apply(&env, &mut fx);
                    if env.source == Source::Hook {
                        heard = at;
                        last = Some(*env);
                    }
                }
                What::Interrupted => state.interrupted(&due.id, at, &mut fx),
                What::Tokens(data) => fx.store.push(StoreMsg::Telemetry {
                    ts: at,
                    session: due.id.clone(),
                    name: "api_request".into(),
                    data,
                }),
                What::Cost(cost) => fx.store.push(StoreMsg::Sample {
                    ts: at,
                    session: due.id.clone(),
                    model: state.session(&due.id).and_then(|s| s.model.clone()),
                    context_pct: None,
                    cost_usd: Some(cost.usd),
                    lines_added: Some(cost.added),
                    lines_removed: Some(cost.removed),
                }),
            }
        }
        if let Some(last) = last {
            state.tick(heard, &mut fx);
            state.apply(&edge(&last, heard, "SessionEnd", ENDS), &mut fx);
        }
        for msg in &mut fx.store {
            // NOTE: the reducer's word for a turn the panel stopped
            if let StoreMsg::Event {
                event: Event::Interrupted { panel },
                ..
            } = msg
            {
                *panel = false;
            }
        }
        fx.store
    }

    /// Writes the rows of a session and its mark, unless its hooks came
    /// meanwhile: then the next pass looks again.
    fn write(
        &self,
        due: &Due,
        stored_before: Stored,
        rows: Vec<StoreMsg>,
        from: Option<String>,
    ) -> Result<usize> {
        let (id, host, title) = (due.id.clone(), due.host.clone(), due.title.clone());
        let until = due.last_at;
        self.store.exec_waiting(move |conn| -> Result<usize> {
            let tx = conn.transaction()?;
            if stored(&tx, "", &id)? != stored_before {
                return Ok(0);
            }
            let events = rows.len();
            let first = rows.iter().find_map(|msg| match msg {
                StoreMsg::Event { ts, .. } => Some(*ts),
                _ => None,
            });
            let rows: Vec<(String, StoreMsg)> =
                rows.into_iter().map(|msg| (host.clone(), msg)).collect();
            store::write_in(&tx, &rows)?;
            if stored_before.known {
                tx.execute(
                    "UPDATE sessions SET started_at = min(started_at, coalesce(?2, started_at)),
                        title = coalesce(title, ?3), updated_at = ?4 WHERE uuid = ?1",
                    params![id, first, title, now_ms()],
                )?;
            }
            if let Some(from) = from {
                link(&tx, &host, &id, &from)?;
            }
            let replayed = ReplayedRecord {
                id: Id::NEW,
                at: now_ms(),
                session_uuid: id,
                events: i64::try_from(events)?,
                until,
            };
            insert(&tx, &replayed)?;
            tx.commit()?;
            Ok(events)
        })?
    }

    /// The lines `due` has from sessions it was copied from, and the one it
    /// goes on from with what that had cost: Claude Code starts a copy's
    /// transcript with them. `noted`: relatives the catalog knows of; the
    /// lines themselves name more.
    fn copied(
        &mut self,
        conn: &Connection,
        tree: &Path,
        due: &Due,
        noted: HashSet<String>,
    ) -> Result<(HashSet<String>, Option<Origin>)> {
        let Some(own) = self.lines_of(conn, tree, &due.id)? else {
            return Ok((HashSet::new(), None));
        };
        let mut relatives = noted;
        relatives.extend(own.lines.values().filter_map(|(_, by)| by.clone()));
        relatives.remove(&due.id);
        let mut before = Vec::new();
        for id in relatives {
            if let Some(other) = self.lines_of(conn, tree, &id)?
                && other.shares(&own)
                && other.precedes(&own)
            {
                before.push(other);
            }
        }
        let shared = |l: &Arc<Lines>| {
            own.lines
                .keys()
                .filter(|k| l.lines.contains_key(*k))
                .count()
        };
        // NOTE: whoever wrote the last copied line is the one it goes on from, not
        // another copy of the same; else the one it has the most of
        let last = own
            .lines
            .iter()
            .filter(|(uuid, _)| before.iter().any(|l| l.lines.contains_key(*uuid)))
            .max_by_key(|(uuid, (at, _))| (*at, *uuid))
            .and_then(|(_, (_, by))| by.clone());
        let from = before
            .iter()
            .max_by_key(|l| (Some(&l.id) == last.as_ref(), shared(l), Reverse(&l.id)));
        // NOTE: what it cost after the copy was made is not in the copy's totals
        let began = own
            .lines
            .iter()
            .filter(|(uuid, _)| before.iter().all(|l| !l.lines.contains_key(*uuid)))
            .map(|(_, (at, _))| *at)
            .min();
        let from = from.map(|l| {
            let went_on = l
                .lines
                .values()
                .any(|(at, _)| began.is_some_and(|b| *at >= b));
            (l.id.clone(), l.cost.filter(|_| !went_on))
        });
        let skip = before
            .iter()
            .flat_map(|l| l.lines.keys().cloned())
            .collect();
        Ok((skip, from))
    }

    /// The lines of all files of the session `id`; none for one the catalog
    /// does not have.
    fn lines_of(&mut self, conn: &Connection, tree: &Path, id: &str) -> Result<Option<Arc<Lines>>> {
        if let Some(lines) = self.lines.get(id) {
            return Ok(Some(Arc::clone(lines)));
        }
        let mut all: Option<Lines> = None;
        for row in conn
            .prepare_cached(
                "SELECT path, continued_in FROM catalog WHERE id = ?1 ORDER BY last_at DESC",
            )?
            .query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get(1)?)))?
        {
            let (path, continued_in) = row?;
            let read = Lines::read(&tree.join(path), id, continued_in)?;
            match &mut all {
                Some(all) => all.lines.extend(read.lines),
                None => all = Some(read),
            }
        }
        Ok(all.map(|lines| {
            let lines = Arc::new(lines);
            self.lines.insert(id.to_owned(), Arc::clone(&lines));
            lines
        }))
    }
}

/// When something was first said in a session: a prompt from the phone is
/// none in the catalog, Claude's answer to it is.
fn first_text(conn: &Connection, due: &Due) -> Result<Option<i64>> {
    let mut stmt = conn.prepare_cached("SELECT min(at) FROM catalog_texts WHERE session = ?1")?;
    let mut first: Option<i64> = None;
    for (n, _) in &due.files {
        let at: Option<i64> = stmt.query_row([n], |r| r.get(0))?;
        first = first.into_iter().chain(at).min();
    }
    Ok(first)
}

/// The sessions the catalog tells to be of one origin with this: they
/// begin with the same line, or went on in it.
fn noted_relatives(conn: &Connection, due: &Due) -> Result<HashSet<String>> {
    Ok(conn
        .prepare_cached(
            "SELECT id FROM catalog WHERE (first_at = ?1 OR continued_in = ?2) AND id != ?2",
        )?
        .query_map(params![due.first_at, due.id], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Which lines a transcript has, and who wrote them.
#[derive(Debug)]
struct Lines {
    id: String,
    continued_in: Option<String>,
    /// By `uuid`: when, and the session that wrote it (a copy keeps both).
    lines: HashMap<String, (i64, Option<String>)>,
    /// Its last totals.
    cost: Option<Cost>,
}

#[derive(Deserialize)]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    uuid: Option<String>,
    timestamp: Option<String>,
    session_id: Option<String>,
}

impl Lines {
    fn read(path: &Path, id: &str, continued_in: Option<String>) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut file = BufReader::with_capacity(1 << 16, file);
        let (mut lines, mut cost) = (HashMap::new(), None);
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            if file.read_until(b'\n', &mut bytes)? == 0 {
                break;
            }
            let Ok(line) = serde_json::from_slice::<Line>(&bytes) else {
                continue;
            };
            if line.kind == "cost-state" {
                let state = serde_json::from_slice(&bytes).ok();
                cost = state.as_ref().and_then(Cost::of).or(cost);
                continue;
            }
            let at = line.timestamp.as_deref().and_then(parse_rfc3339);
            if let (Some(uuid), Some(at)) = (line.uuid, at)
                && matches!(
                    line.kind.as_str(),
                    "user" | "assistant" | "system" | "attachment"
                )
            {
                lines.insert(uuid, (at, line.session_id));
            }
        }
        Ok(Self {
            id: id.to_owned(),
            continued_in,
            lines,
            cost,
        })
    }

    fn shares(&self, other: &Self) -> bool {
        self.lines.keys().any(|uuid| other.lines.contains_key(uuid))
    }

    /// Whether `other` was copied from this one, given that they share
    /// lines. Never both ways.
    fn precedes(&self, other: &Self) -> bool {
        if self.continued_in.as_deref() == Some(&other.id) {
            return true;
        }
        if other.continued_in.as_deref() == Some(&self.id) {
            return false;
        }
        let wrote = |by: &str| {
            self.lines.iter().any(|(uuid, (_, session))| {
                session.as_deref() == Some(by) && other.lines.contains_key(uuid)
            })
        };
        match (wrote(&self.id), wrote(&other.id)) {
            (true, false) => return true,
            (false, true) => return false,
            _ => {}
        }
        // NOTE: the one that went on by itself first; one that never did was there before
        let alone = |a: &Self, b: &Self| {
            let own = a
                .lines
                .iter()
                .filter(|(uuid, _)| !b.lines.contains_key(*uuid));
            own.map(|(_, (at, _))| *at).min().unwrap_or(i64::MIN)
        };
        (alone(self, other), &self.id) < (alone(other, self), &other.id)
    }
}

/// What the store has of `id`; `db`: the schema it is attached as.
fn stored(conn: &Connection, db: &str, id: &str) -> Result<Stored> {
    let known = conn
        .prepare_cached(&format!(
            "SELECT 1 FROM {db}sessions WHERE uuid = ?1 AND started_at IS NOT NULL"
        ))?
        .exists([id])?;
    let (first, hooked, started) = conn
        .prepare_cached(&format!(
            "SELECT min(at), min(CASE WHEN kind IN ({HOOKED}) THEN at END),
                    min(CASE WHEN kind = 'start' THEN at END)
                FROM {db}events WHERE session_id = (SELECT id FROM {db}sessions WHERE uuid = ?1)"
        ))?
        .query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let totals = conn
        .prepare_cached(&format!(
            "SELECT 1 FROM {db}samples
                WHERE session_id = (SELECT id FROM {db}sessions WHERE uuid = ?1)
                    AND cost_usd IS NOT NULL LIMIT 1"
        ))?
        .exists([id])?;
    Ok(Stored {
        known,
        first,
        hooked,
        started,
        totals,
    })
}

fn is_event(told: &Told, event: &str) -> bool {
    matches!(&told.what, What::Said(env) if env.payload["hook_event_name"] == event)
}

/// Whether a line is of the conversation, not of its frame.
fn says_something(told: &Told) -> bool {
    ["UserPromptSubmit", "MessageDisplay", "PreToolUse"]
        .iter()
        .any(|event| is_event(told, event))
}

/// Whether a row goes before what the store has of a session it knows: the
/// session's own row and its states since are the store's. It did not end
/// where the hub's own record begins: it is only gone until then.
fn fits(msg: &StoreMsg, stored: Stored) -> bool {
    match msg {
        StoreMsg::Event { event, ts, .. } => match event {
            Event::End { .. } => false,
            Event::Start { .. } => stored.started.is_none_or(|at| at > *ts + SAME_START_MS),
            Event::Activity { .. } => stored.first.is_none_or(|first| *ts < first),
            _ => true,
        },
        // NOTE: the status line's totals count from the session's beginning
        StoreMsg::Sample { cost_usd, .. } => cost_usd.is_none() || !stored.totals,
        StoreMsg::Telemetry { .. } => true,
        _ => false,
    }
}

/// The start or the end of a process nobody told of.
fn edge(like: &Envelope, at: i64, event: &str, word: &str) -> Envelope {
    let key = if event == "SessionEnd" {
        "reason"
    } else {
        "source"
    };
    let mut payload = json!({
        "session_id": like.payload["session_id"],
        "cwd": like.payload["cwd"],
        "hook_event_name": event,
    });
    payload[key] = word.into();
    Envelope {
        ts: at,
        payload,
        source: Source::Hook,
        ..like.clone()
    }
}

/// The subagents' transcripts of a session: id, type and file; those of a
/// workflow stand in directories of their own.
fn subagents(transcript: &Path) -> Vec<(String, String, PathBuf)> {
    let mut out = Vec::new();
    let mut dirs = vec![(transcript.with_extension("").join("subagents"), 0)];
    while let Some((dir, deep)) = dirs.pop() {
        for file in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = file.path();
            if file.file_type().is_ok_and(|t| t.is_dir()) {
                if deep < SUBAGENT_DIRS {
                    dirs.push((path, deep + 1));
                }
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let id = name
                .strip_prefix("agent-")
                .and_then(|n| n.strip_suffix(".jsonl"));
            let Some(id) = id.map(str::to_owned) else {
                continue;
            };
            let meta = std::fs::read(path.with_extension("meta.json")).ok();
            let meta: Option<Value> = meta.and_then(|m| serde_json::from_slice(&m).ok());
            let kind = meta.as_ref().and_then(|m| m["agentType"].as_str());
            let kind = kind.unwrap_or("general-purpose").to_owned();
            out.push((id, kind, path));
        }
    }
    out.sort();
    out
}

/// Notes that `id` goes on from `from` as a copy, unless the hub saw which
/// one it does.
fn link(tx: &Transaction<'_>, host: &str, id: &str, from: &str) -> Result<()> {
    if let Some(ts) = sessions::link(tx, id, from, now_ms())? {
        let msg = StoreMsg::Event {
            ts,
            session: id.to_owned(),
            event: Event::Continues {
                session: from.to_owned(),
                from_model: None,
                from_effort: None,
                model: None,
                effort: None,
            },
        };
        store::write_in(tx, &[(host.to_owned(), msg)])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
