//! Session state. Every input is applied here; I/O lives in the callers.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    actions::valid_model,
    agent_message,
    ask::Answer,
    attachments,
    model::{
        Activity, Ask, AskKind, Claim, HostStatus, Kind, Limit, Message, MoveStep, Moving,
        PARKED_AFTER_MS, ProcInfo, RateLimits, Resolved, Resources, ScopedLimit, Session, Stamped,
        Step, Subagent, Task, TaskStatus, ToolRun, Turn, WindowRef,
    },
    task_notification,
    util::{tail, truncate},
    wire::{Envelope, Source},
    workspace::Workspaces,
    wrap_up,
};

const GONE_RETENTION_MS: i64 = 10 * 60 * 1000;
/// Hooks are authoritative; `claude agents` only corrects state after this much hook silence.
const HOOK_QUIET_MS: i64 = 10_000;
const PENDING_WINDOW_MS: i64 = 30_000;
const SAMPLE_EVERY_MS: i64 = 60_000;
const SAMPLE_MIN_GAP_MS: i64 = 5_000;
const SUMMARY_LEN: usize = 160;
/// Bytes of a Bash command kept with its event, for the Shell view.
const COMMAND_LEN: usize = 4096;
const DEFAULT_TOOL_OUTPUT: usize = 8192;
const COMPACT_SUMMARY_LEN: usize = 8192;
const MAX_SUBAGENTS: usize = 32;
const MAX_PENDING_AGENTS: usize = 8;
/// Subagents of a session whose call is remembered, for one woken later.
const MAX_CALLED_AGENTS: usize = 64;
const MAX_TASKS: usize = 100;
const MAX_TASK_FORMS: usize = 64;
/// What a finished subagent said, kept on the live session with each of
/// them; the full text lives in events.
const SAID_LEN: usize = 300;
/// Prompt and reply text kept on the live session; full text lives in events.
pub const PREVIEW_LEN: usize = 1200;
const MESSAGE_TAIL: usize = 800;
const MESSAGE_MAX: usize = 32 * 1024;
const MAX_STREAMS: usize = 8;
const PROC_SAMPLE_EVERY_MS: i64 = 60_000;
/// A session starting this soon after Claude ran `claude --bg` is its child.
const SPAWN_LINK_MS: i64 = 60_000;
const MAX_OUTBOX: usize = 10;
const MAX_ASKS: usize = 8;
/// A finished job left asleep this long stops showing as open; Continue
/// still brings it back.
const ASLEEP_KEEP_MS: i64 = 7 * 24 * 3_600_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub id: u64,
    pub app_id: String,
    pub title: String,
    pub focused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum NiriEvent {
    Windows(Vec<Window>),
    WindowChanged(Window),
    WindowClosed(u64),
    Focus(Option<u64>),
}

/// One entry of `claude agents --json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEntry {
    pub session_id: String,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    /// A background session's job state: `working`, `blocked` (it waits
    /// for an answer), `done` (ready for the next prompt; finished jobs are
    /// only listed with `--all`), `failed`, `stopped`. `blocked` and `done`
    /// may have no process left: a reply restarts it.
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub waiting_for: Option<String>,
    #[serde(default)]
    pub started_at: Option<i64>,
    /// The git branch of `cwd`, added by the collector (not part of
    /// `claude agents`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

impl AgentEntry {
    /// A background job waiting for its next prompt with no process left.
    pub fn asleep(&self) -> bool {
        self.kind.as_deref() == Some("background")
            && self.pid.is_none()
            && matches!(self.state.as_deref(), Some("done" | "blocked"))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StoreMsg {
    /// A machine's worktrees as it reported them, for the log of them
    /// over time.
    Worktrees {
        ts: i64,
        seen: Vec<crate::worktrees::log::Seen>,
    },
    Event {
        ts: i64,
        session: String,
        kind: &'static str,
        data: Value,
    },
    Sample {
        ts: i64,
        session: String,
        model: Option<String>,
        context_pct: Option<f64>,
        cost_usd: Option<f64>,
        lines_added: Option<u64>,
        lines_removed: Option<u64>,
        five_hour: Option<f64>,
        seven_day: Option<f64>,
    },
    /// Process tree usage, averaged (CPU) or peaked (memory) over a minute.
    ProcSample {
        ts: i64,
        session: String,
        cpu_pct: f64,
        mem_bytes: u64,
        procs: u32,
    },
    /// The owner went on with a session Claude had started: it is theirs.
    Adopted {
        session: String,
    },
    Session {
        id: String,
        cwd: String,
        name: Option<String>,
        title: Option<String>,
        kind: Kind,
        started_at: i64,
        ended_at: Option<i64>,
        branch: Option<String>,
        launched: bool,
        /// The explicit project (None leaves a stored one alone; only
        /// `Placed` takes one away).
        project: Option<String>,
        /// The workspace, and the project the session counts under (the
        /// explicit one, else that of the directory it started in). Once
        /// a workspace is stored, only an explicit project or `Placed`
        /// changes them.
        workspace: Option<String>,
        place: Option<String>,
        /// The session it continues as a copy (None leaves a stored one alone).
        continues: Option<String>,
        /// The session that started it (None leaves a stored one alone; only
        /// `Adopted` takes it away).
        parent: Option<String>,
        /// What it runs on (None leaves a stored one alone).
        model: Option<String>,
        model_id: Option<String>,
        effort: Option<String>,
    },
    /// The owner moved the session: `project` is the explicit one, None
    /// when its directory decides, and `place` what it counts under now.
    Placed {
        session: String,
        project: Option<String>,
        place: Option<String>,
    },
    /// A scoped limit read from `/usage`.
    Limit {
        ts: i64,
        limit: ScopedLimit,
    },
    /// The session's claim changed; None drops it.
    Claim {
        session: String,
        claim: Option<Claim>,
    },
    /// A draft the panel writes (see `drafts`); `DraftRemove` drops one.
    Draft {
        key: String,
        text: String,
        at: i64,
    },
    DraftRemove {
        key: String,
    },
    /// One OpenTelemetry metric point or event Claude Code exported.
    Telemetry {
        ts: i64,
        session: String,
        name: String,
        data: Value,
    },
    /// The host's status as the hub keeps it across restarts.
    Host(Box<HostStatus>),
    /// The owner forgot the host.
    ForgetHost,
}

/// What an input changed; the hub turns this into broadcasts and writes.
#[derive(Debug, Default)]
pub struct Effects {
    pub touched: BTreeSet<String>,
    pub created: Vec<String>,
    pub removed: Vec<String>,
    pub store: Vec<StoreMsg>,
    pub rate_limits: bool,
    /// Resolved sessions whose wrap-up turn ended: the hub closes them.
    pub close: Vec<String>,
}

/// The model and effort a session runs (or ran) on, as far as the hub knows.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RanOn {
    pub model: Option<String>,
    /// What `claude --model` takes for it.
    pub model_id: Option<String>,
    pub effort: Option<String>,
}

impl From<&Session> for RanOn {
    fn from(s: &Session) -> Self {
        Self {
            model: s.model.clone(),
            model_id: s.model_id.clone(),
            effort: s.effort.clone(),
        }
    }
}

/// The copy of a session on the machine it left, as the one it goes on on
/// takes it over ([`State::arrived`]).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Departed {
    pub host: String,
    pub ran_on: RanOn,
    /// `YourTurn` or `Parked`, and since when, when it was left so.
    pub waiting: Option<(Activity, i64)>,
}

impl From<&Session> for Departed {
    fn from(s: &Session) -> Self {
        Self {
            host: s.host.clone(),
            ran_on: RanOn::from(s),
            waiting: matches!(s.activity, Activity::YourTurn | Activity::Parked)
                .then_some((s.activity, s.activity_since)),
        }
    }
}

/// Persisted fields used to refill a session first seen after a daemon restart.
#[derive(Debug, Default)]
pub struct Restored {
    /// The machine the store has it on; none for a session it never had.
    pub host: Option<String>,
    pub prompt: Option<Stamped>,
    pub reply: Option<Stamped>,
    pub title: Option<String>,
    /// When the session first appeared, so a hub restart keeps its start.
    pub started_at: Option<i64>,
    pub hooked: bool,
    pub turn: Option<Turn>,
    pub tasks: Vec<Task>,
    pub inbox: Vec<Message>,
    pub claim: Option<Claim>,
    pub branch: Option<String>,
    pub launched: bool,
    pub resolved: Option<Resolved>,
    /// The explicit project, when one was set.
    pub project: Option<String>,
    /// The workspace and the project it was placed in, once it was.
    pub place: Option<(String, Option<String>)>,
    /// The session it continues as a copy, and the newest that continues it.
    pub continues: Option<String>,
    pub continued_as: Option<String>,
    /// The session that started it.
    pub parent: Option<String>,
    /// What it last ran on: a hub restart keeps it until the next hook.
    pub ran_on: RanOn,
    /// When the session itself last did something the store kept: the
    /// last event a hook of its own wrote, none without one.
    pub last_event_at: Option<i64>,
    /// The waiting state the store left it in (`YourTurn` or `Parked`) and
    /// its hand-over, the time that state counts from; none when it last
    /// worked, ended or was never seen waiting.
    pub waiting: Option<(Activity, i64)>,
    /// The subagents it had, the newest last.
    pub called: Vec<CalledAgent>,
}

/// A subagent the session had: named again when a message wakes it, and
/// listed again when it still works after a hub restart.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CalledAgent {
    pub id: String,
    /// The `tool_use_id` of the Agent call it was taken to be started by.
    pub call: Option<String>,
    pub agent_type: String,
    pub description: Option<String>,
    /// The subagent that started it; none for the main thread.
    pub by: Option<String>,
    /// When its last run began, and its tool calls in it as the store has
    /// them.
    pub started_at: i64,
    pub tools: u32,
    /// That run is over.
    pub ended: bool,
}

/// How sure it is which session started one.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Link {
    /// Nothing told yet.
    #[default]
    Untold,
    /// Guessed by the time, or gone on with by somebody: not its parent any
    /// more once the poll finds it in a terminal.
    Guessed,
    /// Told by the process, by what its start printed, or by the store.
    Known,
}

#[derive(Debug, Default)]
struct Aux {
    last_hook_at: i64,
    kind_known: bool,
    missing_polls: u8,
    pending_window: Option<(u64, i64)>,
    last_sample: Option<(i64, Option<f64>)>,
    /// `agent_id` of the pending permission request (None = main thread).
    permission_agent: Option<String>,
    /// When each agent (None = main thread) last got a tool result: a
    /// permission prompt from before then is already answered.
    resolved_at: HashMap<Option<String>, i64>,
    /// Agent calls awaiting SubagentStart.
    pending_agents: Vec<AgentCall>,
    /// The subagents it had, the newest last.
    called: Vec<CalledAgent>,
    /// SendMessage calls on their way: one that wakes a finished subagent
    /// is what its next SubagentStart is about.
    sent: Vec<AgentCall>,
    /// How sure the session's parent is.
    link: Link,
    /// The owner went on with a session Claude had started.
    adopted: bool,
    /// TaskCreate `activeForm` by subject, until the task id is known.
    task_forms: HashMap<String, String>,
    /// Text of assistant messages still streaming, by `message_id`.
    streams: HashMap<String, String>,
    /// Title from `ccdash rename` that Claude Code has not adopted yet.
    pending_title: Option<String>,
    proc_window: Option<ProcWindow>,
    /// The time of the hook that stopped the turn for an interrupt from
    /// the panel: a PreToolUse from then arriving later changes nothing.
    interrupted_at: Option<i64>,
    /// The last poll read this session's job as `done`.
    job_done: bool,
    /// The process that left this session, and when: `/clear` goes on in
    /// it under a new id.
    left: Option<(u32, i64)>,
}

impl Aux {
    /// Forgets the calls of one that is done (none: the main thread): one
    /// refused in the terminal is told by no hook.
    fn drop_calls_of(&mut self, by: Option<&str>) {
        self.pending_agents.retain(|c| c.by.as_deref() != by);
        self.sent.retain(|c| c.by.as_deref() != by);
    }

    /// Its process is gone, and what ran in it.
    fn end_agents(&mut self) {
        self.called.iter_mut().for_each(|c| c.ended = true);
    }
}

/// An Agent call, or a SendMessage to a subagent: what SubagentStart does
/// not tell of it.
#[derive(Debug, Clone, Default)]
struct AgentCall {
    /// The call's `tool_use_id`.
    call: Option<String>,
    /// Whom a SendMessage is to: an `agent_id`, or a name.
    to: Option<String>,
    agent_type: String,
    description: Option<String>,
    /// What the subagent is told to do.
    prompt: String,
    /// The subagent that made the call; none for the main thread.
    by: Option<String>,
}

/// Process samples collected since the last stored one.
#[derive(Debug)]
struct ProcWindow {
    since: i64,
    cpu_sum: f64,
    polls: u32,
    mem_max: u64,
    procs_max: u32,
}

/// One poll of a session's process tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcPoll {
    pub session: String,
    pub cpu_pct: f64,
    pub mem_bytes: u64,
    pub procs: u32,
    pub top: Vec<ProcInfo>,
    /// Session id this process was forked from (`--fork-session --resume`).
    pub forked_from: Option<String>,
}

