//! The task that owns the hub's state: one reducer per host, the store,
//! the collector links, open asks and notifications. Everything else
//! talks to it through `Cmd`.

mod between_sessions;
mod cmd;
mod flush;
mod handle;
mod harness_changes;
mod harness_machines;
mod knowledge_calls;
mod launches;
mod machine_asks;
mod machines;
mod project_requests;
mod replies;
mod restarts;
mod run;
mod workspace_sync;
mod workspaces;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    net::IpAddr,
    sync::Arc,
};

/// Workspace name → the directories under it on one host.
pub type Dirs = BTreeMap<String, Vec<String>>;

/// Where a knowledge call stands (see `Caller`), for the HTTP side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub workspace: String,
    pub project: Option<String>,
    pub session: Option<String>,
}

use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tracing::{info, warn};

use super::{attachments::PICTURES, chats};
use crate::{
    completion::Listed,
    directory::DirectoryFacts,
    machine::PowerAction,
    model::{
        Activity, Draft, HostFeatures, HostStatus, HubStatus, Launch, RateLimits, Refused, Session,
        Snapshot, Update,
    },
    notify::{Composer, Note},
    projects::ProjectReply,
    protocol::{self, ToCollector, VERSION, Who},
    settings::{Effective, Scope},
    state::{State, StoreMsg},
    store::Store,
    sync::{SyncHost, SyncStatus},
    terminal::Shell,
    util::{self, now_ms},
    visibility::{self, Private, Sight, Viewer},
    workspace::{
        Cost, NewDir, Place, Removal, UnitStatus, WorkspaceConfig, WorkspaceHost, WorkspaceSetup,
        Workspaces,
        hub::{Reported, Repos},
        traffic::TrafficDelta,
    },
    worktrees::{Worktree, WorktreeReply},
};

pub use self::cmd::*;
pub use self::handle::*;
pub use self::project_requests::{Decision, Opened, Outcome, Waiter};
use self::run::*;

/// A unit failing for this long notifies.
const FAILING_MS: i64 = 600_000;
/// Traffic and cost deltas go to the database this often.
const FLUSH_MS: i64 = 60_000;
const HOUR_MS: i64 = 3_600_000;

const MAX_TITLE: usize = 100;
const MAX_REPLY: usize = 20_000;
const GONE: &str = "that prompt is no longer open";
const MINUTE_MS: i64 = 60_000;
/// A launch the session has not reported for within this fails.
const LAUNCH_WAIT_MS: i64 = 2 * MINUTE_MS;
/// Launches are kept this long for `GET /launches/{id}`.
const LAUNCH_KEEP_MS: i64 = 15 * MINUTE_MS;
/// A machine that has not connected this long after its magic packets is
/// shown as offline again.
const WAKING_KEEP_MS: i64 = 10 * MINUTE_MS;
/// A report this long after a suspend says the machine did not sleep, or
/// is awake again on the same link.
const ASLEEP_STALE_MS: i64 = 15_000;

/// The live part of the Workspace page.
#[derive(Debug, Clone)]
pub struct WorkspaceState {
    pub hosts: Vec<WorkspaceHost>,
    /// Host → unit → its last report.
    pub reports: HashMap<String, HashMap<String, UnitStatus>>,
    pub config: WorkspaceConfig,
    pub version: i64,
    /// The worktrees removed on one machine and still held on another.
    pub removed: BTreeMap<String, Removal>,
}

/// The hub's side of the workspace sync, as the core holds it.
struct WorkspaceCore {
    repos: Arc<Repos>,
    setup: WorkspaceSetup,
    reports: HashMap<String, Reported>,
    /// New directories over the threshold, for the notifications.
    waiting: Vec<NewDir>,
    started: i64,
    /// (host, direction) → traffic since the last flush.
    traffic: HashMap<(String, String), TrafficDelta>,
    /// Host → the counters it reported last, to take deltas from.
    cost_last: HashMap<String, Cost>,
    /// Host → the deltas since the last flush (the gauges as last seen).
    cost_acc: HashMap<String, Cost>,
    last_flush: i64,
    /// (host, unit) → who waits for the collector's answer to a held action.
    held_waits: HashMap<(String, String), oneshot::Sender<Result<(), String>>>,
}

