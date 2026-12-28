//! The collector's side of the workspace sync: a scheduler thread that
//! owns the units (what the hub's setup says travels, what exists here),
//! settles inotify bursts (250 ms, 2 s at most), and hands passes to a
//! pool of four workers, one pass per unit at a time. A pass snapshots,
//! pushes, fetches and applies the other hosts' snapshots (one at a time,
//! re-snapshotting in between), checks held conflicts for markers, and
//! reports the unit's state; the scheduler sends the changed states to the
//! hub. Safety nets: a sweep at start, after an overflow and every 30
//! minutes; a refs refresh every 5 minutes. The setup is cached on disk
//! for an offline start. See `meta/plans/ccdash-hub/h9.md`.
//!
//! A worktree's removal travels: a worktree unit whose registration is
//! gone from a repository that had it in step is reported as removed;
//! the hub then lists it as such, and each machine with a copy that was
//! in step removes it by the rule of `ccdash worktree remove`, between
//! passes and tool calls, or keeps it and says why.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use tokio::sync::{mpsc::UnboundedSender, oneshot};
use tracing::{debug, info, warn};

use super::{
    ConflictMode, ConflictReport, Cost, Diverged, HeldAction, HeldReport, IgnoredDir, Rules,
    SeenUnit, Side, UnitKind, UnitState, UnitStatus, WorkspaceConfig, WorkspaceSetup,
    WorkspaceStatus, apply,
    git::{Git, Opts, Repo},
    snapshot::{self, Local, Outcome as Snap},
    units::{self, Layout, RefNames, Site},
    watch::{self, Event, Registry},
};
use crate::{collector::harness::Written, protocol::ToHub, util::now_ms};

/// A burst of events settles for this long before a pass…
const QUIET: Duration = Duration::from_millis(250);
/// …but waits no longer than this while writes keep coming.
const BURST_MAX: Duration = Duration::from_secs(2);
/// Everything is snapshotted this often, in case an event went missing.
const SWEEP_EVERY: Duration = Duration::from_secs(1800);
/// The sweep of worktrees that travel without their workspace where
/// nothing can be watched (no root to open on Windows).
const UNWATCHED_EVERY: Duration = Duration::from_secs(30);
/// Without a root nothing tells of a new worktree: the repositories are
/// asked this often.
const WORKTREES_EVERY: Duration = Duration::from_secs(10);
/// After the link came up, passes wait this long at most for the hub's
/// setup: the one in hand is the cache's, and a unit may have left it.
const SETUP_WAIT: Duration = Duration::from_secs(10);
/// Nothing tells of a worktree's entry going from its repository once
/// its directory is gone: while one is not here, this often.
const ABSENT_EVERY: Duration = Duration::from_secs(30);
/// Every unit's remote refs are fetched this often, against missed pushes.
const REFRESH_EVERY: Duration = Duration::from_secs(300);
/// Changed unit states go up at most this often.
const REPORT_EVERY: Duration = Duration::from_secs(1);
/// Every unit's state goes up again this often.
const FULL_EVERY: Duration = Duration::from_secs(300);
/// A unit that could not be applied (a lock, a live tool call) is tried
/// again this soon.
const SOON: Duration = Duration::from_secs(2);
const MAX_BACKOFF: Duration = Duration::from_secs(120);
/// A quiescent directory a process holds is looked at again this often.
const LAG_RETRY: Duration = Duration::from_secs(15);
/// A tool call older than this no longer defers applies (its hook went
/// missing).
const TOOL_STALE_MS: i64 = 600_000;
const WORKERS: usize = 4;
/// A copy of a worktree removed elsewhere that could not go yet (it
/// holds work) is tried again this soon, then twice as late each time…
const LEAVE_FIRST: Duration = Duration::from_secs(15);
/// …up to this: nothing tells of the work in it being landed, and asking
/// costs three git calls.
const LEAVE_MAX: Duration = Duration::from_secs(60);
/// A removal behind a pass on the same worktree looks again this soon.
const LEAVE_BEHIND: Duration = Duration::from_millis(500);
/// Every directory at unit depth is measured again this often (what
/// travels, what the never-travelling directories keep home).
const MEASURE_EVERY: Duration = Duration::from_secs(6 * 3600);
/// What is on its way is looked at only this long after it was asked: a
/// write just before has reached the watcher by then, a push of another
/// machine this one.
const SETTLE_MIN: Duration = Duration::from_secs(1);
const SETTLE_LOOK: Duration = Duration::from_millis(100);

/// What the collector, the hub and the watcher ask of the scheduler.
pub enum Cmd {
    /// The hub's (or the cache's) configuration and unit list.
    Setup(WorkspaceSetup),
    /// This machine's directories of the workspaces (name, directory), as
    /// the hub named them: where units are found without a root.
    Workspaces(Vec<(String, PathBuf)>),
    /// A push by `host` landed on the hub for `unit`.
    Changed { unit: String, host: String },
    /// Fetch and snapshot everything (or one unit) now, remotes and
    /// upstreams that changed included.
    Resync(Option<String>),
    /// Write one side of a conflict over the file; answered to the hub.
    Resolve {
        id: i64,
        unit: String,
        path: String,
        blob: String,
    },
    /// Apply or drop a held snapshot (`commit`: only that one).
    Held {
        unit: String,
        action: HeldAction,
        commit: Option<String>,
    },
    /// Take the first snapshot of units that exist here and on the hub
    /// (one unit, or every one "to adopt"); `prefer` makes one side win
    /// outright instead of merging.
    Adopt {
        unit: Option<String>,
        prefer: Option<Side>,
    },
    /// Create every unit the hub has and this host lacks, now.
    Init,
    /// A worktree was made or removed on this machine: look at what is
    /// here again, now.
    Look,
    /// The state of every unit, for the CLI.
    Status(oneshot::Sender<Value>),
    /// Answer once what is on its way now is through, or at `until` with
    /// the units that still wait.
    Settle {
        until: Instant,
        reply: oneshot::Sender<Vec<String>>,
    },
    /// The hub link came up or went down.
    Connected(bool),
}

/// What reaches the scheduler thread: commands, watcher events, finished
/// jobs.
enum Msg {
    Cmd(Cmd),
    Watch(Event),
    Done(Box<Done>),
}

/// Tool calls in flight on this host (PreToolUse without PostToolUse):
/// session → its directory and when the call started. Applies to units
/// under (or over) that directory wait.
#[derive(Clone, Default)]
pub struct Busy(Arc<Mutex<HashMap<String, (String, i64)>>>);

impl Busy {
    pub fn start(&self, session: &str, cwd: &str, at: i64) {
        if let Ok(mut map) = self.0.lock() {
            map.insert(session.to_owned(), (cwd.to_owned(), at));
        }
    }

    pub fn end(&self, session: &str) {
        if let Ok(mut map) = self.0.lock() {
            map.remove(session);
        }
    }

    /// Drops every call of a session (and its subagents) that ended.
    pub fn end_session(&self, session: &str) {
        if let Ok(mut map) = self.0.lock() {
            map.retain(|k, _| k != session && !k.starts_with(&format!("{session}:")));
        }
    }

    /// Whether a live tool call touches `dir`: the session's label. Paths
    /// compare as workspace directories do: a Windows path in any case.
    pub fn covers(&self, dir: &Path, now: i64) -> Option<String> {
        let key = |path: &str| super::path_key(super::trimmed(&super::slashed(path))).into_owned();
        let dir = key(&dir.to_string_lossy());
        let map = self.0.lock().ok()?;
        map.iter()
            .filter(|(_, (_, since))| now - since < TOOL_STALE_MS)
            .find(|(_, (cwd, _))| {
                let cwd = key(cwd);
                super::within(&dir, &cwd) || super::within(&cwd, &dir)
            })
            .map(|(session, _)| session.chars().take(8).collect())
    }
}

/// The collector's handle on the scheduler.
#[derive(Clone)]
pub struct Handle {
    tx: Sender<Msg>,
    pub busy: Busy,
}

impl Handle {
    pub fn send(&self, cmd: Cmd) {
        let _ = self.tx.send(Msg::Cmd(cmd));
    }

    /// The state of every unit, as JSON.
    pub async fn status(&self) -> Result<Value> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Status(tx));
        rx.await.context("the workspace thread stopped")
    }

    /// Waits until each unit with something on its way has been in step
    /// once, for `limit` at most: the units that were not by then. A unit
    /// that cannot be (held, in conflict, failing) is not waited for, nor
    /// is what other sessions write meanwhile.
    pub async fn settle(&self, limit: Duration) -> Vec<String> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Settle {
            until: Instant::now() + limit,
            reply: tx,
        });
        rx.await.unwrap_or_default()
    }
}

/// Who waits for the units to be in step ([`Handle::settle`]).
struct Settling {
    since: Instant,
    until: Instant,
    /// The units not in step since it was asked; none before the first look.
    waits: Option<BTreeSet<String>>,
    reply: oneshot::Sender<Vec<String>>,
}

impl Settling {
    /// Takes note of the units `under_way` at `now`; true once it is to be
    /// answered, with what `waits` holds.
    fn look(&mut self, now: Instant, under_way: &BTreeSet<String>) -> bool {
        match &mut self.waits {
            Some(waits) => waits.retain(|unit| under_way.contains(unit)),
            None if now.duration_since(self.since) >= SETTLE_MIN => {
                self.waits = Some(under_way.clone());
            }
            None => {}
        }
        now >= self.until || self.waits.as_ref().is_some_and(BTreeSet::is_empty)
    }
}

/// How the thread runs.
pub struct Settings {
    pub host: String,
    /// The workspace root; none when only worktrees travel
    /// (`worktrees.sync` without `workspace.enable`).
    pub root: Option<PathBuf>,
    /// `$XDG_STATE_HOME/ccdash/workspace`.
    pub state: PathBuf,
    /// The hub's git base, `https://host/git/`.
    pub hub_base: String,
    pub token_file: PathBuf,
    /// The starting configuration, until the hub's arrives.
    pub starting: WorkspaceConfig,
    /// The instructions and skills ccdash writes itself: they come from
    /// the hub on every machine, and travel in no snapshot.
    pub written: Written,
    /// The worktrees of sessions are units too (`worktrees.sync`).
    pub worktree_sync: bool,
    /// Called when the sync made or removed a worktree on this machine:
    /// what lists this machine's worktrees looks again.
    pub worktrees_changed: Option<Box<dyn Fn() + Send>>,
}

/// Starts the scheduler and its workers; unit states go to the hub
/// through `hub`.
///
/// # Errors
///
/// The state directory or database cannot be opened.
pub fn spawn(settings: Settings, hub: UnboundedSender<ToHub>) -> Result<Handle> {
    fs::create_dir_all(&settings.state)?;
    let git = Git::prepare(
        &settings.state,
        &settings.host,
        &settings.starting.always_exclude,
        Some(settings.hub_base.clone()),
        Some(settings.token_file.clone()),
    )?;
    let db = Db::open(&settings.state.join("workspace.db"))?;
    let (tx, rx) = mpsc::channel();
    let busy = Busy::default();
    let events = {
        let tx = tx.clone();
        let (wtx, wrx) = mpsc::channel::<Event>();
        thread::Builder::new()
            .name("workspace-events".into())
            .spawn(move || {
                while let Ok(event) = wrx.recv() {
                    if tx.send(Msg::Watch(event)).is_err() {
                        return;
                    }
                }
            })?;
        wtx
    };
    let watching = match &settings.root {
        Some(root) => Registry::spawn(root, settings.starting.depth, events),
        None => Registry::rootless(events),
    };
    let sweep_every = match (&settings.root, &watching) {
        (None, Err(_)) => UNWATCHED_EVERY,
        _ => SWEEP_EVERY,
    };
    let registry = match watching {
        Ok(r) => Some(r),
        Err(e) => {
            let what = settings.root.as_ref().map_or_else(
                || "the worktrees".to_owned(),
                |root| root.display().to_string(),
            );
            warn!("workspace: cannot watch {what} ({e}); sweeping every {sweep_every:?} instead");
            None
        }
    };
    let shared = Arc::new(Shared {
        git,
        layout: match &settings.root {
            Some(root) => Layout::rooted(root.clone(), settings.state.clone()),
            None => Layout::by_workspace(settings.state.clone()),
        },
        host: settings.host.clone(),
        hub_base: settings.hub_base.clone(),
        written: settings.written.clone(),
        worktree_sync: settings.worktree_sync,
        runtime: tokio::runtime::Handle::try_current().ok(),
        registry,
        busy: busy.clone(),
        own_cpu_ms: AtomicU64::new(0),
    });
    let (job_tx, job_rx) = mpsc::channel::<Job>();
    let job_rx = Arc::new(Mutex::new(job_rx));
    for n in 0..WORKERS {
        let (shared, rx, tx) = (shared.clone(), job_rx.clone(), tx.clone());
        thread::Builder::new()
            .name(format!("workspace-{n}"))
            .spawn(move || worker(&shared, &rx, &tx))?;
    }
    let cached = read_setup(&settings.state);
    let scheduler = Scheduler {
        shared,
        hub,
        db,
        setup: cached.unwrap_or_else(|| WorkspaceSetup {
            version: 0,
            config: settings.starting.clone(),
            ..WorkspaceSetup::default()
        }),
        setup_known: false,
        setup_wait: None,
        units: BTreeMap::new(),
        leaving: BTreeMap::new(),
        at_work: BTreeSet::new(),
        forgotten: BTreeSet::new(),
        seen: BTreeMap::new(),
        jobs: job_tx,
        in_flight: 0,
        connected: false,
        changed: BTreeSet::new(),
        last_report: Instant::now(),
        last_full: Instant::now(),
        last_sweep: Instant::now(),
        sweep_every,
        last_discover: Instant::now(),
        last_refresh: Instant::now(),
        sweep_due: true,
        discover_due: true,
        started: now_ms(),
        error: None,
        pending_sizes: 0,
        seen_dirty: false,
        starting: settings.starting.clone(),
        worktrees_changed: settings.worktrees_changed,
        last_measure: None,
        passes: 0,
        snapshots: 0,
        failures: 0,
        settling: Vec::new(),
    };
    thread::Builder::new()
        .name("workspace".into())
        .spawn(move || scheduler.run(&rx))?;
    Ok(Handle { tx, busy })
}

