//! What the task is told: `Input` (what a collector reports), `Cmd`
//! (everything else), and for each message the hub sends a collector
//! whether something waits for its answer (`UNAWAITED`,
//! `unsupported_answer`).

use std::{collections::HashMap, net::IpAddr};

use anyhow::Result;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use super::{
    Decision, DirectoryAnswer, Dirs, LaunchReq, Located, Opened, Outcome, PathAnswer,
    ProjectPlaces, Waiter, WorkspaceState,
};
use crate::{
    actors::Actor,
    ask::Answer,
    completion::Listed,
    directory::{DirectoryFacts, DirectoryOp},
    harness,
    hub::chats,
    knowledge,
    machine::{MachineReport, PowerAction},
    model::{Draft, HostFeatures, HostStatus, Launch, Message, ScopedLimit, Session, Snapshot},
    projects::{ProjectFacts, ProjectOp, ProjectReply},
    protocol::{Call, TelemetryRecord, ToCollector, Who},
    push::Press,
    state::{AgentEntry, NiriEvent, ProcPoll, StoreMsg},
    sync::{SyncHost, SyncStatus},
    terminal::{Shell, TerminalAsk, hub::HostShells},
    wire::Envelope,
    workspace::{HeldAction, Kept, Place, SeenUnit, UnitStatus, WorkspaceConfig, WorkspaceStatus},
    worktrees::{HostWorktrees, Worktree, WorktreeAsk, WorktreeReply, changes::Changes},
};

/// What a collector reports about its host.
pub enum Input {
    Envelope(Envelope),
    /// The poll and the pids of known sessions that exited.
    Agents(Vec<AgentEntry>, i64, Vec<u32>),
    Niri(NiriEvent),
    Procs(Vec<ProcPoll>, i64),
    Usage(Vec<ScopedLimit>, i64),
    Telemetry(Vec<TelemetryRecord>),
}