/// `new - last` for one counter, or `new` when the counter went down (a
/// restarted collector).
fn delta(new: u64, last: u64, restarted: bool) -> u64 {
    if restarted {
        new
    } else {
        new.saturating_sub(last)
    }
}

impl WorkspaceCore {
    /// Folds a host's cumulative counters into its deltas. The first
    /// report after a hub start is the baseline only (it would count the
    /// collector's whole run); a decrease means the collector restarted
    /// and its counters are the delta.
    fn take_cost(&mut self, host: &str, cost: &Cost) {
        let Some(last) = self.cost_last.insert(host.to_owned(), cost.clone()) else {
            return;
        };
        let restarted = last.since != cost.since
            || cost.passes < last.passes
            || cost.git_calls < last.git_calls
            || cost.cpu_ms < last.cpu_ms;
        let d = |new: u64, old: u64| delta(new, old, restarted);
        let acc = self.cost_acc.entry(host.to_owned()).or_default();
        acc.cpu_ms += d(cost.cpu_ms, last.cpu_ms);
        acc.git_cpu_ms += d(cost.git_cpu_ms, last.git_cpu_ms);
        acc.git_calls += d(cost.git_calls, last.git_calls);
        acc.git_wall_ms += d(cost.git_wall_ms, last.git_wall_ms);
        acc.io_read += d(cost.io_read, last.io_read);
        acc.io_write += d(cost.io_write, last.io_write);
        acc.passes += d(cost.passes, last.passes);
        acc.snapshots += d(cost.snapshots, last.snapshots);
        acc.pushes += d(cost.pushes, last.pushes);
        acc.fetches += d(cost.fetches, last.fetches);
        acc.push_ms += d(cost.push_ms, last.push_ms);
        acc.fetch_ms += d(cost.fetch_ms, last.fetch_ms);
        acc.failures += d(cost.failures, last.failures);
        acc.max_rss_kb = acc.max_rss_kb.max(cost.max_rss_kb);
        acc.rss_kb = acc.rss_kb.max(cost.rss_kb);
        acc.watches = cost.watches;
    }
}

/// A session to start, with the directory already resolved from a known
/// workspace and project.
#[derive(Debug, Clone)]
pub struct LaunchReq {
    pub host: String,
    pub workspace: String,
    pub project: Option<String>,
    pub cwd: String,
    pub prompt: String,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub effort: Option<String>,
    pub resume: Option<String>,
    /// The session `resume` names, as it is now: a new start with
    /// something changed keeps the rest of it.
    pub resumed: Option<Box<Session>>,
    /// It may still be open: stopped first, then started again.
    pub restart: bool,
    pub issue: Option<LaunchIssue>,
    /// A private chat (`CCDASH_PRIVATE` in its environment).
    pub private: bool,
}

/// The open issue a session is started for.
#[derive(Debug, Clone)]
pub struct LaunchIssue {
    pub slug: String,
    pub title: String,
}

/// Room for an issue's title in a claim's `what`.
const MAX_CLAIM_TITLE: usize = 150;

/// A launch and what the hub needs to finish it.
struct Slot {
    launch: Launch,
    cwd: String,
    /// What the session claims when it reports.
    issue: Option<LaunchIssue>,
    /// The id `claude --bg` printed, until the session shows up.
    short: Option<String>,
    /// The sleeping session this launch wakes: a failure lands on it.
    wakes: Option<String>,
    /// The session it continues is stopped first.
    restart: Option<restarts::Restart>,
    /// What the chat of the session it continues is told, until it is.
    seam: Option<restarts::Seam>,
}

/// What answering an open ask needs and the session doesn't show.
struct Pending {
    host: String,
    session: String,
    /// The ask's own secret: each device's button key is made from it
    /// (`push::act_key`), and it never leaves the hub.
    key: String,
    input: Value,
    updates: Vec<Value>,
}

struct Link {
    conn: u64,
    /// Where the collector connects from, for `here`.
    addr: Option<IpAddr>,
    tx: mpsc::Sender<ToCollector>,
}

/// Notification candidates for the notifier task.
pub struct Notes {
    pub composer: Composer,
    /// How long a note waits; shared with the task that publishes them.
    pub delays: crate::notify::Delays,
    pub tx: watch::Sender<Vec<Note>>,
}

/// A power action a host is carrying out for the panel.
struct PowerWait {
    id: String,
    action: PowerAction,
    reply: oneshot::Sender<Result<HostStatus, String>>,
}

