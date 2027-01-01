//! Types shared by the daemon state and every API.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{
    TS,
    machine::{MachineReport, Power, Wake},
    workspace::Place,
};

crate::text_enum! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
    #[ts(export_to = "types.ts")]
    #[serde(rename_all = "snake_case")]
    pub enum Activity {
        /// Started, no prompt yet; or resolved, its wrap-up done, while the
        /// hub closes it.
        Idle = "idle",
        Working = "working",
        /// Blocked on a permission prompt.
        Permission = "permission",
        /// Turn finished; waiting for the next prompt.
        YourTurn = "your_turn",
        /// Your turn for over `PARKED_AFTER_MS`: most likely done, not counted as
        /// waiting on you.
        Parked = "parked",
        Gone = "gone",
    }
}

/// How long an interactive session stays "your turn" before it is parked.
pub const PARKED_AFTER_MS: i64 = 60 * 60_000;

crate::text_enum! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
    #[ts(export_to = "types.ts")]
    #[serde(rename_all = "snake_case")]
    pub enum Kind {
        Interactive = "interactive",
        Background = "background",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Stamped {
    pub at: i64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ToolRun {
    pub name: String,
    pub summary: String,
    pub started_at: i64,
    /// What Claude said the call does (the Bash tool's `description`).
    #[serde(default)]
    pub description: Option<String>,
}

/// A finished main-thread tool call, as a session's card lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Step {
    pub name: String,
    pub summary: String,
    /// What Claude said the call does (the Bash tool's `description`).
    pub description: Option<String>,
    pub at: i64,
    pub ms: Option<i64>,
    /// The first line of a failed call's error; failed without one is
    /// an empty string.
    pub error: Option<String>,
}

/// Progress of the current or last turn. Counts cover the main thread;
/// `subagent_tools` counts tool calls made by subagents.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Turn {
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub tools: u32,
    pub failures: u32,
    pub subagent_tools: u32,
    /// Edited files, relative to the session cwd, in first-edit order.
    pub files: Vec<String>,
    /// The last few calls, oldest first, without task-list bookkeeping.
    #[serde(default)]
    pub steps: Vec<Step>,
}

impl Turn {
    const MAX_FILES: usize = 50;
    const MAX_STEPS: usize = 6;
    /// Bookkeeping that says nothing about the work.
    const QUIET: [&str; 6] = [
        "TaskCreate",
        "TaskUpdate",
        "TaskList",
        "TaskGet",
        "TodoWrite",
        "ToolSearch",
    ];

    /// Counts a finished main-thread tool call; successful edits add their file.
    pub fn note_tool(&mut self, name: &str, summary: &str, ok: bool) {
        self.tools += 1;
        self.failures += u32::from(!ok);
        if ok
            && matches!(name, "Edit" | "Write" | "MultiEdit" | "NotebookEdit")
            && !summary.is_empty()
            && self.files.len() < Self::MAX_FILES
            && !self.files.iter().any(|f| f == summary)
        {
            self.files.push(summary.to_owned());
        }
    }

