//! Messages between a collector and the hub over the `/collect` WebSocket:
//! JSON text frames, one message each. The collector opens with `Hello`,
//! the hub answers with `Welcome`.
//!
//! The two sides need not be the same build. Each names its number
//! ([`VERSION`]); the hub serves a collector from [`MIN_COLLECTOR`] on, a
//! collector works with a hub from [`MIN_HUB`] on. What one side does not
//! understand of the other it skips ([`decode`]): an unknown field is
//! ignored, a message of an unknown type or shape is logged once and left
//! out, and a request among them is answered as not supported
//! (`ToHub::Unsupported`, an `Err` for a `Call`). The messages of earlier
//! numbers are kept in `protocol/fixtures`, and the tests read them with
//! this build's types.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Mutex, PoisonError},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[cfg(test)]
use crate::state::Window;
use crate::{
    actions,
    ask::Answer,
    completion::Listed,
    harness::{Body, FoundPart, Gone, On, Proposal, Wanted},
    knowledge::{Hit, Note, NoteOp, NoteView, Query, Upsert, Written},
    machine::{MachineReport, PowerAction},
    model::{
        AskKind, Claim, HostFeatures, HostModel, Kind, Palette, ProjectAsk, RateLimits,
        ScopedLimit, Session, Skill, Update,
    },
    state::{AgentEntry, NiriEvent, ProcPoll},
    sync::{Keep, SyncStatus},
    terminal::{Shell, TerminalAsk},
    wire::Envelope,
    workspace::{
        HeldAction, Place, SeenUnit, UnitStatus, WorkspaceConfig, WorkspaceSetup, WorkspaceStatus,
    },
    worktrees::{Worktree, WorktreeAsk, changes::Changes},
};