struct Core {
    host: String,
    /// Where the web UI lives, told to collectors for the links they open.
    public_url: String,
    workspaces: Workspaces,
    /// One reducer per collector host.
    states: HashMap<String, State>,
    links: HashMap<String, Link>,
    /// Every host seen, with its link status.
    hosts: BTreeMap<String, HostStatus>,
    /// The prompts being written in the panel, by key (see `drafts`).
    drafts: BTreeMap<String, Draft>,
    /// Edits the owner cancelled: what their editor still reports is dropped.
    cancelled_edits: HashSet<String>,
    /// `(host, pid)` of Claude processes connected through `ccdash channel`.
    channels: HashSet<(String, u32)>,
    store: Store,
    reader: Option<Connection>,
    /// What each host's collector last got of each of its sessions.
    published: HashMap<(String, String), Session>,
    /// What the panel last got of each session id (see `preferred`).
    shown: HashMap<String, Session>,
    /// The last sync status of each host's collector.
    sync: HashMap<String, SyncStatus>,
    /// Open asks by id.
    pending: HashMap<String, Pending>,
    /// Sessions whose prompt hook still has to acknowledge delivered messages.
    acks: HashSet<String>,
    updates: broadcast::Sender<Update>,
    notes: Option<Notes>,
    /// The shared settings as last read (`apply_settings`): what the core
    /// itself acts on is asked here, at the scope it is about.
    settings: Arc<Effective>,
    /// The private projects the settings mark, shared with the API.
    private: watch::Sender<Private>,
    /// The machines whose desktop leaves private projects out.
    desktops: Vec<String>,
    /// Whether the pictures Claude looks at are kept, and the workspaces
    /// and projects that say otherwise (`ToCollector::KeepPictures`).
    pictures: (bool, Vec<(String, Option<String>, bool)>),
    /// The private chats running, in memory (see `chats`).
    chats: chats::Chats,
    /// Every private chat seen since the start, shared with the sync.
    chat_ids: watch::Sender<HashSet<String>>,
    /// Private chats already ended and purged.
    chats_ended: HashSet<String>,
    chat_ended: broadcast::Sender<String>,
    /// `store.tool_output_bytes`, handed to every host's reducer.
    tool_output_bytes: usize,
    /// For tasks that finish a knowledge call and report back.
    cmds: mpsc::Sender<Cmd>,
    /// Sessions the panel asked to start, by launch id.
    launches: HashMap<String, Slot>,
    /// The machine each session was last opened on, as the store or the
    /// machines' reports say; a few dozen bytes for each one seen since
    /// the hub started.
    on: HashMap<String, String>,
    /// Who waits for a session's host to report its stop.
    stops: HashMap<String, Vec<oneshot::Sender<Result<Session, String>>>>,
    /// Why the project a session asked for at its start was refused, until
    /// its startup context tells Claude.
    refused_projects: HashMap<String, String>,
    /// How many notes of a session, by its id, waited for the hub and could
    /// not land: it hears of them with its next prompt.
    lost_notes: HashMap<String, u32>,
    /// The project directories each host reported.
    dirs: HashMap<String, Dirs>,
    /// What sessions asked the owner about a project and wait for, by
    /// request id (see `project_requests`).
    requests: HashMap<String, project_requests::Held>,
    /// The projects sessions added by themselves of late, for the owner's
    /// notification.
    added: Vec<project_requests::Added>,
    /// The worktrees each machine last reported, and when; kept while it
    /// is offline, gone with a hub restart until it reports again.
    worktrees: HashMap<String, (i64, Vec<Worktree>)>,
    /// The panel's asks about worktrees that wait for a machine's answer,
    /// by ask id: the machine asked and where the answer goes.
    worktree_waits: HashMap<String, (String, oneshot::Sender<Result<WorktreeReply, String>>)>,
    next_worktree_ask: u64,
    /// Machines that adopt a unit as soon as they report it waiting for
    /// that: a renamed project's new unit, seeded by another machine.
    adopt_wanted: HashSet<(String, String)>,
    /// Project asks waiting for their machine's answer, by id.
    project_waits: HashMap<String, (String, oneshot::Sender<Result<ProjectReply, String>>)>,
    next_project_ask: u64,
    /// Asks for a directory's names that wait for their machine, by id.
    path_waits: HashMap<String, (String, oneshot::Sender<PathAnswer>)>,
    next_path_ask: u64,
    /// Asks about a workspace's directory that wait for their machine, by id.
    directory_waits: HashMap<String, (String, oneshot::Sender<DirectoryAnswer>)>,
    next_directory_ask: u64,
    /// The shells each machine last reported; kept while it is offline
    /// (they run on), gone with a hub restart until it reports again.
    terminals: HashMap<String, Vec<Shell>>,
    /// Asks about shells that wait for a machine's answer, by ask id: the
    /// machine asked and where the answer goes.
    terminal_waits: HashMap<String, (String, oneshot::Sender<Result<(), String>>)>,
    next_terminal_ask: u64,
    /// The skills each host reported.
    skills: HashMap<String, Vec<crate::model::Skill>>,
    /// The models each host's Claude Code can run a session on.
    models: HashMap<String, Vec<crate::model::HostModel>>,
    /// The parts that came so far of what a host found of the harness,
    /// until its report is whole.
    found_parts: HashMap<String, harness_changes::FoundParts>,
    /// The task that keeps the whole reports, once there was one.
    found_keeper: Option<harness_changes::FoundKeeper>,
    /// The task that answers the machines about the harness, once there
    /// was something to do.
    harness_keeper: Option<harness_machines::Keeper>,
    /// The drafts of sessions and machines that wait for the owner.
    proposed: Vec<crate::harness::machines::Proposed>,
    /// The workspace sync, when it is on.
    workspace: Option<WorkspaceCore>,
    /// The hub's own machine.
    hub: HubStatus,
    /// `[wake] via`: where magic packets go for hosts on other networks.
    wake_via: BTreeMap<String, String>,
    /// The power action each host is carrying out, and who waits for it.
    power_waits: HashMap<String, PowerWait>,
    next_power: u64,
    /// Transcriptions asked of a machine, by id: the machine, and who waits.
    transcribe_waits: HashMap<String, (String, oneshot::Sender<Result<String, String>>)>,
    next_transcribe: u64,
}