pub struct State {
    host: String,
    terminals: Vec<String>,
    workspaces: Workspaces,
    /// Bytes of a tool's output kept with its event (`store.tool_output_bytes`).
    tool_output_bytes: usize,
    sessions: HashMap<String, Session>,
    aux: HashMap<String, Aux>,
    rate_limits: Option<RateLimits>,
    windows: HashMap<u64, Window>,
    focused: Option<u64>,
    /// `(session, ts)` of Bash calls that started a background session.
    spawns: Vec<(String, i64)>,
    /// Background sessions Claude Code told a session it started, by their
    /// short id, until they turn up: `(short id, parent, at)`.
    backgrounded: Vec<(String, String, i64)>,
    /// Claude processes connected through `ccdash channel`.
    channel_pids: HashSet<u32>,
    /// Pids the collector reported as no longer running.
    dead: HashSet<u32>,
    /// Background sessions the store has open, until the poll lists them:
    /// after a hub restart they are the sleeping jobs that come back.
    open_jobs: HashSet<String>,
}

impl State {
    pub fn new(host: String, terminals: Vec<String>, workspaces: Workspaces) -> Self {
        Self {
            host,
            terminals,
            workspaces,
            tool_output_bytes: DEFAULT_TOOL_OUTPUT,
            sessions: HashMap::new(),
            aux: HashMap::new(),
            rate_limits: None,
            windows: HashMap::new(),
            focused: None,
            spawns: Vec::new(),
            backgrounded: Vec::new(),
            channel_pids: HashSet::new(),
            dead: HashSet::new(),
            open_jobs: HashSet::new(),
        }
    }

    /// Caps the output stored with tool events; 0 keeps none.
    pub fn with_tool_output_bytes(mut self, bytes: usize) -> Self {
        self.tool_output_bytes = bytes;
        self
    }

    /// Takes the background sessions the store has open (see `open_jobs`).
    pub fn with_open_jobs(mut self, jobs: HashSet<String>) -> Self {
        self.open_jobs = jobs;
        self
    }

    /// Takes the collector's word on which known pids have exited; the
    /// hub has no `/proc` of that machine.
    pub fn report_dead(&mut self, dead: &[u32]) {
        self.dead = dead.iter().copied().collect();
    }

    fn alive(&self, pid: Option<u32>) -> bool {
        pid.is_some_and(|pid| !self.dead.contains(&pid))
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.get(id)
    }

    pub fn rate_limits(&self) -> Option<&RateLimits> {
        self.rate_limits.as_ref()
    }

    /// Finds a session by full id, background short id, or unique id prefix.
    pub fn resolve(&self, key: &str) -> Option<&Session> {
        if let Some(s) = self.sessions.get(key) {
            return Some(s);
        }
        if let Some(s) = self
            .sessions
            .values()
            .find(|s| s.short_id.as_deref() == Some(key))
        {
            return Some(s);
        }
        let mut hits = self.sessions.values().filter(|s| s.id.starts_with(key));
        match (hits.next(), hits.next()) {
            (Some(s), None) => Some(s),
            _ => None,
        }
    }

    /// Gives a session this reducer just created what the store kept of
    /// it, so a hub restart reads as none.
    ///
    /// A session a poll found takes its own last event from the store
    /// instead of the poll's time; one no hook ever spoke for has none and
    /// keeps the time it was found. One the step left idle or, by a poll's
    /// word, waiting goes on in the waiting state the store has it in,
    /// from its hand-over, and the step's own transitions of it are not
    /// stored: nothing changed. What a hook said in this step stands.
    ///
    /// # Arguments
    ///
    /// * `id` - The session, one of the step's `fx.created`.
    /// * `saved` - What the store kept of it.
    /// * `fx` - The step's effects, before they are stored.
    pub fn restore(&mut self, id: &str, saved: Restored, fx: &mut Effects) {
        if let Some(s) = self.sessions.get_mut(id) {
            // NOTE: before `hooked` is restored: a hook or its status line made it just now
            let spoke = s.hooked;
            s.prompt = s.prompt.take().or(saved.prompt);
            s.reply = s.reply.take().or(saved.reply);
            s.title = s.title.take().or(saved.title);
            if let Some(t) = saved.started_at {
                s.started_at = s.started_at.min(t);
            }
            if !spoke && let Some(at) = saved.last_event_at {
                s.last_event_at = at;
            }
            let found_waiting = matches!(s.activity, Activity::YourTurn | Activity::Parked);
            if let Some((activity, since)) = saved.waiting
                && (s.activity == Activity::Idle || (found_waiting && !spoke))
            {
                s.activity = activity;
                s.activity_since = since;
                fx.store.retain(|msg| {
                    !matches!(msg, StoreMsg::Event { session, kind: "activity", .. } if session == id)
                });
            }
            s.hooked |= saved.hooked;
            s.turn = s.turn.take().or(saved.turn);
            if s.tasks.is_empty() {
                s.tasks = saved.tasks;
            }
            if s.inbox.is_empty() {
                s.inbox = saved.inbox;
            }
            s.claim = s.claim.take().or(saved.claim);
            s.branch = s.branch.take().or(saved.branch);
            s.launched |= saved.launched;
            s.resolved = s.resolved.or(saved.resolved);
            s.continues = s.continues.take().or(saved.continues);
            s.continued_as = s.continued_as.take().or(saved.continued_as);
            let aux = self.aux.entry(id.to_owned()).or_default();
            let mut called = saved.called;
            called.retain(|c| aux.called.iter().all(|own| own.id != c.id));
            // NOTE: the hook that made the session may be a subagent's end
            for msg in &mut fx.store {
                if let StoreMsg::Event {
                    ts,
                    session,
                    kind: "subagent",
                    data,
                    ..
                } = msg
                    && session == id
                    && let Some(known) = called.iter_mut().find(|c| data["agent"] == *c.id)
                    && !known.ended
                {
                    known.ended = true;
                    data["description"] = json!(known.description);
                    data["by"] = json!(known.by);
                    data["ms"] = (*ts - known.started_at).into();
                    data["tools"] = known.tools.into();
                }
            }
            called.append(&mut aux.called);
            aux.called = called;
            if s.parent.is_none() && saved.parent.is_some() && !aux.adopted {
                s.parent = saved.parent;
                if aux.link == Link::Untold {
                    aux.link = Link::Known;
                }
            }
            s.model = s.model.take().or(saved.ran_on.model);
            s.model_id = s.model_id.take().or(saved.ran_on.model_id);
            s.effort = s.effort.take().or(saved.ran_on.effort);
            let placed = saved.place.is_some() || saved.project.is_some();
            if let Some((workspace, project)) = saved.place {
                s.workspace = Some(workspace);
                if !s.project_pinned {
                    s.project = project;
                }
            }
            if !s.project_pinned
                && let Some(project) = saved.project
            {
                s.project = Some(project);
                s.project_pinned = true;
            }
            if !placed {
                self.inherit(id, fx);
            }
        }
    }

    /// Puts a session that is in no project into the one it came out of:
    /// that of the session which started it (an agent, a fork), else of
    /// the one its process ran until now (`/clear`, `/branch`).
    fn inherit(&mut self, id: &str, fx: &mut Effects) {
        let Some(s) = self.sessions.get(id) else {
            return;
        };
        if s.project.is_some() || s.project_pinned {
            return;
        }
        let same_process = |o: &Session| {
            let Some(pid) = s.pid else { return false };
            let left = self.aux.get(&o.id).and_then(|a| a.left);
            (o.pid == Some(pid) && o.activity != Activity::Gone)
                || left.is_some_and(|(p, at)| p == pid && s.last_event_at - at <= SPAWN_LINK_MS)
        };
        let from = s
            .parent
            .as_ref()
            .and_then(|parent| self.sessions.get(parent))
            .or_else(|| {
                self.sessions
                    .values()
                    .filter(|o| o.id != id && same_process(o))
                    .max_by_key(|o| o.last_event_at)
            })
            .filter(|o| o.workspace.is_some() && o.workspace == s.workspace);
        if let Some(project) = from.and_then(|o| o.project.clone()) {
            self.set_project(id, Some(project), fx);
        }
    }

    /// Drops a session this step created whose row could not be read:
    /// where it belongs is not known, so it is not shown. Its next report
    /// makes it again.
    pub fn unread(&mut self, id: &str) {
        self.sessions.remove(id);
        self.aux.remove(id);
    }

    /// Pins the session's project (the launch, a `claim`, the panel), or
    /// with None lets the directory decide again; true when it is known.
    /// The caller checks the name against the known projects.
    pub fn set_project(&mut self, id: &str, project: Option<String>, fx: &mut Effects) -> bool {
        let Some(s) = self.sessions.get_mut(id) else {
            return false;
        };
        let (project, pinned) = match project {
            Some(p) => (Some(p), true),
            None => (
                self.workspaces
                    .locate(&self.host, &s.cwd)
                    .and_then(|(_, p)| p),
                false,
            ),
        };
        if s.project != project || s.project_pinned != pinned {
            s.project = project;
            s.project_pinned = pinned;
            fx.store.push(session_row(s, None));
            fx.store.push(StoreMsg::Placed {
                session: id.to_owned(),
                project: s.project.clone().filter(|_| pinned),
                place: s.project.clone(),
            });
            fx.touched.insert(id.to_owned());
        }
        true
    }

    /// The hub's workspaces, or this machine's directories of them, are
    /// others than before: a session placed in none, or in one that is no
    /// more, is placed by its directory again. The rows are the caller's to
    /// change.
    pub fn workspaces_changed(&mut self, fx: &mut Effects) {
        let kept = self.workspaces.kept_names();
        for (id, s) in &mut self.sessions {
            let is = s.workspace.as_deref();
            if is.is_some_and(|is| kept.iter().any(|id| id == is)) {
                continue;
            }
            let (workspace, project) = self
                .workspaces
                .locate(&self.host, &s.cwd)
                .map_or((None, None), |(ws, project)| (Some(ws), project));
            if s.workspace != workspace {
                s.workspace = workspace;
                if !s.project_pinned {
                    s.project = project;
                }
                fx.touched.insert(id.clone());
            }
        }
    }

    /// Flags the session as started from the panel, under the launch's
    /// project; true when it is known.
    pub fn set_launched(&mut self, id: &str, project: Option<&str>, fx: &mut Effects) -> bool {
        let Some(s) = self.sessions.get_mut(id) else {
            return false;
        };
        let pin = project.filter(|_| !s.project_pinned);
        if !s.launched || pin.is_some() {
            s.launched = true;
            if let Some(p) = pin {
                s.project = Some(p.to_owned());
                s.project_pinned = true;
            }
            fx.store.push(session_row(s, None));
            fx.touched.insert(id.to_owned());
        }
        true
    }

    /// Ends the session on the owner's word (a ghost, or one on a host
    /// whose collector is offline); a later report brings it back.
    pub fn forget(&mut self, id: &str, now: i64, fx: &mut Effects) {
        self.mark_gone(id, now, "forgotten", fx);
    }

    /// Ends the session its host stopped: Claude Code keeps listing a
    /// stopped job as `done`, so the poll would not.
    pub fn stopped(&mut self, id: &str, now: i64, fx: &mut Effects) {
        self.mark_gone(id, now, "stopped", fx);
    }

    /// Waking it made a copy, which goes on under its own id.
    pub fn replaced(&mut self, id: &str, now: i64, fx: &mut Effects) {
        self.mark_gone(id, now, "copied", fx);
    }

    /// Links `id` to the session it continues as a copy and marks the seam
    /// in its chat, with what `from` ran on (when the hub still knew) and
    /// what the copy starts on. False when `id` is unknown or already
    /// continues a session.
    pub fn continues(&mut self, id: &str, from: &str, ran_on: &RanOn, fx: &mut Effects) -> bool {
        let Some(s) = self.sessions.get_mut(id) else {
            return false;
        };
        if s.continues.is_some() || id == from {
            return false;
        }
        s.continues = Some(from.to_owned());
        // NOTE: stamped with the copy's start (its host's clock, like its prompts), so it leads its chat
        record(
            &mut fx.store,
            s.started_at,
            id,
            "continues",
            json!({
                "session": from,
                "from_model": ran_on.model,
                "from_effort": ran_on.effort,
                "model": s.model,
                "effort": s.effort,
            }),
        );
        fx.store.push(session_row(s, None));
        fx.touched.insert(id.to_owned());
        true
    }

    /// Notes `copy` as the session that continues `id`; false when `id`
    /// is not one of this host's.
    pub fn continued_as(&mut self, id: &str, copy: &str, fx: &mut Effects) -> bool {
        let Some(s) = self.sessions.get_mut(id) else {
            return false;
        };
        if s.continued_as.as_deref() != Some(copy) {
            s.continued_as = Some(copy.to_owned());
            fx.touched.insert(id.to_owned());
        }
        true
    }

    /// Marks the session as on its way to go on as `to` says, or no longer
    /// with None; false when it is not open here.
    pub fn set_moving(&mut self, id: &str, to: Option<Moving>, fx: &mut Effects) -> bool {
        let Some(s) = self
            .sessions
            .get_mut(id)
            .filter(|s| s.activity != Activity::Gone)
        else {
            return false;
        };
        if s.moving != to {
            s.moving = to;
            fx.touched.insert(id.to_owned());
        }
        true
    }

    /// Its host stopped it for a restart: a turn it was in is over, and it
    /// sleeps until it goes on.
    pub fn rest(&mut self, id: &str, now: i64, fx: &mut Effects) {
        let busy = match self.sessions.get(id).map(|s| s.activity) {
            None | Some(Activity::Gone) => return,
            Some(activity) => matches!(activity, Activity::Working | Activity::Permission),
        };
        if busy {
            self.interrupted(id, now, fx);
        }
        self.fall_asleep(id, fx);
    }