/// The number of the protocol this build speaks. Raised with every change
/// to what crosses the link, which by itself moves no machine: the other
/// side skips what it does not know. A change an older peer cannot live
/// with raises [`MIN_COLLECTOR`] or [`MIN_HUB`] as well.
///
/// 30: a session asks the owner for a project (`Call::ProjectRequest`, its
/// `Reply::Said`), and the hub's own prompt on a session
/// (`AskKind::Project`), which a collector below 30 is not sent.
/// 31: what lies on a machine's disk of the files Claude Code reads, the
/// `CLAUDE.md` files, the rules and the skills, with their contents
/// (`HarnessFound` up).
/// 32: the models a machine's Claude Code can run a session on (`Models`
/// up).
/// 29: hub and collector of different numbers work together (the two
/// minimums; `Unsupported` up, a `Call` the hub does not know answered
/// with an `Err`), and the keys of its configuration file a collector does
/// not know (`Hello.unknown_keys`).
/// 24: shells on the machines (`Terminal` down; `Terminals` and
/// `TerminalAnswer` up; the bytes on a socket of their own, see
/// `crate::terminal`).
/// 25: a worktree's changes tried in its base checkout (`WorktreeAsk::Try`
/// and `::Back` down, `tried` on a `Worktree`), and its changed files
/// without the diff (`WorktreeAsk::Summary`).
/// 26: private projects (`Private` down) and private chats (`private` on
/// envelopes and launches; `Purge` down).
/// 27: a project's directory made, looked at and deleted for the panel
/// (`ProjectAsk` down, `ProjectAnswer` up).
/// 28: a project's directory renamed (`ProjectOp::Rename`).
/// 23: a worktree's removal travels (`UnitState::Removed` and `::Kept` in
/// `Workspace`, `WorkspaceSetup.removed`).
/// 22: worktrees as units of the workspace sync (`UnitKind::Worktree` in
/// `WorkspaceSetup`, `WorkspaceUnits` and `Workspace`).
/// 21: what a worktree holds and its removal, asked from the panel
/// (`WorktreeAsk` down, `WorktreeAnswer` up).
/// 20: the worktrees of a machine's repositories (`Worktrees` up).
/// 19: where a machine keeps its workspaces (`place` on `Hello`: its home
/// and its workspace root); the welcome's `workspaces` are that machine's
/// own directories.
/// 18: recordings put into words on a machine (`Transcribe` down,
/// `Transcribed` up).
/// 17: the effort a session starts on (`Launch.effort`).
/// 16: what a collector does (`Hello.features`, replacing `Hello.edit`).
/// 15: drafts opened in an editor on a machine (`Hello.edit`, `Edit` and
/// `EditCancel` down, `Edited` up).
/// 13: the machine's report (`Machine` up) and its power from the panel
/// (`Power` down, `PowerDone` up).
/// 12: the desktop's colours (`Palette` up).
/// 9: the sync's cost and coverage (`WorkspaceStatus.cost`,
/// `SeenUnit.excluded`/`.unsyncable`) and held actions acknowledged
/// (`WorkspaceHeldDone` up).
/// 8: the workspace on the hub (`WorkspaceUnits`, `Workspace`,
/// `WorkspaceResolved` up; `WorkspaceSetup`, `WorkspaceChanged`,
/// `WorkspaceResync`, `WorkspaceResolve`, `WorkspaceHeld`,
/// `WorkspaceAdopt` down).
/// 7: conflicts resolved from the panel (`SyncResolve` down,
/// `SyncResolved` up).
/// 6: Claude Code's state on the hub (`Sync` up, `SyncChanged` and
/// `SyncResync` down) and the one-machine guard (`Call::Guard`).
/// 5: `Dirs`, the project directories under each workspace on the
/// collector's machine (where sessions can start).
/// 4: sessions started, stopped and opened from the panel (`Launch`,
/// `Stop`, `Open` down; `Launched`, `Stopped` up), `branch` and `launched`
/// on sessions, `branch` on agents entries and envelopes, `launch` on
/// envelopes.
/// 33: the pictures a session's tools gave Claude, kept for its chat
/// (`KeepPictures` down; the files themselves go over HTTP).
/// 34: a session asks for a project nothing has yet (`ProjectAsk::Create`
/// on the hub's prompt; a collector below it is sent the session without,
/// [`reads_ask`]).
///
/// 35: the hub's instructions and skills written on the machines
/// (`HarnessWanted` and `HarnessFiles` down; `HarnessNeed`, `HarnessOn`
/// and `HarnessChanged` up), and proposed by a session
/// (`Call::HarnessPropose`).
///
/// 36: a directory of a machine read for a path being typed in the panel
/// (`PathAsk` down, `PathAnswer` up).
///
/// 37: a session restarted with something changed, on its machine or on
/// another ([`RESTARTS`]): `Launch` without a prompt and with a `name`;
/// `Settle` and `Left` down, `Settled` up.
///
/// 38: a workspace's directory looked at or made for the panel
/// (`DirectoryAsk` down, `DirectoryAnswer` up; [`DIRECTORY_ASKS`]). The
/// welcome may come again on a link that is up: the workspaces changed. A
/// workspace's directory says where it leads (`WorkspaceDir::real`).
///
/// 39: a directory that is a git repository says which one it is
/// (`DirectoryFacts::repo`).
///
/// 40: a hook says which session's command started its process
/// (`Envelope::started_by`); a session's subagents say which one started
/// them, when they were done and with what (`Subagent`).
///
/// 41: a hit of a search says which of the words the note does not have
/// (`Hit::missing`).
///
/// 42: a worktree's directory opened in the file manager of its machine
/// (`WorktreeAsk::Show`, `HostFeatures::folder`).
///
/// 43: one file of a worktree read whole, and shown in the file manager
/// (`WorktreeAsk::File` and `ShowFile`, `HostFeatures::worktree_files`).
///
/// 44: a shell says whether a command runs in it or since when it is idle,
/// and after how long idle it is ended (`Shell::doing`, `::timeout_mins`;
/// `TerminalAsk::Timeout` and `::Expire`).
///
/// 45: several browsers on one shell, which has the size of the one it is
/// used from (`TerminalAsk::Attach::take`, `terminal::Seat`,
/// `Control::Take`, `Size` and `Viewers`); a shell started with a timeout
/// of its own (`TerminalAsk::Open::timeout_mins`).
pub const VERSION: u32 = 45;

/// What a session ran on, as `claude` takes it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Was {
    #[serde(default)]
    pub model: Option<String>,
    /// One of `actions::EFFORTS`.
    #[serde(default)]
    pub effort: Option<String>,
}

impl From<&Session> for Was {
    fn from(s: &Session) -> Self {
        Self {
            model: s.model_id.clone().filter(|m| actions::valid_model(m)),
            effort: s
                .effort
                .clone()
                .filter(|e| actions::EFFORTS.contains(&e.as_str())),
        }
    }
}