/// What a machine says of a workspace's directory it was asked about, or
/// made; or why not.
pub type DirectoryAnswer = Result<DirectoryReply, String>;

/// See [`DirectoryAnswer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectoryReply {
    Facts(DirectoryFacts),
    /// What was made, in words.
    Done(String),
}

/// What a machine says of a directory it was asked for: its names, none when
/// there is no such directory, or why it was not read.
pub type PathAnswer = Result<Option<Listed>, String>;

/// Where a project lives (`Hub::project_places`).
#[derive(Debug, Clone, Default)]
pub struct ProjectPlaces {
    /// Its unit in the workspace sync, when the sync is on.
    pub unit: Option<String>,
    /// Every machine that serves its workspace.
    pub hosts: Vec<PlaceHost>,
}

/// A machine of a project's workspace.
#[derive(Debug, Clone)]
pub struct PlaceHost {
    pub host: String,
    pub connected: bool,
    /// Whether its last report had the directory; None without a report
    /// since the hub started.
    pub has_dir: Option<bool>,
}

/// The session behind a knowledge call, placed in its workspace.
#[derive(Debug, Clone)]
struct Caller {
    host: String,
    workspace: String,
    project: Option<String>,
    session: Option<String>,
    title: Option<String>,
    cwd: String,
}

impl Caller {
    fn label(&self) -> String {
        self.title
            .clone()
            .or_else(|| self.session.as_ref().map(|s| s.chars().take(8).collect()))
            .unwrap_or_else(|| "another session".into())
    }
}

/// A `claim` call's arguments, as the tool passed them.
struct ClaimSpec<'a> {
    what: &'a str,
    paths: &'a [String],
    until: Option<i64>,
    issue: Option<&'a str>,
}

/// What the core adds to an injection from the live state.
#[derive(Debug, Default)]
struct Around {
    /// Other sessions of the project, one line each (prompts).
    others: Vec<String>,
    /// Live claims covering the file, one line each (edits).
    claimed: Vec<String>,
    /// Whether a starting session is told about worktrees
    /// (`knowledge.worktrees`).
    worktrees: bool,
    /// Whether a starting session is told how to hand commands over: its
    /// machine keeps shells, so the panel has Run.
    shells: bool,
    /// What the session does not see (edits: who else edited the file).
    sight: Sight,
    /// Where ccdash writes instructions and skills on the session's
    /// machine (edits).
    harness: Vec<(String, crate::harness::Scope)>,
}