    /// Keeps a finished main-thread call among the last few.
    pub fn note_step(&mut self, step: Step) {
        if Self::QUIET.contains(&step.name.as_str()) {
            return;
        }
        self.steps.push(step);
        let excess = self.steps.len().saturating_sub(Self::MAX_STEPS);
        self.steps.drain(..excess);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    InProgress,
    Completed,
}

/// An entry of Claude's task list (TaskCreate/TaskUpdate or TodoWrite).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Task {
    pub id: String,
    pub subject: String,
    /// Present-tense label shown while the task is in progress.
    pub active_form: Option<String>,
    pub status: TaskStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Subagent {
    pub id: String,
    pub agent_type: String,
    /// The `description` the Agent call that started it gave.
    pub description: Option<String>,
    pub started_at: i64,
    pub tools: u32,
    pub tool: Option<ToolRun>,
    /// The subagent that started it; none for one of the main thread.
    #[serde(default)]
    pub parent: Option<String>,
    /// When it finished: it stays listed until your next prompt.
    #[serde(default)]
    pub ended_at: Option<i64>,
    /// The start of what it came back with.
    #[serde(default)]
    pub said: Option<String>,
}

impl Subagent {
    /// Whether it still works.
    pub fn runs(&self) -> bool {
        self.ended_at.is_none()
    }
}

/// CPU and memory of a session's process tree (Claude, its MCP servers and
/// running commands).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Resources {
    /// Percent of one core since the previous poll.
    pub cpu_pct: f64,
    /// Proportional set size of the tree: shared pages are split between the
    /// processes that map them, so sessions add up.
    pub mem_bytes: u64,
    pub procs: u32,
    /// Busiest processes of the tree, Claude itself included.
    pub top: Vec<ProcInfo>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ProcInfo {
    pub pid: u32,
    pub name: String,
    /// Command line, shortened and with obvious secrets masked.
    pub cmd: String,
    pub cpu_pct: f64,
    pub mem_bytes: u64,
    pub started_at: i64,
}

/// A prompt Claude Code holds open, relayed by `ccdash ask` (the
/// PermissionRequest hook). The terminal dialog stays open alongside it;
/// whichever answer comes first wins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Ask {
    pub id: String,
    /// The subagent that asked; None for the main thread.
    pub agent_id: Option<String>,
    pub at: i64,
    #[serde(flatten)]
    pub kind: AskKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AskKind {
    /// A tool call waiting for approval.
    Tool {
        tool: String,
        /// What the call does, in Claude's words, when it said.
        description: Option<String>,
        /// The call's arguments as `(field, text)`, shortened.
        input: Vec<(String, String)>,
        /// What "always allow" would allow, from Claude Code's suggestions.
        always: Option<String>,
    },
    /// `AskUserQuestion`: one to four multiple-choice questions.
    Question { questions: Vec<Question> },
    /// `ExitPlanMode`: a plan to approve, as markdown.
    Plan { plan: String },
    /// A session asks for a project in ccdash (`project_request`): the hub's
    /// own prompt, held by no hook, and answered by a token that manages
    /// projects.
    Project {
        workspace: String,
        name: String,
        request: ProjectAsk,
        /// Why, in Claude's words, when it said.
        why: Option<String>,
        /// When the project was removed (a restore).
        removed_at: Option<i64>,
        /// The notes archived at its removal that a restore brings back.
        notes: u32,
    },
}

impl AskKind {
    /// Whether the hub itself holds the prompt: no hook waits on it, and it
    /// stays open across the session's turns until the hub closes it.
    pub fn held_by_hub(&self) -> bool {
        matches!(self, Self::Project { .. })
    }
}

crate::text_enum! {
    /// What a session asks of a project that ccdash does not list.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
    #[ts(export_to = "types.ts")]
    #[serde(rename_all = "snake_case")]
    pub enum ProjectAsk {
        /// A directory of the workspace becomes a project.
        Add = "add",
        /// A removed project comes back.
        Restore = "restore",
        /// A project nothing has yet is made: a new directory with an empty
        /// git repository on the asking session's machine.
        Create = "create",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Question {
    pub question: String,
    pub header: String,
    pub options: Vec<Choice>,
    pub multi_select: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Choice {
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WindowRef {
    pub id: u64,
    pub title: String,
}

/// The key of the account's 5-hour limit among its others.
pub const FIVE_HOUR: &str = "five_hour";
/// The key of the account's weekly limit.
pub const SEVEN_DAY: &str = "seven_day";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Limit {
    pub used_pct: f64,
    /// Unix seconds.
    pub resets_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct RateLimits {
    pub five_hour: Option<Limit>,
    pub seven_day: Option<Limit>,
    /// When the statusline last reported the two above.
    pub updated_at: i64,
    /// Weekly limits of one model or surface, such as Fable's, from `/usage`.
    #[serde(default)]
    pub scoped: Vec<ScopedLimit>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ScopedLimit {
    /// The server's label for the model or surface, e.g. `Fable`.
    pub label: String,
    pub used_pct: f64,
    /// Unix seconds; 0 when unknown.
    pub resets_at: i64,
    /// The server's rating: `normal`, `warning` or `critical`.
    pub severity: String,
    /// When `/usage` was read, in ms.
    pub read_at: i64,
}

/// A session the owner marked resolved from the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Resolved {
    /// When the owner did.
    pub at: i64,
    /// The wrap-up prompt reached Claude: the session closes when this
    /// turn ends.
    pub wrapping_up: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Session {
    pub host: String,
    pub id: String,
    /// Background session id as shown by `claude agents`.
    pub short_id: Option<String>,
    pub kind: Kind,
    /// Session that started this one (a fork, or `claude --bg` run by Claude).
    pub parent: Option<String>,
    /// The session whose conversation this one continues: Claude Code
    /// resumed it as a copy under a new id (other options, or it was still
    /// running). The chat shows that session's part first.
    #[serde(default)]
    pub continues: Option<String>,
    /// The newest session that continues this one as a copy.
    #[serde(default)]
    pub continued_as: Option<String>,
    pub pid: Option<u32>,
    pub cwd: String,
    /// The directory its job or process was started in, as `claude agents`
    /// lists it: `cwd` follows Claude's `cd`. A restart starts there.
    #[serde(default)]
    pub started_in: Option<String>,
    /// Configured workspace holding the directory it started in.
    pub workspace: Option<String>,
    /// The project inside the workspace: set by the launch, a `claim` or
    /// the panel, else the repo directory it started in. Only the owner
    /// moves a session that is in one.
    #[serde(default)]
    pub project: Option<String>,
    /// The project is explicit (the launch, a claim, the panel), not the
    /// directory's.
    #[serde(default)]
    pub project_pinned: bool,
    /// The git branch of `cwd` (a detached `HEAD` as a short hash), read
    /// by the collector.
    #[serde(default)]
    pub branch: Option<String>,
    /// Started (or continued) from the panel: a finished turn notifies.
    #[serde(default)]
    pub launched: bool,
    /// A private chat: the hub keeps it in memory only, and its machine
    /// deletes what Claude Code wrote of it once it ends.
    #[serde(default)]
    pub private_chat: bool,
    /// A background session Claude Code retired while idle: no process runs
    /// it, and a reply restarts it from its saved conversation.
    #[serde(default)]
    pub asleep: bool,
    /// It is being stopped to go on with something changed: on another
    /// machine, on another model. It stays open meanwhile.
    #[serde(default)]
    pub moving: Option<Moving>,
    /// Name from `claude agents`.
    pub name: Option<String>,
    /// Conversation title from the statusline (also the window title).
    pub title: Option<String>,
    pub activity: Activity,
    pub activity_since: i64,
    pub waiting_for: Option<String>,
    pub tool: Option<ToolRun>,
    /// Start of the last prompt; the full text is in the conversation.
    pub prompt: Option<Stamped>,
    /// Start of Claude's last final reply.
    pub reply: Option<Stamped>,
    /// End of what Claude is saying in the current turn, as it streams.
    pub message: Option<Stamped>,
    pub model: Option<String>,
    /// What `claude --model` takes for it; `model` is Claude Code's name.
    #[serde(default)]
    pub model_id: Option<String>,
    pub effort: Option<String>,
    pub permission_mode: Option<String>,
    pub context_pct: Option<f64>,
    pub cost_usd: Option<f64>,
    pub lines_added: Option<u64>,
    pub lines_removed: Option<u64>,
    pub remote_url: Option<String>,
    pub window: Option<WindowRef>,
    /// Hooks or the statusline have reported; false for sessions started
    /// before ccdash was installed, which only the agents poll sees.
    pub hooked: bool,
    /// Renamed in ccdash; Claude Code adopts the title at the next prompt.
    pub renaming: bool,
    /// The session runs the ccdash channel, so it takes replies.
    pub channel: bool,
    /// Open prompts ccdash can answer, oldest first.
    pub asks: Vec<Ask>,
    /// Replies sent through the channel that Claude has not picked up yet.
    pub outbox: Vec<Stamped>,
    /// Messages waiting for the session's next prompt (text shortened).
    #[serde(default)]
    pub inbox: Vec<Message>,
    /// What the session says it is working on.
    #[serde(default)]
    pub claim: Option<Claim>,
    /// The owner marked it resolved: Claude wraps up, then the hub closes it.
    #[serde(default)]
    pub resolved: Option<Resolved>,
    /// The owner asked to interrupt the turn from the panel, when: Claude
    /// stops at its next step.
    #[serde(default)]
    pub interrupting: Option<i64>,
    pub resources: Option<Resources>,
    pub turn: Option<Turn>,
    pub tasks: Vec<Task>,
    pub subagents: Vec<Subagent>,
    pub started_at: i64,
    /// When this host's process opened the session (started or resumed
    /// it); who opened it first holds it when two hosts have it open.
    #[serde(default)]
    pub opened_at: i64,
    pub last_event_at: i64,
}

impl Session {
    /// Claude started it (a `claude` command of a tool call, a script it
    /// ran, a fork), so it answers to that session. One the owner started,
    /// from the panel or a terminal, is theirs like any other.
    pub fn is_agent(&self) -> bool {
        self.parent.is_some() && !self.launched
    }

    /// Whether this copy of the session keeps other machines from opening
    /// it: it is open and a process runs it, or is on its way back. An
    /// ended one does not, nor one asleep: nothing here writes to it.
    pub fn holds(&self) -> bool {
        self.activity != Activity::Gone && (!self.asleep || self.activity == Activity::Working)
    }

    /// An idle interactive session with nothing reported yet.
    pub fn stub(host: &str, id: &str, cwd: &str) -> Self {
        Self {
            host: host.into(),
            id: id.into(),
            short_id: None,
            kind: Kind::Interactive,
            parent: None,
            continues: None,
            continued_as: None,
            pid: None,
            cwd: cwd.into(),
            started_in: None,
            workspace: None,
            project: None,
            project_pinned: false,
            branch: None,
            launched: false,
            private_chat: false,
            asleep: false,
            moving: None,
            name: None,
            title: None,
            activity: Activity::Idle,
            activity_since: 0,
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
            hooked: true,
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
            started_at: 0,
            opened_at: 0,
            last_event_at: 0,
        }
    }
}

/// A message from one session, or from the owner in the panel, to a
/// session: handed to the recipient as context at its next prompt, never
/// as a turn of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Message {
    pub id: i64,
    pub workspace: String,
    /// None when the owner sent it from the panel.
    pub from_session: Option<String>,
    pub from_host: Option<String>,
    /// The sender's title or id prefix when it was sent; `the owner` from
    /// the panel.
    pub from_label: String,
    pub to_session: String,
    pub to_host: Option<String>,
    pub text: String,
    pub sent_at: i64,
    /// Injected into the recipient's prompt.
    pub delivered_at: Option<i64>,
    /// The recipient's hook took the injection, so Claude read it.
    pub read_at: Option<i64>,
}

/// What a session says it is working on, so the others keep clear.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Claim {
    pub what: String,
    /// Absolute files or directories the claim covers.
    pub paths: Vec<String>,
    /// The issue (slug) the work is on, so the board shows it in progress.
    #[serde(default)]
    pub issue: Option<String>,
    pub since: i64,
    /// When it lapses by itself; None until released or the session ends.
    pub until: Option<i64>,
}

/// A machine whose collector reports to the hub. The hub keeps every one
/// it has seen, across restarts, until the owner forgets it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HostStatus {
    pub name: String,
    pub connected: bool,
    /// When the link last came up or went down.
    pub since: i64,
    /// Round trip of the hub's last WebSocket ping to the collector.
    #[serde(default)]
    pub rtt_ms: Option<u64>,
    /// The colours of the machine's desktop; kept while it is offline.
    #[serde(default)]
    pub palette: Option<Palette>,
    /// What the machine last said about itself; kept while it is offline.
    #[serde(default)]
    pub machine: Option<MachineReport>,
    /// Asleep (suspended from the panel) or waking; None otherwise.
    #[serde(default)]
    pub power: Option<Power>,
    /// Whether and how the hub can wake the machine.
    #[serde(default)]
    pub wake: Option<Wake>,
    /// What its collector does besides reporting; kept while it is offline.
    #[serde(default)]
    pub features: HostFeatures,
    /// Where it keeps its workspaces; kept while it is offline, so its
    /// directories stay known.
    #[serde(default)]
    pub place: Place,
    /// The protocol number its collector named in its last hello; kept
    /// while it is offline. None for a machine last seen by a hub that did
    /// not keep it.
    #[serde(default)]
    pub protocol: Option<u32>,
    /// Why the hub turned its collector away at its last hello; none once
    /// one is welcomed.
    #[serde(default)]
    pub refused: Option<Refused>,
    /// The keys of its configuration file its collector does not know and
    /// so ignores, as its last hello named them.
    #[serde(default)]
    pub unknown_keys: Vec<String>,
}

/// A collector the hub turned away at its hello: one whose protocol is
/// below what the hub serves, or one that calls itself by another name
/// than its token's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Refused {
    /// When it was last turned away.
    pub at: i64,
    /// The protocol number it named.
    pub protocol: u32,
    /// What the hub told it.
    pub reason: String,
}

/// What a machine's collector does besides reporting, as its configuration
/// says, so the panel offers only that.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(default)]
pub struct HostFeatures {
    /// Opens drafts in an editor (`[edit] command`).
    pub edit: bool,
    /// Opens background sessions in a terminal (`[attach] command`).
    pub attach: bool,
    /// Starts and resumes sessions from the panel (`[launch] command`).
    pub launch: bool,
    /// Its sessions load the ccdash channel, so the panel can reply to them
    /// (`[launch] channel`).
    pub channel: bool,
    /// Keeps `~/.claude` in step through the hub (`[sync] enable`).
    pub sync: bool,
    /// Keeps the workspace root in step through the hub (`[workspace] enable`).
    pub workspace: bool,
    /// Fetches the files attached to a prompt for its sessions
    /// (`[attachments] enable`).
    pub attachments: bool,
    /// Puts recordings into words, for dictation in the panel
    /// (`[transcribe] command`).
    pub transcribe: bool,
    /// Reports the worktrees of its repositories (`[worktrees] enable`).
    pub worktrees: bool,
    /// Keeps shells the panel can open (`[shells] enable`, and tmux is
    /// there).
    pub terminal: bool,
    /// Opens a worktree's directory in its file manager (`[folder]
    /// command`, on a machine with a desktop).
    pub folder: bool,
    /// Gives one changed file of a worktree with all of its lines, and
    /// with `folder` shows it in the file manager.
    pub worktree_files: bool,
}

/// A prompt being written in the panel, kept on the hub so it survives a
/// reload and follows the owner from one device to another. One per key:
/// `session:<id>` (a session's composer), `start`, `issue:<slug>` and
/// `resume:<id>` (the start sheet).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Draft {
    pub key: String,
    pub text: String,
    pub updated_at: i64,
    /// Open in an editor on a machine; the text lands when the editor
    /// closes, and the field waits meanwhile.
    #[serde(default)]
    pub editing: Option<Editing>,
    /// How the last edit ended when not with text: cancelled, failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub notice: Option<String>,
}

/// An editor open on a draft.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Editing {
    pub id: String,
    pub host: String,
    pub since: i64,
}

/// The hub's own machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HubStatus {
    pub name: String,
    /// When the hub process started.
    pub started_at: i64,
    #[serde(default)]
    pub machine: Option<MachineReport>,
    #[serde(default)]
    pub features: HubFeatures,
    /// The protocol number the hub speaks with the collectors.
    #[serde(default)]
    pub protocol: u32,
    /// The lowest protocol number of a collector it serves.
    #[serde(default)]
    pub min_collector: u32,
    /// The keys of its configuration file the hub does not know and so
    /// ignores.
    #[serde(default)]
    pub unknown_keys: Vec<String>,
}