/// Collectors from this number on restart a session: they start one
/// without a prompt, keep its title and take their own older job of it
/// away, so it goes on under its id.
pub const RESTARTS: u32 = 37;

/// Collectors from this number on look at a directory and make one.
pub const DIRECTORY_ASKS: u32 = 38;

/// The lowest number of a collector the hub serves; one below it is turned
/// away at its hello, and its machine shows as outdated. Raising it is a
/// roll-out of every machine below the new value.
///
/// 29: a collector before it takes no welcome but one of its own number,
/// and drops the link at a message it does not know.
pub const MIN_COLLECTOR: u32 = 29;

/// The lowest number of a hub a collector works with. Raising it means
/// the hub is rolled out before any collector.
///
/// 29: a hub before it refuses every collector but one of its own number.
pub const MIN_HUB: u32 = 29;

/// Why a hub of number `hub`, serving collectors from `min` on, turns a
/// collector of number `theirs` away; none when it serves it. A collector
/// ahead of the hub is served: whether the hub is new enough is for the
/// collector to say ([`hub_refused`]).
///
/// # Examples
///
/// ```ignore
/// assert_eq!(collector_refused(30, 29, 29), None);
/// assert!(collector_refused(30, 29, 28).is_some());
/// ```
// NOTE: "the hub speaks protocol N" is what the Windows tray reads its release's number from
pub fn collector_refused(hub: u32, min: u32, theirs: u32) -> Option<String> {
    (theirs < min).then(|| {
        format!(
            "the hub speaks protocol {hub} and serves collectors from protocol {min} on, \
            not {theirs}: update ccdash on this machine"
        )
    })
}

/// Why a collector that works with hubs from `min` on leaves a hub of
/// number `theirs`; none when it stays.
pub fn hub_refused(min: u32, theirs: u32) -> Option<String> {
    (theirs < min).then(|| {
        format!(
            "the hub speaks protocol {theirs}, this collector works with {min} and later: \
            update the hub"
        )
    })
}

/// A frame of the link as its receiver takes it.
#[derive(Debug)]
pub enum Frame<T> {
    /// A message this build understands.
    Known(T),
    /// One it does not: left out, never a reason to end the link.
    Unknown(Unknown),
}

/// A frame this build does not understand: a newer peer's message type, a
/// known one in a shape or with a value this build has no name for, or no
/// message at all.
#[derive(Debug, Clone, PartialEq)]
pub struct Unknown {
    /// The frame's `type`; `?` when it names none.
    pub kind: String,
    /// The frame's short top-level values (numbers, booleans, strings up
    /// to [`ECHO_MAX`] bytes): what names a request, so whoever waits for
    /// its answer can be told.
    pub echo: Map<String, Value>,
    /// What the decoder said.
    pub why: String,
}

/// The longest string of a frame that [`Unknown::echo`] keeps.
pub const ECHO_MAX: usize = 256;

mod decode;

pub use self::decode::{ECHO_VALUES, Wire, decode, echo_in};

/// Whether `what` comes up for the first time since this process started:
/// a peer's message this build does not understand is logged once per
/// peer and type, not once per message.
pub fn first_time(what: &str) -> bool {
    /// More kinds than any honest peer has; past it nothing new is logged.
    const MOST: usize = 512;
    static SEEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    seen.len() < MOST && seen.insert(what.to_owned())
}

/// What whoever asked is told when the other end does not know a request
/// or a call: `by` is that end ("the hub", "the collector on navi") with
/// its protocol number `theirs`, `asker` the number of the end that asked.
/// The older of the two is the one to update; it is the other end unless
/// that one is ahead and has dropped what was asked.
///
/// # Examples
///
/// ```ignore
/// assert_eq!(
///     not_supported("the hub", 29, 30),
///     "not supported by this version of the hub (protocol 29, asked with protocol 30): \
///     update ccdash there"
/// );
/// ```
pub fn not_supported(by: &str, theirs: u32, asker: u32) -> String {
    let fix = if theirs < asker {
        "update ccdash there"
    } else {
        "it no longer knows this, so the side that asked is the one to update"
    };
    format!(
        "not supported by this version of {by} (protocol {theirs}, asked with protocol {asker}): \
        {fix}"
    )
}