    /// The restart failed: the session is where it was, on your turn, with
    /// why. Where Claude Code no longer lists its job, the poll ends it.
    pub fn move_failed(&mut self, id: &str, error: &str, now: i64, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        s.moving = None;
        if s.activity == Activity::Gone {
            return;
        }
        s.waiting_for = Some(format!("error: {error}"));
        set_activity(s, Activity::YourTurn, now, &mut fx.store);
        fx.touched.insert(id.to_owned());
    }

    /// Another machine has the session now: this copy is over, the session
    /// is not, so its chat gets no end and its row stays open.
    pub fn left(&mut self, id: &str, ts: i64, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        s.moving = None;
        if s.activity == Activity::Gone {
            return;
        }
        s.tool = None;
        s.waiting_for = None;
        s.subagents.clear();
        if let Some(aux) = self.aux.get_mut(id) {
            aux.end_agents();
        }
        s.resolved = None;
        s.claim = None;
        s.asleep = false;
        s.pid = None;
        sync_channel(s, &self.channel_pids);
        set_activity(s, Activity::Gone, ts, &mut fx.store);
        fx.touched.insert(id.to_owned());
    }

    /// Forgets this host's copy of a session that went on elsewhere since,
    /// so that its next report makes it anew, from what the store has of it
    /// by then ([`Self::restore`]), and not from where this copy stopped.
    pub fn drop_copy(&mut self, id: &str) {
        self.sessions.remove(id);
        self.aux.remove(id);
    }

    /// What the machine a session left still knew of it goes on here: the
    /// store may be a moment behind it.
    pub fn take_over(&mut self, id: &str, from: &Session, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        let newer = |here: &mut Option<Stamped>, there: &Option<Stamped>| {
            if there.as_ref().map(|t| t.at) > here.as_ref().map(|h| h.at) {
                here.clone_from(there);
            }
        };
        newer(&mut s.prompt, &from.prompt);
        newer(&mut s.reply, &from.reply);
        if from.title.is_some() {
            s.title.clone_from(&from.title);
        }
        if from.turn.as_ref().map(|t| t.started_at) >= s.turn.as_ref().map(|t| t.started_at) {
            s.turn.clone_from(&from.turn);
            s.tasks.clone_from(&from.tasks);
        }
        s.project_pinned = from.project_pinned;
        s.project.clone_from(&from.project);
        s.workspace.clone_from(&from.workspace);
        s.started_at = s.started_at.min(from.started_at);
        s.launched |= from.launched;
        s.claim = s.claim.take().or_else(|| from.claim.clone());
        fx.touched.insert(id.to_owned());
    }