fn read_setup(state: &Path) -> Option<WorkspaceSetup> {
    let bytes = fs::read(state.join("setup.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_setup(state: &Path, setup: &WorkspaceSetup) {
    let tmp = state.join("setup.json.tmp");
    let result = serde_json::to_vec(setup)
        .map_err(std::io::Error::other)
        .and_then(|bytes| fs::write(&tmp, bytes))
        .and_then(|()| fs::rename(&tmp, state.join("setup.json")));
    if let Err(e) = result {
        warn!("workspace: caching the setup: {e}");
    }
}

/// What every worker shares.
struct Shared {
    git: Git,
    /// What ccdash wrote itself ([`Settings::written`]).
    written: Written,
    layout: Layout,
    host: String,
    hub_base: String,
    /// This machine syncs the worktrees of sessions.
    worktree_sync: bool,
    /// For the async setup of a worktree made here.
    runtime: Option<tokio::runtime::Handle>,
    registry: Option<Registry>,
    busy: Busy,
    /// CPU time the worker threads spent on jobs, in ms.
    own_cpu_ms: AtomicU64,
}

impl Shared {
    fn url(&self, unit: &str) -> String {
        format!("{}{unit}.git", self.hub_base)
    }

    /// The unit's excludes file, kept in its scratch directory, when its
    /// rules add to the defaults.
    fn excludes(&self, scratch: &Path, rules: &Rules) -> Option<PathBuf> {
        let defaults: Vec<String> = fs::read_to_string(&self.git.excludes_file)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect();
        if rules.always_exclude == defaults {
            return None;
        }
        fs::create_dir_all(scratch).ok()?;
        self.git.excludes_for(scratch, &rules.always_exclude).ok()
    }
}

/// Work for a worker.
enum Job {
    Pass(Box<PassJob>),
    /// Register the unit's watches (or those of new directories).
    Watch {
        unit: String,
        kind: UnitKind,
        rules: Rules,
        /// Directories that appeared, relative to the unit; empty: the
        /// whole unit.
        new_dirs: Vec<String>,
    },
    /// Working tree plus `.git`, the always excluded left out (and what
    /// they weigh, by name). `fresh`: a directory that just appeared, so
    /// wait until it stops growing.
    Size {
        unit: String,
        kind: UnitKind,
        always_exclude: Vec<String>,
        selected: bool,
        fresh: bool,
    },
    /// The ignored directories present, with their size.
    Ignored {
        unit: String,
        kind: UnitKind,
        rules: Rules,
    },
    /// A unit the hub has and this host lacks.
    Create {
        unit: String,
        kind: UnitKind,
        rules: Rules,
    },
    Resolve {
        id: i64,
        unit: String,
        kind: UnitKind,
        path: String,
        blob: String,
    },
    Held {
        unit: String,
        kind: UnitKind,
        action: HeldAction,
        local: Box<Option<Local>>,
    },
    /// This machine's copy of a worktree that was removed on another:
    /// removed too, unless work would be lost with it.
    Remove {
        unit: String,
    },
}

struct PassJob {
    unit: String,
    kind: UnitKind,
    rules: Rules,
    local: Option<Local>,
    /// Host → the snapshot of theirs this host last incorporated.
    merged: BTreeMap<String, String>,
    /// This host's commit as the hub last took it.
    pushed: Option<String>,
    open_conflicts: Vec<ConflictReport>,
    /// Nested units, relative to this one.
    children: Vec<String>,
    /// A worktree whose repository is no unit: that repository's id, for
    /// its store on the hub.
    store: Option<String>,
    fetch: bool,
    apply: bool,
    /// May take the first snapshot although the hub holds others'.
    /// The owner said adopt (not merely: a snapshot was taken before).
    adopt_said: bool,
    /// An adoption where one side wins outright.
    prefer: Option<Side>,
    /// Why applies wait this time (a live tool call).
    defer_apply: Option<String>,
    /// Quiescent directories to write once free.
    lagging: Vec<String>,
    /// A resync: changed remotes or upstreams make a snapshot too.
    resync: bool,
}

#[derive(Default)]
struct PassResult {
    local: Option<Local>,
    pushed: Option<String>,
    merged: BTreeMap<String, String>,
    /// Hosts with a snapshot on the hub and their commits.
    remotes: BTreeMap<String, String>,
    state: Option<UnitState>,
    detail: Option<String>,
    conflicts: Vec<ConflictReport>,
    closed: Vec<String>,
    held: Option<HeldReport>,
    diverged: Vec<Diverged>,
    waiting: Vec<(String, String)>,
    nested: Vec<String>,
    oversize: Vec<String>,
    error: Option<String>,
    retry: Option<Duration>,
    unadopted: bool,
    /// The hub has no repository for the unit yet.
    seeding: bool,
    /// The unit's directory is gone from this host.
    missing: bool,
    /// Lagging directories written this pass.
    caught_up: Vec<String>,
    /// Directories that lagged behind an apply this pass.
    lagged: Vec<String>,
    /// The resync's snapshot was taken (or nothing had changed).
    resynced: bool,
}

/// What creating a unit comes to.
enum Made {
    /// Fast-forwarded from the hub: the snapshot and the remotes merged.
    Done(Box<(Local, BTreeMap<String, String>)>),
    /// The directory held files already (a hand-copied unit): a repository
    /// was initialised, the owner adopts it.
    Adoptable,
}

/// What a created unit comes to, or why not.
type Created = Result<Made, String>;

// NOTE: the big variants are boxed; `Watch` still dwarfs `Resolve`
#[allow(clippy::large_enum_variant)]
enum Done {
    Pass {
        unit: String,
        result: Box<PassResult>,
    },
    Watch {
        unit: String,
        nested: Vec<String>,
        watched: usize,
    },
    Size {
        unit: String,
        kind: UnitKind,
        size: u64,
        excluded: BTreeMap<String, u64>,
        selected: bool,
    },
    Ignored {
        unit: String,
        dirs: Vec<IgnoredDir>,
    },
    Create {
        unit: String,
        result: Box<Created>,
    },
    Resolve {
        id: i64,
        unit: String,
        path: String,
        error: Option<String>,
    },
    Held {
        unit: String,
        result: Result<Option<Local>, String>,
    },
    /// What was done, or why the copy stays.
    Remove {
        unit: String,
        result: Result<String, String>,
    },
}

/// A worktree removed on another machine, as this one stands with it.
struct Leave {
    /// The machine it was removed on.
    by: String,
    /// A copy that was in step with it is here.
    copy: bool,
    /// Why that copy stays, once its removal was refused.
    kept: Option<String>,
    /// Its removal may be tried here (this machine syncs worktrees).
    may_try: bool,
    running: bool,
    /// When the removal is tried (again), and the current wait.
    retry: Instant,
    backoff: Duration,
}

impl Leave {
    /// What the hub is told: nothing of it is here, or the copy stays and
    /// why; nothing yet while the copy's removal has not been tried.
    fn status(&self, unit: &str) -> Option<UnitStatus> {
        let (state, detail) = match (&self.kept, self.copy) {
            (_, false) => (UnitState::Removed, None),
            (Some(why), true) => (UnitState::Kept, Some(why.clone())),
            (None, true) => return None,
        };
        Some(UnitStatus {
            unit: unit.to_owned(),
            kind: UnitKind::Worktree,
            state,
            detail,
            snapshot: None,
            files: 0,
            last_pass: None,
            failing_since: None,
            conflicts: Vec::new(),
            held: None,
            diverged: Vec::new(),
            ignored: Vec::new(),
        })
    }

    /// Why the copy here does not travel, for the list of what this
    /// machine sees; none when no copy of it is here.
    fn left_out(&self) -> Option<String> {
        self.copy.then(|| match &self.kept {
            Some(why) => format!("removed on {}, kept here: {why}", self.by),
            None => format!(
                "removed on {}: this copy goes when nothing is lost with it",
                self.by
            ),
        })
    }
}

/// The scheduler's picture of one unit.
struct Entry {
    kind: UnitKind,
    rules: Rules,
    excludes: Option<PathBuf>,
    present: bool,
    /// The hub lists it as travelling.
    included: bool,
    /// This host took a snapshot of it before.
    adopted: bool,
    /// The owner said adopt (the first snapshot although the hub holds others').
    adopt: bool,
    /// … and which side wins outright, if any.
    adopt_prefer: Option<Side>,
    local: Option<Local>,
    merged: BTreeMap<String, String>,
    remotes: BTreeMap<String, String>,
    pushed: Option<String>,
    conflicts: Vec<ConflictReport>,
    held: Option<HeldReport>,
    diverged: Vec<Diverged>,
    waiting: Vec<(String, String)>,
    ignored: Vec<IgnoredDir>,
    state: UnitState,
    detail: Option<String>,
    last_pass: Option<i64>,
    failing_since: Option<i64>,
    files: u64,
    /// First and last event of the current burst.
    burst: Option<(Instant, Instant)>,
    due_fetch: bool,
    due_apply: bool,
    running: bool,
    retry: Option<(Instant, Duration)>,
    /// The current failure's wait, doubling up to `MAX_BACKOFF`.
    backoff: Option<Duration>,
    /// The current failure was logged at warn level already.
    warned: bool,
    watched: bool,
    creating: bool,
    /// Another host pushed the unit while it was being created here: a
    /// creation that found nothing on the hub is tried again at once.
    pushed_meanwhile: bool,
    /// New directories waiting for the watch job.
    new_dirs: Vec<String>,
    /// What the owner chose for the held snapshot, run once the unit is idle.
    held_action: Option<HeldAction>,
    /// Quiescent directories whose working tree lags behind the snapshot
    /// (a process held them during an apply); written once free.
    lagging: BTreeSet<String>,
    /// Why the unit can never be synced from here (a linked worktree):
    /// no passes, the hub is told through the seen list.
    blocked: Option<String>,
    /// A resync was asked for and its snapshot not taken yet.
    resync: bool,
}

impl Entry {
    fn new(kind: UnitKind, rules: Rules, excludes: Option<PathBuf>) -> Self {
        Self {
            kind,
            rules,
            excludes,
            present: true,
            included: true,
            adopted: false,
            adopt: false,
            adopt_prefer: None,
            backoff: None,
            warned: false,
            local: None,
            merged: BTreeMap::new(),
            remotes: BTreeMap::new(),
            pushed: None,
            conflicts: Vec::new(),
            held: None,
            diverged: Vec::new(),
            waiting: Vec::new(),
            ignored: Vec::new(),
            state: UnitState::Seeding,
            detail: None,
            last_pass: None,
            failing_since: None,
            files: 0,
            burst: None,
            due_fetch: true,
            due_apply: true,
            running: false,
            retry: None,
            watched: false,
            creating: false,
            pushed_meanwhile: false,
            new_dirs: Vec::new(),
            held_action: None,
            lagging: BTreeSet::new(),
            blocked: None,
            resync: false,
        }
    }

    fn status(&self, unit: &str) -> UnitStatus {
        UnitStatus {
            unit: unit.to_owned(),
            kind: self.kind,
            state: self.state,
            detail: self.detail.clone(),
            snapshot: self.local.as_ref().map(|l| l.commit.clone()),
            files: self.files,
            last_pass: self.last_pass,
            failing_since: self.failing_since,
            conflicts: self.conflicts.clone(),
            held: self.held.clone(),
            diverged: self.diverged.clone(),
            ignored: self.ignored.clone(),
        }
    }

    /// Whether a pass is due now, and when the next check is.
    fn due(&self, now: Instant) -> (bool, Option<Instant>) {
        if self.running
            || !self.present
            || !self.included
            || self.rules.paused
            || self.creating
            || self.blocked.is_some()
        {
            return (false, None);
        }
        if self.held_action.is_some() {
            return (true, None);
        }
        if let Some((at, _)) = self.retry {
            return if now >= at {
                (true, None)
            } else {
                (false, Some(at))
            };
        }
        if let Some((first, last)) = self.burst {
            let settled =
                now.duration_since(last) >= QUIET || now.duration_since(first) >= BURST_MAX;
            return if settled {
                (true, None)
            } else {
                (false, Some((last + QUIET).min(first + BURST_MAX)))
            };
        }
        (self.due_fetch || self.due_apply, None)
    }

    /// Whether something of the unit is still on its way, up or down.
    fn under_way(&self) -> bool {
        if !self.included || self.blocked.is_some() {
            return false;
        }
        match self.state {
            UnitState::InStep => {
                self.running || self.burst.is_some() || self.due_fetch || self.due_apply
            }
            UnitState::Ahead
            | UnitState::Behind
            | UnitState::Merging
            | UnitState::Skipped
            | UnitState::Seeding
            | UnitState::Creating => true,
            UnitState::Conflict
            | UnitState::Held
            | UnitState::Paused
            | UnitState::Waiting
            | UnitState::Failed
            | UnitState::Unadopted
            | UnitState::Missing
            | UnitState::Removed
            | UnitState::Kept => self.running,
        }
    }
}

struct Scheduler {
    shared: Arc<Shared>,
    hub: UnboundedSender<ToHub>,
    db: Db,
    setup: WorkspaceSetup,
    /// The hub (or the cache) handed a setup over.
    setup_known: bool,
    /// The link came up and the hub's setup has not arrived over it yet:
    /// nothing is dispatched until it has, or until this.
    setup_wait: Option<Instant>,
    units: BTreeMap<String, Entry>,
    /// The worktrees removed on another machine that this one holds a
    /// copy of or has to answer for.
    leaving: BTreeMap<String, Leave>,
    /// Units with a job on their directory in flight (a pass, a creation,
    /// a held action): a removal waits for it.
    at_work: BTreeSet<String>,
    /// Removed worktrees whose records here were dropped already.
    forgotten: BTreeSet<String>,
    /// Directories at unit depth found here, with their size once known.
    seen: BTreeMap<String, Seen>,
    jobs: Sender<Job>,
    in_flight: usize,
    connected: bool,
    changed: BTreeSet<String>,
    last_report: Instant,
    last_full: Instant,
    last_sweep: Instant,
    /// `SWEEP_EVERY`, or `UNWATCHED_EVERY` for worktrees nothing watches.
    sweep_every: Duration,
    last_discover: Instant,
    last_refresh: Instant,
    sweep_due: bool,
    discover_due: bool,
    started: i64,
    error: Option<String>,
    pending_sizes: usize,
    seen_dirty: bool,
    /// The collector config's starting configuration, offered to a hub
    /// without one.
    starting: WorkspaceConfig,
    /// Tells whoever lists this machine's worktrees that one came or went.
    worktrees_changed: Option<Box<dyn Fn() + Send>>,
    /// When every seen directory was last measured.
    last_measure: Option<Instant>,
    passes: u64,
    snapshots: u64,
    failures: u64,
    settling: Vec<Settling>,
}

/// A directory at unit depth as this host sees it.
#[derive(Debug, Clone, Default)]
struct Seen {
    kind: UnitKind,
    /// Once measured.
    size: Option<u64>,
    selected: bool,
    excluded: BTreeMap<String, u64>,
    unsyncable: Option<String>,
}

impl Scheduler {
    fn run(mut self, rx: &Receiver<Msg>) {
        if self.setup_known || !self.setup.units.is_empty() {
            self.setup_known = true;
        }
        loop {
            self.tick();
            let wait = self.next_wait();
            match rx.recv_timeout(wait) {
                Ok(msg) => self.handle(msg),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            while let Ok(msg) = rx.try_recv() {
                self.handle(msg);
            }
        }
    }

    fn next_wait(&self) -> Duration {
        let now = Instant::now();
        let mut wait = Duration::from_secs(5);
        for e in self.units.values() {
            if let (_, Some(at)) = e.due(now) {
                wait = wait.min(at.saturating_duration_since(now));
            }
        }
        for l in self.leaving.values() {
            if l.copy && l.may_try && !l.running {
                wait = wait.min(l.retry.saturating_duration_since(now));
            }
        }
        if let Some(until) = self.setup_wait {
            wait = wait.min(until.saturating_duration_since(now));
        }
        if !self.settling.is_empty() {
            wait = wait.min(SETTLE_LOOK);
        }
        if !self.changed.is_empty() {
            wait = wait.min(REPORT_EVERY.saturating_sub(now.duration_since(self.last_report)));
        }
        wait.max(Duration::from_millis(10))
    }

    /// Timers, dispatch, reports.
    fn tick(&mut self) {
        let now = Instant::now();
        // NOTE: a hub that sends no setup: on with what the cache holds
        if self.setup_wait.is_some_and(|until| now >= until) {
            self.setup_wait = None;
        }
        if now.duration_since(self.last_sweep) >= self.sweep_every {
            self.sweep_due = true;
            self.discover_due = true;
        }
        // NOTE: no root, no watch above the units: a new worktree is found by asking
        if self.shared.layout.root.is_none()
            && now.duration_since(self.last_discover) >= WORKTREES_EVERY
        {
            self.discover_due = true;
        }
        if now.duration_since(self.last_discover) >= ABSENT_EVERY
            && self
                .units
                .values()
                .any(|e| e.kind == UnitKind::Worktree && e.included && !e.present && !e.creating)
        {
            self.discover_due = true;
        }
        if now.duration_since(self.last_refresh) >= REFRESH_EVERY {
            self.last_refresh = now;
            for e in self.units.values_mut() {
                e.due_fetch = true;
            }
        }
        if self.discover_due {
            self.discover_due = false;
            self.last_discover = now;
            self.discover();
        }
        if self.setup_known
            && self.pending_sizes == 0
            && self
                .last_measure
                .is_none_or(|at| now.duration_since(at) >= MEASURE_EVERY)
        {
            self.last_measure = Some(now);
            self.measure_all();
        }
        if self.sweep_due && self.setup_known {
            self.sweep_due = false;
            self.last_sweep = now;
            for (id, e) in &mut self.units {
                e.due_fetch = true;
                e.due_apply = true;
                if e.burst.is_none() {
                    e.burst = Some((now - BURST_MAX, now - BURST_MAX));
                }
                if e.present && e.included {
                    let _ = self.jobs.send(Job::Ignored {
                        unit: id.clone(),
                        kind: e.kind,
                        rules: e.rules.clone(),
                    });
                }
            }
        }
        self.dispatch();
        self.dispatch_removals();
        self.answer_settling(now);
        if !self.changed.is_empty() && now.duration_since(self.last_report) >= REPORT_EVERY {
            self.report(false);
        }
        if now.duration_since(self.last_full) >= FULL_EVERY {
            self.report(true);
        }
        // NOTE: what is seen is decided by the hub's configuration: not before it has one
        let configured = self.setup.version > 0 || self.starting == WorkspaceConfig::default();
        if self.seen_dirty && self.pending_sizes == 0 && configured {
            self.seen_dirty = false;
            self.report_seen();
        }
    }

    /// Answers who waits for the units to be in step, when they are or the
    /// wait is over.
    fn answer_settling(&mut self, now: Instant) {
        if self.settling.is_empty() {
            return;
        }
        let under_way: BTreeSet<String> = self
            .units
            .iter()
            .filter(|(_, e)| e.under_way())
            .map(|(id, _)| id.clone())
            .collect();
        for mut s in std::mem::take(&mut self.settling) {
            if s.look(now, &under_way) {
                let behind = s.waits.unwrap_or(under_way.clone());
                let _ = s.reply.send(behind.into_iter().collect());
            } else {
                self.settling.push(s);
            }
        }
    }

    fn dispatch(&mut self) {
        // NOTE: every pass talks to the hub; while the link is down 226 units
        // retrying made 2,000 DNS lookups a minute and pihole refused the host.
        // Due units wait, the reconnect marks them all due again.
        if !self.connected || self.awaits_setup() {
            return;
        }
        let now = Instant::now();
        let busy_now = now_ms();
        let due: Vec<String> = self
            .units
            .iter()
            .filter(|(_, e)| e.due(now).0)
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            if self.in_flight >= WORKERS * 2 {
                break;
            }
            if let Some(e) = self.units.get_mut(&id)
                && let Some(action) = e.held_action.take()
            {
                info!("workspace {id}: {action:?} of the held snapshot");
                e.running = true;
                self.in_flight += 1;
                self.at_work.insert(id.clone());
                let _ = self.jobs.send(Job::Held {
                    unit: id.clone(),
                    kind: e.kind,
                    action,
                    local: Box::new(e.local.clone()),
                });
                continue;
            }
            let children: Vec<String> = self
                .units
                .keys()
                .filter_map(|other| other.strip_prefix(&format!("{id}/")).map(str::to_owned))
                .collect();
            let Some(e) = self.units.get_mut(&id) else {
                continue;
            };
            let dir = self.shared.layout.unit_dir(&id);
            let defer_apply = self
                .shared
                .busy
                .covers(&dir, busy_now)
                .map(|s| format!("a tool call of session {s} is in flight"));
            let store = units::worktree_of(&id)
                .filter(|(base, _)| {
                    e.kind == UnitKind::Worktree && !self.setup.units.contains_key(*base)
                })
                .map(|(base, _)| base.to_owned());
            let job = PassJob {
                unit: id.clone(),
                kind: e.kind,
                rules: e.rules.clone(),
                local: e.local.clone(),
                merged: e.merged.clone(),
                pushed: e.pushed.clone(),
                open_conflicts: e.conflicts.clone(),
                children,
                store,
                fetch: e.due_fetch || e.due_apply,
                apply: true,
                adopt_said: e.adopt,
                prefer: if e.adopt { e.adopt_prefer } else { None },
                defer_apply,
                lagging: e.lagging.iter().cloned().collect(),
                resync: e.resync,
            };
            e.running = true;
            e.burst = None;
            e.retry = None;
            e.due_fetch = false;
            e.due_apply = false;
            self.in_flight += 1;
            self.at_work.insert(id.clone());
            let _ = self.jobs.send(Job::Pass(Box::new(job)));
        }
    }

    /// Whether the hub's setup is still to come over the link that just
    /// came up: until then the units in hand may be the cache's, and one
    /// of them may have been removed or left out meanwhile.
    fn awaits_setup(&self) -> bool {
        self.setup_wait.is_some_and(|until| Instant::now() < until)
    }

    /// Hands the copies of worktrees removed elsewhere to a worker, each
    /// once nothing else is at work in it: no pass, no creation, no tool
    /// call of a session in flight.
    fn dispatch_removals(&mut self) {
        if !self.connected || self.awaits_setup() {
            return;
        }
        let now = Instant::now();
        let due: Vec<String> = self
            .leaving
            .iter()
            .filter(|(_, l)| l.copy && l.may_try && !l.running && now >= l.retry)
            .map(|(id, _)| id.clone())
            .collect();
        for id in due {
            let dir = self.shared.layout.unit_dir(&id);
            let waits = if self.at_work.contains(&id) {
                Some(LEAVE_BEHIND)
            } else {
                // NOTE: as an apply waits: a session is writing there
                self.shared.busy.covers(&dir, now_ms()).map(|_| SOON)
            };
            let Some(l) = self.leaving.get_mut(&id) else {
                continue;
            };
            match waits {
                Some(wait) => l.retry = now + wait,
                None => {
                    l.running = true;
                    let _ = self.jobs.send(Job::Remove { unit: id });
                }
            }
        }
    }

    fn handle(&mut self, msg: Msg) {
        let cmd = match msg {
            Msg::Cmd(cmd) => cmd,
            Msg::Watch(event) => return self.watched(event),
            Msg::Done(done) => return self.done(*done),
        };
        match cmd {
            Cmd::Setup(setup) => self.take_setup(setup),
            Cmd::Workspaces(dirs) => {
                if self.shared.layout.set_workspaces(dirs) {
                    self.discover_due = true;
                }
            }
            Cmd::Changed { unit, host } => {
                debug!("workspace: {host} pushed {unit}");
                match self.units.get_mut(&unit) {
                    Some(e) => {
                        e.due_fetch = true;
                        e.due_apply = true;
                        if !e.present && e.included && !e.creating {
                            e.retry = None;
                            self.discover_due = true;
                        }
                        e.pushed_meanwhile = e.creating;
                    }
                    None => self.discover_due = true,
                }
            }
            Cmd::Resync(unit) => match unit {
                Some(id) => {
                    if let Some(e) = self.units.get_mut(&id) {
                        e.due_fetch = true;
                        e.due_apply = true;
                        e.resync = true;
                        e.burst = Some((Instant::now() - BURST_MAX, Instant::now() - BURST_MAX));
                    }
                }
                None => {
                    for e in self.units.values_mut() {
                        e.resync = true;
                    }
                    self.sweep_due = true;
                    self.discover_due = true;
                }
            },
            Cmd::Resolve {
                id,
                unit,
                path,
                blob,
            } => match self.units.get(&unit) {
                Some(e) if e.present => {
                    let _ = self.jobs.send(Job::Resolve {
                        id,
                        unit,
                        kind: e.kind,
                        path,
                        blob,
                    });
                }
                _ => {
                    let _ = self.hub.send(ToHub::WorkspaceResolved {
                        id,
                        error: Some(format!("{unit} is not synced on this host")),
                    });
                }
            },
            Cmd::Held {
                unit,
                action,
                commit,
            } => {
                let error = match self.units.get_mut(&unit) {
                    Some(e) if e.held.is_some() => {
                        let current = e.held.as_ref().map(|h| h.commit.clone());
                        if commit.is_some() && commit != current {
                            Some(format!(
                                "the held snapshot moved on since the panel showed it (now {}); choose again",
                                current.as_deref().map_or("none", |c| &c[..c.len().min(8)])
                            ))
                        } else {
                            // NOTE: run between passes, never under one
                            e.held_action = Some(action);
                            None
                        }
                    }
                    Some(_) => Some("nothing is held here".to_owned()),
                    None => Some("not a unit on this host".to_owned()),
                };
                if let Some(e) = &error {
                    warn!("workspace {unit}: {e}");
                }
                let _ = self.hub.send(ToHub::WorkspaceHeldDone {
                    unit,
                    commit,
                    error,
                });
            }
            Cmd::Adopt { unit, prefer } => {
                for (id, e) in &mut self.units {
                    if unit.as_ref().is_none_or(|u| u == id) && e.state == UnitState::Unadopted {
                        e.adopt = true;
                        e.adopt_prefer = prefer;
                        // NOTE: a restart in the middle (a deploy) must not lose the request
                        if let Err(err) = self.db.save(id, e) {
                            warn!("workspace db: {err:#}");
                        }
                        e.due_fetch = true;
                        e.due_apply = true;
                        e.retry = None;
                    }
                }
            }
            Cmd::Init => {
                for e in self.units.values_mut() {
                    e.retry = None;
                }
                self.discover_due = true;
            }
            Cmd::Look => self.discover_due = true,
            Cmd::Settle { until, reply } => self.settling.push(Settling {
                since: Instant::now(),
                until,
                waits: None,
                reply,
            }),
            Cmd::Status(reply) => {
                let _ = reply.send(self.status_json());
            }
            Cmd::Connected(up) => {
                self.connected = up;
                self.setup_wait = up.then(|| Instant::now() + SETUP_WAIT);
                if up {
                    // NOTE: the link reconnected: the hub may have moved
                    self.shared.git.forget_hub_address();
                    self.report(true);
                    self.seen_dirty = true;
                    for e in self.units.values_mut() {
                        e.due_fetch = true;
                        e.due_apply = true;
                    }
                }
            }
        }
    }

    fn watched(&mut self, event: Event) {
        match event {
            Event::Touched(unit) => {
                if let Some(e) = self.units.get_mut(&unit) {
                    let now = Instant::now();
                    e.burst = Some(match e.burst {
                        Some((first, _)) => (first, now),
                        None => (now, now),
                    });
                }
            }
            Event::NewDir { unit, rel } => {
                if let Some(e) = self.units.get_mut(&unit) {
                    e.new_dirs.push(rel);
                    if !e.running {
                        let dirs = std::mem::take(&mut e.new_dirs);
                        let _ = self.jobs.send(Job::Watch {
                            unit,
                            kind: e.kind,
                            rules: e.rules.clone(),
                            new_dirs: dirs,
                        });
                    }
                }
            }
            Event::Layout => self.discover_due = true,
            Event::Overflow => {
                warn!("workspace: inotify queue overflowed; sweeping");
                self.sweep_due = true;
            }
            Event::Stopped => {
                self.error = Some("the file watcher stopped; sweeping every 30 min".into());
                self.sweep_due = true;
            }
        }
    }

    fn take_setup(&mut self, setup: WorkspaceSetup) {
        if setup.version == 0 && self.starting != WorkspaceConfig::default() {
            info!("workspace: the hub has no configuration yet; offering this machine's");
            let _ = self.hub.send(ToHub::WorkspaceConfig {
                config: self.starting.clone(),
            });
        }
        // NOTE: the version follows pushes and the number of rows: a unit
        // that comes back (included again) can leave it as it was
        let fresh = setup.version != self.setup.version
            || setup.units != self.setup.units
            || setup.removed != self.setup.removed
            || !self.setup_known;
        // NOTE: a worktree made at the place of a removed one is offered
        // again once that one is forgotten: the hub decides on what it is told
        if setup.removed != self.setup.removed {
            self.seen_dirty = true;
        }
        self.setup = setup;
        self.setup_known = true;
        self.setup_wait = None;
        write_setup(&self.shared.layout.state, &self.setup);
        if let Err(e) = Git::prepare(
            &self.shared.layout.state,
            &self.shared.host,
            &self.setup.config.always_exclude,
            Some(self.shared.hub_base.clone()),
            Some(self.shared.git.token_file.clone().unwrap_or_default()),
        ) {
            warn!("workspace: rewriting the excludes file: {e:#}");
        }
        // units that left the setup
        let gone: Vec<String> = self
            .units
            .keys()
            .filter(|id| !self.setup.units.contains_key(*id))
            .cloned()
            .collect();
        for id in gone {
            if let Some(reg) = &self.shared.registry {
                reg.forget(&id);
            }
            self.units.remove(&id);
            self.changed.insert(id);
        }
        for (id, e) in &mut self.units {
            let rules = self.setup.config.rules(id);
            if rules != e.rules {
                let scratch = self.shared.layout.site(id, e.kind).scratch;
                e.excludes = self.shared.excludes(&scratch, &rules);
                e.rules = rules;
                e.due_fetch = true;
                e.due_apply = true;
                e.burst = Some((Instant::now() - BURST_MAX, Instant::now() - BURST_MAX));
                if e.rules.paused {
                    e.state = UnitState::Paused;
                    e.detail = None;
                    self.changed.insert(id.clone());
                }
            }
        }
        if fresh {
            info!(
                "workspace: setup v{} with {} units",
                self.setup.version,
                self.setup.units.len()
            );
            self.discover_due = true;
        }
    }

    /// Lists the directories at unit depth, starts the units the setup
    /// includes, measures the new ones.
    fn discover(&mut self) {
        let found = match &self.shared.layout.root {
            Some(root) => units::discover(root, self.setup.config.depth),
            None => Vec::new(),
        };
        let mut present: BTreeSet<String> = BTreeSet::new();
        for f in &found {
            present.insert(f.id.clone());
            let selected = f.unsyncable.is_none() && self.setup.config.selects(&f.id);
            let included = self.setup.units.contains_key(&f.id);
            let entry = self.seen.entry(f.id.clone()).or_default();
            entry.kind = f.kind;
            entry.selected = selected;
            if entry.unsyncable != f.unsyncable {
                entry.unsyncable = f.unsyncable.clone();
                self.seen_dirty = true;
            }
            if self.setup_known && entry.size.is_none() {
                self.pending_sizes += 1;
                self.seen_dirty = true;
                let _ = self.jobs.send(Job::Size {
                    unit: f.id.clone(),
                    kind: f.kind,
                    always_exclude: self.setup.config.rules(&f.id).always_exclude,
                    selected,
                    // NOTE: a unit that travels already is not being copied in
                    fresh: !included,
                });
            }
        }
        let mut blocked: BTreeMap<String, String> = found
            .iter()
            .filter_map(|f| f.unsyncable.clone().map(|why| (f.id.clone(), why)))
            .collect();
        // nested units the snapshots found live in `seen` too
        for id in self.seen.keys().cloned().collect::<Vec<_>>() {
            if self.shared.layout.unit_dir(&id).join(".git").exists() {
                present.insert(id);
            }
        }
        if !self.setup_known {
            return;
        }
        self.leaving
            .retain(|id, _| self.setup.removed.contains_key(id));
        self.discover_worktrees(&mut present);
        let included: Vec<(String, UnitKind)> = self
            .setup
            .units
            .iter()
            .map(|(id, k)| (id.clone(), *k))
            .collect();
        for (id, kind) in included {
            // NOTE: a nested unit is below unit depth: ask the filesystem
            let dir = self.shared.layout.unit_dir(&id);
            let is_here = present.contains(&id)
                || dir.join(".git").exists()
                || (kind == UnitKind::Plain && dir.is_dir());
            let local_kind = self.seen.get(&id).map_or(kind, |s| s.kind);
            let kind = if is_here { local_kind } else { kind };
            // NOTE: a worktree taken for a repository before worktrees
            // travelled starts over as what it is; never a unit at work
            let worktree = kind == UnitKind::Worktree;
            let other_kind = self
                .units
                .get(&id)
                .is_some_and(|e| e.kind != kind && (worktree || e.kind == UnitKind::Worktree));
            // NOTE: without a root only worktrees are this machine's to sync
            let left_out = if worktree {
                !self.shared.worktree_sync
            } else {
                self.shared.layout.root.is_none()
            };
            if (other_kind || left_out)
                && self
                    .units
                    .get(&id)
                    .is_some_and(|e| !e.running && !e.creating)
                && self.units.remove(&id).is_some()
            {
                if let Some(reg) = &self.shared.registry {
                    reg.forget(&id);
                }
                self.changed.insert(id.clone());
            }
            if left_out {
                continue;
            }
            if kind == UnitKind::Git
                && is_here
                && !blocked.contains_key(&id)
                && let Some(why) = units::linked_worktree(&dir)
            {
                // NOTE: a linked worktree that was taken for a repository:
                // the hub hears it through the seen list and lets go of it
                let entry = self.seen.entry(id.clone()).or_default();
                if entry.unsyncable.as_ref() != Some(&why) {
                    entry.unsyncable = Some(why.clone());
                    self.seen_dirty = true;
                }
                blocked.insert(id.clone(), why);
            }
            if !self.units.contains_key(&id) {
                let rules = self.setup.config.rules(&id);
                let scratch = self.shared.layout.site(&id, kind).scratch;
                let excludes = self.shared.excludes(&scratch, &rules);
                let mut e = Entry::new(kind, rules, excludes);
                if let Ok(saved) = self.db.load(&id) {
                    e.adopted = saved.adopted;
                    e.merged = saved.merged;
                    e.pushed = saved.pushed;
                    e.conflicts = saved.conflicts;
                    e.held = saved.held;
                    e.files = saved.tracked;
                    e.lagging = saved.lagging;
                    if let Some(prefer) = saved.adopt {
                        e.adopt = true;
                        e.adopt_prefer = prefer;
                    }
                }
                e.present = is_here;
                if e.rules.paused {
                    e.state = UnitState::Paused;
                } else if !is_here {
                    e.state = UnitState::Creating;
                }
                self.units.insert(id.clone(), e);
                self.changed.insert(id.clone());
            }
            let Some(e) = self.units.get_mut(&id) else {
                continue;
            };
            e.included = true;
            if let Some(why) = blocked.get(&id) {
                // NOTE: never a pass; the hub drops it from the setup once told
                if e.blocked.as_deref() != Some(why) {
                    e.blocked = Some(why.clone());
                    e.present = true;
                    e.state = UnitState::Skipped;
                    e.detail = Some(format!("{why}: it cannot be synced"));
                    self.changed.insert(id.clone());
                }
                continue;
            }
            // NOTE: not while it is being created: a directory seen half-made
            // would count as here after a creation that failed and took it away
            if e.present != is_here && !e.creating {
                e.present = is_here;
                e.state = if is_here {
                    UnitState::Seeding
                } else {
                    UnitState::Missing
                };
                e.detail = None;
                self.changed.insert(id.clone());
            }
            // NOTE: not while it is being created: a `.git` seen half-made
            // would be watched whole (objects included)
            if is_here && !e.watched && !e.rules.paused && !e.creating {
                e.watched = true;
                let _ = self.jobs.send(Job::Watch {
                    unit: id.clone(),
                    kind: e.kind,
                    rules: e.rules.clone(),
                    new_dirs: Vec::new(),
                });
            }
            let retry_passed = e.retry.is_none_or(|(at, _)| Instant::now() >= at);
            if !is_here && e.kind == UnitKind::Worktree {
                let site = self.shared.layout.site(&id, UnitKind::Worktree);
                if let Some((state, why)) = absent_worktree(&site, &id) {
                    if e.state != state || e.detail.as_ref() != Some(&why) {
                        e.state = state;
                        e.detail = Some(why);
                        self.changed.insert(id.clone());
                    }
                    continue;
                }
            }
            let Some(e) = self.units.get_mut(&id) else {
                continue;
            };
            if !is_here && !e.creating && !e.rules.paused && retry_passed {
                let (kind, rules) = (e.kind, e.rules.clone());
                if self.may_create(&id) {
                    if let Some(e) = self.units.get_mut(&id) {
                        e.creating = true;
                    }
                    self.at_work.insert(id.clone());
                    let _ = self.jobs.send(Job::Create {
                        unit: id.clone(),
                        kind,
                        rules,
                    });
                }
            }
        }
        self.discover_leaving(&present);
    }

    /// Where this machine stands with each worktree that was removed on
    /// another: a copy that was in step here is to go (`dispatch_removals`),
    /// anything else is not that worktree's, and the hub hears "nothing of
    /// it here" while it lists this machine as holding one. What this
    /// machine kept of a removed worktree that is no longer here is
    /// forgotten, so one made anew under its name starts clean.
    fn discover_leaving(&mut self, present: &BTreeSet<String>) {
        let removed = self.setup.removed.clone();
        self.forgotten.retain(|id| removed.contains_key(id));
        for (id, removal) in &removed {
            let site = self.shared.layout.site(id, UnitKind::Worktree);
            let main = site.repository();
            let synced = match (&main, site.name()) {
                (Some(main), Some(name)) => units::was_synced(&main.git_dir, name),
                _ => false,
            };
            let here = present.contains(id);
            let copy = here && synced;
            if !here && !self.at_work.contains(id) && self.forgotten.insert(id.clone()) {
                self.forget_unit(id);
            }
            let holds = removal.holders.contains_key(&self.shared.host);
            if !copy && !holds {
                if self.leaving.remove(id).is_some() {
                    self.kept_note(id);
                }
                continue;
            }
            let may_try = self.shared.worktree_sync;
            let was = self.leaving.get(id).map(|l| (l.copy, l.kept.clone()));
            let l = self.leaving.entry(id.clone()).or_insert_with(|| Leave {
                by: removal.by.clone(),
                copy,
                kept: None,
                may_try,
                running: false,
                retry: Instant::now(),
                backoff: LEAVE_FIRST,
            });
            l.by.clone_from(&removal.by);
            l.copy = copy;
            if !copy {
                l.kept = None;
            } else if !may_try {
                l.kept = Some("worktree sync is off on this machine".to_owned());
            }
            if was != Some((l.copy, l.kept.clone())) {
                self.changed.insert(id.clone());
                self.kept_note(id);
            }
        }
    }

    /// Says in the list of what this machine sees why the worktree `id`
    /// stays here, where it is a copy of one removed elsewhere.
    fn kept_note(&mut self, id: &str) {
        if !self.shared.worktree_sync {
            return;
        }
        let why = self.leaving.get(id).and_then(Leave::left_out);
        if let Some(seen) = self.seen.get_mut(id)
            && seen.kind == UnitKind::Worktree
            && seen.unsyncable != why
        {
            seen.unsyncable = why;
            self.seen_dirty = true;
        }
    }

    /// Drops what this machine kept of a worktree that is no longer here:
    /// its records, its scratch files, its watches, and the note that
    /// this checkout had it in step.
    fn forget_unit(&mut self, id: &str) {
        let site = self.shared.layout.site(id, UnitKind::Worktree);
        if let (Some(main), Some(name)) = (site.repository(), site.name()) {
            units::forget_synced(&main.git_dir, name);
        }
        if let Some(reg) = &self.shared.registry {
            reg.forget(id);
        }
        if site.scratch.exists() {
            let _ = fs::remove_dir_all(&site.scratch);
        }
        if let Err(e) = self.db.forget(id) {
            warn!("workspace db: {e:#}");
        }
    }

    fn done(&mut self, done: Done) {
        match done {
            Done::Pass { unit, result } => {
                let result = *result;
                self.in_flight = self.in_flight.saturating_sub(1);
                self.at_work.remove(&unit);
                self.passes += 1;
                if result.error.is_some() {
                    self.failures += 1;
                }
                let Some(e) = self.units.get_mut(&unit) else {
                    return;
                };
                e.running = false;
                e.last_pass = Some(now_ms());
                if let Some(local) = &result.local
                    && e.local.as_ref().is_none_or(|l| l.commit != local.commit)
                {
                    self.snapshots += 1;
                    // NOTE: a copy kept for commits its base checkout lacked
                    // may go now that the repository moved
                    for (id, l) in &mut self.leaving {
                        if units::worktree_of(id).is_some_and(|(base, _)| base == unit) {
                            l.retry = Instant::now();
                            l.backoff = LEAVE_FIRST;
                        }
                    }
                }
                if result.missing {
                    e.present = false;
                    e.watched = false;
                    e.state = UnitState::Missing;
                    e.detail = result.detail;
                    self.discover_due = true;
                    self.changed.insert(unit);
                    return;
                }
                if result.resynced {
                    e.resync = false;
                }
                if let Some(local) = result.local {
                    e.files = local.tracked;
                    e.local = Some(local);
                    e.adopted = true;
                    if result.error.is_none() {
                        e.adopt = false;
                        e.adopt_prefer = None;
                    }
                }
                if let Some(pushed) = result.pushed {
                    e.pushed = Some(pushed);
                }
                e.merged.extend(result.merged);
                e.remotes = result.remotes;
                for path in &result.closed {
                    e.conflicts.retain(|c| &c.path != path);
                }
                for c in result.conflicts {
                    e.conflicts.retain(|o| o.path != c.path);
                    e.conflicts.push(c);
                }
                for d in result.diverged {
                    e.diverged
                        .retain(|o| o.branch != d.branch || o.host != d.host);
                    e.diverged.push(d);
                }
                e.waiting = result.waiting;
                for p in &result.caught_up {
                    e.lagging.remove(p);
                }
                e.lagging.extend(result.lagged.iter().cloned());
                e.held = result.held.clone().or(e.held.take());
                for rel in &result.nested {
                    self.note_nested(format!("{unit}/{rel}"));
                }
                if let Some(e2) = self.units.get_mut(&unit) {
                    match &result.error {
                        Some(error) => {
                            let changed = e2.detail.as_deref() != Some(error.as_str());
                            e2.state = UnitState::Failed;
                            e2.detail = Some(error.clone());
                            e2.failing_since.get_or_insert(now_ms());
                            // NOTE: `retry` is taken at dispatch; the wait lives here
                            let backoff = e2
                                .backoff
                                .map_or(Duration::from_secs(2), |b| (b * 2).min(MAX_BACKOFF));
                            e2.backoff = Some(backoff);
                            e2.retry = Some((Instant::now() + backoff, backoff));
                            let lasting = e2.failing_since.is_some_and(|s| now_ms() - s > 60_000);
                            if lasting && (changed || !e2.warned) {
                                warn!("workspace {unit}: {error}");
                                e2.warned = true;
                            } else {
                                debug!("workspace {unit}: {error}");
                            }
                        }
                        None => {
                            e2.failing_since = None;
                            e2.backoff = None;
                            e2.warned = false;
                            e2.state = result.state.unwrap_or(UnitState::InStep);
                            e2.detail = result.detail.clone();
                            e2.retry = result.retry.map(|d| (Instant::now() + d, d));
                            if result.unadopted {
                                e2.state = UnitState::Unadopted;
                            }
                            if !e2.conflicts.is_empty() && e2.state == UnitState::InStep {
                                e2.state = UnitState::Conflict;
                            }
                            if !e2.lagging.is_empty() && e2.retry.is_none() {
                                e2.retry = Some((Instant::now() + LAG_RETRY, LAG_RETRY));
                            }
                            if !e2.waiting.is_empty() && e2.state == UnitState::InStep {
                                e2.state = UnitState::Waiting;
                                e2.detail = Some(
                                    e2.waiting
                                        .iter()
                                        .map(|(p, proc_)| format!("{proc_} holds {p} open"))
                                        .collect::<Vec<_>>()
                                        .join(", "),
                                );
                            }
                            if e2.held.is_some() {
                                e2.state = UnitState::Held;
                            }
                            if !result.oversize.is_empty() {
                                let list = result.oversize.join(", ");
                                e2.detail = Some(match e2.detail.take() {
                                    Some(d) => format!("{d}; oversize left out: {list}"),
                                    None => format!("oversize left out: {list}"),
                                });
                            }
                        }
                    }
                    if !e2.new_dirs.is_empty() {
                        let dirs = std::mem::take(&mut e2.new_dirs);
                        let _ = self.jobs.send(Job::Watch {
                            unit: unit.clone(),
                            kind: e2.kind,
                            rules: e2.rules.clone(),
                            new_dirs: dirs,
                        });
                    }
                    if let Err(err) = self.db.save(&unit, e2) {
                        warn!("workspace db: {err:#}");
                    }
                }
                self.changed.insert(unit);
            }
            Done::Watch {
                unit,
                nested,
                watched,
            } => {
                debug!("workspace: {unit}: {watched} directories watched");
                for rel in nested {
                    self.note_nested(format!("{unit}/{rel}"));
                }
            }
            Done::Size {
                unit,
                kind,
                size,
                excluded,
                selected,
            } => {
                self.pending_sizes = self.pending_sizes.saturating_sub(1);
                let entry = self.seen.entry(unit).or_default();
                entry.kind = kind;
                entry.selected = selected;
                if entry.size != Some(size) || entry.excluded != excluded {
                    entry.size = Some(size);
                    entry.excluded = excluded;
                    self.seen_dirty = true;
                }
            }
            Done::Ignored { unit, dirs } => {
                if let Some(e) = self.units.get_mut(&unit)
                    && e.ignored != dirs
                {
                    e.ignored = dirs;
                    self.changed.insert(unit);
                }
            }
            Done::Create { unit, result } => {
                self.at_work.remove(&unit);
                let Some(e) = self.units.get_mut(&unit) else {
                    // NOTE: it left the setup meanwhile; removed elsewhere, it goes again
                    self.discover_due = true;
                    return;
                };
                e.creating = false;
                match *result {
                    Ok(Made::Done(done)) => {
                        let (local, merged) = *done;
                        info!("workspace: created {unit} from the hub");
                        if let (UnitKind::Worktree, Some(tell)) = (e.kind, &self.worktrees_changed)
                        {
                            tell();
                        }
                        // NOTE: units nested under this one may be created now
                        self.discover_due = true;
                        e.present = true;
                        e.adopted = true;
                        e.files = local.tracked;
                        e.local = Some(local);
                        e.merged = merged;
                        e.pushed = None;
                        e.state = UnitState::Behind;
                        e.detail = None;
                        e.due_fetch = true;
                        e.due_apply = true;
                        e.watched = true;
                        let _ = self.jobs.send(Job::Watch {
                            unit: unit.clone(),
                            kind: e.kind,
                            rules: e.rules.clone(),
                            new_dirs: Vec::new(),
                        });
                        if let Err(err) = self.db.save(&unit, e) {
                            warn!("workspace db: {err:#}");
                        }
                    }
                    Ok(Made::Adoptable) => {
                        info!("workspace: {unit} exists here as a copy: adopt it");
                        self.discover_due = true;
                        e.present = true;
                        e.state = UnitState::Unadopted;
                        e.detail = Some(
                            "exists here as a copy without this sync's history: run `ccdash workspace adopt`"
                                .into(),
                        );
                        e.due_fetch = true;
                        e.due_apply = true;
                    }
                    Err(error) => {
                        // the seeding host's first push has not landed yet
                        if error.contains("no such unit") || error.contains("not found") {
                            debug!("workspace: creating {unit}: {error}");
                        } else {
                            warn!("workspace: creating {unit}: {error}");
                        }
                        e.state = UnitState::Missing;
                        e.detail = Some(error);
                        if std::mem::take(&mut e.pushed_meanwhile) {
                            // NOTE: the push this creation raced has landed by now
                            e.retry = None;
                            self.discover_due = true;
                        } else {
                            e.retry = Some((
                                Instant::now() + Duration::from_secs(30),
                                Duration::from_secs(30),
                            ));
                        }
                    }
                }
                self.changed.insert(unit);
            }
            Done::Resolve {
                id,
                unit,
                path,
                error,
            } => {
                if error.is_none()
                    && let Some(e) = self.units.get_mut(&unit)
                {
                    // NOTE: a binary conflict has no markers to notice; the choice closes it
                    e.conflicts.retain(|c| c.path != path);
                    if e.conflicts.is_empty() && e.state == UnitState::Conflict {
                        e.state = UnitState::InStep;
                    }
                    e.burst = Some((Instant::now(), Instant::now()));
                    let _ = self.db.save(&unit, e);
                    self.changed.insert(unit.clone());
                }
                let _ = self.hub.send(ToHub::WorkspaceResolved { id, error });
            }
            Done::Held { unit, result } => {
                self.in_flight = self.in_flight.saturating_sub(1);
                self.at_work.remove(&unit);
                let Some(e) = self.units.get_mut(&unit) else {
                    return;
                };
                e.running = false;
                match &result {
                    Ok(_) => info!("workspace {unit}: the held snapshot is settled"),
                    Err(error) => warn!("workspace {unit}: held snapshot: {error}"),
                }
                match result {
                    Ok(local) => {
                        e.held = None;
                        if let Some(local) = local {
                            e.files = local.tracked;
                            e.local = Some(local);
                            e.pushed = None;
                        }
                        e.state = UnitState::Ahead;
                        e.detail = None;
                        e.due_fetch = true;
                        e.due_apply = true;
                        let _ = self.db.save(&unit, e);
                    }
                    Err(error) => {
                        e.detail = Some(error);
                    }
                }
                self.changed.insert(unit);
            }
            Done::Remove { unit, result } => {
                let Some(l) = self.leaving.get_mut(&unit) else {
                    self.discover_due = true;
                    return;
                };
                l.running = false;
                match result {
                    Ok(done) => {
                        info!("workspace {unit}: {done}, as it was on {}", l.by);
                        l.copy = false;
                        l.kept = None;
                        if let Some(tell) = &self.worktrees_changed {
                            tell();
                        }
                        self.forget_unit(&unit);
                        // NOTE: the list of what is seen here follows
                        self.discover_due = true;
                    }
                    Err(why) => {
                        if l.kept.as_ref() != Some(&why) {
                            info!("workspace {unit}: removed on {}, kept here: {why}", l.by);
                        }
                        l.kept = Some(why);
                        l.retry = Instant::now() + l.backoff;
                        l.backoff = (l.backoff * 2).min(LEAVE_MAX);
                    }
                }
                self.kept_note(&unit);
                self.changed.insert(unit);
            }
        }
    }

    /// Whether a unit the hub has and this host lacks may be created now:
    /// not while a unit above it is being created (the parent's checkout
    /// and the child's creation would race for the path).
    fn may_create(&self, id: &str) -> bool {
        !self
            .units
            .iter()
            .any(|(parent, e)| id.starts_with(&format!("{parent}/")) && e.creating)
    }

    /// The worktrees of sessions (`<repository>/.claude/worktrees/<name>`)
    /// of the repositories that travel, read from each repository's own
    /// list: seen as units of their own where this machine syncs
    /// worktrees, and as left out where it does not.
    fn discover_worktrees(&mut self, present: &mut BTreeSet<String>) {
        let mut here = BTreeSet::new();
        // the repositories that travel, or, without a root, those of this
        // machine's workspaces
        let bases: Vec<String> = match &self.shared.layout.root {
            Some(_) => self
                .setup
                .units
                .iter()
                .filter(|(_, kind)| **kind == UnitKind::Git)
                .map(|(id, _)| id.clone())
                .collect(),
            None => self
                .shared
                .layout
                .repositories()
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
        };
        for base in &bases {
            let site = self.shared.layout.site(base, UnitKind::Git);
            let Ok(git_dir) = site.git_dir() else {
                continue;
            };
            // NOTE: git's spelling of the path against the unit's (`units::real`)
            let place = units::real(&site.dir.join(units::WORKTREES));
            for (_, dir) in units::linked_worktrees(&git_dir) {
                if units::real(&dir).parent() == Some(place.as_path())
                    && dir.join(".git").exists()
                    && let Some(name) = dir.file_name().and_then(|n| n.to_str())
                {
                    let id = format!("{base}/{}/{name}", units::WORKTREES);
                    // NOTE: one being made from the hub is not here yet: seen
                    // half-made it would be offered, and stay so if it fails
                    if !self.units.get(&id).is_some_and(|e| e.creating) {
                        here.insert(id);
                    }
                }
            }
            // NOTE: a note of a worktree the hub no longer lists, travelling
            // or removed, says nothing: whatever is at its place is new
            for name in units::synced(&git_dir) {
                let id = format!("{base}/{}/{name}", units::WORKTREES);
                if self.setup.units.contains_key(&id) || self.setup.removed.contains_key(&id) {
                    continue;
                }
                if here.contains(&id) {
                    units::forget_synced(&git_dir, &name);
                } else {
                    self.forget_unit(&id);
                }
            }
        }
        let off =
            (!self.shared.worktree_sync).then(|| "worktree sync is off on this machine".to_owned());
        for id in &here {
            present.insert(id.clone());
            let selected = self.setup.config.selects(id);
            let unsyncable = off
                .clone()
                .or_else(|| self.leaving.get(id).and_then(Leave::left_out));
            let entry = self.seen.entry(id.clone()).or_default();
            if entry.kind != UnitKind::Worktree
                || entry.selected != selected
                || entry.unsyncable != unsyncable
            {
                entry.kind = UnitKind::Worktree;
                entry.selected = selected;
                entry.unsyncable.clone_from(&unsyncable);
                self.seen_dirty = true;
            }
            if entry.size.is_none() {
                self.pending_sizes += 1;
                self.seen_dirty = true;
                let _ = self.jobs.send(Job::Size {
                    unit: id.clone(),
                    kind: UnitKind::Worktree,
                    always_exclude: self.setup.config.rules(id).always_exclude,
                    selected,
                    fresh: !self.setup.units.contains_key(id),
                });
            }
        }
        let gone: Vec<String> = self
            .seen
            .iter()
            .filter(|(id, s)| s.kind == UnitKind::Worktree && !here.contains(*id))
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            self.seen.remove(&id);
            self.seen_dirty = true;
        }
    }

    /// A nested repository a snapshot or a watch found: a candidate unit,
    /// measured and reported like one found at unit depth.
    fn note_nested(&mut self, id: String) {
        // NOTE: a linked worktree is no repository of its own, and a
        // worktree being made may be gone again by now
        let dir = self.shared.layout.unit_dir(&id);
        if units::linked_worktree(&dir).is_some() || !dir.join(".git").exists() {
            self.discover_due = true;
            return;
        }
        if let std::collections::btree_map::Entry::Vacant(v) = self.seen.entry(id.clone()) {
            let selected = self.setup.config.selects(&id);
            v.insert(Seen {
                kind: UnitKind::Git,
                selected,
                ..Seen::default()
            });
            self.discover_due = true;
            if self.setup_known {
                self.pending_sizes += 1;
                self.seen_dirty = true;
                let _ = self.jobs.send(Job::Size {
                    always_exclude: self.setup.config.rules(&id).always_exclude,
                    fresh: !self.setup.units.contains_key(&id),
                    unit: id,
                    kind: UnitKind::Git,
                    selected,
                });
            }
        }
    }

    /// Measures every seen directory again (its size and what the
    /// never-travelling directories inside keep home).
    fn measure_all(&mut self) {
        let jobs: Vec<Job> = self
            .seen
            .iter()
            .filter(|(_, s)| s.size.is_some())
            .map(|(id, s)| Job::Size {
                unit: id.clone(),
                kind: s.kind,
                always_exclude: self.setup.config.rules(id).always_exclude,
                selected: s.selected,
                fresh: false,
            })
            .collect();
        if jobs.is_empty() {
            return;
        }
        debug!("workspace: measuring {} directories", jobs.len());
        self.pending_sizes += jobs.len();
        for job in jobs {
            let _ = self.jobs.send(job);
        }
    }

    /// What the sync has cost since the collector started.
    fn cost(&self) -> Cost {
        let git = &self.shared.git.cost;
        let get = |a: &AtomicU64| a.load(Ordering::Relaxed);
        Cost {
            since: self.started,
            cpu_ms: get(&self.shared.own_cpu_ms) + thread_cpu_ms(),
            git_cpu_ms: get(&git.cpu_ms),
            git_calls: get(&git.calls),
            git_wall_ms: get(&git.wall_ms),
            io_read: get(&git.io_read),
            io_write: get(&git.io_write),
            max_rss_kb: get(&git.max_rss_kb),
            passes: self.passes,
            snapshots: self.snapshots,
            pushes: get(&git.pushes),
            fetches: get(&git.fetches),
            push_ms: get(&git.push_ms),
            fetch_ms: get(&git.fetch_ms),
            failures: self.failures,
            rss_kb: rss_kb(),
            watches: self
                .shared
                .registry
                .as_ref()
                .map_or(0, |r| r.total() as u64),
        }
    }

    fn status_json(&self) -> Value {
        let units: Vec<UnitStatus> = self.units.iter().map(|(id, e)| e.status(id)).collect();
        json!({
            "host": self.shared.host,
            "root": self.shared.layout.root,
            "worktrees_only": self.shared.layout.root.is_none(),
            "setup_version": self.setup.version,
            "connected": self.connected,
            "status": self.overall(),
            "units": units,
            "new": self.seen.iter().filter(|(id, _)| !self.units.contains_key(*id)).map(|(id, s)| json!({"unit": id, "kind": s.kind, "size": s.size, "selected": s.selected, "excluded": s.excluded, "unsyncable": s.unsyncable})).collect::<Vec<_>>(),
            "removed": self.setup.removed.iter().map(|(id, r)| json!({"unit": id, "by": r.by, "at": r.at, "holders": r.holders, "here": self.leaving.get(id).map(|l| json!({"copy": l.copy, "kept": l.kept}))})).collect::<Vec<_>>(),
            "cost": self.cost(),
        })
    }

    fn overall(&self) -> WorkspaceStatus {
        let in_step = self
            .units
            .values()
            .filter(|e| e.state == UnitState::InStep)
            .count() as u64;
        let pending = self
            .units
            .values()
            .filter(|e| {
                matches!(
                    e.state,
                    UnitState::Ahead | UnitState::Behind | UnitState::Merging
                )
            })
            .count() as u64;
        let total = self.units.values().filter(|e| e.included).count() as u64;
        let busy = self
            .units
            .values()
            .filter(|e| matches!(e.state, UnitState::Seeding | UnitState::Creating) || e.creating)
            .count() as u64;
        WorkspaceStatus {
            root: self
                .shared
                .layout
                .root
                .as_ref()
                .map_or_else(String::new, |root| root.to_string_lossy().into_owned()),
            setup_version: self.setup.version,
            watching: self.shared.registry.is_some(),
            units: total,
            in_step,
            pending,
            error: self.error.clone(),
            progress: (busy > 0 && now_ms() - self.started < 3_600_000)
                .then(|| (total - busy, total)),
            last_pass: self.units.values().filter_map(|e| e.last_pass).max(),
            cost: Some(self.cost()),
        }
    }

    fn report(&mut self, full: bool) {
        let ids: Vec<String> = if full {
            self.units
                .keys()
                .chain(self.leaving.keys())
                .cloned()
                .collect()
        } else {
            self.changed.iter().cloned().collect()
        };
        let units: Vec<UnitStatus> = ids
            .iter()
            .filter_map(|id| match self.units.get(id) {
                Some(e) => Some(e.status(id)),
                None => self.leaving.get(id).and_then(|l| l.status(id)),
            })
            .collect();
        let _ = self.hub.send(ToHub::Workspace {
            status: self.overall(),
            units,
            full,
        });
        self.changed.clear();
        self.last_report = Instant::now();
        if full {
            self.last_full = Instant::now();
        }
    }

    fn report_seen(&self) {
        let units: Vec<SeenUnit> = self
            .seen
            .iter()
            .map(|(id, s)| SeenUnit {
                unit: id.clone(),
                kind: s.kind,
                size: s.size.unwrap_or(0),
                selected: s.selected,
                excluded: s.excluded.clone(),
                unsyncable: s.unsyncable.clone(),
            })
            .collect();
        let _ = self.hub.send(ToHub::WorkspaceUnits { units });
    }
}

/// How a worktree unit whose directory is not on this machine stands,
/// with the words for it; none when it is to be made from the hub (this
/// checkout of its repository never had it in step).
///
/// It was removed here when the repository no longer lists it and this
/// very checkout had it: the hub then tells the other machines. A
/// directory that merely vanished (git still lists the worktree) removes
/// nothing anywhere and is not made again either. Without a checkout of
/// its repository it waits.
fn absent_worktree(site: &Site, id: &str) -> Option<(UnitState, String)> {
    let (Some(main), Some(name)) = (site.repository(), site.name()) else {
        let base = units::worktree_of(id).map_or("", |(base, _)| base);
        return Some((
            UnitState::Missing,
            format!("waiting: no checkout of {base} on this machine"),
        ));
    };
    if !units::was_synced(&main.git_dir, name) {
        return None;
    }
    Some(if units::registered(&main.git_dir, &site.dir) {
        (
            UnitState::Missing,
            "its directory is gone from this machine, git still lists the worktree".to_owned(),
        )
    } else {
        (UnitState::Removed, "removed on this machine".to_owned())
    })
}

/// Runs jobs until the queue closes.
fn worker(shared: &Shared, rx: &Arc<Mutex<Receiver<Job>>>, tx: &Sender<Msg>) {
    loop {
        let job = {
            let Ok(guard) = rx.lock() else {
                return;
            };
            guard.recv()
        };
        let Ok(job) = job else {
            return;
        };
        let cpu0 = thread_cpu_ms();
        let done = match job {
            Job::Pass(job) => {
                let unit = job.unit.clone();
                let result = Box::new(pass(shared, &job));
                Done::Pass { unit, result }
            }
            Job::Watch {
                unit,
                kind,
                rules,
                new_dirs,
            } => {
                let (nested, watched) = watch_unit(shared, &unit, kind, &rules, &new_dirs);
                Done::Watch {
                    unit,
                    nested,
                    watched,
                }
            }
            Job::Size {
                unit,
                kind,
                always_exclude,
                selected,
                fresh,
            } => {
                let dir = shared.layout.site(&unit, kind).dir;
                let mut m = units::measure(&dir, &always_exclude, true);
                if fresh {
                    // NOTE: a directory being copied in is measured once it stops growing
                    for _ in 0..10 {
                        thread::sleep(Duration::from_secs(2));
                        let again = units::measure(&dir, &always_exclude, true);
                        if again.bytes == m.bytes {
                            break;
                        }
                        m = again;
                    }
                }
                Done::Size {
                    unit,
                    kind: kind_now(&dir, kind),
                    size: m.bytes,
                    excluded: m.excluded,
                    selected,
                }
            }
            Job::Ignored { unit, kind, rules } => Done::Ignored {
                dirs: ignored_dirs(shared, &unit, kind, &rules),
                unit,
            },
            Job::Create { unit, kind, rules } => {
                let result =
                    Box::new(create(shared, &unit, kind, &rules).map_err(|e| format!("{e:#}")));
                Done::Create { unit, result }
            }
            Job::Resolve {
                id,
                unit,
                kind,
                path,
                blob,
            } => {
                let error = shared
                    .layout
                    .site(&unit, kind)
                    .repo()
                    .and_then(|repo| apply::resolve(&shared.git, &repo, &path, &blob))
                    .err()
                    .map(|e| format!("{e:#}"));
                Done::Resolve {
                    id,
                    unit,
                    path,
                    error,
                }
            }
            Job::Held {
                unit,
                kind,
                action,
                local,
            } => {
                let result = held(shared, &unit, kind, action, (*local).as_ref())
                    .map_err(|e| format!("{e:#}"));
                Done::Held { unit, result }
            }
            Job::Remove { unit } => Done::Remove {
                result: remove(shared, &unit).map_err(|e| format!("{e:#}")),
                unit,
            },
        };
        shared
            .own_cpu_ms
            .fetch_add(thread_cpu_ms().saturating_sub(cpu0), Ordering::Relaxed);
        if tx.send(Msg::Done(Box::new(done))).is_err() {
            return;
        }
    }
}

/// CPU time of the calling thread (user + system), in ms.
#[cfg(windows)]
fn thread_cpu_ms() -> u64 {
    crate::win::thread_cpu_ms()
}

/// CPU time of the calling thread (user + system), in ms.
#[cfg(unix)]
fn thread_cpu_ms() -> u64 {
    // SAFETY: a zeroed rusage is a valid value; getrusage fills it in.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: plain libc call with a pointer to a live local.
    if unsafe { libc::getrusage(libc::RUSAGE_THREAD, &mut usage) } != 0 {
        return 0;
    }
    let tv = |t: libc::timeval| (t.tv_sec as u64) * 1000 + (t.tv_usec as u64) / 1000;
    tv(usage.ru_utime) + tv(usage.ru_stime)
}

/// The process's working set, in kB.
#[cfg(windows)]
fn rss_kb() -> u64 {
    crate::win::process_memory(std::process::id()).map_or(0, |bytes| bytes / 1024)
}

/// The process's resident set, in kB (`/proc/self/statm`).
#[cfg(unix)]
fn rss_kb() -> u64 {
    fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1)?.parse::<u64>().ok())
        .map_or(0, |pages| pages * 4)
}