pub enum Cmd {
    /// Something a collector reported about `host`.
    Input(String, Input),
    /// Where a caller on `host` stands: its workspace, project and session.
    Locate {
        host: String,
        who: Who,
        reply: oneshot::Sender<Result<Located, String>>,
    },
    /// The session a caller on `host` is, by its pid or its id; none when
    /// that machine has none such now.
    SessionOf {
        host: String,
        who: Who,
        reply: oneshot::Sender<Option<Session>>,
    },
    /// Something for a session's chat that came another way than its hooks
    /// (a file it showed): kept where the rest of the chat is, so a private
    /// one's in memory.
    ChatEvent {
        host: String,
        event: StoreMsg,
    },
    Tick(i64),
    Snapshot(oneshot::Sender<Snapshot>),
    /// Answers once everything the core handed to the store before is
    /// written.
    #[cfg(test)]
    Written(oneshot::Sender<()>),
    Resolve(String, oneshot::Sender<Option<Session>>),
    /// Renames a session; replies with the updated session or why not.
    Rename(String, String, oneshot::Sender<Result<Session, String>>),
    /// Pins a session's project (None: the directory's again).
    SetProject {
        key: String,
        project: Option<String>,
        reply: oneshot::Sender<Result<Session, String>>,
    },
    /// Sends a message to a session through its channel.
    Reply(String, String, oneshot::Sender<Result<Session, String>>),
    /// The owner's message to the session `key` names, for its next prompt.
    Message {
        key: String,
        text: String,
        by: Actor,
        reply: oneshot::Sender<Result<Message, String>>,
    },
    /// The messages waiting for `session` changed.
    Inbox {
        session: String,
        inbox: Vec<Message>,
    },
    /// An injection handed `session` its waiting messages; the hook's
    /// acknowledgement marks them read.
    Delivered {
        session: String,
    },
    /// The prompt hook of `session` on `host` printed the hub's context.
    Injected {
        host: String,
        session: String,
    },
    /// Answers ask `ask` of the session `key` names.
    Answer {
        key: String,
        ask: String,
        answer: Answer,
        reply: oneshot::Sender<Result<Session, String>>,
    },
    /// The owner's answer to a prompt the hub itself holds on a session: a
    /// project request (`ask` is its prompt's id). `by` names who answers.
    AnswerRequest {
        ask: String,
        answer: Answer,
        by: Actor,
        reply: oneshot::Sender<Result<Session, String>>,
    },
    /// What the store made of a session's `project_request`.
    ProjectRequested {
        waiter: Waiter,
        name: String,
        result: Result<Opened, String>,
    },
    /// What the store made of the owner's answer to request `id`.
    ProjectDecided {
        id: String,
        decision: Decision,
        result: Result<Outcome, String>,
        reply: Option<oneshot::Sender<Result<Session, String>>>,
    },
    /// The projects of `workspace` changed: one made, added, removed,
    /// renamed or restored. `added` names one a session's write added by
    /// itself, with the session.
    ProjectsChanged {
        workspace: String,
        added: Option<(String, Option<String>)>,
    },
    /// The project requests the owner has not answered.
    Requests(oneshot::Sender<Vec<crate::hub::projects::ProjectRequest>>),
    /// A notification button pressed on a device: its action on the ask
    /// its key was made for, when the device's token may and sees the
    /// session.
    Button {
        press: Box<Press>,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// A collector link came up; `conn` tells its connections apart.
    CollectorOpen {
        host: String,
        conn: u64,
        /// The protocol number its hello named.
        protocol: u32,
        /// The keys of its configuration file it does not know.
        unknown_keys: Vec<String>,
        terminals: Vec<String>,
        /// What its collector does besides reporting.
        features: HostFeatures,
        /// Where it keeps its workspaces.
        place: Place,
        /// Where it connects from.
        addr: Option<IpAddr>,
        tx: mpsc::Sender<ToCollector>,
    },
    CollectorClosed {
        host: String,
        conn: u64,
    },
    /// A collector was turned away at its hello: its protocol number, and
    /// what it was told.
    CollectorRefused {
        host: String,
        protocol: u32,
        reason: String,
    },
    /// A collector did not understand a message of the hub's `kind`; `echo`
    /// holds what names it (`protocol::Unknown::echo`).
    Unsupported {
        host: String,
        kind: String,
        echo: serde_json::Map<String, Value>,
    },
    /// The keys of the hub's configuration file that it does not know.
    HubUnknownKeys(Vec<String>),
    ChannelOpen {
        host: String,
        pid: u32,
    },
    ChannelClosed {
        host: String,
        pid: u32,
    },
    /// `ccdash ask` on `host` holds a prompt open under `id`.
    Ask {
        host: String,
        id: String,
        envelope: Box<Envelope>,
    },
    /// The hook holding ask `id` on `host` went away.
    AskGone {
        host: String,
        id: String,
    },
    /// A collector's local API asks for something only the hub can do.
    Call {
        host: String,
        id: u64,
        call: Call,
    },
    /// A write a collector made while the link was down, replayed.
    Queued {
        host: String,
        call: Call,
        at: i64,
    },
    /// Notes changed (written here or by the panel): pushed to every
    /// collector's cache and announced to the panel.
    NotesChanged {
        notes: Vec<knowledge::Note>,
    },
    /// A shared setting was written: announced to the panel.
    SettingsChanged,
    /// An instruction or a skill was written or decided: announced to the
    /// panel.
    HarnessChanged(harness::Change),
    /// Entries stand otherwise on a machine than before.
    HarnessStands,
    /// The drafts of sessions and machines that wait, read again.
    HarnessProposed(Vec<harness::machines::Proposed>),
    /// A machine asks for the files of a version (`ToHub::HarnessNeed`).
    HarnessNeed {
        host: String,
        id: i64,
        version: u32,
    },
    /// How the entries stand on a machine (`ToHub::HarnessOn`).
    HarnessOn {
        host: String,
        entries: Vec<harness::On>,
    },
    /// What a machine has in the place of files ccdash wrote
    /// (`ToHub::HarnessChanged`).
    HarnessChangedOn {
        host: String,
        body: harness::Body,
    },
    /// The memory of a private chat, while it runs.
    Chat {
        session: String,
        reply: oneshot::Sender<Option<chats::ChatStore>>,
    },
    /// Resends the whole cache of one workspace (or all) to collectors.
    NotesResync {
        workspace: Option<String>,
    },
    /// The daily lifecycle pass.
    Reflect,
    /// Starts (or continues) a session; replies with the launch.
    Launch {
        req: LaunchReq,
        reply: oneshot::Sender<Result<Launch, String>>,
    },
    /// The launch with this id, while the hub keeps it.
    LaunchOf(String, oneshot::Sender<Option<Launch>>),
    /// The connected host whose collector links from `addr`: the machine
    /// a panel at that address sits on.
    Here {
        addr: IpAddr,
        reply: oneshot::Sender<Option<String>>,
    },
    /// The panel wrote draft `key`; an empty text drops it.
    Draft {
        key: String,
        text: String,
        reply: oneshot::Sender<Result<Draft, String>>,
    },
    /// Opens draft `key` (with `text`, the panel's latest) in `host`'s
    /// editor; the draft waits until the editor closes.
    Edit {
        key: String,
        host: String,
        text: String,
        reply: oneshot::Sender<Result<Draft, String>>,
    },
    /// Closes the editor open on draft `key`; the text stays as it was.
    EditCancel {
        key: String,
        reply: oneshot::Sender<Result<Draft, String>>,
    },
    /// The editor `host` opened for edit `id` closed.
    Edited {
        host: String,
        id: String,
        key: String,
        text: Option<String>,
        error: Option<String>,
    },
    /// What `claude --bg` on `host` made of a launch.
    Launched {
        host: String,
        launch: String,
        session: Option<String>,
        error: Option<String>,
    },
    /// The files of the session that moves as `launch` are in step on
    /// `host`, but for `behind`.
    Settled {
        host: String,
        launch: String,
        behind: Vec<String>,
    },
    /// Stops the session `key` names; replies once its host has.
    Stop {
        key: String,
        reply: oneshot::Sender<Result<Session, String>>,
    },
    Stopped {
        host: String,
        session: String,
        error: Option<String>,
    },
    /// Interrupts the turn of the session `key` names: an open prompt is
    /// denied with a stop, otherwise its next tool hook ends the turn.
    Interrupt {
        key: String,
        reply: oneshot::Sender<Result<Session, String>>,
    },
    /// A tool hook on `host` stopped `session`'s turn at `at`.
    Interrupted {
        host: String,
        session: String,
        at: i64,
    },
    /// Marks the session `key` names resolved: the wrap-up prompt goes
    /// through its channel, and the session closes when that turn ends.
    MarkResolved {
        key: String,
        reply: oneshot::Sender<Result<Session, String>>,
    },
    /// Takes the resolved mark of the session `key` names back.
    KeepOpen {
        key: String,
        reply: oneshot::Sender<Result<Session, String>>,
    },
    /// Marks the session `key` names gone (a ghost, an offline host).
    Forget {
        key: String,
        reply: oneshot::Sender<Result<Session, String>>,
    },
    /// Focuses or attaches the session `key` names on its host.
    Open {
        key: String,
        reply: oneshot::Sender<Result<Session, String>>,
    },
    /// The project directories a collector found on its host.
    Dirs {
        host: String,
        dirs: Dirs,
    },
    /// The worktrees a collector found in its host's repositories.
    Worktrees {
        host: String,
        worktrees: Vec<Worktree>,
    },
    /// Every machine's worktrees as last reported, with their sessions.
    WorktreeList(oneshot::Sender<Vec<HostWorktrees>>),
    /// The shells a collector's tmux keeps.
    Terminals {
        host: String,
        shells: Vec<Shell>,
    },
    /// Every machine's shells as last reported.
    TerminalList(oneshot::Sender<Vec<HostShells>>),
    /// Whether `host` can be asked for a shell now, or why not.
    TerminalHost {
        host: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// Asks `host` for the shell `id`. `answer` hears the machine's
    /// refusal, or that an ending or a naming is done; a shell that comes
    /// up answers by its socket instead.
    TerminalAsk {
        host: String,
        id: String,
        what: TerminalAsk,
        answer: oneshot::Sender<Result<(), String>>,
    },
    TerminalAnswer {
        host: String,
        ask: String,
        error: Option<String>,
    },
    /// Asks `host` about its worktree at `path`.
    WorktreeAsk {
        host: String,
        path: String,
        what: WorktreeAsk,
        reply: oneshot::Sender<Result<WorktreeReply, String>>,
    },
    /// What `host` answers to worktree ask `id`.
    WorktreeAnswer {
        host: String,
        id: String,
        changes: Option<Box<Changes>>,
        done: Option<String>,
        error: Option<String>,
    },
    /// Read the directory `dir` of `host` for the names that hold `name`:
    /// none when there is no such directory.
    PathAsk {
        host: String,
        dir: String,
        name: String,
        reply: oneshot::Sender<PathAnswer>,
    },
    /// What `host` answers to path ask `id`.
    PathAnswer {
        host: String,
        id: String,
        listed: Option<Listed>,
        error: Option<String>,
    },
    /// Look at the directory `dir` of `host`, or make it: a workspace's.
    DirectoryAsk {
        host: String,
        dir: String,
        op: DirectoryOp,
        reply: oneshot::Sender<DirectoryAnswer>,
    },
    /// What `host` answers to directory ask `id`.
    DirectoryAnswer {
        host: String,
        id: String,
        facts: Option<DirectoryFacts>,
        done: Option<String>,
        error: Option<String>,
    },
    /// The workspaces there are now, with their directories.
    WorkspacesChanged {
        kept: Vec<Kept>,
        reply: oneshot::Sender<()>,
    },
    /// A workspace stands otherwise on a machine than the panels were told;
    /// the workspaces are as they were.
    WorkspacesLooked,
    /// Make, look at or delete a project's directory on `host`.
    ProjectAsk {
        host: String,
        workspace: String,
        name: String,
        op: ProjectOp,
        reply: oneshot::Sender<Result<ProjectReply, String>>,
    },
    /// What `host` answers to project ask `id`.
    ProjectAnswer {
        host: String,
        id: String,
        facts: Option<ProjectFacts>,
        done: Option<String>,
        error: Option<String>,
    },
    /// A removed project's directories are gone from every machine that
    /// had to delete one: the workspace sync forgets its unit.
    ProjectGone {
        workspace: String,
        name: String,
    },
    /// These machines adopt `unit` once they report it waiting.
    WantAdopt {
        unit: String,
        hosts: Vec<String>,
    },
    /// Where a project lives: its unit and the machines of its workspace.
    ProjectPlaces {
        workspace: String,
        name: String,
        reply: oneshot::Sender<ProjectPlaces>,
    },
    /// The connected hosts with their directories.
    HostDirs(oneshot::Sender<Vec<(String, Dirs)>>),
    /// The skills a collector found on its host.
    Skills {
        host: String,
        skills: Vec<crate::model::Skill>,
    },
    /// The models a host's Claude Code can run a session on.
    Models {
        host: String,
        models: Vec<crate::model::HostModel>,
    },
    /// Every host's models; a host that never said is left out.
    HostModels(oneshot::Sender<HashMap<String, Vec<crate::model::HostModel>>>),
    /// A part of what a collector found on its host's disk of the files
    /// Claude Code reads (`ToHub::HarnessFound`).
    HarnessFound {
        host: String,
        walk: u64,
        part: u32,
        last: bool,
        items: Vec<harness::Found>,
    },
    /// The colours of a collector's desktop.
    Palette {
        host: String,
        palette: Option<crate::model::Palette>,
    },
    /// One host's skills (none for a host never heard from).
    HostSkills {
        host: String,
        reply: oneshot::Sender<Vec<crate::model::Skill>>,
    },
    /// How a collector's copy of Claude Code's state stands.
    SyncStatus {
        host: String,
        status: SyncStatus,
    },
    /// Every host with its sync status, for the panel.
    SyncHosts(oneshot::Sender<Vec<SyncHost>>),
    /// The host holding session `session` when it is not `host`.
    Holder {
        host: String,
        session: String,
        reply: oneshot::Sender<Option<String>>,
    },
    /// What `host` made of a conflict resolution.
    SyncResolved {
        host: String,
        id: i64,
        error: Option<String>,
        copy: Option<String>,
    },
    /// Hands `msg` to `host`'s collector; fails when it is not connected.
    SendTo {
        host: String,
        msg: Box<ToCollector>,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// Asks `host`'s collector to compare everything with the hub again.
    SyncResync {
        host: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// How the workspace stands on `host`: the changed units, or all.
    WorkspaceReport {
        host: String,
        status: WorkspaceStatus,
        units: Vec<UnitStatus>,
        full: bool,
    },
    /// What `host` sees at unit depth.
    WorkspaceSeen {
        host: String,
        units: Vec<SeenUnit>,
    },
    /// A receive-pack for `unit` from `host` ran; `bytes` came in.
    WorkspacePushed {
        unit: String,
        host: String,
        bytes: u64,
    },
    /// A smart HTTP request of `host` for `unit` finished.
    WorkspaceTransfer {
        host: String,
        unit: String,
        /// `push` or `fetch`.
        kind: String,
        bytes_in: u64,
        bytes_out: u64,
        ms: u64,
        ok: bool,
    },
    /// Apply or drop a held snapshot on `host`; answered once the
    /// collector took (or refused) it.
    WorkspaceHeld {
        host: String,
        unit: String,
        action: HeldAction,
        commit: Option<String>,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// What `host` made of a `WorkspaceHeld`.
    WorkspaceHeldDone {
        host: String,
        unit: String,
        error: Option<String>,
    },
    /// How a collector's machine is doing.
    Machine {
        host: String,
        report: Box<MachineReport>,
    },
    /// The hub's own machine.
    HubMachine(Box<MachineReport>),
    /// Suspends `host` or locks its session; a suspend with `force` even
    /// while sessions there work.
    Power {
        host: String,
        action: PowerAction,
        force: bool,
        /// Whether a refusal for the sessions working there may name
        /// them: not to a caller that does not see every session.
        names: bool,
        reply: oneshot::Sender<Result<HostStatus, String>>,
    },
    /// What came of power action `id` on `host`.
    PowerDone {
        host: String,
        id: String,
        error: Option<String>,
    },
    /// Asks `host` for what is said in recording `attachment`.
    Transcribe {
        host: String,
        attachment: String,
        reply: oneshot::Sender<Result<String, String>>,
    },
    /// The words of transcription `id` from `host`, or why there are none.
    Transcribed {
        host: String,
        id: String,
        text: Option<String>,
        error: Option<String>,
    },
    /// Sends magic packets to `host`.
    Wake {
        host: String,
        reply: oneshot::Sender<Result<HostStatus, String>>,
    },
    /// The magic packets for `host` went out.
    WakeSent {
        host: String,
        reply: oneshot::Sender<Result<HostStatus, String>>,
    },
    /// Drops an offline host from the list the hub keeps.
    ForgetHost {
        host: String,
        reply: oneshot::Sender<Result<(), String>>,
    },
    /// The hub's ping to `host`'s collector came back.
    CollectorRtt {
        host: String,
        conn: u64,
        ms: u64,
    },
    /// `host`'s snapshot of `unit` moved on the hub: tell the others.
    WorkspaceMoved {
        unit: String,
        host: String,
        version: i64,
    },
    /// The configuration or the unit set changed in the database: reload
    /// it and hand it to every collector.
    WorkspaceSetupChanged,
    /// What `host` made of a conflict resolution.
    WorkspaceResolved {
        host: String,
        id: i64,
        error: Option<String>,
    },
    /// The hosts, their reports and the setup, for the panel.
    WorkspaceState(oneshot::Sender<Option<WorkspaceState>>),
    /// A collector's starting configuration, kept when the hub has none.
    WorkspaceStarting {
        host: String,
        config: WorkspaceConfig,
    },
}

/// The messages to a collector that nothing on the hub waits an answer
/// for: news, settings, and requests whose outcome shows in the machine's
/// own reports. A collector that does not understand one is named in the
/// log once ([`Core::unsupported`]) and nobody is told. `say`, `title` and
/// `interrupt` leave a mark on their session (`outbox`, `renaming`,
/// `interrupting`) that only the session's own reports take off.
///
/// Every other message is a request and has its line in
/// [`unsupported_answer`]; the test
/// `protocol::recorded::what_a_collector_is_asked_is_answered_for_it_or_waits_for_nothing`
/// holds every message type to one of the two.
pub const UNAWAITED: &[&str] = &[
    "welcome",
    "snapshot",
    "update",
    "result",
    "private",
    "keep_pictures",
    "harness_wanted",
    "harness_files",
    "purge",
    "left",
    "say",
    "decision",
    "ask_release",
    "title",
    "interrupt",
    "open",
    "edit_cancel",
    "notes",
    "note_changed",
    "sync_changed",
    "sync_resync",
    "workspace_setup",
    "workspace_changed",
    "workspace_resync",
    "workspace_adopt",
];

/// The answer the hub gives itself in the place of a collector that did
/// not understand a request: the command the collector's own answer
/// becomes, with `error` ([`protocol::not_supported`]) as what came of it.
/// Whoever waits (an HTTP request with a deadline, a pending launch, a
/// draft's editor, a conflict's resolution) is then told at once instead
/// of at its deadline, or never.
///
/// `kind` is the request's `type` on the wire, asked of `host`'s
/// collector; `echo` what the collector sent back of it
/// ([`protocol::Unknown::echo`]), which holds the values that name the
/// request. `None` for a kind without a line here, which has to be one of
/// [`UNAWAITED`], and for an echo without those values.
///
/// # Examples
///
/// ```ignore
/// let echo = serde_json::json!({"session": "5f1c"});
/// let answer = unsupported_answer("rig".into(), "stop", echo.as_object().unwrap(), why);
/// assert!(matches!(answer, Some(Cmd::Stopped { error: Some(_), .. })));
/// ```
pub fn unsupported_answer(
    host: String,
    kind: &str,
    echo: &serde_json::Map<String, Value>,
    error: String,
) -> Option<Cmd> {
    let error = Some(error);
    let text = |key: &str| echo.get(key).and_then(Value::as_str).map(str::to_owned);
    let number = |key: &str| echo.get(key).and_then(Value::as_i64);
    match kind {
        "worktree_ask" => text("id").map(|id| Cmd::WorktreeAnswer {
            host,
            id,
            changes: None,
            done: None,
            error,
        }),
        "project_ask" => text("id").map(|id| Cmd::ProjectAnswer {
            host,
            id,
            facts: None,
            done: None,
            error,
        }),
        "path_ask" => text("id").map(|id| Cmd::PathAnswer {
            host,
            id,
            listed: None,
            error,
        }),
        "directory_ask" => text("id").map(|id| Cmd::DirectoryAnswer {
            host,
            id,
            facts: None,
            done: None,
            error,
        }),
        "terminal" => text("ask").map(|ask| Cmd::TerminalAnswer { host, ask, error }),
        "power" => text("id").map(|id| Cmd::PowerDone { host, id, error }),
        "transcribe" => text("id").map(|id| Cmd::Transcribed {
            host,
            id,
            text: None,
            error,
        }),
        "launch" => text("launch").map(|launch| Cmd::Launched {
            host,
            launch,
            session: None,
            error,
        }),
        "settle" => text("launch").map(|launch| Cmd::Settled {
            host,
            launch,
            behind: Vec::new(),
        }),
        "stop" => text("session").map(|session| Cmd::Stopped {
            host,
            session,
            error,
        }),
        "edit" => text("id").zip(text("key")).map(|(id, key)| Cmd::Edited {
            host,
            id,
            key,
            text: None,
            error,
        }),
        "sync_resolve" => number("id").map(|id| Cmd::SyncResolved {
            host,
            id,
            error,
            copy: None,
        }),
        "workspace_resolve" => number("id").map(|id| Cmd::WorkspaceResolved { host, id, error }),
        "workspace_held" => text("unit").map(|unit| Cmd::WorkspaceHeldDone { host, unit, error }),
        _ => None,
    }
}