    /// The session came here from another machine (or went on here with
    /// something changed): writes the seam into its chat, and leaves it
    /// waiting on you if it was.
    ///
    /// # Arguments
    ///
    /// * `from` - Its copy where it was.
    /// * `to` - What it was asked to go on on, as far as that is known.
    /// * `ts` - When this host opened it, on its own clock.
    pub fn arrived(
        &mut self,
        id: &str,
        from: &Departed,
        to: &RanOn,
        behind: &[String],
        ts: i64,
        fx: &mut Effects,
    ) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        s.moving = None;
        let ran_on = &from.ran_on;
        // NOTE: by id where both have one: Claude Code names a model in more than one way
        let other_model = match (&ran_on.model_id, &to.model_id) {
            (Some(was), Some(is)) => was != is,
            _ => ran_on.model != to.model,
        };
        let model = to.model.clone().filter(|_| other_model);
        let effort = to.effort.clone().filter(|_| ran_on.effort != to.effort);
        if model.is_some() {
            s.model.clone_from(&model);
            s.model_id.clone_from(&to.model_id);
        } else if ran_on.model.is_some() && s.model_id == ran_on.model_id {
            // NOTE: the start's hook only has the id
            s.model.clone_from(&ran_on.model);
        }
        if effort.is_some() {
            s.effort.clone_from(&effort);
        }
        record(
            &mut fx.store,
            ts,
            id,
            "moved",
            json!({
                "from": from.host,
                "to": s.host,
                "from_model": ran_on.model,
                "from_effort": ran_on.effort,
                "model": model,
                "effort": effort,
                "behind": behind,
            }),
        );
        if let Some((activity, since)) = from.waiting
            && matches!(s.activity, Activity::Idle | Activity::Parked)
        {
            set_activity(s, activity, ts, &mut fx.store);
            // NOTE: what waits on you has waited since it was handed over
            s.activity_since = since;
        }
        // NOTE: a row that says it is here and open, whatever the other machine wrote last
        fx.store.push(session_row(s, None));
        fx.touched.insert(id.to_owned());
    }

    /// The owner's reply is on its way to a sleeping session as the prompt
    /// that restarts it.
    pub fn waking(&mut self, id: &str, text: &str, now: i64, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        s.outbox.clear();
        s.waiting_for = None;
        set_activity(s, Activity::Working, now, &mut fx.store);
        // NOTE: the poll reads the job as finished until the process is back
        self.aux.entry(id.to_owned()).or_default().last_hook_at = now;
        self.sent_reply(id, text, now, fx);
    }

    /// Waking it failed: back on your turn, with why.
    pub fn wake_failed(&mut self, id: &str, error: &str, now: i64, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        if s.activity == Activity::Gone {
            return;
        }
        s.waiting_for = Some(format!("error: waking it failed: {error}"));
        set_activity(s, Activity::YourTurn, now, &mut fx.store);
        fx.touched.insert(id.to_owned());
    }

    /// Shows the messages waiting for the session's next prompt; true
    /// when that changed anything.
    pub fn set_inbox(&mut self, id: &str, inbox: Vec<Message>, fx: &mut Effects) -> bool {
        let Some(s) = self.sessions.get_mut(id) else {
            return false;
        };
        if s.inbox == inbox {
            return false;
        }
        s.inbox = inbox;
        fx.touched.insert(id.to_owned());
        true
    }

    /// Sets or clears what the session says it is working on.
    pub fn set_claim(&mut self, id: &str, claim: Option<Claim>, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        if s.claim == claim {
            return;
        }
        s.claim = claim.clone();
        fx.store.push(StoreMsg::Claim {
            session: id.to_owned(),
            claim,
        });
        fx.touched.insert(id.to_owned());
    }

    pub fn apply(&mut self, env: &Envelope, fx: &mut Effects) {
        match env.source {
            Source::Hook => self.hook(env, fx),
            Source::Statusline => self.statusline(env, fx),
        }
    }

    fn hook(&mut self, env: &Envelope, fx: &mut Effects) {
        let p = &env.payload;
        let (Some(id), Some(event)) = (str_of(p, "session_id"), str_of(p, "hook_event_name"))
        else {
            return;
        };
        let ts = env.ts;
        if event == "SessionEnd" {
            let pid = env
                .pid
                .or_else(|| self.sessions.get(id).and_then(|s| s.pid));
            if let Some(aux) = self.aux.get_mut(id) {
                aux.left = pid.map(|pid| (pid, ts));
            }
            // NOTE: Claude Code retires idle background processes: the job stays, the poll says
            if self.sleeps_on_exit(id) {
                self.fall_asleep(id, fx);
            } else {
                self.mark_gone(id, ts, str_of(p, "reason").unwrap_or("ended"), fx);
            }
            return;
        }
        self.ensure(id, str_of(p, "cwd"), ts, ts, fx);

        let store = &mut fx.store;
        let aux = self.aux.entry(id.to_owned()).or_default();
        aux.last_hook_at = ts;
        let s = self.sessions.get_mut(id).expect("ensured above");
        let ran_on = RanOn::from(&*s);
        s.hooked = true;
        s.last_event_at = ts;
        if let Some(pid) = env.pid {
            if s.asleep || s.pid.is_some_and(|old| old != pid) {
                s.opened_at = ts;
            }
            s.pid = Some(pid);
            s.asleep = false;
            sync_channel(s, &self.channel_pids);
        }
        if let Some(remote) = &env.remote_id {
            s.remote_url = Some(remote_url(remote));
        }
        // NOTE: once private, always: the hub drops what it kept of it before
        s.private_chat |= env.private;
        if let Some(cwd) = str_of(p, "cwd")
            && cwd != s.cwd
        {
            s.cwd = cwd.to_owned();
            // NOTE: placed once: a `cd` never moves a session to another project or out of a private one
            if s.workspace.is_none()
                && let Some((workspace, project)) = self.workspaces.locate(&self.host, cwd)
            {
                s.workspace = Some(workspace);
                if !s.project_pinned {
                    s.project = project;
                }
                store.push(session_row(s, None));
            }
        }
        if let Some(mode) = str_of(p, "permission_mode") {
            s.permission_mode = Some(mode.to_owned());
        }
        if let Some(effort) = p.get("effort").and_then(effort_of) {
            s.effort = Some(effort);
        }
        let mut title_changed = false;
        if let Some(applied) = &env.applied_title {
            aux.pending_title = None;
            s.renaming = false;
            if s.title.as_ref() != Some(applied) {
                s.title = Some(applied.clone());
                store.push(session_row(s, None));
                title_changed = true;
            }
        }
        if s.activity == Activity::Gone {
            set_activity(s, Activity::Idle, ts, store);
            s.opened_at = ts;
        }

        let tool_name = str_of(p, "tool_name").unwrap_or("?");
        let tool_input = p.get("tool_input").unwrap_or(&Value::Null);
        // Only set inside a subagent (and on Subagent* events, as the subagent's own id).
        let agent_id = str_of(p, "agent_id");
        let mut focus_candidate = false;
        let mut spawned = false;
        let mut parent = None;
        let mut children = Vec::new();
        let mut close = false;
        if let Some(agent) = agent_id.filter(|_| event != "SubagentStart") {
            relist(s, &aux.called, agent);
        }
        match event {
            "SessionStart" => {
                let source = str_of(p, "source").unwrap_or("startup");
                if s.model.is_none() {
                    s.model = str_of(p, "model").map(str::to_owned);
                }
                if let Some(model) = str_of(p, "model").filter(|m| valid_model(m)) {
                    s.model_id = Some(model.to_owned());
                }
                if source == "clear" {
                    s.turn = None;
                    s.tasks.clear();
                    s.subagents.retain(Subagent::runs);
                }
                self.spawns.retain(|(_, at)| ts - at <= SPAWN_LINK_MS);
                self.backgrounded
                    .retain(|(_, _, at)| ts - at <= SPAWN_LINK_MS);
                // NOTE: `env.launch` says nothing: what a launched session starts inherits it too
                let told = env
                    .started_by
                    .clone()
                    .filter(|by| by != id && !s.launched)
                    .or_else(|| {
                        let named = |(short, ..): &(String, _, _)| id.starts_with(short.as_str());
                        let i = self.backgrounded.iter().position(named)?;
                        Some(self.backgrounded.remove(i).1)
                    });
                if let Some(by) = told {
                    // NOTE: one of yours that Claude goes on with stays yours
                    if source != "resume" || s.parent.is_some() {
                        aux.link = Link::Known;
                        if let Some(i) = self.spawns.iter().position(|(from, _)| *from == by) {
                            self.spawns.remove(i);
                        }
                        parent = Some(by);
                    }
                } else if source == "resume" {
                    // NOTE: yours now if a terminal has it; for one last seen in the
                    // background the poll says whether that is so
                    aux.link = Link::Guessed;
                    if s.kind == Kind::Interactive {
                        adopt(s, aux, store);
                    }
                } else if s.parent.is_none()
                    && matches!(source, "startup" | "fork")
                    && let Some(i) = self.spawns.iter().position(|(by, _)| by != id)
                {
                    aux.link = Link::Guessed;
                    parent = Some(self.spawns.remove(i).0);
                }
                spawned = parent.is_some();
                record(store, ts, id, "start", json!({ "source": source }));
                focus_candidate = matches!(source, "startup" | "resume");
            }
            "UserPromptSubmit" => {
                let raw = str_of(p, "prompt").unwrap_or_default();
                // NOTE: Claude Code's or a subagent's message, not one you typed: no prompt, no window
                let notice = task_notification::is(raw);
                let sender = agent_message::sender(raw).filter(|_| !notice);
                let typed = !notice && sender.is_none();
                let relayed = if typed { channel_text(raw) } else { None };
                let text = relayed.as_deref().unwrap_or(raw);
                if relayed.is_some() {
                    s.outbox.clear();
                } else if typed {
                    // NOTE: a wake carries the reply as the session's prompt
                    let sent = truncate(raw.trim(), PREVIEW_LEN);
                    s.outbox.retain(|m| m.text != sent);
                }
                if relayed.as_deref().is_some_and(wrap_up::asked) {
                    if let Some(r) = &mut s.resolved {
                        r.wrapping_up = true;
                    }
                } else if typed {
                    // NOTE: the owner carried on instead
                    s.resolved = None;
                }
                if typed {
                    s.prompt = Some(Stamped {
                        at: ts,
                        text: truncate(text, PREVIEW_LEN),
                    });
                    s.subagents.retain(Subagent::runs);
                }
                s.message = None;
                s.tool = None;
                s.waiting_for = None;
                s.asks.retain(|a| a.kind.held_by_hub());
                s.interrupting = None;
                aux.interrupted_at = None;
                aux.drop_calls_of(None);
                s.turn = Some(Turn {
                    started_at: ts,
                    ..Turn::default()
                });
                if let Some(title) = str_of(p, "session_title").filter(|t| !t.is_empty())
                    && aux.pending_title.is_none()
                    && s.title.as_deref() != Some(title)
                {
                    s.title = Some(title.to_owned());
                    store.push(session_row(s, None));
                    title_changed = true;
                }
                set_activity(s, Activity::Working, ts, store);
                let (kind, data) = match (sender, relayed.is_some()) {
                    _ if notice => (
                        task_notification::KIND,
                        json!({ "text": truncate(raw, MESSAGE_MAX) }),
                    ),
                    // NOTE: named now: a report arrives just before its SubagentStop
                    (Some(from), _) => {
                        let agent = s.subagents.iter().find(|a| a.id == from);
                        (
                            agent_message::KIND,
                            json!({
                                "text": truncate(raw, MESSAGE_MAX),
                                "name": agent.and_then(|a| a.description.as_deref()),
                                "agent_type": agent.map(|a| a.agent_type.as_str()),
                            }),
                        )
                    }
                    (None, true) => ("prompt", json!({ "text": text, "via": "ccdash" })),
                    (None, false) => ("prompt", json!({ "text": text })),
                };
                record(store, ts, id, kind, data);
                focus_candidate = typed;
            }
            "PreToolUse" => {
                let run = ToolRun {
                    name: tool_name.to_owned(),
                    summary: tool_summary(tool_name, tool_input, &s.cwd),
                    started_at: ts,
                    description: tool_description(tool_name, tool_input),
                };
                if tool_name == "TaskCreate"
                    && let (Some(subject), Some(form)) = (
                        str_of(tool_input, "subject"),
                        str_of(tool_input, "activeForm"),
                    )
                {
                    aux.task_forms.insert(subject.to_owned(), form.to_owned());
                }
                if matches!(tool_name, "Agent" | "Task") {
                    aux.pending_agents.push(AgentCall {
                        call: str_of(p, "tool_use_id").map(str::to_owned),
                        to: None,
                        agent_type: str_of(tool_input, "subagent_type")
                            .unwrap_or_default()
                            .to_owned(),
                        description: str_of(tool_input, "description").map(str::to_owned),
                        prompt: truncate(
                            str_of(tool_input, "prompt").unwrap_or_default(),
                            MESSAGE_MAX,
                        ),
                        by: agent_id.map(str::to_owned),
                    });
                    let excess = aux.pending_agents.len().saturating_sub(MAX_PENDING_AGENTS);
                    aux.pending_agents.drain(..excess);
                }
                if tool_name == "SendMessage" {
                    aux.sent.push(AgentCall {
                        call: str_of(p, "tool_use_id").map(str::to_owned),
                        to: str_of(tool_input, "to").map(str::to_owned),
                        prompt: truncate(
                            str_of(tool_input, "message").unwrap_or_default(),
                            MESSAGE_MAX,
                        ),
                        by: agent_id.map(str::to_owned),
                        ..AgentCall::default()
                    });
                    let excess = aux.sent.len().saturating_sub(MAX_PENDING_AGENTS);
                    aux.sent.drain(..excess);
                }
                if let Some(agent) = agent_id {
                    if let Some(sub) = s.subagents.iter_mut().find(|a| a.id == agent) {
                        // NOTE: it works, whatever a Stop left out of its list
                        sub.ended_at.take_if(|at| ts > *at);
                        sub.tool = Some(run);
                    }
                } else if aux.interrupted_at.is_none_or(|at| ts > at) {
                    if tool_name == "Bash"
                        && str_of(tool_input, "command").is_some_and(starts_background_session)
                    {
                        self.spawns.push((id.to_owned(), ts));
                    }
                    s.tool = Some(run);
                    if s.activity != Activity::Permission {
                        set_activity(s, Activity::Working, ts, store);
                    }
                }
            }
            "PermissionRequest" => {
                let summary = tool_summary(tool_name, tool_input, &s.cwd);
                // NOTE: `ccdash ask` sends this over api.sock, so it can trail the
                // tool result that answered it
                let answered = aux
                    .resolved_at
                    .get(&agent_id.map(str::to_owned))
                    .is_some_and(|at| *at > ts);
                if !answered {
                    s.waiting_for = Some(if summary.is_empty() {
                        tool_name.to_owned()
                    } else {
                        format!("{tool_name}: {summary}")
                    });
                    aux.permission_agent = agent_id.map(str::to_owned);
                    set_activity(s, Activity::Permission, ts, store);
                }
                record(
                    store,
                    ts,
                    id,
                    "permission",
                    json!({ "tool": tool_name, "summary": summary }),
                );
            }
            "Notification" => {
                let kind = str_of(p, "notification_type").unwrap_or_default();
                match kind {
                    "permission_prompt" if s.activity != Activity::Permission => {
                        s.waiting_for = str_of(p, "message").map(str::to_owned);
                        set_activity(s, Activity::Permission, ts, store);
                    }
                    "idle_prompt" if s.activity == Activity::Working && s.tool.is_none() => {
                        set_activity(s, Activity::YourTurn, ts, store);
                    }
                    _ => {}
                }
                record(
                    store,
                    ts,
                    id,
                    "notification",
                    json!({ "type": kind, "message": str_of(p, "message") }),
                );
            }
            "PostToolUse" | "PostToolUseFailure" => {
                let ok = event == "PostToolUse";
                aux.resolved_at.insert(agent_id.map(str::to_owned), ts);
                close_asks(s, agent_id, Some(tool_name));
                if ok {
                    for delta in task_deltas(&s.tasks, tool_name, tool_input, p, aux) {
                        apply_and_record_task(s, &delta, ts, store);
                    }
                }
                let response = p.get("tool_response").unwrap_or(&Value::Null);
                if tool_name == "Bash" {
                    children = str_of(response, "stdout")
                        .map(backgrounded)
                        .unwrap_or_default();
                }
                let call = str_of(p, "tool_use_id");
                // NOTE: one still there was refused, or its subagent is named right below
                drop_call(&mut aux.pending_agents, call);
                // NOTE: SubagentStart is matched to its call by order; this one is exact
                if matches!(tool_name, "Agent" | "Task")
                    && let Some(agent) = str_of(response, "agentId")
                {
                    let description = str_of(tool_input, "description").map(str::to_owned);
                    if let Some(sub) = s.subagents.iter_mut().find(|sub| sub.id == agent) {
                        sub.parent = agent_id.map(str::to_owned);
                        if description.is_some() {
                            sub.description.clone_from(&description);
                        }
                    }
                    let known = aux.called.iter().find(|c| c.id == agent);
                    if call.is_none() || known.is_none_or(|c| c.call.as_deref() != call) {
                        let exact = AgentCall {
                            call: call.map(str::to_owned),
                            description,
                            prompt: truncate(
                                str_of(tool_input, "prompt").unwrap_or_default(),
                                MESSAGE_MAX,
                            ),
                            by: agent_id.map(str::to_owned),
                            ..AgentCall::default()
                        };
                        record(store, ts, id, "agent_told", told(agent, &exact, true));
                        let before = known.cloned().unwrap_or(CalledAgent {
                            id: agent.to_owned(),
                            started_at: ts,
                            ..CalledAgent::default()
                        });
                        remember(
                            &mut aux.called,
                            CalledAgent {
                                call: exact.call,
                                description: exact.description,
                                by: exact.by,
                                ..before
                            },
                        );
                    }
                }
                if tool_name == "SendMessage" {
                    let sent = aux.sent.iter().position(|m| m.call.as_deref() == call);
                    // NOTE: gone when a SubagentStart took it: then it is told with that
                    if let Some(message) = sent.map(|i| aux.sent.remove(i))
                        && ok
                        && let Some(agent) = str_of(&response["pin"], "id")
                            .or(message.to.as_deref())
                            .filter(|a| aux.called.iter().any(|c| c.id == *a))
                    {
                        record(store, ts, id, "agent_told", told(agent, &message, false));
                    }
                }
                if let Some(agent) = agent_id {
                    let running = s
                        .subagents
                        .iter_mut()
                        .find(|a| a.id == agent)
                        .and_then(|sub| {
                            sub.tools += 1;
                            sub.tool.take_if(|t| t.name == tool_name)
                        });
                    let mut data = tool_data(p, ts, running, &s.cwd, self.tool_output_bytes);
                    data["agent"] = agent.into();
                    record(store, ts, id, "agent_tool", data);
                    if let Some(turn) = &mut s.turn {
                        turn.subagent_tools += 1;
                    }
                } else {
                    let running = s.tool.take_if(|t| t.name == tool_name);
                    let data = tool_data(p, ts, running, &s.cwd, self.tool_output_bytes);
                    if let Some(turn) = &mut s.turn {
                        let summary = data["summary"].as_str().unwrap_or_default();
                        turn.note_tool(tool_name, summary, ok);
                        turn.note_step(Step {
                            name: tool_name.to_owned(),
                            summary: summary.to_owned(),
                            description: data["description"].as_str().map(str::to_owned),
                            at: ts,
                            ms: data["ms"].as_i64(),
                            error: (!ok).then(|| {
                                let text = data["output"].as_str().unwrap_or_default().trim();
                                truncate(text.lines().next().unwrap_or_default(), SUMMARY_LEN)
                            }),
                        });
                    }
                    record(store, ts, id, "tool", data);
                }
                if s.activity == Activity::Permission && aux.permission_agent.as_deref() == agent_id
                {
                    end_permission(s, &mut aux.permission_agent, ts, store);
                }
            }
            "PermissionDenied" => {
                aux.resolved_at.insert(agent_id.map(str::to_owned), ts);
                close_asks(s, agent_id, Some(tool_name));
                let call = str_of(p, "tool_use_id");
                drop_call(&mut aux.pending_agents, call);
                drop_call(&mut aux.sent, call);
                record(
                    store,
                    ts,
                    id,
                    "denied",
                    json!({
                        "tool": tool_name,
                        "summary": tool_summary(tool_name, tool_input, &s.cwd),
                        "reason": str_of(p, "reason"),
                    }),
                );
                if agent_id.is_none() {
                    s.tool = None;
                }
                if agent_id.is_none()
                    || (s.activity == Activity::Permission
                        && aux.permission_agent.as_deref() == agent_id)
                {
                    end_permission(s, &mut aux.permission_agent, ts, store);
                }
            }
            "Stop" => {
                // NOTE: Claude Code delivers an appended notification again as its own prompt
                let text = task_notification::strip_trailing(
                    str_of(p, "last_assistant_message").unwrap_or_default(),
                );
                if !text.is_empty() {
                    s.reply = Some(Stamped {
                        at: ts,
                        text: truncate(text, PREVIEW_LEN),
                    });
                }
                s.tool = None;
                s.waiting_for = None;
                aux.drop_calls_of(None);
                if let Some(tasks) = p.get("background_tasks").and_then(Value::as_array) {
                    end_unlisted(&mut s.subagents, tasks, ts);
                }
                if let Some(turn) = &mut s.turn {
                    turn.ended_at = Some(ts);
                }
                close = s.resolved.is_some_and(|r| r.wrapping_up);
                let next = if close {
                    Activity::Idle
                } else {
                    Activity::YourTurn
                };
                set_activity(s, next, ts, store);
                record(store, ts, id, "reply", json!({ "text": text }));
            }
            "StopFailure" => {
                let error = str_of(p, "error")
                    .or_else(|| str_of(p, "message"))
                    .unwrap_or("turn failed");
                s.tool = None;
                s.waiting_for = Some(format!("error: {error}"));
                s.resolved = None;
                if let Some(turn) = &mut s.turn {
                    turn.ended_at = Some(ts);
                }
                set_activity(s, Activity::YourTurn, ts, store);
                record(store, ts, id, "error", json!({ "error": error }));
            }
            "SubagentStart" => {
                let agent_type = str_of(p, "agent_type").unwrap_or_default();
                if let Some(agent) = agent_id {
                    let listed = s.subagents.iter().position(|a| a.id == agent);
                    let known = aux.called.iter().find(|c| c.id == agent).cloned();
                    // NOTE: the newest: one before it that is still there was refused in the terminal
                    let sent = aux
                        .sent
                        .iter()
                        .rposition(|m| m.to.as_deref() == Some(agent))
                        .map(|i| aux.sent.remove(i).prompt);
                    let call = if known.is_some() || sent.is_some() {
                        let known = known.unwrap_or_default();
                        AgentCall {
                            call: known.call,
                            description: known.description,
                            prompt: sent.clone().unwrap_or_default(),
                            by: known.by,
                            ..AgentCall::default()
                        }
                    } else {
                        take_pending_agent(&mut aux.pending_agents, agent_type).unwrap_or_default()
                    };
                    remember(
                        &mut aux.called,
                        CalledAgent {
                            id: agent.to_owned(),
                            call: call.call.clone(),
                            agent_type: agent_type.to_owned(),
                            description: call.description.clone(),
                            by: call.by.clone(),
                            started_at: ts,
                            tools: 0,
                            ended: false,
                        },
                    );
                    let runs = listed.is_some_and(|i| s.subagents[i].runs());
                    if !runs || sent.is_some() {
                        let mut data = told(agent, &call, false);
                        data["agent_type"] = agent_type.into();
                        record(store, ts, id, "agent_start", data);
                    }
                    if let Some(sub) = listed.map(|i| &mut s.subagents[i]) {
                        // NOTE: a finished one that got another message: a run of its own
                        if !runs {
                            sub.started_at = ts;
                            sub.tools = 0;
                            sub.ended_at = None;
                            sub.said = None;
                        }
                    } else {
                        relist(s, &aux.called, agent);
                    }
                }
            }
            "SubagentStop" => {
                close_asks(s, agent_id, None);
                if let Some(agent) = agent_id {
                    aux.drop_calls_of(Some(agent));
                    if let Some(called) = aux.called.iter_mut().find(|c| c.id == agent) {
                        called.ended = true;
                    }
                }
                let text = str_of(p, "last_assistant_message").unwrap_or_default();
                let done = s
                    .subagents
                    .iter_mut()
                    .find(|a| Some(a.id.as_str()) == agent_id)
                    .map(|a| {
                        a.tool = None;
                        a.ended_at = Some(ts);
                        a.said = Some(truncate(text.trim(), SAID_LEN)).filter(|t| !t.is_empty());
                        a.clone()
                    });
                let agent_type = done.as_ref().map_or_else(
                    || str_of(p, "agent_type").unwrap_or_default(),
                    |a| a.agent_type.as_str(),
                );
                // NOTE: Claude Code 2.1.312 fires a bare SubagentStop (no agent, no type, no
                // text) after some turns; it is no subagent of this conversation
                let bare = done.is_none() && agent_type.is_empty() && text.trim().is_empty();
                if !bare {
                    record(
                        store,
                        ts,
                        id,
                        "subagent",
                        json!({
                            "agent": agent_id,
                            "agent_type": agent_type,
                            "description": done.as_ref().and_then(|a| a.description.as_deref()),
                            "by": done.as_ref().and_then(|a| a.parent.as_deref()),
                            "ms": done.as_ref().map(|a| ts - a.started_at),
                            "tools": done.as_ref().map(|a| a.tools),
                            "text": truncate(text, MESSAGE_MAX),
                        }),
                    );
                }
            }
            "TaskCreated" | "TaskCompleted" => {
                if let (Some(task), Some(subject)) =
                    (str_of(p, "task_id"), str_of(p, "task_subject"))
                {
                    let mut delta = json!({ "id": task, "subject": subject });
                    if let Some(form) = aux.task_forms.remove(subject) {
                        delta["active_form"] = form.into();
                    }
                    if event == "TaskCompleted" {
                        delta["status"] = "completed".into();
                    }
                    apply_and_record_task(s, &delta, ts, store);
                }
            }
            "MessageDisplay" => {
                if agent_id.is_none()
                    && let Some(message) = str_of(p, "message_id")
                {
                    let text = aux.streams.entry(message.to_owned()).or_default();
                    if text.len() < MESSAGE_MAX {
                        text.push_str(str_of(p, "delta").unwrap_or_default());
                    }
                    if !text.trim().is_empty() {
                        s.message = Some(Stamped {
                            at: ts,
                            text: tail(text.trim(), MESSAGE_TAIL),
                        });
                    }
                    if p.get("final").and_then(Value::as_bool) == Some(true) {
                        let text = aux.streams.remove(message).unwrap_or_default();
                        let text = task_notification::strip_trailing(&text).trim();
                        if !text.is_empty() {
                            record(
                                store,
                                ts,
                                id,
                                "message",
                                json!({ "text": truncate(text, MESSAGE_MAX) }),
                            );
                        }
                    }
                    if aux.streams.len() > MAX_STREAMS {
                        aux.streams.clear();
                    }
                }
            }
            "PostCompact" => {
                let summary = str_of(p, "compact_summary").unwrap_or_default();
                record(
                    store,
                    ts,
                    id,
                    "compact",
                    json!({
                        "trigger": str_of(p, "trigger"),
                        "summary": truncate(summary, COMPACT_SUMMARY_LEN),
                    }),
                );
            }
            _ => {}
        }
        if let Some(s) = self.sessions.get(id)
            && ran_on != RanOn::from(s)
        {
            fx.store.push(session_row(s, None));
        }
        if close {
            fx.close.push(id.to_owned());
        }
        if title_changed {
            self.match_titles(fx);
        }
        if let Some(parent) = parent {
            self.link(id, &parent, fx);
        }
        for short in children {
            if let Some(i) = self.spawns.iter().position(|(from, _)| from == id) {
                self.spawns.remove(i);
            }
            match self.started(&short, ts) {
                Some(child) => {
                    self.aux.entry(child.clone()).or_default().link = Link::Known;
                    self.link(&child, id, fx);
                    self.inherit(&child, fx);
                }
                None => self.backgrounded.push((short, id.to_owned(), ts)),
            }
        }
        if spawned {
            self.inherit(id, fx);
        }
        if focus_candidate {
            self.note_focus_candidate(id, ts, fx);
        }
    }

    /// The session of a short id that started just before `ts`.
    fn started(&self, short: &str, ts: i64) -> Option<String> {
        self.sessions
            .values()
            .find(|s| s.id.starts_with(short) && !s.launched && ts - s.started_at <= SPAWN_LINK_MS)
            .map(|s| s.id.clone())
    }

    /// Puts session `id` under the one that started it, unless that one is
    /// itself under `id`.
    fn link(&mut self, id: &str, parent: &str, fx: &mut Effects) {
        let mut above = Some(parent);
        for _ in 0..=self.sessions.len() {
            match above {
                Some(a) if a == id => return,
                Some(a) => above = self.sessions.get(a).and_then(|s| s.parent.as_deref()),
                None => break,
            }
        }
        if let Some(s) = self.sessions.get_mut(id)
            && s.parent.as_deref() != Some(parent)
        {
            s.parent = Some(parent.to_owned());
            fx.store.push(session_row(s, None));
            fx.touched.insert(id.to_owned());
        }
    }

    fn statusline(&mut self, env: &Envelope, fx: &mut Effects) {
        let p = &env.payload;
        let Some(id) = str_of(p, "session_id") else {
            return;
        };
        let ts = env.ts;
        self.ensure(id, str_of(p, "cwd"), ts, ts, fx);

        let s = self.sessions.get_mut(id).expect("ensured above");
        let aux = self.aux.entry(id.to_owned()).or_default();
        s.hooked = true;
        if let Some(pid) = env.pid {
            if s.asleep || s.pid.is_some_and(|old| old != pid) {
                s.opened_at = ts;
            }
            s.pid = Some(pid);
            s.asleep = false;
            sync_channel(s, &self.channel_pids);
        }
        if let Some(remote) = &env.remote_id {
            s.remote_url = Some(remote_url(remote));
        }
        s.private_chat |= env.private;
        if s.branch != env.branch {
            s.branch = env.branch.clone();
            fx.store.push(session_row(s, None));
        }
        let mut title = str_of(p, "session_name")
            .filter(|t| !t.is_empty())
            .map(str::to_owned);
        if let Some(pending) = &aux.pending_title {
            // NOTE: Claude reports its old title until a hook hands it the new one
            if title.as_ref() == Some(pending) {
                aux.pending_title = None;
                s.renaming = false;
                fx.touched.insert(id.to_owned());
            } else {
                title = None;
            }
        }
        let title_changed = title.is_some() && title != s.title;
        if title_changed {
            s.title = title;
            fx.store.push(session_row(s, None));
        }
        let ran_on = RanOn::from(&*s);
        if let Some(model) = p.pointer("/model/display_name").and_then(Value::as_str) {
            s.model = Some(model.to_owned());
        }
        if let Some(id) = p.pointer("/model/id").and_then(Value::as_str)
            && valid_model(id)
        {
            s.model_id = Some(id.to_owned());
        }
        if let Some(effort) = p.get("effort").and_then(effort_of) {
            s.effort = Some(effort);
        }
        if ran_on != RanOn::from(&*s) {
            fx.store.push(session_row(s, None));
        }
        s.context_pct = p
            .pointer("/context_window/used_percentage")
            .and_then(Value::as_f64);
        s.cost_usd = p.pointer("/cost/total_cost_usd").and_then(Value::as_f64);
        s.lines_added = p.pointer("/cost/total_lines_added").and_then(Value::as_u64);
        s.lines_removed = p
            .pointer("/cost/total_lines_removed")
            .and_then(Value::as_u64);
        let (context_pct, cost_usd, model) = (s.context_pct, s.cost_usd, s.model.clone());
        let (lines_added, lines_removed) = (s.lines_added, s.lines_removed);

        if let Some(mut limits) = parse_rate_limits(p, ts) {
            let old = self.rate_limits.take().unwrap_or_default();
            fx.rate_limits |=
                old.five_hour != limits.five_hour || old.seven_day != limits.seven_day;
            limits.scoped = old.scoped;
            self.rate_limits = Some(limits);
        }

        let aux = self.aux.entry(id.to_owned()).or_default();
        let due = aux.last_sample.is_none_or(|(at, ctx)| {
            ts - at >= SAMPLE_EVERY_MS || (ctx != context_pct && ts - at >= SAMPLE_MIN_GAP_MS)
        });
        if due {
            aux.last_sample = Some((ts, context_pct));
            let limits = self.rate_limits.as_ref();
            fx.store.push(StoreMsg::Sample {
                ts,
                session: id.to_owned(),
                model,
                context_pct,
                cost_usd,
                lines_added,
                lines_removed,
                five_hour: limits
                    .and_then(|l| l.five_hour.as_ref())
                    .map(|l| l.used_pct),
                seven_day: limits
                    .and_then(|l| l.seven_day.as_ref())
                    .map(|l| l.used_pct),
            });
        }
        if title_changed {
            self.match_titles(fx);
        }
    }

    /// Applies one process poll; sessions missing from it lose their numbers.
    pub fn resources(&mut self, polls: Vec<ProcPoll>, now: i64, fx: &mut Effects) {
        let mut polled = HashSet::new();
        let mut forked = Vec::new();
        for poll in polls {
            let Some(s) = self.sessions.get_mut(&poll.session) else {
                continue;
            };
            polled.insert(poll.session.clone());
            let resources = Resources {
                cpu_pct: poll.cpu_pct.round(),
                mem_bytes: round_mib(poll.mem_bytes),
                procs: poll.procs,
                top: poll
                    .top
                    .into_iter()
                    .map(|p| ProcInfo {
                        cpu_pct: p.cpu_pct.round(),
                        mem_bytes: round_mib(p.mem_bytes),
                        ..p
                    })
                    .collect(),
            };
            if s.resources.as_ref() != Some(&resources) {
                s.resources = Some(resources);
                fx.touched.insert(poll.session.clone());
            }
            if s.kind == Kind::Background
                && self
                    .aux
                    .get(&poll.session)
                    .is_none_or(|a| a.link != Link::Known)
                && poll.forked_from.is_some()
                && s.parent != poll.forked_from
            {
                s.parent = poll.forked_from.clone();
                fx.touched.insert(poll.session.clone());
                forked.push(poll.session.clone());
            }
            let aux = self.aux.entry(poll.session.clone()).or_default();
            let window = aux.proc_window.get_or_insert(ProcWindow {
                since: now,
                cpu_sum: 0.0,
                polls: 0,
                mem_max: 0,
                procs_max: 0,
            });
            window.cpu_sum += poll.cpu_pct;
            window.polls += 1;
            window.mem_max = window.mem_max.max(poll.mem_bytes);
            window.procs_max = window.procs_max.max(poll.procs);
            if now - window.since >= PROC_SAMPLE_EVERY_MS {
                fx.store.push(StoreMsg::ProcSample {
                    ts: now,
                    session: poll.session,
                    cpu_pct: window.cpu_sum / f64::from(window.polls),
                    mem_bytes: window.mem_max,
                    procs: window.procs_max,
                });
                aux.proc_window = None;
            }
        }
        for id in forked {
            self.inherit(&id, fx);
        }
        for s in self.sessions.values_mut() {
            if !polled.contains(&s.id) && s.resources.take().is_some() {
                fx.touched.insert(s.id.clone());
            }
        }
    }

    /// Shows `title` at once and remembers it until Claude Code adopts it
    /// (the caller queues it for the session's next prompt). Returns the
    /// session id.
    pub fn rename(&mut self, key: &str, title: &str, fx: &mut Effects) -> Result<String, String> {
        let id = match self.resolve(key) {
            Some(s) if s.activity == Activity::Gone => return Err("the session has ended".into()),
            Some(s) => s.id.clone(),
            None => return Err(format!("no session matches {key:?}")),
        };
        self.mark_pending(&id, title, fx);
        Ok(id)
    }

    /// Marks `title` as waiting for Claude Code to adopt it.
    pub fn mark_pending(&mut self, id: &str, title: &str, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        s.title = Some(title.to_owned());
        s.renaming = true;
        fx.store.push(session_row(s, None));
        fx.touched.insert(id.to_owned());
        self.aux.entry(id.to_owned()).or_default().pending_title = Some(title.to_owned());
    }

    /// Marks the session run by `pid` as connected to (or cut off from) its
    /// ccdash channel.
    pub fn channel(&mut self, pid: u32, up: bool, fx: &mut Effects) {
        if up {
            self.channel_pids.insert(pid);
        } else {
            self.channel_pids.remove(&pid);
        }
        for s in self.sessions.values_mut().filter(|s| s.pid == Some(pid)) {
            if sync_channel(s, &self.channel_pids) {
                fx.touched.insert(s.id.clone());
            }
        }
    }

    /// Marks the session resolved, its wrap-up prompt sent: the session
    /// closes when the turn that prompt starts ends.
    pub fn mark_resolved(&mut self, id: &str, now: i64, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        s.resolved = Some(Resolved {
            at: now,
            wrapping_up: false,
        });
        record(&mut fx.store, now, id, "resolved", json!({ "keep": false }));
        fx.touched.insert(id.to_owned());
    }

    /// Takes the resolved mark back: the session stays open after its
    /// wrap-up. False when it had none.
    pub fn keep_open(&mut self, id: &str, now: i64, fx: &mut Effects) -> bool {
        let Some(s) = self.sessions.get_mut(id).filter(|s| s.resolved.is_some()) else {
            return false;
        };
        s.resolved = None;
        record(&mut fx.store, now, id, "resolved", json!({ "keep": true }));
        fx.touched.insert(id.to_owned());
        true
    }

    /// The hub could not close a session after its wrap-up: back to your
    /// turn, with why.
    pub fn close_failed(&mut self, id: &str, error: &str, now: i64, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        if s.activity != Activity::Idle || !s.resolved.is_some_and(|r| r.wrapping_up) {
            return;
        }
        s.resolved = None;
        s.waiting_for = Some(format!("error: closing it failed: {error}"));
        set_activity(s, Activity::YourTurn, now, &mut fx.store);
        fx.touched.insert(id.to_owned());
    }

    /// Shows a reply sent through the channel until Claude picks it up.
    pub fn sent_reply(&mut self, id: &str, text: &str, now: i64, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        s.outbox.push(Stamped {
            at: now,
            text: truncate(text, PREVIEW_LEN),
        });
        let excess = s.outbox.len().saturating_sub(MAX_OUTBOX);
        s.outbox.drain(..excess);
        fx.touched.insert(id.to_owned());
    }

    /// The owner asked to interrupt the session's turn from the panel:
    /// Claude stops at its next step.
    pub fn interrupting(&mut self, id: &str, now: i64, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        s.interrupting = Some(now);
        fx.touched.insert(id.to_owned());
    }

    /// The interrupt landed: the hook at `at` ended the turn (Claude Code
    /// fires no Stop for it), or an open prompt was denied with a stop.
    /// Your turn, the turn closed, an `interrupted` event; the owner
    /// carried on, so a resolved mark goes.
    pub fn interrupted(&mut self, id: &str, at: i64, fx: &mut Effects) {
        let Some(s) = self
            .sessions
            .get_mut(id)
            .filter(|s| s.activity != Activity::Gone)
        else {
            return;
        };
        let aux = self.aux.entry(id.to_owned()).or_default();
        aux.interrupted_at = Some(at);
        aux.permission_agent = None;
        s.interrupting = None;
        s.tool = None;
        s.waiting_for = None;
        s.asks.retain(|a| a.kind.held_by_hub());
        s.resolved = None;
        if let Some(turn) = &mut s.turn {
            turn.ended_at = Some(at);
        }
        record(
            &mut fx.store,
            at,
            id,
            "interrupted",
            json!({ "via": "ccdash" }),
        );
        set_activity(s, Activity::YourTurn, at, &mut fx.store);
        fx.touched.insert(id.to_owned());
    }

    /// Shows a prompt `ccdash ask` holds open; false if the session is
    /// unknown or ended, or a tool result already answered the prompt.
    pub fn add_ask(&mut self, session: &str, ask: Ask, fx: &mut Effects) -> bool {
        let Some(s) = self
            .sessions
            .get_mut(session)
            .filter(|s| s.activity != Activity::Gone)
        else {
            return false;
        };
        let answered = self
            .aux
            .get(session)
            .and_then(|aux| aux.resolved_at.get(&ask.agent_id))
            .is_some_and(|at| *at > ask.at);
        if answered {
            return false;
        }
        s.asks.push(ask);
        let excess = s.asks.len().saturating_sub(MAX_ASKS);
        s.asks.drain(..excess);
        fx.touched.insert(session.to_owned());
        true
    }

    /// Shows a prompt the hub itself holds ([`AskKind::held_by_hub`]) on a
    /// live session, once; false if the session is unknown or ended. No
    /// event of the session closes it: the hub takes it off again
    /// ([`State::remove_ask`]).
    pub fn hold_ask(&mut self, session: &str, ask: Ask, fx: &mut Effects) -> bool {
        let Some(s) = self
            .sessions
            .get_mut(session)
            .filter(|s| s.activity != Activity::Gone)
        else {
            return false;
        };
        if !s.asks.iter().any(|a| a.id == ask.id) {
            s.asks.push(ask);
            fx.touched.insert(session.to_owned());
        }
        true
    }

    pub fn ask(&self, session: &str, id: &str) -> Option<&Ask> {
        self.sessions.get(session)?.asks.iter().find(|a| a.id == id)
    }

    /// Takes the ask `id` off its session, e.g. once its hook went away.
    pub fn remove_ask(&mut self, session: &str, id: &str, fx: &mut Effects) -> Option<Ask> {
        let s = self.sessions.get_mut(session)?;
        let i = s.asks.iter().position(|a| a.id == id)?;
        fx.touched.insert(session.to_owned());
        Some(s.asks.remove(i))
    }

    /// Closes an ask ccdash answered and records how. An answer that
    /// stops Claude ends the turn: no hook reports an interrupt.
    pub fn answered(
        &mut self,
        session: &str,
        id: &str,
        answer: &Answer,
        via: &str,
        now: i64,
        fx: &mut Effects,
    ) {
        let Some(ask) = self.remove_ask(session, id, fx) else {
            return;
        };
        let store = &mut fx.store;
        record(
            store,
            now,
            session,
            "answered",
            json!({ "tool": ask_tool(&ask.kind), "action": answer.name(), "via": via }),
        );
        if answer.interrupts()
            && let Some(s) = self.sessions.get_mut(session)
        {
            s.tool = None;
            s.waiting_for = None;
            if let Some(turn) = &mut s.turn {
                turn.ended_at = Some(now);
            }
            set_activity(s, Activity::YourTurn, now, store);
        }
    }

    pub fn sessions(&self) -> impl Iterator<Item = &Session> {
        self.sessions.values()
    }

    /// The niri window id with keyboard focus.
    pub fn focused(&self) -> Option<u64> {
        self.focused
    }

    pub fn agents(&mut self, list: &[AgentEntry], now: i64, fx: &mut Effects) {
        let mut seen = HashSet::new();
        for e in list {
            let id = e.session_id.as_str();
            // NOTE: being stopped is part of a restart: what the job is in between says nothing
            let on_its_way = self
                .sessions
                .get(id)
                .and_then(|s| s.moving.as_ref())
                .is_some_and(|m| m.step != MoveStep::Starting || e.pid.is_none());
            if on_its_way {
                seen.insert(id);
                continue;
            }
            if let Some(state) = e.state.as_deref().filter(|s| ENDED_JOBS.contains(s)) {
                self.mark_gone(id, now, state, fx);
                continue;
            }
            let asleep = e.asleep();
            if e.state.as_deref() == Some("done") {
                // NOTE: an agent reports to its parent: its job is over
                if self.sessions.get(id).is_some_and(Session::is_agent) {
                    self.mark_gone(id, now, "done", fx);
                    continue;
                }
                // NOTE: `--all` keeps every finished job: asleep, one only keeps a session open
                if asleep && !self.job_open(id) {
                    continue;
                }
            }
            seen.insert(id);
            self.ensure(id, e.cwd.as_deref(), e.started_at.unwrap_or(now), now, fx);
            let aux = self.aux.entry(id.to_owned()).or_default();
            aux.kind_known = true;
            aux.missing_polls = 0;
            aux.job_done = e.state.as_deref() == Some("done");
            let quiet = now - aux.last_hook_at > HOOK_QUIET_MS;

            let s = self.sessions.get_mut(id).expect("ensured above");
            s.pid = if asleep { None } else { e.pid.or(s.pid) };
            s.asleep = asleep && s.activity != Activity::Gone;
            sync_channel(s, &self.channel_pids);
            let kind = match e.kind.as_deref() {
                Some("background") => Kind::Background,
                _ => Kind::Interactive,
            };
            if kind != s.kind {
                s.kind = kind;
                fx.store.push(session_row(s, None));
            }
            if kind == Kind::Interactive && aux.link != Link::Known && s.parent.is_some() {
                adopt(s, aux, &mut fx.store);
            }
            s.short_id = e.id.clone();
            if e.cwd.is_some() {
                s.started_in = e.cwd.clone();
            }
            if e.name.is_some() {
                s.name = e.name.clone();
            }
            if s.branch != e.branch {
                s.branch = e.branch.clone();
                fx.store.push(session_row(s, None));
            }
            // NOTE: an open ask means a live hook holds the prompt, whatever the poll says
            if quiet
                && s.asks.iter().all(|a| a.kind.held_by_hub())
                && let Some(to) = agent_activity(e, s)
            {
                if to == Activity::Permission {
                    s.waiting_for = e.waiting_for.clone();
                } else if s.activity == Activity::Permission {
                    s.waiting_for = None;
                }
                set_activity(s, to, now, &mut fx.store);
            }
        }
        for e in list {
            self.resolve_pending(&e.session_id, now, fx);
        }

        let mut vanished = Vec::new();
        for (id, s) in &self.sessions {
            if s.activity == Activity::Gone || s.moving.is_some() || seen.contains(id.as_str()) {
                continue;
            }
            let aux = self.aux.entry(id.clone()).or_default();
            aux.missing_polls = aux.missing_polls.saturating_add(1);
            if aux.missing_polls >= 2 && !self.alive(s.pid) {
                vanished.push(id.clone());
            }
        }
        for id in vanished {
            self.mark_gone(&id, now, "vanished", fx);
        }
    }

    pub fn niri(&mut self, event: NiriEvent, fx: &mut Effects) {
        match event {
            NiriEvent::Windows(list) => {
                self.focused = list.iter().find(|w| w.focused).map(|w| w.id);
                self.windows = list.into_iter().map(|w| (w.id, w)).collect();
                for s in self.sessions.values_mut() {
                    let Some(r) = &mut s.window else { continue };
                    match self.windows.get(&r.id) {
                        None => {
                            s.window = None;
                            fx.touched.insert(s.id.clone());
                        }
                        Some(w) if shown_title(&w.title) != r.title => {
                            r.title = shown_title(&w.title).to_owned();
                            fx.touched.insert(s.id.clone());
                        }
                        Some(_) => {}
                    }
                }
            }
            NiriEvent::WindowChanged(w) => {
                if w.focused {
                    self.focused = Some(w.id);
                }
                let (wid, title) = (w.id, shown_title(&w.title).to_owned());
                self.windows.insert(w.id, w);
                if let Some(owner) = self.owner_of(wid)
                    && let Some(r) = self
                        .sessions
                        .get_mut(&owner)
                        .and_then(|s| s.window.as_mut())
                    && r.title != title
                {
                    r.title = title;
                    fx.touched.insert(owner);
                }
            }
            NiriEvent::WindowClosed(wid) => {
                self.windows.remove(&wid);
                if self.focused == Some(wid) {
                    self.focused = None;
                }
                if let Some(owner) = self.owner_of(wid)
                    && let Some(s) = self.sessions.get_mut(&owner)
                {
                    s.window = None;
                    fx.touched.insert(owner);
                }
                return;
            }
            NiriEvent::Focus(id) => {
                self.focused = id;
                return;
            }
        }
        self.match_titles(fx);
    }

    /// Takes the scoped limits (Fable's, say) a `/usage` poll read.
    pub fn usage(&mut self, scoped: Vec<ScopedLimit>, now: i64, fx: &mut Effects) {
        let limits = self.rate_limits.get_or_insert_with(RateLimits::default);
        let same = |a: &ScopedLimit, b: &ScopedLimit| {
            (&a.label, a.used_pct, a.resets_at, &a.severity)
                == (&b.label, b.used_pct, b.resets_at, &b.severity)
        };
        fx.rate_limits |= limits.scoped.len() != scoped.len()
            || limits.scoped.iter().zip(&scoped).any(|(a, b)| !same(a, b));
        fx.store.extend(scoped.iter().map(|limit| StoreMsg::Limit {
            ts: now,
            limit: limit.clone(),
        }));
        limits.scoped = scoped;
    }

    /// Parks long-waiting sessions, marks sessions whose process died as gone
    /// and forgets old gone ones.
    pub fn tick(&mut self, now: i64, fx: &mut Effects) {
        for s in self.sessions.values_mut() {
            if !s.is_agent()
                && s.activity == Activity::YourTurn
                && now - s.activity_since >= PARKED_AFTER_MS
            {
                let handed_over = s.activity_since;
                set_activity(
                    s,
                    Activity::Parked,
                    handed_over + PARKED_AFTER_MS,
                    &mut fx.store,
                );
                // NOTE: a parked session's age counts from the hand-over
                s.activity_since = handed_over;
                fx.touched.insert(s.id.clone());
            }
        }
        let lapsed: Vec<String> = self
            .sessions
            .values()
            .filter(|s| {
                s.claim
                    .as_ref()
                    .is_some_and(|c| c.until.is_some_and(|u| u <= now))
            })
            .map(|s| s.id.clone())
            .collect();
        for id in lapsed {
            self.set_claim(&id, None, fx);
        }
        // NOTE: a background job outlives its process: the poll decides
        let dead: Vec<String> = self
            .sessions
            .values()
            .filter(|s| s.activity != Activity::Gone && s.pid.is_some() && !self.alive(s.pid))
            .filter(|s| !sleeps(s) && s.moving.is_none())
            .map(|s| s.id.clone())
            .collect();
        for id in dead {
            self.mark_gone(&id, now, "exited", fx);
        }
        let forgotten: Vec<String> = self
            .sessions
            .values()
            .filter(|s| {
                s.asleep
                    && s.activity == Activity::Parked
                    && now - s.activity_since >= ASLEEP_KEEP_MS
                    && self.aux.get(&s.id).is_some_and(|a| a.job_done)
            })
            .map(|s| s.id.clone())
            .collect();
        for id in forgotten {
            self.mark_gone(&id, now, "asleep", fx);
        }
        let expired: Vec<String> = self
            .sessions
            .values()
            .filter(|s| s.activity == Activity::Gone && now - s.activity_since > GONE_RETENTION_MS)
            .map(|s| s.id.clone())
            .collect();
        for id in expired {
            self.sessions.remove(&id);
            self.aux.remove(&id);
            fx.removed.push(id);
        }
        for aux in self.aux.values_mut() {
            if aux
                .pending_window
                .is_some_and(|(_, at)| now - at > PENDING_WINDOW_MS)
            {
                aux.pending_window = None;
            }
        }
    }

    fn ensure(&mut self, id: &str, cwd: Option<&str>, started_at: i64, now: i64, fx: &mut Effects) {
        fx.touched.insert(id.to_owned());
        if self.sessions.contains_key(id) {
            return;
        }
        let (workspace, project) = cwd
            .and_then(|cwd| self.workspaces.locate(&self.host, cwd))
            .map_or((None, None), |(ws, project)| (Some(ws), project));
        let session = Session {
            host: self.host.clone(),
            id: id.to_owned(),
            short_id: None,
            kind: Kind::Interactive,
            parent: None,
            continues: None,
            continued_as: None,
            pid: None,
            cwd: cwd.unwrap_or_default().to_owned(),
            started_in: None,
            workspace,
            project,
            project_pinned: false,
            branch: None,
            launched: false,
            private_chat: false,
            asleep: false,
            moving: None,
            name: None,
            title: None,
            activity: Activity::Idle,
            activity_since: now,
            waiting_for: None,
            tool: None,
            prompt: None,
            reply: None,
            message: None,
            model: None,
            model_id: None,
            effort: None,
            permission_mode: None,
            context_pct: None,
            cost_usd: None,
            lines_added: None,
            lines_removed: None,
            remote_url: None,
            window: None,
            hooked: false,
            renaming: false,
            channel: false,
            asks: Vec::new(),
            outbox: Vec::new(),
            inbox: Vec::new(),
            claim: None,
            resolved: None,
            interrupting: None,
            resources: None,
            turn: None,
            tasks: Vec::new(),
            subagents: Vec::new(),
            started_at,
            opened_at: started_at,
            last_event_at: now,
        };
        fx.store.push(session_row(&session, None));
        fx.created.push(id.to_owned());
        self.sessions.insert(id.to_owned(), session);
        self.aux.insert(id.to_owned(), Aux::default());
    }

    /// Whether the poll may list this job with no process: an open
    /// session, or one the store had open before a hub restart.
    fn job_open(&mut self, id: &str) -> bool {
        self.sessions
            .get(id)
            .is_some_and(|s| s.activity != Activity::Gone)
            || self.open_jobs.remove(id)
    }

    fn sleeps_on_exit(&self, id: &str) -> bool {
        self.sessions
            .get(id)
            .is_some_and(|s| s.activity != Activity::Gone && (sleeps(s) || s.moving.is_some()))
    }

    /// Its process ended and its job may stay. A poll that no longer
    /// lists the job ends the session.
    fn fall_asleep(&mut self, id: &str, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        s.pid = None;
        s.asleep = true;
        s.tool = None;
        s.subagents.clear();
        if let Some(aux) = self.aux.get_mut(id) {
            aux.end_agents();
        }
        sync_channel(s, &self.channel_pids);
        fx.touched.insert(id.to_owned());
    }

    fn mark_gone(&mut self, id: &str, ts: i64, reason: &str, fx: &mut Effects) {
        let Some(s) = self.sessions.get_mut(id) else {
            return;
        };
        if s.activity == Activity::Gone {
            return;
        }
        s.tool = None;
        s.waiting_for = None;
        s.subagents.clear();
        if let Some(aux) = self.aux.get_mut(id) {
            aux.end_agents();
        }
        s.resolved = None;
        s.asleep = false;
        s.moving = None;
        set_activity(s, Activity::Gone, ts, &mut fx.store);
        record(&mut fx.store, ts, id, "end", json!({ "reason": reason }));
        fx.store.push(session_row(s, Some(ts)));
        fx.touched.insert(id.to_owned());
        self.set_claim(id, None, fx);
    }

    fn is_terminal(&self, window: &Window) -> bool {
        self.terminals.contains(&window.app_id)
    }

    fn owner_of(&self, wid: u64) -> Option<String> {
        self.sessions
            .values()
            .find(|s| s.window.as_ref().is_some_and(|w| w.id == wid))
            .map(|s| s.id.clone())
    }

    /// Remembers the focused terminal as this session's likely window. Claimed
    /// once `claude agents` confirms the session is interactive and the window
    /// shows a Claude title.
    fn note_focus_candidate(&mut self, id: &str, ts: i64, fx: &mut Effects) {
        let Some(wid) = self.focused else { return };
        if !self.windows.get(&wid).is_some_and(|w| self.is_terminal(w)) {
            return;
        }
        if let Some(aux) = self.aux.get_mut(id) {
            aux.pending_window = Some((wid, ts));
        }
        self.resolve_pending(id, ts, fx);
    }

    fn resolve_pending(&mut self, id: &str, now: i64, fx: &mut Effects) {
        let Some(aux) = self.aux.get_mut(id) else {
            return;
        };
        let Some((wid, at)) = aux.pending_window else {
            return;
        };
        if !aux.kind_known {
            if now - at > PENDING_WINDOW_MS {
                aux.pending_window = None;
            }
            return;
        }
        aux.pending_window = None;
        let interactive = self
            .sessions
            .get(id)
            .is_some_and(|s| s.kind == Kind::Interactive);
        let titled = self
            .windows
            .get(&wid)
            .is_some_and(|w| claude_title(&w.title).is_some());
        if interactive && titled {
            self.claim(id, wid, fx);
        }
    }

    fn claim(&mut self, id: &str, wid: u64, fx: &mut Effects) {
        let Some(w) = self.windows.get(&wid) else {
            return;
        };
        if !self.is_terminal(w) {
            return;
        }
        let title = shown_title(&w.title).to_owned();
        let Some(s) = self.sessions.get(id) else {
            return;
        };
        if let (Some(known), Some(shown)) = (&s.title, claude_title(&w.title))
            && known != shown
        {
            return;
        }
        if let Some(owner) = self.owner_of(wid) {
            if owner == id || self.sessions[&owner].activity != Activity::Gone {
                return;
            }
            if let Some(old) = self.sessions.get_mut(&owner) {
                old.window = None;
            }
            fx.touched.insert(owner);
        }
        if let Some(s) = self.sessions.get_mut(id) {
            s.window = Some(WindowRef { id: wid, title });
            fx.touched.insert(id.to_owned());
        }
    }

    /// Pairs live sessions without a window with the one terminal whose
    /// Claude title equals the session title.
    fn match_titles(&mut self, fx: &mut Effects) {
        let pairs: Vec<(String, u64)> = self
            .sessions
            .values()
            .filter(|s| s.activity != Activity::Gone && s.window.is_none())
            .filter_map(|s| {
                let title = s.title.as_deref()?;
                let mut hits = self
                    .windows
                    .values()
                    .filter(|w| self.is_terminal(w) && claude_title(&w.title) == Some(title));
                match (hits.next(), hits.next()) {
                    (Some(w), None) => Some((s.id.clone(), w.id)),
                    _ => None,
                }
            })
            .collect();
        for (id, wid) in pairs {
            self.claim(&id, wid, fx);
        }
    }
}