impl Core {
    fn snapshot(&self, now: i64) -> Snapshot {
        let ids: BTreeSet<&str> = self
            .states
            .values()
            .flat_map(|s| s.sessions().map(|s| s.id.as_str()))
            .collect();
        let mut sessions: Vec<Session> = ids
            .into_iter()
            .filter_map(|id| self.preferred(id).map(|(_, s)| s.clone()))
            .collect();
        sessions.sort_by_key(|s| s.started_at);
        Snapshot {
            host: self.host.clone(),
            now,
            workspaces: self.workspaces.names(),
            workspace_names: self.workspace_names(),
            hosts: self.hosts.values().cloned().collect(),
            sessions,
            rate_limits: self.rate_limits(),
            hub: Some(self.hub.clone()),
            drafts: self.drafts.values().cloned().collect(),
        }
    }

    /// The account's limits as the freshest host reported them.
    fn rate_limits(&self) -> Option<RateLimits> {
        let mut limits = self
            .states
            .values()
            .filter_map(State::rate_limits)
            .max_by_key(|l| l.updated_at)
            .cloned()?;
        let scoped = self
            .states
            .values()
            .filter_map(State::rate_limits)
            .filter(|l| !l.scoped.is_empty())
            .max_by_key(|l| l.scoped.iter().map(|s| s.read_at).max().unwrap_or(0));
        if let Some(scoped) = scoped {
            limits.scoped = scoped.scoped.clone();
        }
        Some(limits)
    }

    /// Finds a session on any host by id, background short id or unique
    /// id prefix; a session handed between hosts is its `preferred` copy.
    fn resolve(&self, key: &str) -> Option<(&str, &Session)> {
        let mut ids: Vec<&str> = self
            .states
            .values()
            .filter_map(|state| state.resolve(key))
            .map(|s| s.id.as_str())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        match ids.as_slice() {
            [id] => self.preferred(id),
            many if many.contains(&key) => self.preferred(key),
            _ => None,
        }
    }

    /// The copy of session `id` that stands for it when several hosts
    /// know it (one ran it, then another resumed it): the one that runs
    /// it, the earliest opened when two do; else an open one, asleep; else
    /// the one that ended last.
    fn preferred(&self, id: &str) -> Option<(&str, &Session)> {
        self.states
            .iter()
            .filter_map(|(host, st)| Some((host.as_str(), st.session(id)?)))
            .max_by_key(|(_, s)| {
                if s.activity == Activity::Gone {
                    (0, s.activity_since)
                } else if s.holds() {
                    (2, -s.opened_at)
                } else {
                    (1, s.opened_at)
                }
            })
    }

    /// Why the caller's session must not take a prompt on `host`: another
    /// host opened it earlier and still has it open. One session runs on
    /// one machine at a time (`h7.md`).
    fn guard(&self, host: &str, who: &Who, now: i64) -> Option<String> {
        let id = who.session.as_deref()?;
        let (other, _) = self.holder(host, id)?;
        let link = format!("{}/sessions/{id}", self.public_url.trim_end_matches('/'));
        Some(if self.links.contains_key(other) {
            format!(
                "This session is open on {other}, and a session runs on one machine at a time. \
                Stop it there or in ccdash ({link}), then send your prompt again."
            )
        } else {
            let since = self.hosts.get(other).map_or(now, |h| h.since);
            format!(
                "This session was open on {other} when {other} went offline {} ago. If it is \
                closed there, Forget it in ccdash ({link}), then send your prompt again.",
                util::age(now - since)
            )
        })
    }

    /// The host (and its copy) that holds session `id` against `host`: it
    /// runs the session ([`Session::holds`]: one asleep lets go of it) and
    /// opened it no later than `host` did.
    fn holder(&self, host: &str, id: &str) -> Option<(&str, &Session)> {
        let opened = self
            .states
            .get(host)
            .and_then(|st| st.session(id))
            .filter(|s| s.holds())
            .map(|s| s.opened_at);
        self.states
            .iter()
            .filter(|(h, _)| h.as_str() != host)
            .filter_map(|(h, st)| Some((h.as_str(), st.session(id)?)))
            .filter(|(_, s)| s.holds())
            .filter(|(_, s)| opened.is_none_or(|o| s.opened_at <= o))
            .min_by_key(|(_, s)| s.opened_at)
    }