/// Collector → hub.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToHub {
    /// First message on a link.
    Hello {
        v: u32,
        host: String,
        /// Window `app_id`s that count as terminals on this host.
        terminals: Vec<String>,
        /// What this collector does besides reporting.
        #[serde(default)]
        features: HostFeatures,
        /// Where this machine keeps its workspaces: the hub's `~/…` and
        /// relative entries are directories under these.
        #[serde(default)]
        place: Place,
        /// The keys of its configuration file this collector does not
        /// know, and so ignores (`http.lisen`): shown on its machine's page.
        #[serde(default)]
        unknown_keys: Vec<String>,
    },
    /// A hook or statusline payload, as `ccdash emit` sent it.
    Envelope {
        envelope: Envelope,
    },
    /// One `claude agents --json` poll; `dead` lists the pids of this
    /// host's known sessions that no longer exist.
    Agents {
        list: Vec<AgentEntry>,
        at: i64,
        dead: Vec<u32>,
    },
    Niri {
        event: NiriEvent,
    },
    Procs {
        polls: Vec<ProcPoll>,
        at: i64,
    },
    Usage {
        limits: Vec<ScopedLimit>,
        at: i64,
    },
    Telemetry {
        records: Vec<TelemetryRecord>,
    },
    /// A `ccdash channel` of the Claude process `pid` connected or left.
    ChannelOpen {
        pid: u32,
    },
    ChannelClosed {
        pid: u32,
    },
    /// `ccdash ask` holds a prompt open; the collector picked `id`.
    Ask {
        id: String,
        envelope: Envelope,
    },
    /// The hook holding ask `id` went away.
    AskGone {
        id: String,
    },
    /// A request from the collector's local API, answered by `Result`.
    Call {
        id: u64,
        call: Call,
    },
    /// A write made while the hub was unreachable, replayed from the
    /// outbox; carried out without an answer. `at` is when it was made.
    Queued {
        call: Call,
        at: i64,
    },
    /// The UserPromptSubmit hook of `session` took the context the hub
    /// sent, so the messages delivered in it were read.
    Injected {
        session: String,
    },
    /// What `claude --bg` made of launch `launch`: the id it printed, or
    /// why it failed.
    Launched {
        launch: String,
        #[serde(default)]
        session: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    /// Answers `Settle` `launch`: the units of the workspace sync that
    /// were still not in step here when the wait was over.
    Settled {
        launch: String,
        #[serde(default)]
        behind: Vec<String>,
    },
    /// The editor opened by `Edit` `id` closed: with the file's text, or
    /// with why there is none (cancelled, failed). Durable: the text must
    /// not be lost to a link that is down when the editor closes.
    Edited {
        id: String,
        key: String,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    /// Stopping `session` went through (`claude stop` or SIGTERM), or not.
    Stopped {
        session: String,
        #[serde(default)]
        error: Option<String>,
    },
    /// A tool hook of `session` answered a pending `Interrupt` with a stop;
    /// `at` is the hook payload's time, which ends the turn.
    Interrupted {
        session: String,
        at: i64,
    },
    /// Workspace name → the directories directly under it on this machine;
    /// a workspace whose directory is missing here is left out. Sent after
    /// each welcome and when it changes.
    Dirs {
        dirs: BTreeMap<String, Vec<String>>,
    },
    /// The linked git worktrees of the repositories under this machine's
    /// workspaces. Sent after each welcome and when they change.
    Worktrees {
        worktrees: Vec<Worktree>,
    },
    /// The skills and commands Claude Code loads on this host: the user's,
    /// the plugins', each workspace's. Sent after each welcome and when
    /// they change.
    Skills {
        skills: Vec<Skill>,
    },
    /// The models this host's Claude Code can run a session on, once it
    /// said so. Sent after each welcome and when they change.
    Models {
        models: Vec<HostModel>,
    },
    /// The `CLAUDE.md` files, the rules and the skills on this machine's
    /// disk where Claude Code reads them, with their contents: the whole
    /// of what the machine found, in the place of what it said before.
    /// Sent after each welcome and when it changed, in as many parts as
    /// keep each within a frame of the link: the parts of one report name
    /// the same `walk` and are counted from 0, the last one says so. The
    /// hub takes a report once its last part came and none was missing. A
    /// part with more items than a report has, or an item with far more
    /// files than a version, is not read at all ([`Wire::bounded`]).
    HarnessFound(FoundPart),
    /// Asks for the files of a version `HarnessWanted` named; answered
    /// with `HarnessFiles`.
    HarnessNeed {
        id: i64,
        version: u32,
    },
    /// How every entry the machine was told of stands on its disk, in the
    /// place of what it said before. Sent once the machine has gone
    /// through what is wanted, and when it changed.
    HarnessOn {
        entries: Vec<On>,
    },
    /// What a machine has in the place of files ccdash wrote there and
    /// somebody changed: the hub makes a draft of it.
    HarnessChanged(Body),
    /// The colours of this machine's desktop, if it has any. Sent after
    /// each welcome and when the wallpaper changes them.
    Palette {
        palette: Option<Palette>,
    },
    /// How this machine's copy of Claude Code's state stands.
    Sync {
        status: SyncStatus,
    },
    /// What came of `SyncResolve` for conflict `id`; after "use the copy",
    /// where the replaced version now is.
    SyncResolved {
        id: i64,
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        copy: Option<String>,
    },
    /// The directories at unit depth (and nested repositories) on this
    /// host, with their size: the hub's list of what exists where.
    WorkspaceUnits {
        units: Vec<SeenUnit>,
    },
    /// How the workspace stands here: the units that changed since the
    /// last report, or every unit (`full`).
    Workspace {
        status: WorkspaceStatus,
        units: Vec<UnitStatus>,
        full: bool,
    },
    /// What came of `WorkspaceResolve` for conflict `id`.
    WorkspaceResolved {
        id: i64,
        #[serde(default)]
        error: Option<String>,
    },
    /// Whether `WorkspaceHeld` for `unit` was taken (it runs between
    /// passes), or why not.
    WorkspaceHeldDone {
        unit: String,
        #[serde(default)]
        commit: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    /// The collector's starting configuration, offered when the hub sent
    /// a setup without one (version 0); the hub keeps the first it gets.
    WorkspaceConfig {
        config: WorkspaceConfig,
    },
    /// How this machine is doing: after each welcome, every half minute
    /// and right after a resume.
    Machine {
        report: Box<MachineReport>,
    },
    /// What came of `Power` `id`: done (a suspend: on its way to sleep,
    /// sent before the freeze), or why not.
    PowerDone {
        id: String,
        #[serde(default)]
        error: Option<String>,
    },
    /// What came of `Transcribe` `id`: the words, or why not.
    Transcribed {
        id: String,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    /// What came of `ProjectAsk` `id`: what the directory holds, or what
    /// was done to it, or why not.
    ProjectAnswer {
        id: String,
        #[serde(default)]
        facts: Option<crate::projects::ProjectFacts>,
        #[serde(default)]
        done: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    /// What came of `PathAsk` `id`: what the directory holds, or why it
    /// was not read; neither when there is no such directory.
    PathAnswer {
        id: String,
        #[serde(default)]
        listed: Option<Listed>,
        #[serde(default)]
        error: Option<String>,
    },
    /// What came of `DirectoryAsk` `id`: what is there, or what was made,
    /// or why not.
    DirectoryAnswer {
        id: String,
        #[serde(default)]
        facts: Option<crate::directory::DirectoryFacts>,
        #[serde(default)]
        done: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    /// What came of `WorktreeAsk` `id`: the worktree's changes, or what
    /// was done to it, or why not.
    WorktreeAnswer {
        id: String,
        #[serde(default)]
        changes: Option<Box<Changes>>,
        #[serde(default)]
        done: Option<String>,
        #[serde(default)]
        error: Option<String>,
    },
    /// The shells tmux keeps on this machine, whenever that changed.
    Terminals {
        shells: Vec<Shell>,
    },
    /// What came of `Terminal` `ask`: done, or why not. A shell that was
    /// opened or attached answers by dialling its socket instead; only its
    /// failure comes here.
    TerminalAnswer {
        ask: String,
        #[serde(default)]
        error: Option<String>,
    },
    /// The hub sent a message this collector does not understand (a newer
    /// hub's): its `type` and its short top-level values
    /// ([`Unknown::echo`]). The hub tells whoever waits for an answer.
    Unsupported {
        kind: String,
        #[serde(default)]
        echo: Map<String, Value>,
    },
}

impl ToHub {
    /// Kept in the on-disk queue while the hub is unreachable; polls are
    /// not, the next one replaces them.
    pub fn durable(&self) -> bool {
        // NOTE: a private chat's hooks never wait on disk: lost when the hub is away
        if let Self::Envelope { envelope } = self
            && envelope.private
        {
            return false;
        }
        matches!(
            self,
            Self::Envelope { .. }
                | Self::Telemetry { .. }
                | Self::Queued { .. }
                | Self::Interrupted { .. }
                | Self::Edited { text: Some(_), .. }
        )
    }
}

/// Who makes a knowledge call: enough for the hub to find the session and
/// its workspace. Hooks know the session id and cwd; the channel's MCP
/// server knows its parent pid and the project directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Who {
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub cwd: Option<String>,
}

/// What a hook wants injected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Injection {
    /// Open issues, relevant memories, documents and recent progress.
    SessionStart,
    /// Other sessions active in the same project; with `since`, also what
    /// changed in the workspace since then (a session that started while
    /// the hub was unreachable catching up).
    Prompt {
        #[serde(default)]
        since: Option<i64>,
    },
    /// Who else edited `path` lately.
    Edit { path: String },
}

/// A local request that only the hub can carry out.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "snake_case")]
pub enum Call {
    Rename {
        session: String,
        title: String,
    },
    Reply {
        session: String,
        text: String,
    },
    Answer {
        session: String,
        ask: String,
        answer: Answer,
    },
    /// A knowledge write, scoped to the caller's workspace.
    Note {
        who: Who,
        op: NoteOp,
    },
    /// A knowledge read.
    Recall {
        who: Who,
        query: Query,
    },
    /// Context for a hook.
    Inject {
        who: Who,
        what: Injection,
    },
    /// A message to another session of the caller's workspace, handed to
    /// it at its next prompt.
    Tell {
        who: Who,
        to: String,
        text: String,
    },
    /// What the caller is working on; paths are relative to its cwd,
    /// `until` is minutes from now and `issue` the slug of the issue.
    Claim {
        who: Who,
        what: String,
        #[serde(default)]
        paths: Vec<String>,
        #[serde(default)]
        until: Option<i64>,
        #[serde(default)]
        issue: Option<String>,
        /// Pins the session's project first (a session at the workspace root).
        #[serde(default)]
        project: Option<String>,
    },
    /// Drops the caller's claim.
    Release {
        who: Who,
    },
    /// `ccdash import`: notes for the workspace holding `dir`.
    Import {
        dir: String,
        notes: Vec<Upsert>,
    },
    /// Whether the caller's session is open on another machine.
    Guard {
        who: Who,
    },
    /// Asks the owner to add a directory of the workspace as a project, or
    /// to bring a removed one back. Answered when the owner did, or after
    /// [`REQUEST_BUDGET_MS`] with the request still open.
    ProjectRequest {
        who: Who,
        project: String,
        #[serde(default)]
        why: Option<String>,
    },
    /// Proposes an instruction or a skill, or a change to one: a draft
    /// the owner decides on in the panel. Answered with `Reply::Said`.
    HarnessPropose {
        who: Who,
        proposal: Box<Proposal>,
    },
}

/// The number from which a collector reads a prompt the hub itself holds
/// on a session ([`crate::model::AskKind::held_by_hub`]); one below it is
/// sent the session without.
pub const HUB_ASKS: u32 = 30;

/// The number from which a collector reads the hub's prompt for a project
/// that is to be made ([`ProjectAsk::Create`]): a kind an older one has no
/// name for, which would cost it the whole session.
pub const CREATE_ASKS: u32 = 34;

/// Whether a collector that speaks `protocol` can read a prompt of `kind`
/// on a session it is sent; one it cannot is left off that session.
pub fn reads_ask(protocol: u32, kind: &AskKind) -> bool {
    match kind {
        AskKind::Project {
            request: ProjectAsk::Create,
            ..
        } => protocol >= CREATE_ASKS,
        kind if kind.held_by_hub() => protocol >= HUB_ASKS,
        _ => true,
    }
}

/// How long the hub lets a `Call::ProjectRequest` wait for the owner before
/// it answers that the request stays open; whoever waits for the hub waits
/// a little longer.
pub const REQUEST_BUDGET_MS: i64 = 600_000;

/// What a `Call` returns.
// NOTE: adjacently tagged: internally tagged enums cannot hold lists or plain values
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply", content = "data", rename_all = "snake_case")]
pub enum Reply {
    Session(Box<Session>),
    Written(Written),
    Hits(Vec<Hit>),
    Note(Box<NoteView>),
    /// None when there is nothing to inject.
    Context(Option<String>),
    /// The caller's claim after `Claim` or `Release`.
    Claimed(Option<Claim>),
    Imported {
        added: usize,
        updated: usize,
        unchanged: usize,
        /// Notes the hub kept because it changed them after the file.
        #[serde(default)]
        kept: usize,
    },
    Sent,
    /// Why the session must not go on here; none when it may.
    Guard(Option<String>),
    /// What the hub says to the tool that asked, as it is to be read.
    Said(String),
}

/// A workspace's directory on the machine that is told, so collectors can
/// scope offline reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDir {
    /// The workspace's identifier.
    pub name: String,
    pub dir: String,
    /// Where `dir` leads, for one with a symbolic link in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub real: Option<String>,
}

/// One OpenTelemetry metric point or event a collector received.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryRecord {
    pub ts: i64,
    pub session: String,
    pub name: String,
    pub data: Value,
}

/// Hub → collector.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToCollector {
    Welcome {
        v: u32,
        host: String,
        /// Where the web UI lives, for links opened on the collector's host.
        web_url: String,
        /// This machine's directories of the workspaces: its own, and the
        /// paths every machine may have.
        workspaces: Vec<WorkspaceDir>,
    },
    /// Make, look at or delete the directory of the project `name` of
    /// `workspace` on this machine. Answered with `ProjectAnswer`.
    ProjectAsk {
        id: String,
        workspace: String,
        name: String,
        op: crate::projects::ProjectOp,
    },
    /// Read the directory at `dir`, an absolute path, for the names that
    /// hold `name`. Answered with `PathAnswer`.
    PathAsk {
        id: String,
        dir: String,
        name: String,
    },
    /// Look at the directory `dir`, an absolute path, or make it: a
    /// workspace's. Answered with `DirectoryAnswer`.
    DirectoryAsk {
        id: String,
        dir: String,
        op: crate::directory::DirectoryOp,
    },
    /// A private chat ended: the machine deletes what Claude Code and the
    /// collector keep of it.
    Purge {
        session: String,
    },
    /// The private projects `(workspace, project)`, and whether this
    /// machine's desktop leaves them out (its tray, `ccdash status`).
    Private {
        projects: Vec<(String, String)>,
        hidden: bool,
    },
    /// Whether the pictures Claude looks at are kept for the chat
    /// (`attachments.claude_pictures`): `on` where nothing narrower is said,
    /// and the places that say so, `(workspace, project or all of it, on)`.
    KeepPictures {
        on: bool,
        places: Vec<(String, Option<String>, bool)>,
    },
    /// This host's sessions as the hub sees them; replaces the mirror.
    Snapshot {
        sessions: Vec<Session>,
        rate_limits: Option<RateLimits>,
    },
    Update {
        update: Box<Update>,
    },
    /// A message for the session run by `pid`, through its channel.
    Say {
        pid: u32,
        text: String,
    },
    /// The PermissionRequest decision for ask `id`.
    Decision {
        id: String,
        decision: Value,
    },
    /// Ask `id` closed elsewhere; let the hook go.
    AskRelease {
        id: String,
    },
    /// Queue `title` for the session's next prompt.
    Title {
        session: String,
        title: String,
    },
    Result {
        id: u64,
        result: Result<Reply, String>,
    },
    /// The live notes of one workspace, replacing the collector's cache
    /// of it; sent after the welcome and after the nightly pass.
    Notes {
        workspace: String,
        notes: Vec<Note>,
    },
    /// A note changed; one no longer live leaves the cache.
    NoteChanged {
        note: Box<Note>,
    },
    /// Starts a background session in `cwd` with `prompt` (`claude --bg`),
    /// or continues session `resume`; answered by `Launched`. The hooks of
    /// the new session carry `launch` in their envelopes. Without a prompt
    /// (only with `resume`) it starts idle.
    Launch {
        launch: String,
        cwd: String,
        prompt: String,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        permission_mode: Option<String>,
        /// One of `actions::EFFORTS`; the session's own when None.
        #[serde(default)]
        effort: Option<String>,
        #[serde(default)]
        resume: Option<String>,
        /// A private chat: its hooks are told (`CCDASH_PRIVATE`).
        #[serde(default)]
        private: bool,
        /// The title the session goes on under; Claude Code would name it
        /// anew.
        #[serde(default)]
        name: Option<String>,
        /// What `resume` ran on: for what was not picked, where it cannot
        /// go on on the options its job here has saved.
        #[serde(default)]
        was: Was,
    },
    /// A session moves between machines as `launch`: wait until the syncs
    /// of this one (it left here, or is about to start here) are in step,
    /// for a bounded time; answered by `Settled`.
    Settle {
        launch: String,
    },
    /// The session goes on on another machine: this one's job of it goes
    /// from Claude Code's list. Its conversation stays.
    Left {
        session: String,
    },
    /// Stops a running session: `claude stop` for a background one,
    /// SIGTERM to `pid` for an interactive one; answered by `Stopped`.
    Stop {
        session: String,
        pid: Option<u32>,
        kind: Kind,
    },
    /// The owner asked to interrupt the session's turn at `at`: its next
    /// tool hook answers with a stop; answered by `Interrupted`.
    Interrupt {
        session: String,
        at: i64,
    },
    /// Opens draft `key`'s `text` in the machine's editor (`[edit] command`,
    /// a terminal with nvim); answered by `Edited` when the editor closes.
    Edit {
        id: String,
        key: String,
        text: String,
    },
    /// Closes the editor `Edit` `id` opened; its `Edited` is then ignored.
    EditCancel {
        id: String,
    },
    /// Focuses the session's window, or attaches to a background session
    /// (what `ccdash open` does on that host).
    Open {
        session: String,
    },
    /// The hub's copy of Claude Code's state changed; `seq` counts writes.
    SyncChanged {
        seq: u64,
    },
    /// Forget the sync records and compare everything again.
    SyncResync,
    /// Resolve conflict `id`: keep the hub's version of `path` (delete the
    /// copy) or the copy at `copy` (it replaces the hub's).
    SyncResolve {
        id: i64,
        path: String,
        copy: String,
        keep: Keep,
    },
    /// The workspace configuration and the units that travel, after the
    /// welcome and on every change.
    WorkspaceSetup {
        setup: Box<WorkspaceSetup>,
    },
    /// `host` pushed a snapshot of `unit`; `version` counts the unit's
    /// accepted pushes.
    WorkspaceChanged {
        unit: String,
        host: String,
        version: i64,
    },
    /// Fetch and snapshot everything (or one unit) again.
    WorkspaceResync {
        #[serde(default)]
        unit: Option<String>,
    },
    /// Write `blob` over `path` of `unit` (the owner chose a side of
    /// conflict `id`); an empty blob deletes the file. Answered by
    /// `WorkspaceResolved`.
    WorkspaceResolve {
        id: i64,
        unit: String,
        path: String,
        blob: String,
    },
    /// Apply or drop the held snapshot of `unit`; with `commit`, only
    /// that one (the owner chose it in the panel).
    WorkspaceHeld {
        unit: String,
        action: HeldAction,
        #[serde(default)]
        commit: Option<String>,
    },
    /// Take the first snapshot of units that exist here and on the hub
    /// (all of them, or one).
    WorkspaceAdopt {
        #[serde(default)]
        unit: Option<String>,
    },
    /// Suspend this machine or lock its session (`[power]`); answered by
    /// `PowerDone`.
    Power {
        id: String,
        action: PowerAction,
    },
    /// Put what is said in attachment `attachment` (a recording) into
    /// words with `[transcribe] command`; answered by `Transcribed`.
    Transcribe {
        id: String,
        attachment: String,
    },
    /// Asks about the worktree at `path`, one this machine reported:
    /// what it holds, or to remove it. Answered with `WorktreeAnswer`.
    WorktreeAsk {
        id: String,
        path: String,
        what: WorktreeAsk,
    },
    /// Every instruction and skill this machine is to have, and those the
    /// owner removed. Sent after each welcome and when it changed.
    HarnessWanted {
        entries: Vec<Wanted>,
        gone: Vec<Gone>,
    },
    /// The files of a version the machine asked for (`HarnessNeed`).
    HarnessFiles(Body),
    /// Asks for the shell `id`: to start or attach it (the machine then
    /// dials `/collect/terminal/<id>` for its bytes), to end or to name
    /// it. Failures and what needs no socket are answered with
    /// `TerminalAnswer`.
    Terminal {
        ask: String,
        id: String,
        what: TerminalAsk,
    },
}

impl Wire for ToHub {
    fn bounded(kind: &str, text: &str) -> Option<serde_json::Result<Self>> {
        let part = || serde_json::from_str(text).map(Self::HarnessFound);
        (kind == "harness_found").then(part)
    }
}

impl Wire for ToCollector {}

#[cfg(test)]
mod tests;