/// Updates `s.channel` from the connected pids; true if it changed. A lost
/// channel takes the undelivered replies with it.
fn sync_channel(s: &mut Session, channel_pids: &HashSet<u32>) -> bool {
    let up = s.pid.is_some_and(|pid| channel_pids.contains(&pid));
    if s.channel == up {
        return false;
    }
    s.channel = up;
    if !up {
        s.outbox.clear();
    }
    true
}

/// The text of a prompt made only of ccdash channel messages, as Claude Code
/// wraps them: `<channel source="…ccdash…" …>\ntext\n</channel>`.
fn channel_text(prompt: &str) -> Option<String> {
    let mut rest = prompt.trim();
    let mut parts = Vec::new();
    while !rest.is_empty() {
        let (source, after) = rest.strip_prefix("<channel source=\"")?.split_once('"')?;
        if !source.contains("ccdash") {
            return None;
        }
        let (content, after) = after.split_once('>')?.1.split_once("</channel>")?;
        parts.push(content.trim_matches('\n'));
        rest = after.trim_start();
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// The agent that raised the permission wait got its answer: the session
/// works on, or waits on the next open ask.
fn end_permission(
    s: &mut Session,
    permission_agent: &mut Option<String>,
    ts: i64,
    store: &mut Vec<StoreMsg>,
) {
    let Some(next) = s.asks.iter().find(|a| !a.kind.held_by_hub()) else {
        s.waiting_for = None;
        set_activity(s, Activity::Working, ts, store);
        return;
    };
    *permission_agent = next.agent_id.clone();
    s.waiting_for = Some(match &next.kind {
        AskKind::Tool { tool, input, .. } => match input.first() {
            Some((_, value)) => truncate(&format!("{tool}: {value}"), SUMMARY_LEN),
            None => tool.clone(),
        },
        other => ask_tool(other).to_owned(),
    });
}

/// Closes the asks of `agent` (None = main thread), only those of `tool`
/// when given.
fn close_asks(s: &mut Session, agent: Option<&str>, tool: Option<&str>) {
    s.asks.retain(|a| {
        a.kind.held_by_hub()
            || a.agent_id.as_deref() != agent
            || tool.is_some_and(|t| t != ask_tool(&a.kind))
    });
}

/// The tool behind an ask.
pub fn ask_tool(kind: &AskKind) -> &str {
    match kind {
        AskKind::Tool { tool, .. } => tool,
        AskKind::Question { .. } => "AskUserQuestion",
        AskKind::Plan { .. } => "ExitPlanMode",
        AskKind::Project { .. } => "project_request",
    }
}

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// `claude … --bg …` in a shell command.
fn starts_background_session(command: &str) -> bool {
    let words: Vec<&str> = command.split_whitespace().collect();
    words.contains(&"--bg") && words.iter().any(|w| w.rsplit('/').next() == Some("claude"))
}

fn round_mib(bytes: u64) -> u64 {
    const MIB: u64 = 1 << 20;
    (bytes + MIB / 2) / MIB * MIB
}

/// A hook's `effort`: `{"level": "xhigh"}` (Claude Code 2.1), or the bare level.
fn effort_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Object(o) => o
            .get("level")
            .filter(|l| !l.is_object())
            .and_then(effort_of),
        _ => None,
    }
}