    fn sync_hosts(&self) -> Vec<SyncHost> {
        self.hosts
            .values()
            .map(|h| SyncHost {
                host: h.name.clone(),
                connected: h.connected,
                status: self.sync.get(&h.name).cloned(),
            })
            .collect()
    }

    fn sync_resync(&mut self, host: &str) -> Result<(), String> {
        if !self.links.contains_key(host) {
            return Err(format!("{host} is not connected"));
        }
        if !self.sync.contains_key(host) {
            return Err(format!("{host} does not sync (`sync.enable` is off there)"));
        }
        info!("asking {host} to compare everything again");
        self.tell(host, ToCollector::SyncResync);
        Ok(())
    }

    /// Tells the panel about session `id` as `preferred` has it now; a
    /// session no host holds any more is removed.
    fn show(&mut self, id: &str, host: &str) {
        match self.preferred(id).map(|(_, s)| s.clone()) {
            Some(s) => {
                if self.shown.get(id) != Some(&s) {
                    self.shown.insert(id.to_owned(), s.clone());
                    let _ = self.updates.send(Update::Session {
                        session: Box::new(s),
                    });
                }
            }
            None => {
                if self.shown.remove(id).is_some() {
                    let _ = self.updates.send(Update::Removed {
                        host: host.to_owned(),
                        id: id.to_owned(),
                    });
                }
            }
        }
    }

    fn tell(&mut self, host: &str, msg: ToCollector) {
        if let Some(link) = self.links.get(host)
            && link.tx.try_send(msg).is_err()
        {
            warn!("collector {host}: link backed up, dropping a message");
        }
    }

    /// A machine's collector did not understand a message of the hub's:
    /// whoever waits for its answer is told why none comes
    /// ([`unsupported_answer`]), and the log says once what came of it.
    fn unsupported(&mut self, host: String, kind: &str, echo: &serde_json::Map<String, Value>) {
        let theirs = self.hosts.get(&host).and_then(|h| h.protocol);
        let error = protocol::not_supported(
            &format!("the collector on {host}"),
            theirs.unwrap_or_default(),
            VERSION,
        );
        let answer = unsupported_answer(host.clone(), kind, echo, error);
        if protocol::first_time(&format!("to {host}: {kind}")) {
            let then = match (&answer, UNAWAITED.contains(&kind)) {
                (Some(_), _) => "what asks for it is told so",
                (None, true) => "it is left out there, and nothing here waits for its answer",
                (None, false) => "nothing here can tell what waits for its answer",
            };
            warn!(
                "collector {host} (protocol {}) does not understand `{kind}` of this hub \
                (protocol {VERSION}): {then}",
                theirs.unwrap_or_default()
            );
        }
        // NOTE: the answer takes the way the collector's own would
        if let Some(answer) = answer
            && self.cmds.try_send(answer).is_err()
        {
            warn!("the hub is backed up: an answer to `{kind}` is dropped");
        }
    }

    /// Keeps why `host`'s collector was turned away at its hello, for the
    /// panel: a machine below what the hub serves is outdated, not off.
    fn collector_refused(&mut self, host: &str, protocol: u32, reason: String) {
        let now = now_ms();
        let status = self
            .hosts
            .entry(host.to_owned())
            .or_insert_with(|| HostStatus {
                name: host.to_owned(),
                connected: false,
                since: now,
                rtt_ms: None,
                palette: None,
                machine: None,
                power: None,
                wake: None,
                features: HostFeatures::default(),
                place: Place::default(),
                protocol: None,
                refused: None,
                unknown_keys: Vec::new(),
            });
        // NOTE: it asks again every half minute: the same refusal is no news
        if status
            .refused
            .as_ref()
            .is_some_and(|r| r.protocol == protocol && r.reason == reason)
        {
            return;
        }
        // NOTE: it said hello, so it is neither asleep nor waking
        status.power = None;
        status.protocol = Some(protocol);
        status.refused = Some(Refused {
            at: now,
            protocol,
            reason,
        });
        self.save_host(host);
        self.hosts_changed();
    }