/// Hosts with a snapshot in the repository and their commits.
fn remotes(shared: &Shared, repo: &Repo, refs: &RefNames) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (name, sha) in shared.git.refs(repo, &refs.chains())? {
        if let Some(host) = refs.chain_host(&name)
            && host != shared.host
        {
            out.insert(host.to_owned(), sha);
        }
    }
    Ok(out)
}

/// Whether a fetch failed because the hub has no repository for the unit.
fn no_repo(e: &anyhow::Error) -> bool {
    let text = format!("{e:#}");
    text.contains("not found") || text.contains("404") || text.contains("no such unit")
}

/// Processes holding files open, for the quiescent rule; read once per
/// pass when needed. None on Windows (no `/proc`).
struct OpenFiles(Vec<(PathBuf, String)>);

impl OpenFiles {
    fn scan() -> Self {
        let me = std::process::id();
        let mut out = Vec::new();
        for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<u32>() else {
                continue;
            };
            if pid == me {
                continue;
            }
            let comm = fs::read_to_string(entry.path().join("comm"))
                .map(|c| c.trim().to_owned())
                .unwrap_or_default();
            for fd in fs::read_dir(entry.path().join("fd"))
                .into_iter()
                .flatten()
                .flatten()
            {
                if let Ok(target) = fs::read_link(fd.path())
                    && target.is_absolute()
                {
                    out.push((target, comm.clone()));
                }
            }
        }
        Self(out)
    }

    fn holder(&self, dir: &Path) -> Option<String> {
        self.0
            .iter()
            .find(|(p, _)| p.starts_with(dir))
            .map(|(_, comm)| comm.clone())
    }
}