fn id_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// Makes a session the owner's: no other one started it.
fn adopt(s: &mut Session, aux: &mut Aux, store: &mut Vec<StoreMsg>) {
    aux.adopted = true;
    s.parent = None;
    store.push(StoreMsg::Adopted {
        session: s.id.clone(),
    });
}

/// The short ids of the background sessions a command's output tells of:
/// `backgrounded · 1e8d8b06 · name`, as `claude --bg` prints it.
fn backgrounded(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|line| {
            let mut parts = line.trim().split(" · ");
            let id = (parts.next()? == "backgrounded").then(|| parts.next())??;
            (id.len() == 8 && id.chars().all(|c| c.is_ascii_hexdigit())).then(|| id.to_owned())
        })
        .collect()
}

/// Ends the subagents that stopped without a word: Claude Code tells no
/// SubagentStop of one that was stopped. A Stop lists what still runs
/// (`background_tasks`); one under a listed one is not named there, nor are
/// those of a task of another kind (a workflow).
fn end_unlisted(subagents: &mut [Subagent], tasks: &[Value], ts: i64) {
    let plain = |t: &Value| matches!(str_of(t, "type"), Some("subagent" | "shell" | "monitor"));
    if !tasks.iter().all(plain) {
        return;
    }
    let mut runs: HashSet<String> = tasks
        .iter()
        .filter_map(|t| str_of(t, "id").map(str::to_owned))
        .collect();
    // NOTE: a subagent starts after the one it is under
    for a in subagents.iter() {
        if a.parent.as_ref().is_some_and(|by| runs.contains(by)) {
            runs.insert(a.id.clone());
        }
    }
    for a in subagents.iter_mut().filter(|a| a.runs()) {
        if !runs.contains(&a.id) {
            a.tool = None;
            a.ended_at = Some(ts);
        }
    }
}