    /// Reads the shared settings anew, for what the hub itself acts on:
    /// what notifies and after how long, when a memory turns stale, whether
    /// a session is told about worktrees. At the start, and whenever one
    /// was changed in the panel.
    fn apply_settings(&mut self) {
        let Some(conn) = &self.reader else {
            return;
        };
        let settings = match Effective::load(conn) {
            Ok(settings) => Arc::new(settings),
            Err(e) => {
                warn!("the shared settings could not be read: {e:#}");
                return;
            }
        };
        if let Some(notes) = &mut self.notes {
            let everywhere = Scope::everywhere();
            notes.delays.set(
                settings.get("notify.desk_delay_secs", &everywhere),
                settings.get("notify.delay_secs", &everywhere),
                settings.get("notify.focused_delay_secs", &everywhere),
            );
            notes.composer.prefer(settings.clone());
        }
        let private = settings.private();
        let desktops: Vec<String> = settings.get(visibility::DESKTOPS, &Scope::everywhere());
        let pictures = if self.hub.features.attachments {
            (
                settings.get(PICTURES, &Scope::everywhere()),
                settings.places_of(PICTURES),
            )
        } else {
            (false, Vec::new())
        };
        self.settings = settings;
        // NOTE: a kind turned off takes its waiting notes with it
        self.refresh_notes();
        let moved = *self.private.borrow() != private;
        if moved {
            self.private.send_replace(private);
            // NOTE: the collectors' caches never hold a private project's notes
            self.notes_resync(None);
        }
        if moved || self.desktops != desktops {
            self.desktops = desktops;
            let hosts: Vec<String> = self.links.keys().cloned().collect();
            for host in hosts {
                self.tell(&host, self.private_down(&host));
            }
        }
        if self.pictures != pictures {
            self.pictures = pictures;
            let hosts: Vec<String> = self.links.keys().cloned().collect();
            for host in hosts {
                self.tell(&host, self.pictures_down());
            }
        }
    }

    /// What every collector is told of the pictures Claude looks at.
    fn pictures_down(&self) -> ToCollector {
        ToCollector::KeepPictures {
            on: self.pictures.0,
            places: self.pictures.1.clone(),
        }
    }

    /// Keeps `event` where the rest of its session's chat is.
    fn chat_event(&mut self, host: &str, event: StoreMsg) {
        let private = chats::session_of(&event)
            .filter(|id| self.chat_ids.borrow().contains(*id))
            .map(str::to_owned);
        match private {
            // NOTE: one that ended meanwhile gets no new memory
            Some(id) if self.chats.get(&id).is_none() => {}
            Some(id) => self.chats.write(&id, host, vec![event]),
            None => self.store.send(host, event),
        }
    }

    /// Stores `msg` unless it is a private chat's: then only its numbers.
    fn keep_store(&self, host: &str, msg: StoreMsg) {
        let private = chats::session_of(&msg).is_some_and(|id| self.chat_ids.borrow().contains(id));
        if !private {
            self.store.send(host, msg);
        } else if let Some(numbers) = chats::on_disk(&msg) {
            self.store.send(host, numbers);
        }
    }

    /// Whether `c` is a private chat.
    fn is_chat(&self, c: &Caller) -> bool {
        c.session
            .as_ref()
            .is_some_and(|s| self.chat_ids.borrow().contains(s))
    }

    /// What `host`'s collector is told of private projects: which they
    /// are, and whether its desktop leaves them out.
    fn private_down(&self, host: &str) -> ToCollector {
        ToCollector::Private {
            projects: self.private.borrow().pairs(),
            hidden: self.desktops.iter().any(|d| d == host),
        }
    }

    /// What `c` does not see.
    fn sight_of(&self, c: &Caller) -> Sight {
        Viewer::session(&c.workspace, c.project.as_deref()).sight(&self.private.borrow())
    }
}

/// `"title" on host (id prefix)`, how injections name a session.
fn session_ref(s: &Session, host: &str) -> String {
    let label = s
        .title
        .clone()
        .or_else(|| s.name.clone())
        .unwrap_or_else(|| s.id.chars().take(8).collect());
    format!(
        "\"{label}\" on {host} ({})",
        s.id.chars().take(8).collect::<String>()
    )
}

#[cfg(test)]
pub(super) mod tests;

#[cfg(test)]
mod project_tests;

#[cfg(test)]
mod place_tests;

#[cfg(test)]
mod completion_tests;

#[cfg(test)]
mod restart_tests;