/// What the hub runs besides the panel and the store, as its configuration
/// says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(default)]
pub struct HubFeatures {
    /// The sync through the hub's repositories is there: the workspace
    /// sync (`[workspace] enable`), or worktrees alone (`[worktrees]
    /// sync`).
    pub workspace: bool,
    /// Worktrees travel as units (`[worktrees] sync`).
    pub worktree_sync: bool,
    /// Files attached to prompts are kept here (`[attachments] enable`).
    pub attachments: bool,
}

/// Colours generated from a machine's wallpaper, which a panel can follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Palette {
    pub source: PaletteSource,
    /// The wallpaper's file name.
    pub wallpaper: Option<String>,
    /// The two modes; pywal generates only the one its colours are.
    pub dark: Option<PaletteColours>,
    pub light: Option<PaletteColours>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum PaletteSource {
    /// DankMaterialShell's matugen run.
    Dms,
    Pywal,
}

/// One mode's colours, all `#rrggbb`. The roles are Material You's and only
/// DankMaterialShell has them; the panel picks its own from `ansi` without.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct PaletteColours {
    pub background: String,
    pub foreground: String,
    pub primary: Option<String>,
    pub secondary: Option<String>,
    pub tertiary: Option<String>,
    /// A raised surface (cards).
    pub surface: Option<String>,
    /// Dim text.
    pub muted: Option<String>,
    /// The 16 terminal colours, or none. pywal's follow the wallpaper, not
    /// the ANSI hues: slot 1 is not necessarily a red.
    pub ansi: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Snapshot {
    /// The machine answering: the hub, or a collector showing its mirror.
    pub host: String,
    pub now: i64,
    /// The active workspaces by identifier, for filtering.
    pub workspaces: Vec<String>,
    /// What those are called whose name is another than their identifier.
    #[serde(default)]
    pub workspace_names: BTreeMap<String, String>,
    /// Machines with sessions, for filtering.
    #[serde(default)]
    pub hosts: Vec<HostStatus>,
    pub sessions: Vec<Session>,
    pub rate_limits: Option<RateLimits>,
    /// The hub's own machine; None from a collector's mirror.
    #[serde(default)]
    pub hub: Option<HubStatus>,
    /// The prompts being written, every key.
    #[serde(default)]
    pub drafts: Vec<Draft>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Update {
    Session {
        session: Box<Session>,
    },
    Removed {
        host: String,
        id: String,
    },
    RateLimits {
        rate_limits: RateLimits,
    },
    Hosts {
        hosts: Vec<HostStatus>,
    },
    Hub {
        hub: HubStatus,
    },
    /// Notes of `workspace` changed; the panel reloads what it shows.
    Notes {
        workspace: String,
    },
    /// A session started from the panel moved on.
    Launch {
        launch: Launch,
    },
    /// A draft changed: its text, or an editor opened or closed on it. An
    /// empty text with no editor is a draft that is gone.
    Draft {
        draft: Draft,
    },
    /// The worktrees of `host` changed; the panel reloads what it shows.
    Worktrees {
        host: String,
    },
    /// The shells of `host` changed.
    Terminals {
        host: String,
    },
    /// A shared setting changed; the panel reads them again.
    Settings,
    /// The workspaces changed: one was made, renamed, archived, restored
    /// or deleted, or stands otherwise on a machine.
    Workspaces {
        /// The active ones now by identifier, in their order.
        workspaces: Vec<String>,
        /// [`Snapshot::workspace_names`].
        names: BTreeMap<String, String>,
    },
    /// An instruction or a skill of `scope` changed: a draft, a publish,
    /// a rejection, a removal. The panel reads the list again; nothing of
    /// the entry is in here.
    Harness {
        scope: crate::harness::Scope,
    },
}

/// Where a session can start: a connected host and, per workspace whose
/// directory it has, the projects that have a directory there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct LaunchTarget {
    pub host: String,
    pub workspaces: Vec<TargetWorkspace>,
    /// What its Claude Code can run a session on, in Claude Code's order;
    /// empty when the host has not said (a collector before protocol 32, a
    /// Claude Code that did not answer).
    pub models: Vec<HostModel>,
}