/// The Agent call that started a subagent of `agent_type`.
fn take_pending_agent(pending: &mut Vec<AgentCall>, agent_type: &str) -> Option<AgentCall> {
    let i = pending.iter().position(|c| {
        c.agent_type == agent_type || (c.agent_type.is_empty() && agent_type == "general-purpose")
    })?;
    Some(pending.remove(i))
}

/// Forgets a call that is over: it is what no later start is about.
fn drop_call(calls: &mut Vec<AgentCall>, call: Option<&str>) {
    calls.retain(|c| call.is_none() || c.call.as_deref() != call);
}

/// Remembers a subagent, the newest last.
fn remember(called: &mut Vec<CalledAgent>, agent: CalledAgent) {
    called.retain(|c| c.id != agent.id);
    called.push(agent);
    let excess = called.len().saturating_sub(MAX_CALLED_AGENTS);
    called.drain(..excess);
}

/// Lists a subagent that works and is not listed: it starts, or the hub was
/// restarted since it did.
fn relist(s: &mut Session, called: &[CalledAgent], agent: &str) {
    let Some(known) = called.iter().find(|c| c.id == agent && !c.ended) else {
        return;
    };
    if s.subagents.iter().any(|a| a.id == agent) {
        return;
    }
    if s.subagents.len() >= MAX_SUBAGENTS {
        let Some(i) = s.subagents.iter().position(|a| !a.runs()) else {
            return;
        };
        s.subagents.remove(i);
    }
    s.subagents.push(Subagent {
        id: known.id.clone(),
        agent_type: known.agent_type.clone(),
        description: known.description.clone(),
        started_at: known.started_at,
        tools: known.tools,
        tool: None,
        parent: known.by.clone(),
        ended_at: None,
        said: None,
    });
}