/// One pass over a unit.
fn pass(shared: &Shared, job: &PassJob) -> PassResult {
    let mut res = PassResult {
        merged: job.merged.clone(),
        pushed: job.pushed.clone(),
        ..PassResult::default()
    };
    match run_pass(shared, job, &mut res) {
        Ok(()) => {}
        Err(e) => {
            res.error = Some(format!("{e:#}"));
        }
    }
    res
}

fn run_pass(shared: &Shared, job: &PassJob, res: &mut PassResult) -> Result<()> {
    let site = shared.layout.site(&job.unit, job.kind);
    if !site.dir.is_dir() {
        res.missing = true;
        res.state = Some(UnitState::Missing);
        res.detail = Some("the directory is not here".into());
        return Ok(());
    }
    let repo = match job.kind {
        UnitKind::Plain => site.ensure_hidden(&shared.git)?,
        UnitKind::Git | UnitKind::Worktree => site.repo()?,
    };
    let (scratch, refs) = (&site.scratch, &site.refs);
    fs::create_dir_all(scratch)?;
    let excludes = shared.excludes(scratch, &job.rules);
    let url = shared.url(&job.unit);
    let mut local = match &job.local {
        Some(l) => Some(l.clone()),
        None => apply::own_snapshot(&shared.git, &repo, refs, &shared.host)?,
    };
    let needs_open_files = job
        .rules
        .sync_ignored
        .iter()
        .any(|e| e.quiescent && !snapshot::expand(&repo.work_tree, &e.pattern).is_empty());
    let open = needs_open_files.then(OpenFiles::scan);
    let busy = |dir: &Path| open.as_ref().and_then(|o| o.holder(dir));

    if job.fetch {
        match shared.git.fetch(&repo, &url, &refs.fetch(&shared.host)) {
            Ok(()) => {}
            Err(e) if no_repo(&e) => res.seeding = true,
            Err(e) => {
                res.retry = Some(Duration::from_secs(5));
                return Err(e).context("fetching from the hub");
            }
        }
    }
    let mut remotes_now = remotes(shared, &repo, refs)?;
    let mut from_hub = false;
    if !job.adopt_said && !remotes_now.is_empty() {
        // a copy the hub never saw: no snapshot yet, or a first snapshot
        // (one not built on another snapshot) whose push never landed
        let unseen = match &local {
            None => true,
            // NOTE: a unit created from the hub holds the hub's own commit before
            // its first push: that one is known there, not an unseen copy
            Some(l) => {
                let mut unseen = job.pushed.is_none();
                if unseen {
                    // known there when it is a tip or behind one
                    for sha in remotes_now.values() {
                        if sha == &l.commit
                            || shared.git.merge_base(&repo, &l.commit, sha)?.as_deref()
                                == Some(l.commit.as_str())
                        {
                            unseen = false;
                            break;
                        }
                    }
                }
                unseen && first_snapshot(&shared.git, &repo, &l.commit)?
            }
        };
        if !unseen {
            // the hub knows this copy
        } else if local.is_none() && !site.has_files_beside(&shared.written.under(&site.dir)) {
            // NOTE: nothing here to adopt (an empty directory or repository):
            // the hub's snapshot becomes the first content, as on a new machine
            from_hub = true;
        } else {
            res.unadopted = true;
            res.local = local.clone();
            res.remotes = remotes_now;
            res.detail = Some(format!(
                "exists here and on the hub ({}): run `ccdash workspace adopt`",
                res.remotes.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
            return Ok(());
        }
    }

    if !job.lagging.is_empty()
        && let Some(l) = local.as_ref()
    {
        match apply::catch_up(&shared.git, &repo, scratch, l, &job.lagging, &busy) {
            Ok(done) => {
                if !done.is_empty() {
                    info!("workspace {}: {} caught up", job.unit, done.join(", "));
                }
                res.caught_up = done;
            }
            Err(e) => debug!("workspace {}: {e:#}", job.unit),
        }
    }
    let mut children = job.children.clone();
    let mut pushed = res.pushed.clone();
    // NOTE: an adoption with a preference pushes its merge first, never the
    // raw first snapshot: another host would merge that one its own way
    let mut hold_push = job.prefer.is_some() && !remotes_now.is_empty();
    for round in 0..6 {
        if from_hub && local.is_none() {
            // straight to the apply: the hub's snapshot is written as the first content
        } else {
            let report = snapshot::take(&snapshot::Take {
                git: &shared.git,
                repo: &repo,
                scratch,
                excludes: excludes.as_deref(),
                rules: &job.rules,
                kind: job.kind,
                refs,
                host: &shared.host,
                children: &children,
                apart: &|| shared.written.under(&repo.work_tree),
                previous: local.as_ref(),
                busy: &busy,
                resync: job.resync,
            })?;
            res.waiting = report.waiting.clone();
            res.oversize = report.oversize.clone();
            for n in &report.nested {
                if !children.contains(n) {
                    children.push(n.clone());
                    res.nested.push(n.clone());
                }
            }
            match report.outcome {
                Snap::Skipped(reason) => {
                    res.state = Some(UnitState::Skipped);
                    res.detail = Some(reason);
                    res.retry = Some(SOON);
                    break;
                }
                Snap::Held(h) => {
                    res.held = Some(h);
                    res.state = Some(UnitState::Held);
                    break;
                }
                Snap::Taken(l) => {
                    local = Some(*l);
                    res.resynced |= job.resync;
                }
                Snap::Unchanged => res.resynced |= job.resync,
            }
        }
        if let Some(l) = local.as_ref()
            && pushed.as_deref() != Some(l.commit.as_str())
            && !hold_push
        {
            // NOTE: before this host's first push of the worktree, so the
            // hub makes its repository with the store to borrow from
            if let (Some(base), None, Some(head), Some((_, name))) = (
                &job.store,
                &job.pushed,
                &l.meta.head,
                units::worktree_of(&job.unit),
            ) && pushed.is_none()
            {
                let spec = RefNames::store(&shared.host, name, head);
                shared
                    .git
                    .push(&repo, &shared.url(base), &[spec], true)
                    .and_then(|taken| taken.map_err(|refused| anyhow!(refused.message)))
                    .context("pushing what the worktree stands on to the hub")?;
            }
            let specs = match job.kind {
                UnitKind::Worktree => refs.push_head(&shared.host, l.meta.head.as_deref()),
                UnitKind::Git | UnitKind::Plain => refs.push(&shared.host, &l.meta.stash),
            };
            let mut attempt = shared.git.push(&repo, &url, &specs, true);
            // NOTE: a shallow clone's first push to a fresh repository loses its branch
            // tips with "remote failed to report status"; the second push lands them
            if attempt
                .as_ref()
                .is_err_and(|e| format!("{e:#}").contains("remote failure"))
            {
                attempt = shared.git.push(&repo, &url, &specs, true);
            }
            match attempt {
                Ok(Ok(())) => {
                    pushed = Some(l.commit.clone());
                    res.seeding = false;
                }
                Ok(Err(refused)) => {
                    // NOTE: the hub's compare-and-swap: another host moved; fetch and merge again
                    debug!("workspace {}: {}", job.unit, refused.message);
                    if round == 5 {
                        bail!("the hub kept refusing the merge: {}", refused.message);
                    }
                    shared.git.fetch(&repo, &url, &refs.fetch(&shared.host))?;
                    remotes_now = remotes(shared, &repo, refs)?;
                    for (host, sha) in &remotes_now {
                        if let Some(tip) = refused.tips.get(host)
                            && tip != sha
                        {
                            debug!("workspace {}: {host} is at {tip} now", job.unit);
                        }
                    }
                    // NOTE: a merge commit naming a tip that moved on is refused for
                    // ever; when it added nothing to our side, our side alone goes
                    if let Some(first) = merge_of_moved_tips(&shared.git, &repo, l, &remotes_now)? {
                        debug!(
                            "workspace {}: dropping the merge {}, back to {}",
                            job.unit,
                            &l.commit[..8],
                            &first[..8]
                        );
                        shared
                            .git
                            .update_ref(&repo, &refs.chain(&shared.host), &first)?;
                        local = apply::own_snapshot(&shared.git, &repo, refs, &shared.host)?;
                        pushed = None;
                    }
                }
                Err(e) => {
                    res.state = Some(UnitState::Ahead);
                    res.retry = Some(Duration::from_secs(5));
                    res.local = local;
                    return Err(e).context("pushing to the hub");
                }
            }
        }
        if !job.apply {
            break;
        }
        let mut applied = false;
        for (host, sha) in &remotes_now {
            if res.merged.get(host) == Some(sha) {
                continue;
            }
            if let Some(reason) = &job.defer_apply {
                res.state = Some(UnitState::Skipped);
                res.detail = Some(reason.clone());
                res.retry = Some(SOON);
                break;
            }
            let report = apply::apply(&apply::Apply {
                git: &shared.git,
                repo: &repo,
                scratch,
                excludes: excludes.as_deref(),
                rules: &job.rules,
                refs,
                host: &shared.host,
                local: local.as_ref(),
                other: host,
                remote: sha,
                busy: &busy,
                prefer: job.prefer,
                kind: job.kind,
                apart: &shared.written.under(&repo.work_tree),
                pushed: local
                    .as_ref()
                    .is_some_and(|l| pushed.as_deref() == Some(l.commit.as_str())),
            })?;
            res.waiting = report.waiting.clone();
            if !report.added.is_empty() {
                info!(
                    "workspace {}: added {} from {host}",
                    job.unit,
                    report.added.join(", ")
                );
            }
            hold_push = false;
            match report.outcome {
                apply::Outcome::Ahead => {
                    res.merged.insert(host.clone(), sha.clone());
                }
                apply::Outcome::FastForward { commit } | apply::Outcome::Merged { commit } => {
                    info!(
                        "workspace {}: applied {} from {host} ({} files{})",
                        job.unit,
                        &sha[..8.min(sha.len())],
                        report.files,
                        if report.conflicts.is_empty() {
                            String::new()
                        } else {
                            format!(", {} conflicts", report.conflicts.len())
                        }
                    );
                    res.merged.insert(host.clone(), sha.clone());
                    res.conflicts.extend(report.conflicts);
                    res.diverged.extend(report.diverged);
                    res.lagged
                        .extend(report.waiting.iter().map(|(p, _)| p.clone()));
                    for note in report.notes {
                        debug!("workspace {}: {note}", job.unit);
                    }
                    local = apply::own_snapshot(&shared.git, &repo, refs, &shared.host)?
                        .or_else(|| local.clone());
                    if let Some(l) = &mut local {
                        l.commit = commit;
                    }
                    pushed = None;
                    applied = true;
                    break;
                }
                apply::Outcome::Retry(reason) => {
                    res.state = Some(UnitState::Skipped);
                    res.detail = Some(reason);
                    res.retry = Some(SOON);
                    break;
                }
            }
        }
        if !applied {
            break;
        }
    }
    res.local = local.clone();
    res.pushed = pushed.clone();
    res.remotes = remotes_now.clone();
    if job.kind == UnitKind::Worktree && local.is_some() {
        note_synced(&site);
    }

    // NOTE: a resync also adds what the others' snapshots carry and this copy
    // lacks: snapshots applied before remotes travelled, or an add that failed
    if job.resync && job.kind == UnitKind::Git {
        for (host, sha) in &remotes_now {
            let added = apply::read_snapshot(&shared.git, &repo, sha).and_then(|snap| {
                super::remotes::add_missing(&shared.git, &repo, &snap.meta.config)
            });
            match added {
                Ok(added) if !added.is_empty() => {
                    info!(
                        "workspace {}: added {} from {host}",
                        job.unit,
                        added.join(", ")
                    );
                }
                Ok(_) => {}
                Err(e) => debug!("workspace {}: remotes from {host}: {e:#}", job.unit),
            }
        }
    }

    // conflicts whose markers are gone are over; a binary one, or one kept
    // whole (`set_aside`), once the file is no longer the kept version
    for c in &job.open_conflicts {
        let kept_whole = c.kind == "binary" || job.rules.conflicts == ConflictMode::SetAside;
        let over = if kept_whole {
            let now = shared.git.run(
                Some(&repo),
                &["hash-object", "--", &c.path],
                &Opts::default(),
            )?;
            !now.ok || now.text() != c.ours
        } else {
            !apply::has_markers(&repo.work_tree.join(&c.path))
        };
        if over {
            res.closed.push(c.path.clone());
        }
    }
    if res.state.is_none() {
        let behind = remotes_now
            .iter()
            .any(|(h, sha)| res.merged.get(h) != Some(sha));
        res.state = Some(if res.seeding {
            UnitState::Seeding
        } else if local
            .as_ref()
            .is_some_and(|l| pushed.as_deref() != Some(l.commit.as_str()))
        {
            UnitState::Ahead
        } else if behind {
            UnitState::Behind
        } else {
            UnitState::InStep
        });
        if res.seeding {
            res.detail = Some("the hub has no repository for it yet".into());
            res.retry = Some(Duration::from_secs(60));
        }
    }
    Ok(())
}

/// For a merge commit whose extra parents are no host's current tip and
/// whose tree is its first parent's (the merge added nothing of ours):
/// that first parent, to fall back to.
fn merge_of_moved_tips(
    git: &Git,
    repo: &Repo,
    local: &Local,
    remotes: &BTreeMap<String, String>,
) -> Result<Option<String>> {
    let line = git
        .ok(
            Some(repo),
            &["rev-list", "--parents", "-n", "1", &local.commit],
            &Opts::default(),
        )?
        .text();
    let parents: Vec<&str> = line.split_whitespace().skip(1).collect();
    if parents.len() < 2 {
        return Ok(None);
    }
    let moved = parents[1..]
        .iter()
        .any(|p| !remotes.values().any(|tip| tip == p));
    if !moved {
        return Ok(None);
    }
    let first = parents[0];
    if git.tree_of(repo, first)? != local.tree {
        return Ok(None);
    }
    Ok(Some(first.to_owned()))
}

/// Whether `commit` is a first snapshot: none of its parents is a
/// snapshot commit (the hub has seen nothing of this chain).
fn first_snapshot(git: &Git, repo: &Repo, commit: &str) -> Result<bool> {
    let parents = git
        .ok(
            Some(repo),
            &["rev-list", "--parents", "-n", "1", commit],
            &Opts::default(),
        )?
        .text();
    for parent in parents.split_whitespace().skip(1) {
        let raw = git.ok(
            Some(repo),
            &["cat-file", "commit", parent],
            &Opts::default(),
        )?;
        let text = String::from_utf8_lossy(&raw.stdout);
        let message = text.split_once("\n\n").map_or("", |(_, m)| m);
        if snapshot::Meta::host_of(message).is_some() {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Registers the unit's watches: every directory `ls-files` knows, the
/// git dir with its refs, the opted-in ignored directories; or, for new
/// directories, those that `check-ignore` lets through.
fn watch_unit(
    shared: &Shared,
    unit: &str,
    kind: UnitKind,
    rules: &Rules,
    new_dirs: &[String],
) -> (Vec<String>, usize) {
    let Some(reg) = &shared.registry else {
        return (Vec::new(), 0);
    };
    let site = shared.layout.site(unit, kind);
    let Ok(repo) = site.repo() else {
        return (Vec::new(), 0);
    };
    let excludes = shared.excludes(&site.scratch, rules);
    let unit_dir = site.dir;
    let mut nested = Vec::new();
    if !new_dirs.is_empty() {
        let ignored = shared
            .git
            .ignored(&repo, excludes.as_deref(), new_dirs)
            .unwrap_or_default();
        for rel in new_dirs {
            let opted_in = rules
                .sync_ignored
                .iter()
                .any(|e| rel == &e.pattern || rel.starts_with(&format!("{}/", e.pattern)));
            if ignored.contains(rel) && !opted_in {
                continue;
            }
            // a new ref namespace in the git dir (`refs/sync`, a branch
            // directory): the hidden git dir of a plain unit is not under
            // the unit. Nothing else in `.git` is watched: watching
            // `objects/` made every snapshot's own writes a new event.
            if let Some(inner) = rel.strip_prefix(".git/") {
                if inner == "refs" || inner.starts_with("refs/") {
                    let dir = repo.git_dir.join(inner);
                    if let Err(e) = reg.watch(unit, rel, &dir) {
                        debug!("workspace: cannot watch {}: {e}", dir.display());
                    }
                }
                continue;
            }
            // a repository initialised inside a watched directory: that
            // directory is a nested unit's now, its watches go with it
            if let Some(parent) = rel.strip_suffix("/.git") {
                reg.forget_under(unit, parent);
                nested.push(parent.to_owned());
                continue;
            }
            if rel.split('/').any(|seg| seg == ".git") {
                continue;
            }
            if unit_dir.join(rel).join(".git").exists() {
                nested.push(rel.clone());
                continue;
            }
            nested.extend(reg.watch_tree(unit, &unit_dir, rel, &rules.always_exclude));
        }
        return (nested, reg.count(unit));
    }
    let listed = shared.git.run(
        Some(&repo),
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
        &Opts {
            excludes: excludes.as_deref(),
            ..Opts::default()
        },
    );
    let paths: Vec<String> = listed.map(|o| o.records()).unwrap_or_default();
    for rel in watch::parent_dirs(&paths) {
        let dir = if rel.is_empty() {
            unit_dir.clone()
        } else {
            unit_dir.join(&rel)
        };
        if dir.join(".git").exists() && !rel.is_empty() {
            nested.push(rel);
            continue;
        }
        if let Err(e) = reg.watch(unit, &rel, &dir) {
            debug!("workspace: cannot watch {}: {e}", dir.display());
        }
    }
    for dir in watch::git_dirs(&repo.git_dir) {
        let rel = format!(
            ".git/{}",
            dir.strip_prefix(&repo.git_dir)
                .unwrap_or(&dir)
                .to_string_lossy()
        );
        if let Err(e) = reg.watch(unit, rel.trim_end_matches('/'), &dir) {
            debug!("workspace: cannot watch {}: {e}", dir.display());
        }
    }
    for entry in &rules.sync_ignored {
        for rel in snapshot::expand(&unit_dir, &entry.pattern) {
            if unit_dir.join(&rel).is_dir() {
                nested.extend(reg.watch_tree(unit, &unit_dir, &rel, &rules.always_exclude));
            }
        }
    }
    (nested, reg.count(unit))
}

/// The ignored directories present in a unit with their size, for the
/// panel's switches.
fn ignored_dirs(shared: &Shared, unit: &str, kind: UnitKind, rules: &Rules) -> Vec<IgnoredDir> {
    let site = shared.layout.site(unit, kind);
    let Ok(repo) = site.repo() else {
        return Vec::new();
    };
    let excludes = shared.excludes(&site.scratch, rules);
    let Ok(out) = shared.git.run(
        Some(&repo),
        &[
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--directory",
            "--exclude-standard",
        ],
        &Opts {
            excludes: excludes.as_deref(),
            ..Opts::default()
        },
    ) else {
        return Vec::new();
    };
    let mut dirs = Vec::new();
    for record in out.records() {
        let Some(path) = record.strip_suffix('/') else {
            continue;
        };
        if path.starts_with(".git") {
            continue;
        }
        let (files, bytes) = units::size_of(&repo.work_tree.join(path), &[]);
        if files == 0 {
            continue;
        }
        // a rule naming the directory, or one under it
        let carried = rules.sync_ignored.iter().find(|e| {
            snapshot::expand(&repo.work_tree, &e.pattern)
                .iter()
                .any(|p| p == path || p.starts_with(&format!("{path}/")))
        });
        dirs.push(IgnoredDir {
            path: path.to_owned(),
            files,
            bytes,
            carried: carried.is_some(),
            quiescent: carried.is_some_and(|e| e.quiescent),
        });
        if dirs.len() >= 50 {
            break;
        }
    }
    dirs.sort_by_key(|d| std::cmp::Reverse(d.bytes));
    dirs
}

/// What the directory `dir`, first seen as a `seen`, is once it was
/// measured: `git init` right after the `mkdir` made it a repository.
fn kind_now(dir: &Path, seen: UnitKind) -> UnitKind {
    match seen {
        UnitKind::Plain if dir.join(".git").exists() => UnitKind::Git,
        seen => seen,
    }
}

/// Creates a unit the hub has: an empty repository fast-forwarded to the
/// newest snapshot, then pushed as this host's.
fn create(shared: &Shared, unit: &str, kind: UnitKind, rules: &Rules) -> Result<Made> {
    let site = shared.layout.site(unit, kind);
    let fresh = !site.dir.exists();
    let result = create_in(shared, unit, &site, rules);
    // NOTE: a half-made repository would be snapshotted as the unit's state next
    if result.is_err() && fresh && !site.has_files() {
        match kind {
            UnitKind::Worktree => site.discard_worktree(),
            UnitKind::Git => {
                let _ = fs::remove_dir_all(&site.dir);
            }
            UnitKind::Plain => {
                let _ = fs::remove_dir_all(&site.dir);
                let _ = fs::remove_dir_all(&site.hidden_git);
            }
        }
    }
    if kind == UnitKind::Worktree && matches!(result, Ok(Made::Done(_))) {
        note_synced(&site);
        if let (Some(runtime), Some(base)) = (&shared.runtime, site.base()) {
            // what a worktree made here by `ccdash worktree new` gets
            for line in runtime.block_on(crate::worktrees::door::set_up(base, &site.dir)) {
                info!("workspace {unit}: {line}");
            }
        }
    }
    result
}

/// Notes in the worktree's repository that this checkout had it in step
/// with the hub: what tells its removal here from a repository that was
/// cloned anew.
fn note_synced(site: &Site) {
    if let (Some(main), Some(name)) = (site.repository(), site.name()) {
        units::note_synced(&main.git_dir, name);
    }
}

/// Removes this machine's copy of a worktree that was removed on another,
/// by the rule of `ccdash worktree remove` without `--discard`: the
/// worktree, and its branch when that is the task's own and merged.
/// Returns what was done.
///
/// # Errors
///
/// The copy holds uncommitted files or commits its base checkout lacks
/// (it stays, the error says what it holds), the repository has no
/// checkout here, or git refuses.
fn remove(shared: &Shared, unit: &str) -> Result<String> {
    let site = shared.layout.site(unit, UnitKind::Worktree);
    let (Some(main), Some(name)) = (site.repository(), site.name()) else {
        bail!("its repository has no checkout on this machine");
    };
    let runtime = shared
        .runtime
        .as_ref()
        .context("nothing to run the removal on")?;
    let done = runtime.block_on(crate::worktrees::door::remove_at(
        &main.work_tree,
        &site.dir,
        crate::worktrees::door::How::default(),
    ))?;
    units::forget_synced(&main.git_dir, name);
    Ok(done)
}

fn create_in(shared: &Shared, unit: &str, site: &Site, rules: &Rules) -> Result<Made> {
    let (kind, refs) = (site.kind, &site.refs);
    let had_files = site.has_files_beside(&shared.written.under(&site.dir));
    let (repo, had_files) = match kind {
        UnitKind::Plain => (site.ensure_hidden(&shared.git)?, had_files),
        UnitKind::Git => (site.create_git(&shared.git)?, had_files),
        UnitKind::Worktree => site.create_worktree(&shared.git)?,
    };
    if had_files {
        return Ok(Made::Adoptable);
    }
    let url = shared.url(unit);
    shared
        .git
        .fetch(&repo, &url, &refs.fetch(&shared.host))
        .context("fetching from the hub")?;
    let remotes = remotes(shared, &repo, refs)?;
    if remotes.is_empty() {
        bail!("nothing on the hub yet");
    }
    let mut newest: Option<(i64, String, String)> = None;
    for (host, sha) in &remotes {
        let at: i64 = shared
            .git
            .ok(
                Some(&repo),
                &["log", "-1", "--format=%ct", sha],
                &Opts::default(),
            )?
            .text()
            .parse()
            .unwrap_or(0);
        if newest.as_ref().is_none_or(|(t, _, _)| at > *t) {
            newest = Some((at, host.clone(), sha.clone()));
        }
    }
    let (_, host, sha) = newest.expect("a remote");
    let report = apply::create(
        &shared.git,
        &repo,
        &site.scratch,
        rules,
        refs,
        &shared.host,
        &host,
        &sha,
        kind,
        &shared.written.under(&site.dir),
    )?;
    if let apply::Outcome::Retry(reason) = report.outcome {
        bail!("{reason}");
    }
    if !report.added.is_empty() {
        info!(
            "workspace {unit}: added {} from {host}",
            report.added.join(", ")
        );
    }
    for note in &report.notes {
        debug!("workspace {unit}: {note}");
    }
    let local = apply::own_snapshot(&shared.git, &repo, refs, &shared.host)?
        .ok_or_else(|| anyhow!("no snapshot after creating the unit"))?;
    let mut merged = BTreeMap::new();
    merged.insert(host, sha);
    Ok(Made::Done(Box::new((local, merged))))
}

/// Applies or drops a held snapshot.
fn held(
    shared: &Shared,
    unit: &str,
    kind: UnitKind,
    action: HeldAction,
    local: Option<&Local>,
) -> Result<Option<Local>> {
    let site = shared.layout.site(unit, kind);
    let repo = site.repo()?;
    let held_ref = site.refs.held(&shared.host);
    let held = shared
        .git
        .rev(&repo, &held_ref)?
        .ok_or_else(|| anyhow!("no held snapshot"))?;
    match action {
        HeldAction::Apply => {
            shared
                .git
                .update_ref(&repo, &site.refs.chain(&shared.host), &held)?;
            shared.git.delete_ref(&repo, &held_ref)?;
            apply::own_snapshot(&shared.git, &repo, &site.refs, &shared.host)
        }
        HeldAction::Drop => {
            let previous = local.ok_or_else(|| anyhow!("no previous snapshot to go back to"))?;
            let snap = apply::read_snapshot(&shared.git, &repo, &held)?;
            apply::roll_back(&shared.git, &repo, &site.scratch, &snap.work, previous)?;
            shared.git.delete_ref(&repo, &held_ref)?;
            Ok(None)
        }
    }
}

/// What the scheduler keeps per unit between runs.
struct Saved {
    adopted: bool,
    tracked: u64,
    pushed: Option<String>,
    merged: BTreeMap<String, String>,
    conflicts: Vec<ConflictReport>,
    held: Option<HeldReport>,
    lagging: BTreeSet<String>,
    /// The owner's pending adopt request, with its preference.
    adopt: Option<Option<Side>>,
}

/// `$XDG_STATE_HOME/ccdash/workspace/workspace.db`.
struct Db {
    conn: Connection,
}

const DB_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS units (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    adopted INTEGER NOT NULL DEFAULT 0,
    tracked INTEGER NOT NULL DEFAULT 0,
    pushed TEXT
);
CREATE TABLE IF NOT EXISTS merged (
    unit TEXT NOT NULL,
    host TEXT NOT NULL,
    commit_id TEXT NOT NULL,
    PRIMARY KEY (unit, host)
);
CREATE TABLE IF NOT EXISTS conflicts (
    unit TEXT NOT NULL,
    path TEXT NOT NULL,
    kind TEXT NOT NULL,
    ours TEXT NOT NULL,
    theirs TEXT NOT NULL,
    other_host TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (unit, path)
);
CREATE TABLE IF NOT EXISTS held (
    unit TEXT PRIMARY KEY,
    commit_id TEXT NOT NULL,
    added INTEGER NOT NULL,
    deleted INTEGER NOT NULL,
    tracked INTEGER NOT NULL,
    at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS lagging (
    unit TEXT NOT NULL,
    path TEXT NOT NULL,
    PRIMARY KEY (unit, path)
);
CREATE TABLE IF NOT EXISTS adopt (
    unit TEXT PRIMARY KEY,
    prefer TEXT
);
";

impl Db {
    fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(DB_SCHEMA)?;
        Ok(Self { conn })
    }

    fn load(&self, unit: &str) -> Result<Saved> {
        let (adopted, tracked, pushed): (bool, i64, Option<String>) = self
            .conn
            .query_row(
                "SELECT adopted, tracked, pushed FROM units WHERE id = ?1",
                [unit],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap_or((false, 0, None));
        let merged = self
            .conn
            .prepare("SELECT host, commit_id FROM merged WHERE unit = ?1")?
            .query_map([unit], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let conflicts = self
            .conn
            .prepare(
                "SELECT path, kind, ours, theirs, other_host, at FROM conflicts WHERE unit = ?1",
            )?
            .query_map([unit], |r| {
                Ok(ConflictReport {
                    path: r.get(0)?,
                    kind: r.get(1)?,
                    ours: r.get(2)?,
                    theirs: r.get(3)?,
                    other_host: r.get(4)?,
                    at: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let held = self
            .conn
            .query_row(
                "SELECT commit_id, added, deleted, tracked, at FROM held WHERE unit = ?1",
                [unit],
                |r| {
                    Ok(HeldReport {
                        commit: r.get(0)?,
                        added: r.get::<_, i64>(1)?.try_into().unwrap_or(0),
                        deleted: r.get::<_, i64>(2)?.try_into().unwrap_or(0),
                        tracked: r.get::<_, i64>(3)?.try_into().unwrap_or(0),
                        at: r.get(4)?,
                    })
                },
            )
            .ok();
        let lagging = self
            .conn
            .prepare("SELECT path FROM lagging WHERE unit = ?1")?
            .query_map([unit], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let adopt = self
            .conn
            .query_row("SELECT prefer FROM adopt WHERE unit = ?1", [unit], |r| {
                r.get::<_, Option<String>>(0)
            })
            .optional()?
            .map(|p| match p.as_deref() {
                Some("mine") => Some(Side::Mine),
                Some("theirs") => Some(Side::Theirs),
                _ => None,
            });
        Ok(Saved {
            adopted,
            tracked: tracked.try_into().unwrap_or(0),
            pushed,
            merged,
            conflicts,
            held,
            lagging,
            adopt,
        })
    }

    /// Drops everything kept of `unit`.
    fn forget(&mut self, unit: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        for (table, key) in [
            ("units", "id"),
            ("merged", "unit"),
            ("conflicts", "unit"),
            ("held", "unit"),
            ("lagging", "unit"),
            ("adopt", "unit"),
        ] {
            tx.execute(&format!("DELETE FROM {table} WHERE {key} = ?1"), [unit])?;
        }
        tx.commit()?;
        Ok(())
    }

    fn save(&mut self, unit: &str, e: &Entry) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO units (id, kind, adopted, tracked, pushed) VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT (id) DO UPDATE SET kind = ?2, adopted = ?3, tracked = ?4, pushed = ?5",
            params![
                unit,
                match e.kind {
                    UnitKind::Git => "git",
                    UnitKind::Plain => "plain",
                    UnitKind::Worktree => "worktree",
                },
                e.adopted,
                i64::try_from(e.files).unwrap_or(0),
                e.pushed
            ],
        )?;
        tx.execute("DELETE FROM merged WHERE unit = ?1", [unit])?;
        for (host, sha) in &e.merged {
            tx.execute(
                "INSERT INTO merged (unit, host, commit_id) VALUES (?1, ?2, ?3)",
                params![unit, host, sha],
            )?;
        }
        tx.execute("DELETE FROM conflicts WHERE unit = ?1", [unit])?;
        for c in &e.conflicts {
            tx.execute(
                "INSERT INTO conflicts (unit, path, kind, ours, theirs, other_host, at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![unit, c.path, c.kind, c.ours, c.theirs, c.other_host, c.at],
            )?;
        }
        tx.execute("DELETE FROM adopt WHERE unit = ?1", [unit])?;
        if e.adopt {
            let prefer = e.adopt_prefer.map(|s| match s {
                Side::Mine => "mine",
                Side::Theirs => "theirs",
            });
            tx.execute(
                "INSERT INTO adopt (unit, prefer) VALUES (?1, ?2)",
                params![unit, prefer],
            )?;
        }
        tx.execute("DELETE FROM lagging WHERE unit = ?1", [unit])?;
        for path in &e.lagging {
            tx.execute(
                "INSERT INTO lagging (unit, path) VALUES (?1, ?2)",
                params![unit, path],
            )?;
        }
        tx.execute("DELETE FROM held WHERE unit = ?1", [unit])?;
        if let Some(h) = &e.held {
            tx.execute(
                "INSERT INTO held (unit, commit_id, added, deleted, tracked, at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    unit,
                    h.commit,
                    i64::try_from(h.added).unwrap_or(0),
                    i64::try_from(h.deleted).unwrap_or(0),
                    i64::try_from(h.tracked).unwrap_or(0),
                    h.at
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_live_call_covers_its_unit_in_any_case_on_windows() {
        let busy = super::Busy::default();
        busy.start("aaaaaaaa-1", r"C:\Users\me\code\Work\x", 0);
        busy.start("bbbbbbbb-1", "/home/me/w/u/src", 0);
        let covers = |dir: &str| busy.covers(std::path::Path::new(dir), 1);
        assert_eq!(
            covers(r"C:\Users\me\code\work\x").as_deref(),
            Some("aaaaaaaa")
        );
        assert_eq!(covers("c:/users/me/code/work").as_deref(), Some("aaaaaaaa"));
        assert_eq!(covers("/home/me/w/u").as_deref(), Some("bbbbbbbb"));
        assert_eq!(covers("/home/me/w/U"), None, "case counts on Linux");
        assert_eq!(covers("/home/me/w/u2"), None);
    }

    use super::*;

    #[test]
    fn busy_covers_units_under_and_over_a_tool_call() {
        let busy = Busy::default();
        busy.start("s1", "/w/tsandrini", 1000);
        busy.start("s2", "/w/meteopress/radar/src", 1000);
        assert!(
            busy.covers(Path::new("/w/tsandrini/ccdash"), 2000)
                .is_some()
        );
        assert!(
            busy.covers(Path::new("/w/meteopress/radar"), 2000)
                .is_some()
        );
        assert!(
            busy.covers(Path::new("/w/meteopress/other"), 2000)
                .is_none()
        );
        busy.end("s1");
        assert!(
            busy.covers(Path::new("/w/tsandrini/ccdash"), 2000)
                .is_none()
        );
        // a stale call no longer counts
        assert!(
            busy.covers(Path::new("/w/meteopress/radar"), 1000 + TOOL_STALE_MS + 1)
                .is_none()
        );
    }

    #[test]
    fn a_directory_that_became_a_repository_while_it_was_measured_is_one() {
        let dir = std::env::temp_dir().join(format!("ccdash-kind-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(kind_now(&dir, UnitKind::Plain), UnitKind::Plain);
        fs::create_dir(dir.join(".git")).unwrap();
        assert_eq!(kind_now(&dir, UnitKind::Plain), UnitKind::Git);
        assert_eq!(kind_now(&dir, UnitKind::Worktree), UnitKind::Worktree);
        let _ = fs::remove_dir_all(&dir);
    }

    /// Two machines and a hub between them, for what ccdash writes itself.
    struct Pair {
        dir: PathBuf,
        machines: Vec<(Shared, PathBuf)>,
        last: Vec<PassResult>,
        unit: &'static str,
    }

    const WRITTEN: &str = ".claude/rules/written.md";
    const MINE: &str = ".claude/rules/mine.md";

    impl Pair {
        fn new(name: &str, unit: &'static str) -> Self {
            use crate::workspace::git::{Opts, tests::fixture};
            let (dir, git, _) = fixture(name);
            let bare = dir.join(format!("hub/{unit}.git"));
            let init = ["init", "-q", "--bare", &bare.to_string_lossy()];
            git.ok(None, &init, &Opts::default()).unwrap();
            let hub_base = format!("file://{}/", dir.join("hub").display());
            let token = dir.join("token");
            fs::write(&token, "test").unwrap();
            let machine = |host: &str| {
                let root = dir.join(host);
                fs::create_dir_all(root.join("acme/.claude/rules")).unwrap();
                let shared = Shared {
                    git: Git {
                        host: host.into(),
                        hub_base: Some(hub_base.clone()),
                        token_file: Some(token.clone()),
                        ..git.clone()
                    },
                    written: Written::one(&root.join("acme"), WRITTEN),
                    layout: Layout::rooted(root.clone(), dir.join(format!("{host}-state"))),
                    host: host.into(),
                    hub_base: hub_base.clone(),
                    worktree_sync: false,
                    runtime: None,
                    registry: None,
                    busy: Busy::default(),
                    own_cpu_ms: AtomicU64::new(0),
                };
                (shared, root.join("acme"))
            };
            let machines = vec![machine("desk"), machine("laptop")];
            Self {
                dir,
                machines,
                last: vec![PassResult::default(), PassResult::default()],
                unit,
            }
        }

        fn rules() -> Rules {
            Rules {
                always_exclude: Vec::new(),
                sync_ignored: Vec::new(),
                max_file_mb: 64,
                conflicts: Default::default(),
                paused: false,
            }
        }

        fn run(&mut self, on: usize) {
            let before = std::mem::take(&mut self.last[on]);
            let job = PassJob {
                unit: self.unit.into(),
                kind: UnitKind::Plain,
                rules: Self::rules(),
                local: before.local,
                merged: before.merged,
                pushed: before.pushed,
                open_conflicts: Vec::new(),
                children: Vec::new(),
                store: None,
                fetch: true,
                apply: true,
                adopt_said: true,
                prefer: None,
                defer_apply: None,
                lagging: Vec::new(),
                resync: false,
            };
            let done = pass(&self.machines[on].0, &job);
            assert_eq!((&done.error, &done.detail), (&None, &None), "on {on}");
            self.last[on] = done;
        }

        fn put(&self, on: usize, path: &str, text: &str) {
            fs::write(self.machines[on].1.join(path), text).unwrap();
        }

        fn read(&self, on: usize, path: &str) -> String {
            fs::read_to_string(self.machines[on].1.join(path)).unwrap_or_default()
        }

        /// The machine `on` has these of ccdash's from now on.
        fn wrote(&self, on: usize, paths: &[&str]) {
            let (shared, root) = &self.machines[on];
            shared.written.now(root, paths);
        }
    }

    const DESK: usize = 0;
    const LAPTOP: usize = 1;

    /// A file ccdash writes itself on both travels in no pass, is not taken
    /// off the other machine's disk by one, and what lies beside it travels
    /// as ever: in a workspace that is a unit, and in one whose `.claude` is.
    #[test]
    fn what_ccdash_wrote_itself_stays_out_of_the_sync() {
        use crate::workspace::git::Opts;
        for (name, unit) in [("written-root", "acme"), ("written-dir", "acme/.claude")] {
            let mut pair = Pair::new(name, unit);
            pair.put(DESK, WRITTEN, "version 2");
            pair.put(DESK, MINE, "mine");
            pair.put(LAPTOP, WRITTEN, "version 1");
            pair.run(DESK);
            pair.run(LAPTOP);
            assert_eq!(pair.read(LAPTOP, MINE), "mine", "{unit}");
            assert_eq!(pair.read(LAPTOP, WRITTEN), "version 1");

            pair.put(LAPTOP, MINE, "mine, changed");
            pair.run(LAPTOP);
            pair.run(DESK);
            assert_eq!(pair.read(DESK, MINE), "mine, changed");
            assert_eq!(pair.read(DESK, WRITTEN), "version 2");
            let bare = pair.dir.join(format!("hub/{unit}.git"));
            let bare = bare.to_string_lossy();
            let log = ["log", "--all", "--name-only", "--format="];
            let args = [&["--git-dir", &bare][..], &log].concat();
            let sent = pair.machines[DESK].0.git.ok(None, &args, &Opts::default());
            let sent = sent.unwrap().text();
            assert!(
                sent.contains("mine.md") && !sent.contains("written.md"),
                "{sent}"
            );
            fs::remove_dir_all(&pair.dir).unwrap();
        }
    }

    /// Somebody has a file of their own on one machine where ccdash wrote
    /// on the other: neither is touched by the other, nothing stands still,
    /// and once ccdash took its own away the file is there as well.
    #[test]
    fn a_file_of_ones_own_and_one_ccdash_wrote_do_not_meet() {
        let mut pair = Pair::new("written-beside", "acme");
        pair.wrote(DESK, &[]);
        pair.put(DESK, WRITTEN, "the owner's");
        pair.put(LAPTOP, WRITTEN, "ccdash's");
        for on in [DESK, LAPTOP, DESK, LAPTOP] {
            pair.run(on);
        }
        assert_eq!(pair.read(DESK, WRITTEN), "the owner's");
        assert_eq!(pair.read(LAPTOP, WRITTEN), "ccdash's");
        pair.put(DESK, WRITTEN, "the owner's, changed");
        pair.put(LAPTOP, MINE, "mine");
        for on in [DESK, LAPTOP, DESK] {
            pair.run(on);
        }
        assert_eq!(pair.read(DESK, MINE), "mine");
        assert_eq!(pair.read(LAPTOP, WRITTEN), "ccdash's");

        // the entry is removed in the hub: ccdash's goes, the owner's stays
        fs::remove_file(pair.machines[LAPTOP].1.join(WRITTEN)).unwrap();
        pair.wrote(LAPTOP, &[]);
        for on in [LAPTOP, DESK, LAPTOP] {
            pair.run(on);
        }
        assert_eq!(pair.read(DESK, WRITTEN), "the owner's, changed");
        assert_eq!(pair.read(LAPTOP, WRITTEN), "the owner's, changed");
        // from there on it is one file on both
        fs::remove_file(pair.machines[LAPTOP].1.join(WRITTEN)).unwrap();
        pair.run(LAPTOP);
        pair.run(DESK);
        assert_eq!(pair.read(DESK, WRITTEN), "");
        fs::remove_dir_all(&pair.dir).unwrap();
    }

    /// A machine whose workspace holds nothing but what ccdash wrote there
    /// is filled from the hub, with nothing to adopt.
    #[test]
    fn a_workspace_with_ccdash_s_files_alone_is_filled_from_the_hub() {
        let mut pair = Pair::new("written-first", "acme");
        pair.put(DESK, MINE, "mine");
        pair.run(DESK);
        pair.put(LAPTOP, WRITTEN, "ccdash's");
        let (shared, _) = &pair.machines[LAPTOP];
        let made = create(shared, "acme", UnitKind::Plain, &Pair::rules()).unwrap();
        assert!(matches!(made, Made::Done(_)));
        assert_eq!(pair.read(LAPTOP, MINE), "mine");
        assert_eq!(pair.read(LAPTOP, WRITTEN), "ccdash's");
        // with a file of somebody's own it is to be adopted
        let mut other = Pair::new("written-adopt", "acme");
        other.put(DESK, MINE, "mine");
        other.run(DESK);
        other.put(LAPTOP, ".claude/rules/own.md", "own");
        let (shared, _) = &other.machines[LAPTOP];
        let made = create(shared, "acme", UnitKind::Plain, &Pair::rules()).unwrap();
        assert!(matches!(made, Made::Adoptable));
        for dir in [pair.dir, other.dir] {
            fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn the_unit_db_round_trips() {
        let dir = std::env::temp_dir().join(format!("ccdash-wsdb-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut db = Db::open(&dir.join("w.db")).unwrap();
        let mut e = Entry::new(UnitKind::Git, WorkspaceConfig::default().rules("a/b"), None);
        e.adopted = true;
        e.files = 42;
        e.pushed = Some("p".repeat(40));
        e.merged.insert("flat".into(), "f".repeat(40));
        e.conflicts.push(ConflictReport {
            path: "x.txt".into(),
            kind: "text".into(),
            ours: "1".repeat(40),
            theirs: "2".repeat(40),
            other_host: "flat".into(),
            at: 5,
        });
        e.held = Some(HeldReport {
            commit: "h".repeat(40),
            added: 3000,
            deleted: 0,
            tracked: 100,
            at: 6,
        });
        db.save("a/b", &e).unwrap();
        let saved = db.load("a/b").unwrap();
        assert!(saved.adopted);
        assert_eq!(saved.tracked, 42);
        assert_eq!(saved.pushed.as_deref(), Some("p".repeat(40).as_str()));
        assert_eq!(saved.merged["flat"], "f".repeat(40));
        assert_eq!(saved.conflicts.len(), 1);
        assert_eq!(saved.held.unwrap().added, 3000);
        assert!(!db.load("none").unwrap().adopted);
        db.forget("a/b").unwrap();
        let gone = db.load("a/b").unwrap();
        assert!(!gone.adopted && gone.pushed.is_none() && gone.merged.is_empty());
        assert!(gone.conflicts.is_empty() && gone.held.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    /// A worktree unit that is not here was removed here only when the
    /// repository no longer lists it and this checkout had it in step; a
    /// vanished directory, a repository cloned anew and a missing
    /// repository each say something else.
    #[test]
    fn a_worktree_gone_from_here_is_removed_only_when_this_checkout_had_it() {
        let root = std::env::temp_dir().join(format!("ccdash-wsabsent-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let layout = Layout::rooted(root.join("w"), root.join("state"));
        let id = "b/app/.claude/worktrees/fix";
        let site = layout.site(id, UnitKind::Worktree);
        let state = |site: &Site| absent_worktree(site, id).map(|(state, _)| state);

        // no checkout of the repository
        let (_, why) = absent_worktree(&site, id).unwrap();
        assert_eq!(why, "waiting: no checkout of b/app on this machine");

        // a checkout that never had it: to be made from the hub
        let git_dir = root.join("w/b/app/.git");
        fs::create_dir_all(&git_dir).unwrap();
        assert_eq!(state(&site), None);

        // it was in step here and git still lists it: only its directory went
        let admin = git_dir.join("worktrees/fix");
        fs::create_dir_all(&admin).unwrap();
        fs::write(
            admin.join("gitdir"),
            format!("{}\n", site.dir.join(".git").display()),
        )
        .unwrap();
        units::note_synced(&git_dir, "fix");
        assert_eq!(state(&site), Some(UnitState::Missing));

        // git no longer lists it: removed here
        fs::remove_dir_all(&admin).unwrap();
        let (removed, why) = absent_worktree(&site, id).unwrap();
        assert_eq!(
            (removed, why.as_str()),
            (UnitState::Removed, "removed on this machine")
        );

        // the repository cloned anew has no note of it: made again
        fs::remove_dir_all(&git_dir).unwrap();
        fs::create_dir_all(&git_dir).unwrap();
        assert_eq!(state(&site), None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_leaving_worktree_says_gone_or_why_it_stays() {
        let mut leave = Leave {
            by: "navi".into(),
            copy: true,
            kept: None,
            may_try: true,
            running: false,
            retry: Instant::now(),
            backoff: LEAVE_FIRST,
        };
        let unit = "b/app/.claude/worktrees/fix";
        assert!(leave.status(unit).is_none(), "not tried yet: no answer");
        assert!(leave.left_out().unwrap().starts_with("removed on navi: "));
        leave.kept = Some("it holds 1 changed file(s)".into());
        let said = leave.status(unit).unwrap();
        assert_eq!(
            (said.state, said.kind, said.detail.as_deref()),
            (
                UnitState::Kept,
                UnitKind::Worktree,
                Some("it holds 1 changed file(s)")
            )
        );
        assert_eq!(
            leave.left_out().as_deref(),
            Some("removed on navi, kept here: it holds 1 changed file(s)")
        );
        leave.copy = false;
        assert_eq!(leave.status(unit).unwrap().state, UnitState::Removed);
        assert_eq!(leave.left_out(), None);
    }

    #[test]
    fn a_move_waits_for_what_was_on_its_way_and_no_longer() {
        let units = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect();
        let now = Instant::now();
        let settling = || Settling {
            since: now,
            until: now + Duration::from_secs(20),
            waits: None,
            reply: oneshot::channel().0,
        };
        let mut s = settling();
        assert!(!s.look(now, &units(&[])), "a write may not have shown yet");
        let first = now + SETTLE_MIN;
        assert!(!s.look(first, &units(&["w/p", "w/q"])));
        assert!(!s.look(first, &units(&["w/q", "w/other"])));
        // `w/p` was in step once: what is written to it since is not waited for
        assert!(s.look(first, &units(&["w/p", "w/other"])));
        assert!(settling().look(first, &units(&[])), "nothing to wait for");
        let mut late = settling();
        late.look(first, &units(&["w/q"]));
        assert!(late.look(late.until, &units(&["w/q"])));
        assert_eq!(late.waits.unwrap(), units(&["w/q"]));
    }

    #[test]
    fn a_unit_is_under_way_until_it_is_in_step_or_cannot_be() {
        let mut e = Entry::new(UnitKind::Git, WorkspaceConfig::default().rules("a"), None);
        e.included = true;
        e.due_fetch = false;
        e.due_apply = false;
        e.state = UnitState::InStep;
        assert!(!e.under_way());
        e.burst = Some((Instant::now(), Instant::now()));
        assert!(e.under_way(), "written to");
        e.burst = None;
        for (state, waits) in [
            (UnitState::Ahead, true),
            (UnitState::Behind, true),
            (UnitState::Creating, true),
            (UnitState::Conflict, false),
            (UnitState::Held, false),
            (UnitState::Failed, false),
        ] {
            e.state = state;
            assert_eq!(e.under_way(), waits, "{state:?}");
        }
        e.state = UnitState::Ahead;
        e.included = false;
        assert!(!e.under_way(), "not synced here");
    }

    #[test]
    fn entries_settle_bursts_and_back_off() {
        let mut e = Entry::new(UnitKind::Git, WorkspaceConfig::default().rules("a"), None);
        let now = Instant::now();
        e.due_fetch = false;
        e.due_apply = false;
        assert_eq!(e.due(now), (false, None));
        e.burst = Some((now, now));
        assert!(!e.due(now).0);
        assert!(e.due(now + QUIET).0);
        e.burst = Some((now, now + Duration::from_secs(3)));
        assert!(e.due(now + BURST_MAX).0, "a steady stream still settles");
        e.burst = None;
        e.retry = Some((now + Duration::from_secs(1), Duration::from_secs(1)));
        assert_eq!(e.due(now), (false, Some(now + Duration::from_secs(1))));
        assert!(e.due(now + Duration::from_secs(1)).0);
        e.rules.paused = true;
        assert!(!e.due(now + Duration::from_secs(1)).0);
    }
}