/// A model a session on a host can run on, as that host's Claude Code
/// lists it (`collector: models`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HostModel {
    /// What `claude --model` takes: an alias (`opus`) or a full name
    /// (`claude-opus-5-5`).
    pub value: String,
    /// The full name `value` stands for there; none when not said.
    #[serde(default)]
    pub resolved: Option<String>,
    /// Claude Code's own name for it.
    pub label: String,
    #[serde(default)]
    pub description: String,
    /// The effort levels it takes, of `actions::EFFORTS`; empty for a model
    /// without.
    #[serde(default)]
    pub efforts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct TargetWorkspace {
    pub name: String,
    pub projects: Vec<String>,
    /// The host's directory of the workspace, where a session starts; none
    /// when the hub cannot tell which of several it is.
    pub dir: Option<String>,
}

/// A slash command a session on a host can run: a skill or command Claude
/// Code loads from the user's, a plugin's or a workspace's directories, as
/// the collector found it (`collector::skills`). The composer offers them
/// after a `/`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Skill {
    /// What follows the slash: `name`, or `plugin:name`.
    pub command: String,
    pub description: String,
    pub scope: SkillScope,
    /// The workspace, for `Workspace` scope.
    pub workspace: Option<String>,
}

/// Where a skill comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum SkillScope {
    /// `~/.claude/skills`, `~/.claude/commands`.
    User,
    /// A plugin Claude Code loads: inline (`--plugin-dir`), a skills
    /// directory, a marketplace, the account's synced skills.
    Plugin,
    /// `<workspace>/.claude/skills`, `<workspace>/.claude/commands`.
    Workspace,
}

/// Where a session on its way goes on ([`Session::moving`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Moving {
    /// The machine it goes on on; its own when only its model, effort or
    /// permission mode changes.
    pub to: String,
    pub step: MoveStep,
    pub since: i64,
}

/// How far a session on its way is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum MoveStep {
    /// Its process is being stopped.
    Stopping,
    /// Its files and its conversation go to the other machine.
    Syncing,
    /// Claude Code is started with it again.
    Starting,
}

/// A session the panel asked a host to start (or continue).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Launch {
    pub id: String,
    pub host: String,
    pub workspace: String,
    pub project: Option<String>,
    /// The session continued, for a resume (Claude Code may continue it
    /// as a copy under a new id: `state` names the one that runs).
    pub resume: Option<String>,
    pub at: i64,
    #[serde(flatten)]
    pub state: LaunchState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LaunchState {
    /// Sent to the host; the session has not reported yet.
    Pending,
    /// The session is running; its page opens under this id.
    Started {
        session: String,
    },
    Failed {
        error: String,
    },
}