/// What a subagent is told, as kept: its task, or another message.
/// `first`: this is its task, whatever its start was taken to be about.
fn told(agent: &str, call: &AgentCall, first: bool) -> Value {
    let mut data = json!({ "agent": agent, "by": call.by, "text": call.prompt });
    if let Some(description) = &call.description {
        data["description"] = description.as_str().into();
    }
    if first {
        data["first"] = true.into();
    }
    data
}

/// Task-list changes made by a successful TaskCreate, TaskUpdate or TodoWrite call.
fn task_deltas(
    tasks: &[Task],
    tool: &str,
    input: &Value,
    payload: &Value,
    aux: &mut Aux,
) -> Vec<Value> {
    match tool {
        "TaskCreate" => {
            let subject = str_of(input, "subject");
            if let Some(subject) = subject {
                aux.task_forms.remove(subject);
            }
            if aux.task_forms.len() > MAX_TASK_FORMS {
                aux.task_forms.clear();
            }
            payload
                .pointer("/tool_response/task/id")
                .and_then(id_of)
                .map(|id| {
                    json!({
                        "id": id,
                        "subject": subject,
                        "active_form": str_of(input, "activeForm"),
                    })
                })
                .into_iter()
                .collect()
        }
        "TaskUpdate" => input
            .get("taskId")
            .and_then(id_of)
            .map(|id| {
                json!({
                    "id": id,
                    "subject": str_of(input, "subject"),
                    "active_form": str_of(input, "activeForm"),
                    "status": str_of(input, "status"),
                })
            })
            .into_iter()
            .collect(),
        "TodoWrite" => {
            let Some(todos) = input.get("todos").and_then(Value::as_array) else {
                return Vec::new();
            };
            let listed = |t: &Task| todos.iter().any(|d| str_of(d, "content") == Some(&t.id));
            let mut out: Vec<Value> = tasks
                .iter()
                .filter(|t| !listed(t))
                .map(|t| json!({ "id": t.id, "status": "deleted" }))
                .collect();
            out.extend(todos.iter().filter_map(|d| {
                let content = str_of(d, "content")?;
                Some(json!({
                    "id": content,
                    "subject": content,
                    "active_form": str_of(d, "activeForm"),
                    "status": str_of(d, "status"),
                }))
            }));
            out
        }
        _ => Vec::new(),
    }
}

fn apply_and_record_task(s: &mut Session, delta: &Value, ts: i64, store: &mut Vec<StoreMsg>) {
    if let Some(entry) = apply_task(&mut s.tasks, delta) {
        record(store, ts, &s.id, "task", entry);
    }
}

/// Applies one task-list change (`{id, subject?, active_form?, status?}`,
/// status `deleted` removes). Returns the resulting entry when anything
/// changed; replaying those entries rebuilds the list.
pub fn apply_task(tasks: &mut Vec<Task>, delta: &Value) -> Option<Value> {
    let id = str_of(delta, "id")?;
    let status = str_of(delta, "status");
    if status == Some("deleted") {
        let i = tasks.iter().position(|t| t.id == id)?;
        let gone = tasks.remove(i);
        return Some(json!({ "id": id, "subject": gone.subject, "status": "deleted" }));
    }
    let (i, created) = match tasks.iter().position(|t| t.id == id) {
        Some(i) => (i, false),
        None => {
            let subject = str_of(delta, "subject")?;
            if tasks.len() >= MAX_TASKS {
                return None;
            }
            tasks.push(Task {
                id: id.to_owned(),
                subject: subject.to_owned(),
                active_form: None,
                status: TaskStatus::Pending,
            });
            (tasks.len() - 1, true)
        }
    };
    let task = &mut tasks[i];
    let before = task.clone();
    if let Some(subject) = str_of(delta, "subject") {
        task.subject = subject.to_owned();
    }
    if let Some(form) = str_of(delta, "active_form") {
        task.active_form = Some(form.to_owned());
    }
    if let Some(status) = status.and_then(task_status) {
        task.status = status;
    }
    (created || *task != before).then(|| serde_json::to_value(&*task).unwrap_or_default())
}

fn task_status(s: &str) -> Option<TaskStatus> {
    match s {
        "pending" => Some(TaskStatus::Pending),
        "in_progress" => Some(TaskStatus::InProgress),
        "completed" => Some(TaskStatus::Completed),
        _ => None,
    }
}

fn remote_url(remote_id: &str) -> String {
    format!("https://claude.ai/code/{remote_id}")
}

/// What is kept of a tool call that ended: `running` is what was told of it
/// when it began.
fn tool_data(p: &Value, ts: i64, running: Option<ToolRun>, cwd: &str, output_max: usize) -> Value {
    let name = str_of(p, "tool_name").unwrap_or("?");
    let input = p.get("tool_input").unwrap_or(&Value::Null);
    let ok = str_of(p, "hook_event_name") == Some("PostToolUse");
    let ms = p
        .get("duration_ms")
        .and_then(Value::as_i64)
        .or_else(|| running.as_ref().map(|t| ts - t.started_at));
    let (summary, description) = match running {
        Some(t) => (t.summary, t.description),
        None => (
            tool_summary(name, input, cwd),
            tool_description(name, input),
        ),
    };
    let mut data = json!({ "name": name, "summary": summary, "ms": ms, "ok": ok });
    if let Some(description) = description {
        data["description"] = description.into();
    }
    if name == "Bash"
        && let Some(command) = str_of(input, "command")
    {
        data["command"] = truncate(command, COMMAND_LEN).into();
    }
    if let Some(output) = tool_output(ok, p, output_max) {
        data["output"] = output.into();
    }
    let pictures = attachments::pictures(p);
    if !pictures.is_empty() {
        data["pictures"] = json!(pictures);
    }
    data
}

fn record(store: &mut Vec<StoreMsg>, ts: i64, session: &str, kind: &'static str, data: Value) {
    store.push(StoreMsg::Event {
        ts,
        session: session.to_owned(),
        kind,
        data,
    });
}

fn set_activity(s: &mut Session, to: Activity, ts: i64, store: &mut Vec<StoreMsg>) {
    if s.activity == to {
        return;
    }
    if !matches!(to, Activity::Permission | Activity::Working) {
        s.asks.retain(|a| a.kind.held_by_hub());
        s.interrupting = None;
    }
    record(
        store,
        ts,
        &s.id,
        "activity",
        json!({ "from": s.activity, "to": to }),
    );
    s.activity = to;
    s.activity_since = ts;
}

fn session_row(s: &Session, ended_at: Option<i64>) -> StoreMsg {
    StoreMsg::Session {
        id: s.id.clone(),
        cwd: s.cwd.clone(),
        name: s.name.clone(),
        title: s.title.clone(),
        kind: s.kind,
        started_at: s.started_at,
        ended_at,
        branch: s.branch.clone(),
        launched: s.launched,
        project: s.project.clone().filter(|_| s.project_pinned),
        workspace: s.workspace.clone(),
        place: s.project.clone(),
        continues: s.continues.clone(),
        parent: s.parent.clone(),
        model: s.model.clone(),
        model_id: s.model_id.clone(),
        effort: s.effort.clone(),
    }
}

/// The poll's view of `s`, when it should override the hooks'. After a Stop,
/// only hooks end the turn: the poll can report `busy` for minutes past it.
/// Background job states of sessions that are over. Not `done`: that job
/// is ready for its next prompt, whether or not its process is alive.
const ENDED_JOBS: &[&str] = &["stopped", "failed", "error", "cancelled"];

/// A session that sleeps when its process ends, instead of ending: Claude
/// Code keeps the job, and an agent's belongs to the session that started it.
fn sleeps(s: &Session) -> bool {
    // NOTE: a private chat ends with its process: nothing is kept to wake it from
    s.kind == Kind::Background && !s.is_agent() && !s.private_chat
}

fn agent_activity(e: &AgentEntry, s: &Session) -> Option<Activity> {
    // NOTE: wrapped up and being closed: only its end counts
    if s.activity == Activity::Idle && s.resolved.is_some_and(|r| r.wrapping_up) {
        return None;
    }
    match e.state.as_deref() {
        Some("working") => return Some(Activity::Working),
        // NOTE: a turn that ended here waits on you; one found so (a hub
        // restart, a job from weeks ago) is parked straight away
        Some("blocked" | "done") => {
            return match s.activity {
                Activity::Working | Activity::Permission => Some(Activity::YourTurn),
                Activity::Idle => Some(Activity::Parked),
                _ => None,
            };
        }
        _ => {}
    }
    let waiting_permission = e
        .waiting_for
        .as_deref()
        .is_some_and(|w| w.contains("permission"));
    let turn_over = matches!(s.activity, Activity::YourTurn | Activity::Parked);
    match e.status.as_deref()? {
        "busy" if s.hooked && turn_over && !s.subagents.iter().any(Subagent::runs) => None,
        "busy" => Some(Activity::Working),
        "waiting" if waiting_permission => Some(Activity::Permission),
        "waiting" if turn_over => None,
        "waiting" => Some(Activity::YourTurn),
        "idle" if matches!(s.activity, Activity::Working | Activity::Permission) => {
            Some(Activity::YourTurn)
        }
        _ => None,
    }
}

fn parse_rate_limits(p: &Value, ts: i64) -> Option<RateLimits> {
    let limits = p.get("rate_limits")?;
    let limit = |key: &str| {
        let l = limits.get(key)?;
        Some(Limit {
            used_pct: l.get("used_percentage")?.as_f64()?,
            resets_at: l.get("resets_at").and_then(Value::as_i64).unwrap_or(0),
        })
    };
    Some(RateLimits {
        five_hour: limit("five_hour"),
        seven_day: limit("seven_day"),
        updated_at: ts,
        scoped: Vec::new(),
    })
}

/// What a tool call left behind, for the Shell view: a Bash call's stdout
/// and stderr, or the error of a failed call of any tool. Empty → None.
fn tool_output(ok: bool, payload: &Value, max: usize) -> Option<String> {
    if max == 0 {
        return None;
    }
    let text = if ok {
        let response = &payload["tool_response"];
        let part = |key: &str| response[key].as_str().unwrap_or_default().trim_end();
        match (part("stdout"), part("stderr")) {
            (out, "") => out.to_owned(),
            ("", err) => err.to_owned(),
            (out, err) => format!("{out}\n{err}"),
        }
    } else {
        str_of(payload, "error")
            .unwrap_or_default()
            .trim_end()
            .to_owned()
    };
    (!text.trim().is_empty()).then(|| truncate(&text, max))
}

fn tool_summary(name: &str, input: &Value, cwd: &str) -> String {
    let field = |key: &str| input.get(key).and_then(Value::as_str);
    let text = match name {
        "Bash" => field("command").map(|c| c.lines().next().unwrap_or_default().to_owned()),
        "Read" | "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => field("file_path")
            .or_else(|| field("notebook_path"))
            .map(|p| relative(p, cwd)),
        "Grep" | "Glob" => field("pattern").map(str::to_owned),
        "WebFetch" => field("url").map(str::to_owned),
        "WebSearch" | "ToolSearch" => field("query").map(str::to_owned),
        "Skill" => field("skill").map(str::to_owned),
        "AskUserQuestion" => input
            .pointer("/questions/0/question")
            .and_then(Value::as_str)
            .map(str::to_owned),
        "TaskCreate" => field("subject").map(str::to_owned),
        "TaskUpdate" => input.get("taskId").and_then(id_of).map(|id| {
            let status = field("status").map(|s| s.replace('_', " "));
            format!("#{id} {}", status.unwrap_or_else(|| "updated".into()))
        }),
        _ => field("description")
            .map(str::to_owned)
            .or_else(|| argument_of(input)),
    };
    truncate(&text.unwrap_or_default(), SUMMARY_LEN)
}

/// Argument keys that make a one-line summary of an MCP or unknown tool
/// call, best first.
const ARGUMENT_KEYS: &[&str] = &[
    // NOTE: before `project` and the rest: a worktree's card finds it by this name
    "task",
    "url",
    "element",
    "query",
    "text",
    "key",
    "filename",
    "title",
    "subject",
    "what",
    "pattern",
    "path",
    "file_path",
    "skill",
    "slug",
    "name",
    "action",
];
/// Longest argument that reads as a summary.
const ARGUMENT_LEN: usize = 200;

/// What a tool without a known shape was given: the first short one-line
/// string among its arguments, [`ARGUMENT_KEYS`] first.
fn argument_of(input: &Value) -> Option<String> {
    let map = input.as_object()?;
    let short = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.contains('\n') && s.chars().count() <= ARGUMENT_LEN)
            .map(str::to_owned)
    };
    ARGUMENT_KEYS
        .iter()
        .find_map(|key| map.get(*key).and_then(short))
        .or_else(|| map.values().find_map(short))
}

/// What Claude said a call does, for tools that take a description apart
/// from their arguments (Bash); for the others the description is the
/// summary.
fn tool_description(name: &str, input: &Value) -> Option<String> {
    if name != "Bash" {
        return None;
    }
    let description = input.get("description")?.as_str()?.trim();
    (!description.is_empty()).then(|| truncate(description, SUMMARY_LEN))
}

fn relative(path: &str, cwd: &str) -> String {
    path.strip_prefix(cwd)
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(path)
        .to_owned()
}

/// Claude Code prefixes its terminal title with a status glyph and a space.
fn claude_title(title: &str) -> Option<&str> {
    let mut chars = title.chars();
    let glyph = chars.next()?;
    if glyph.is_ascii() || glyph.is_alphanumeric() {
        return None;
    }
    chars.as_str().strip_prefix(' ')
}

fn shown_title(title: &str) -> &str {
    claude_title(title).unwrap_or(title)
}

#[cfg(test)]
mod tests;
