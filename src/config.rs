//! Configuration of the two daemons. `ccdash hub` reads a [`HubConfig`],
//! `ccdash collector` a [`CollectorConfig`]; both default to
//! `$XDG_CONFIG_HOME/ccdash/config.toml`.
//!
//! A key the build does not know is ignored and kept by name
//! ([`Checked::unknown`]): a daemon warns of it at its start and the panel
//! shows it, so a file written for another version of ccdash still starts
//! the daemon. `ccdash config check` ([`check`]) fails on one, which is
//! where a typo is caught: the NixOS and Home Manager modules run it when
//! they build the file. A value of the wrong type is an error everywhere.

use std::{
    collections::BTreeMap,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, de::DeserializeOwned};

use crate::paths;

/// `ccdash hub`: the store, the web UI and API, the collector links and
/// notifications.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct HubConfig {
    /// Name reported to clients; defaults to the kernel host name.
    pub host: Option<String>,
    pub http: Http,
    pub collect: Collect,
    pub store: Store,
    pub workspaces: Workspaces,
    pub notify: Notify,
    pub push: Push,
    pub knowledge: Knowledge,
    pub sync: HubSync,
    pub workspace: HubWorkspace,
    pub worktrees: HubWorktrees,
    pub reports: HubReports,
    pub attachments: HubAttachments,
    pub wake: HubWake,
    /// The keys of the file this build does not know, as [`load`] found
    /// them.
    #[serde(skip)]
    pub unknown: Vec<String>,
}

/// `ccdash collector`: the hub link plus everything read on this machine.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CollectorConfig {
    /// Name this machine reports to the hub; defaults to the kernel host
    /// name. The hub must hold a token under the same name.
    pub host: Option<String>,
    pub hub: HubLink,
    pub agents: Agents,
    pub niri: Niri,
    pub procs: Procs,
    pub attach: Attach,
    pub attachments: CollectorAttachments,
    pub transcribe: Transcribe,
    pub video: Video,
    pub edit: Edit,
    pub launch: Launch,
    pub telemetry: Telemetry,
    pub usage: Usage,
    pub skills: Skills,
    pub queue: Queue,
    pub inject: Inject,
    pub sync: Sync,
    pub workspace: Workspace,
    pub worktrees: Worktrees,
    pub shells: Shells,
    pub power: Power,
    /// The keys of the file this build does not know, as [`load`] found
    /// them.
    #[serde(skip)]
    pub unknown: Vec<String>,
}

/// Waking machines over the LAN. The hub sends the magic packet to the
/// broadcast address of a network it shares with the machine's wake-on-LAN
/// card, learned from the machine's reports.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct HubWake {
    /// Host → where its magic packet goes when the hub shares no network
    /// with it: an address the hub routes to, `ip` or `ip:port` (port 9 by
    /// default). Either the machine's own address, when its router keeps a
    /// permanent ARP entry for it (a sleeping machine answers no ARP), or
    /// its network's broadcast address, when the router forwards directed
    /// broadcasts.
    pub via: BTreeMap<String, String>,
}

/// What the panel may do to this machine's power.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Power {
    /// Suspend the machine when the panel asks.
    pub suspend: bool,
    /// Suspends the machine; it must return once the sleep is on its way
    /// (`systemctl suspend` does). logind allows it to the user of an
    /// active seat session. Windows: see `WINDOWS_SUSPEND`.
    pub suspend_command: Vec<String>,
    /// Lock the user's graphical session when the panel asks.
    pub lock: bool,
    /// Locks it; `{session}` is replaced with the session's id (logind's
    /// `Display`; on Windows the Remote Desktop session's). `loginctl
    /// lock-session` reaches any locker that listens to logind,
    /// DankMaterialShell's included; Windows: `LockWorkStation`.
    pub lock_command: Vec<String>,
}

/// Where the hub keeps Claude Code's state for the collectors.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct HubSync {
    /// Defaults to `claude/` next to the database. `$VAR` expands.
    pub dir: Option<PathBuf>,
}

/// The workspace sync on the hub: bare repositories under
/// `sync.dir/workspace/`, the git smart HTTP routes, the configuration.
/// The HTML reports sessions publish (`report_publish`), kept as plain
/// files outside the database.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct HubReports {
    /// Defaults to `reports/` next to the database. `$VAR` expands.
    pub dir: Option<PathBuf>,
    /// The largest report taken, in MiB.
    pub max_mb: u32,
}

impl Default for HubReports {
    fn default() -> Self {
        Self {
            dir: None,
            max_mb: 32,
        }
    }
}

/// The files attached to prompts in the panel (photos, recordings,
/// documents), kept as plain files outside the database until a session's
/// machine fetches them.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct HubAttachments {
    /// Off: the panel offers no attaching and the routes answer 404.
    pub enable: bool,
    /// Defaults to `attachments/` next to the database. `$VAR` expands.
    pub dir: Option<PathBuf>,
    /// The largest image taken, in MiB.
    pub max_image_mb: u32,
    /// The largest sound recording taken, in MiB.
    pub max_audio_mb: u32,
    /// The largest video taken, in MiB.
    pub max_video_mb: u32,
    /// The largest file of any other kind taken, in MiB.
    pub max_file_mb: u32,
    /// All attachments together, in MiB: over it the oldest unpinned ones
    /// go first. 0 sets no quota.
    pub quota_mb: u64,
    /// Unpinned attachments older than this many days are dropped. 0
    /// keeps them until the quota or the owner removes them.
    pub retention_days: u32,
}

impl Default for HubAttachments {
    fn default() -> Self {
        Self {
            enable: true,
            dir: None,
            max_image_mb: 25,
            max_audio_mb: 50,
            max_video_mb: 300,
            max_file_mb: 50,
            quota_mb: 5120,
            retention_days: 30,
        }
    }
}

impl HubAttachments {
    /// The largest upload of any kind, in MiB.
    pub fn max_mb(&self) -> u32 {
        self.max_image_mb
            .max(self.max_audio_mb)
            .max(self.max_video_mb)
            .max(self.max_file_mb)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct HubWorkspace {
    pub enable: bool,
}

/// The worktrees of sessions on the hub.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct HubWorktrees {
    /// Worktrees travel as units of their own, with `workspace.enable`
    /// or without it: the hub takes those the machines offer into the
    /// setup, keeps a repository for each, and tells the others of one
    /// that was removed on a machine.
    pub sync: bool,
}

/// Keeping the workspace root (every repository and plain directory
/// under it) in step with the other machines through the hub.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub enable: bool,
    /// The workspace root, e.g. `~/ProjectBundle`. `$VAR` and `~/` expand.
    /// The hub's relative workspaces are directories under it on this
    /// machine, whether or not the sync is on.
    pub root: Option<PathBuf>,
    /// The starting configuration (unit globs, excludes, the opted-in
    /// ignored paths), until the hub's takes over.
    pub depth: u32,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub always_exclude: Vec<String>,
    pub sync_ignored: Vec<String>,
    pub max_file_mb: u64,
    pub auto_include_mb: u64,
}

impl Default for Workspace {
    fn default() -> Self {
        let defaults = crate::workspace::WorkspaceConfig::default();
        Self {
            enable: false,
            root: None,
            depth: defaults.depth,
            include: Vec::new(),
            exclude: Vec::new(),
            always_exclude: defaults.always_exclude,
            sync_ignored: defaults
                .sync_ignored
                .into_iter()
                .map(|i| i.pattern)
                .collect(),
            max_file_mb: defaults.max_file_mb,
            auto_include_mb: defaults.auto_include_mb,
        }
    }
}

impl Workspace {
    /// The starting configuration for the hub.
    pub fn starting(&self) -> crate::workspace::WorkspaceConfig {
        crate::workspace::WorkspaceConfig {
            depth: self.depth.max(1),
            include: self.include.clone(),
            exclude: self.exclude.clone(),
            always_exclude: self.always_exclude.clone(),
            sync_ignored: self
                .sync_ignored
                .iter()
                .map(|p| crate::workspace::Ignored {
                    pattern: p.clone(),
                    quiescent: p.starts_with(crate::workspace::QUIESCENT_PREFIX),
                })
                .collect(),
            max_file_mb: self.max_file_mb,
            auto_include_mb: self.auto_include_mb,
            ..crate::workspace::WorkspaceConfig::default()
        }
    }
}

/// Keeping this machine's Claude Code state (sessions, rewind
/// checkpoints, plans, tasks, pasted content, prompt history) in step
/// with the hub.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Sync {
    pub enable: bool,
    /// The Claude config dir; defaults to `$CLAUDE_CONFIG_DIR`, else
    /// `~/.claude`. `$VAR` expands.
    pub root: Option<PathBuf>,
    /// Globs relative to the root (`*` spans directories) of what travels.
    pub include: Vec<String>,
    /// Globs of what stays home even when included.
    pub exclude: Vec<String>,
    /// Seconds between full scans when inotify is unavailable; with it,
    /// changes are seen as they happen.
    pub interval_secs: u64,
}

impl Default for Sync {
    fn default() -> Self {
        Self {
            enable: false,
            root: None,
            include: crate::sync::collector::DEFAULT_INCLUDE
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            exclude: crate::sync::collector::DEFAULT_EXCLUDE
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            interval_secs: 3,
        }
    }
}

/// The knowledge layer's lifecycle: a daily pass that flags memories.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Knowledge {
    /// Whether the daily pass runs at all.
    pub reflect: bool,
    /// Memories not verified for this many days turn stale; 0 never.
    pub stale_unverified_days: u32,
    /// Memories not recalled for this many days turn stale; 0 never.
    pub stale_unrecalled_days: u32,
    /// Whether a starting session is told to change repositories in
    /// worktrees and how to make one.
    pub worktrees: bool,
}

/// What the hooks inject into sessions from the knowledge layer.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Inject {
    /// Open issues, memories, documents and recent progress at session start.
    pub session_start: bool,
    /// Other sessions active in the project, at every prompt.
    pub prompt: bool,
    /// Who else edited the file, before an edit.
    pub edits: bool,
}

impl Default for Knowledge {
    fn default() -> Self {
        Self {
            reflect: true,
            stale_unverified_days: 90,
            stale_unrecalled_days: 60,
            worktrees: false,
        }
    }
}

impl Default for Inject {
    fn default() -> Self {
        Self {
            session_start: true,
            prompt: true,
            edits: true,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Http {
    pub listen: Vec<SocketAddr>,
    /// File holding the bearer token of the web UI and API; generated in
    /// the state dir when unset. `$VAR` and `${VAR}` expand.
    pub token_file: Option<PathBuf>,
    /// How phones reach the web UI (links in notifications, pairing),
    /// e.g. `https://ccdash.example.org`. Defaults to this machine's LAN
    /// address and the first HTTP port.
    pub public_url: Option<String>,
    /// Directory holding the built panel (`index.html`, `_app/`). Defaults
    /// to the one the Nix build bakes in, else `web/build` under the
    /// working directory; the `CCDASH_WEB_DIR` environment variable
    /// overrides both.
    pub web_dir: Option<PathBuf>,
}

/// Collector links: one token per machine, keyed by the host name the
/// collector announces.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Collect {
    /// Host name → file holding that machine's token (`$VAR` expands).
    pub tokens: BTreeMap<String, PathBuf>,
}

/// How a collector reaches the hub.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct HubLink {
    /// The `/collect` endpoint, e.g. `wss://ccdash.example.org/collect`.
    pub url: String,
    /// File holding this machine's collector token (`$VAR` expands).
    pub token_file: Option<PathBuf>,
}

/// The on-disk queue of hook events kept while the hub is unreachable.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Queue {
    /// Newer events are dropped once the queue file reaches this size.
    pub max_bytes: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Agents {
    pub command: Vec<String>,
    pub interval_secs: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Niri {
    pub enable: bool,
    /// Window `app_id`s that count as terminals hosting Claude Code.
    pub terminals: Vec<String>,
}

/// The workspaces, each named by its entry's last component. An entry is
/// a path of its own, `~/…` (under each machine's home) or a relative path
/// (under each machine's workspace root): `crate::workspace::Workspaces`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Workspaces {
    pub dirs: Vec<String>,
}

/// CPU and memory of each session's process tree, from `/proc`.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Procs {
    pub enable: bool,
    pub interval_secs: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Attach {
    /// Opens a background session in a terminal; `{id}` is replaced with its
    /// short id (`["ghostty", "-e", "claude", "attach", "{id}"]`). Empty (the
    /// default) turns the panel's Open off on this machine.
    pub command: Vec<String>,
}

/// The files attached to prompts in the panel, fetched from the hub for
/// the sessions of this machine.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct CollectorAttachments {
    /// Off: a prompt's attachments do not reach this machine's sessions
    /// (the prompt says so in their place) and the panel offers no
    /// attaching for them.
    pub enable: bool,
    /// Where fetched files are kept. Defaults to `attachments/` in
    /// ccdash's state directory. `$VAR` expands. Sessions need to read
    /// here: see `claudeCode.attachments` in the Home Manager module.
    pub dir: Option<PathBuf>,
    /// A fetched file nobody used for this many days is dropped here (the
    /// hub keeps its own copy by its own rules). 0 keeps them.
    pub keep_days: u32,
}

impl Default for CollectorAttachments {
    fn default() -> Self {
        Self {
            enable: true,
            dir: None,
            keep_days: 7,
        }
    }
}

/// Recordings put into words on this machine: the panel's dictation, and
/// what is said in a recording or a video attached to a prompt.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Transcribe {
    /// Prints what is said in a recording; `{file}` is replaced with its
    /// path (`["whisper-cli", "-m", "/models/ggml-small.bin", "-l",
    /// "auto", "-nt", "-np", "-f", "{file}"]`). Its standard output is
    /// the text. Empty (the default) turns dictation off on this machine.
    pub command: Vec<String>,
    /// The command is stopped after this many seconds.
    pub timeout_secs: u64,
    /// Recordings and videos attached to a prompt get their words in a
    /// file beside them, named in the prompt. Off, only dictation uses
    /// the command.
    pub attachments: bool,
}

impl Default for Transcribe {
    fn default() -> Self {
        Self {
            command: Vec::new(),
            timeout_secs: 300,
            attachments: true,
        }
    }
}

/// Videos attached to a prompt: Claude cannot watch one, so still frames
/// are cut from it for the prompt to name.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Video {
    /// The `ffmpeg` to cut frames with; `ffprobe` is taken from beside
    /// it. Empty (the default) turns the frames off on this machine.
    pub ffmpeg: String,
    /// How many frames, spread evenly over the video.
    pub frames: u32,
    /// The frames' longest side, in pixels.
    pub edge: u32,
    /// Cutting is stopped after this many seconds.
    pub timeout_secs: u64,
}

impl Default for Video {
    fn default() -> Self {
        Self {
            ffmpeg: String::new(),
            frames: 12,
            edge: 1568,
            timeout_secs: 300,
        }
    }
}

/// The panel's drafts opened in an editor on this machine (the panel's
/// Ctrl+G, as Claude Code's own opens the prompt in `$EDITOR`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Edit {
    /// Opens the draft's file and returns when the editor closes; `{file}`
    /// is replaced with its path (`["ghostty", "-e", "nvim", "{file}"]`).
    /// Exit status 0 takes the file's content, anything else (`:cq`)
    /// cancels. Empty (the default) turns editing from the panel off on
    /// this machine.
    pub command: Vec<String>,
}

/// Sessions the panel starts, continues and stops on this machine.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Launch {
    /// The Claude Code executable and any leading arguments (never
    /// `--settings`: ccdash passes its own); ccdash adds `--bg`, the model,
    /// the permission mode, `--resume`, the channel (with `channel`) and
    /// the prompt. Empty turns starting sessions from the panel off.
    pub command: Vec<String>,
    /// Sessions here load the ccdash channel (`--channels
    /// plugin:ccdash@inline`, the plugin through `--plugin-dir` in
    /// `command`), so the panel can reply to them. The Home Manager module
    /// sets it with `claudeCode.channel.enable`.
    pub channel: bool,
    /// Stops a background session; `{id}` is replaced with its short id.
    pub stop: Vec<String>,
    /// Removes a background session no process runs any more, when `stop`
    /// fails on it (Claude Code keeps listing blocked jobs); `{id}` as
    /// above. The conversation is kept. Empty never removes.
    pub remove: Vec<String>,
    /// Prints, as JSON, the environment direnv exports in the launch
    /// directory (`["direnv", "export", "json"]`); the variables matching
    /// `env` reach the session through its settings file (a `--bg` session
    /// never sees the collector's environment). Empty leaves the
    /// environment alone; a failure (not allowed, an error) fails the
    /// launch.
    pub direnv: Vec<String>,
    /// Globs (`*`, `?`) of the direnv variables to pass on, such as
    /// `CLAUDE_META_*`. Nothing passes without a match.
    pub env: Vec<String>,
}

/// Polls Claude Code's `/usage` report for the per-model weekly limits the
/// statusline doesn't carry, such as Fable's.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Usage {
    /// The Claude Code executable and any leading arguments; ccdash adds the
    /// `-p /usage` ones. Empty turns the poll off.
    pub command: Vec<String>,
    pub interval_secs: u64,
}

/// What the panel's composer offers after a `/`: the collector reports the
/// skills Claude Code loads on this machine.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Skills {
    /// Plugin directories sessions are started with (`--plugin-dir`), whose
    /// `skills/*/SKILL.md` count as `<plugin>:<skill>`.
    pub plugin_dirs: Vec<PathBuf>,
}

/// Which prompts and turns notify the phone (through Web Push, `[push]`),
/// and when; prompt notifications carry buttons that answer them.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Notify {
    /// Where tap links point; defaults to `http.public_url`.
    pub web_url: Option<String>,
    /// Seconds a prompt or a finished turn waits before it notifies, so
    /// one answered at the desk never does.
    pub delay_secs: u64,
    /// The wait while the session's window has focus.
    pub focused_delay_secs: u64,
    pub permissions: bool,
    pub questions: bool,
    pub plans: bool,
    /// Finished turns of interactive sessions and of sessions started
    /// from the panel ("Finished").
    pub turns: bool,
    /// Workspace names to notify for; empty notifies for every session.
    pub workspaces: Vec<String>,
}

/// Web Push (RFC 8030) to the panel installed on phones.
/// Subscriptions come from the panel's pairing dialog; the hub signs
/// (VAPID) and encrypts every message itself.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Push {
    pub enabled: bool,
    /// VAPID contact (`mailto:` or `https:` URL) push services may use to
    /// reach the operator; defaults to `http.public_url`.
    pub subject: Option<String>,
    /// How long a push service keeps an undelivered message, in seconds.
    pub ttl_secs: u64,
    /// PKCS#8 file holding the VAPID key pair; generated on first start
    /// (in the state dir when unset). `$VAR` and `${VAR}` expand.
    pub key_file: Option<PathBuf>,
}

/// OTLP/HTTP (JSON) receiver for Claude Code's OpenTelemetry export. It
/// takes no token, so only loopback addresses are accepted; empty is off.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Telemetry {
    pub listen: Vec<SocketAddr>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Store {
    pub path: Option<PathBuf>,
    /// Days the history is kept; 0, the default, keeps it for good.
    pub retention_days: u32,
    /// Days the long texts of the history are kept (prompts, replies,
    /// tool output): after them a session's numbers stay for History and
    /// Analytics, its conversation does not. 0, the default, keeps the
    /// texts as long as the rest.
    pub text_days: u32,
    /// Bytes of a Bash call's output (or a failed call's error) kept with
    /// its event, for the session page's Shell view; 0 keeps none.
    pub tool_output_bytes: usize,
}

impl Store {
    /// How long the history is kept.
    pub fn keep(&self) -> crate::store::Keep {
        crate::store::Keep {
            days: self.retention_days,
            text_days: self.text_days,
        }
    }
}

impl Default for Http {
    fn default() -> Self {
        Self {
            listen: vec![SocketAddr::from(([127, 0, 0, 1], 7837))],
            token_file: None,
            public_url: None,
            web_dir: None,
        }
    }
}

/// Windows: a hidden PowerShell calls `SetSuspendState` (sleep, not
/// hibernation), so the command returns before the machine sleeps.
const WINDOWS_SUSPEND: &str = "Start-Process -WindowStyle Hidden powershell.exe -ArgumentList \
    '-NoProfile -Command Add-Type -AssemblyName System.Windows.Forms; \
    [void][System.Windows.Forms.Application]::SetSuspendState(\
    [System.Windows.Forms.PowerState]::Suspend, $false, $false)'";

impl Default for Power {
    fn default() -> Self {
        if cfg!(windows) {
            return Self {
                suspend: false,
                suspend_command: ["powershell.exe", "-NoProfile", "-Command", WINDOWS_SUSPEND]
                    .map(String::from)
                    .to_vec(),
                lock: false,
                lock_command: ["rundll32.exe", "user32.dll,LockWorkStation"]
                    .map(String::from)
                    .to_vec(),
            };
        }
        Self {
            suspend: false,
            suspend_command: vec!["systemctl".into(), "suspend".into()],
            lock: false,
            lock_command: vec!["loginctl".into(), "lock-session".into(), "{session}".into()],
        }
    }
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            max_bytes: 32 << 20,
        }
    }
}

/// Shells on this machine that the panel can open (`crate::terminal`):
/// kept by a tmux server of ccdash's own, so they outlive the browser and
/// the collector. Off unless turned on: with it, whoever holds a token of
/// the hub's panel has a shell as this user.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Shells {
    pub enable: bool,
    /// The tmux program (3.2 or later).
    pub tmux: String,
    /// The name of the tmux server's socket (`tmux -L`): ccdash's shells
    /// live on a server of their own, apart from the user's tmux.
    pub socket: String,
    /// The shell a new one starts; tmux's own choice (`$SHELL`, else the
    /// user's login shell) when empty.
    pub shell: String,
    /// Under systemd, start the tmux server in a scope of its own, so a
    /// restart of the collector's unit leaves the shells running.
    pub scope: bool,
}

impl Default for Shells {
    fn default() -> Self {
        Self {
            enable: false,
            tmux: "tmux".into(),
            socket: "ccdash".into(),
            shell: String::new(),
            scope: true,
        }
    }
}

/// The linked git worktrees of the repositories under the workspaces,
/// reported to the hub. Reading only.
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct Worktrees {
    pub enable: bool,
    /// How often the repositories are looked at.
    pub interval_secs: u64,
    /// The worktrees of sessions (`<repository>/.claude/worktrees/<name>`)
    /// travel between the machines through the hub, with
    /// `workspace.enable` or without it; one removed on another machine
    /// is removed here too when nothing is lost with it. Needs the hub's
    /// `worktrees.sync`.
    pub sync: bool,
}

impl Default for Worktrees {
    fn default() -> Self {
        Self {
            enable: true,
            interval_secs: 30,
            sync: false,
        }
    }
}

impl Default for Agents {
    fn default() -> Self {
        Self {
            command: ["claude", "agents", "--json", "--all"]
                .map(String::from)
                .to_vec(),
            interval_secs: 5,
        }
    }
}

impl Default for Usage {
    fn default() -> Self {
        Self {
            command: vec!["claude".into()],
            interval_secs: 600,
        }
    }
}

impl Default for Notify {
    fn default() -> Self {
        Self {
            web_url: None,
            delay_secs: 15,
            focused_delay_secs: 120,
            permissions: true,
            questions: true,
            plans: true,
            turns: true,
            workspaces: Vec::new(),
        }
    }
}

impl Default for Push {
    fn default() -> Self {
        Self {
            enabled: true,
            subject: None,
            ttl_secs: 3600,
            key_file: None,
        }
    }
}

impl Default for Niri {
    fn default() -> Self {
        Self {
            enable: cfg!(unix),
            terminals: [
                "com.mitchellh.ghostty",
                "foot",
                "kitty",
                "Alacritty",
                "org.wezfurlong.wezterm",
            ]
            .map(String::from)
            .to_vec(),
        }
    }
}

impl Default for Procs {
    fn default() -> Self {
        Self {
            enable: true,
            interval_secs: 5,
        }
    }
}

impl Default for Launch {
    fn default() -> Self {
        Self {
            command: vec!["claude".into()],
            channel: false,
            stop: ["claude", "stop", "{id}"].map(String::from).to_vec(),
            remove: ["claude", "rm", "{id}"].map(String::from).to_vec(),
            direnv: Vec::new(),
            env: Vec::new(),
        }
    }
}

impl Default for Store {
    fn default() -> Self {
        Self {
            path: None,
            retention_days: 0,
            text_days: 0,
            tool_output_bytes: 8192,
        }
    }
}

/// A daemon's configuration, which keeps the keys of its file that this
/// build does not know.
pub trait Checked: DeserializeOwned + Default {
    /// Which daemon's it is, for messages: `hub` or `collector`.
    const DAEMON: &'static str;

    /// The unknown keys, as dotted paths, sorted: `http.lisen` for a key,
    /// `stor` for a whole table.
    fn unknown(&mut self) -> &mut Vec<String>;
}

impl Checked for HubConfig {
    const DAEMON: &'static str = "hub";

    fn unknown(&mut self) -> &mut Vec<String> {
        &mut self.unknown
    }
}

impl Checked for CollectorConfig {
    const DAEMON: &'static str = "collector";

    fn unknown(&mut self) -> &mut Vec<String> {
        &mut self.unknown
    }
}

/// Reads a configuration from TOML text, its unknown keys kept with it.
///
/// # Errors
///
/// The text is not TOML, or a known key holds a value of the wrong type.
///
/// # Examples
///
/// ```ignore
/// let cfg: HubConfig = parse("[http]\nlisen = []\n")?;
/// assert_eq!(cfg.unknown, ["http.lisen"]);
/// ```
pub fn parse<T: Checked>(text: &str) -> Result<T, toml::de::Error> {
    let mut unknown = Vec::new();
    let mut config: T = serde_ignored::deserialize(toml::Deserializer::parse(text)?, |path| {
        unknown.push(path.to_string());
    })?;
    unknown.sort();
    *config.unknown() = unknown;
    Ok(config)
}

/// Loads `path`, or the default config file when it exists. Keys this
/// build does not know are ignored and kept ([`Checked::unknown`]).
///
/// # Errors
///
/// A file that was named cannot be read, or the file does not parse.
pub fn load<T: Checked>(path: Option<PathBuf>) -> Result<T> {
    let (path, explicit) = match path {
        Some(p) => (p, true),
        None => (paths::config_file(), false),
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text).with_context(|| format!("parsing {}", path.display())),
        Err(e) if !explicit && e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

/// What a daemon says at its start about each key of its file that it does
/// not know.
pub fn unknown_warning<T: Checked>(key: &str) -> String {
    format!(
        "unknown key `{key}` in the {} configuration: ignored (a typo, a key in the wrong \
        table, or one of another version of ccdash; `ccdash config check` names them all)",
        T::DAEMON
    )
}

/// `ccdash config check`: reads `path` as the configuration of `T`'s
/// daemon and fails on what the daemon would only warn of.
///
/// # Errors
///
/// The file cannot be read, does not parse, or holds unknown keys (all of
/// them are named).
pub fn check<T: Checked>(path: &Path) -> Result<()> {
    let mut config: T = load(Some(path.to_owned()))?;
    let unknown = std::mem::take(config.unknown());
    if unknown.is_empty() {
        return Ok(());
    }
    bail!(
        "{}: {} the {} does not know: {}",
        path.display(),
        if unknown.len() == 1 { "a key" } else { "keys" },
        T::DAEMON,
        unknown
            .iter()
            .map(|key| format!("`{key}`"))
            .collect::<Vec<_>>()
            .join(", ")
    );
}

impl HubConfig {
    pub fn host(&self) -> String {
        self.host.clone().unwrap_or_else(crate::util::hostname)
    }

    pub fn store_path(&self) -> PathBuf {
        self.store
            .path
            .clone()
            .unwrap_or_else(|| paths::state_dir().join("ccdash.db"))
    }

    /// Where the panel's files are: `CCDASH_WEB_DIR`, else `http.web_dir`,
    /// else the directory baked in at build time, else `web/build`.
    pub fn web_dir(&self) -> PathBuf {
        if let Some(dir) = std::env::var_os("CCDASH_WEB_DIR") {
            return PathBuf::from(dir);
        }
        if let Some(dir) = &self.http.web_dir {
            return PathBuf::from(crate::util::expand_env(&dir.to_string_lossy()));
        }
        match option_env!("CCDASH_WEB_DIR_DEFAULT") {
            Some(dir) => PathBuf::from(dir),
            None => PathBuf::from("web/build"),
        }
    }

    /// Where Claude Code's state is kept: `sync.dir`, else `claude/` next
    /// to the database.
    pub fn sync_dir(&self) -> PathBuf {
        if let Some(dir) = &self.sync.dir {
            return PathBuf::from(crate::util::expand_env(&dir.to_string_lossy()));
        }
        let db = self.store_path();
        db.parent()
            .map_or_else(|| PathBuf::from("claude"), |dir| dir.join("claude"))
    }

    /// The session catalog (derived from the synced transcripts, rebuilt
    /// when missing): `catalog.db` next to the database.
    pub fn catalog_path(&self) -> PathBuf {
        self.store_path()
            .parent()
            .map_or_else(|| PathBuf::from("catalog.db"), |dir| dir.join("catalog.db"))
    }

    /// Where the reports' HTML files are kept: `reports.dir`, else
    /// `reports/` next to the database.
    pub fn reports_dir(&self) -> PathBuf {
        if let Some(dir) = &self.reports.dir {
            return PathBuf::from(crate::util::expand_env(&dir.to_string_lossy()));
        }
        let db = self.store_path();
        db.parent()
            .map_or_else(|| PathBuf::from("reports"), |dir| dir.join("reports"))
    }

    /// Where attached files are kept: `attachments.dir`, else
    /// `attachments/` next to the database.
    pub fn attachments_dir(&self) -> PathBuf {
        if let Some(dir) = &self.attachments.dir {
            return PathBuf::from(crate::util::expand_env(&dir.to_string_lossy()));
        }
        let db = self.store_path();
        db.parent().map_or_else(
            || PathBuf::from("attachments"),
            |dir| dir.join("attachments"),
        )
    }

    pub fn push_key_file(&self) -> PathBuf {
        self.push
            .key_file
            .as_ref()
            .map(|p| PathBuf::from(crate::util::expand_env(&p.to_string_lossy())))
            .unwrap_or_else(|| paths::state_dir().join("vapid.p8"))
    }

    /// The web UI's address for phones: `http.public_url`, else the LAN
    /// address and the first HTTP port.
    pub fn public_url(&self) -> String {
        if let Some(url) = &self.http.public_url {
            return url.trim_end_matches('/').to_owned();
        }
        let port = self.http.listen.first().map_or(7837, SocketAddr::port);
        let host = crate::util::lan_address().map_or_else(|| self.host(), |ip| ip.to_string());
        crate::util::base_url(&host, port)
    }
}

impl CollectorConfig {
    pub fn host(&self) -> String {
        self.host.clone().unwrap_or_else(crate::util::hostname)
    }

    /// The workspace root the workspace sync keeps in step.
    pub fn workspace_root(&self) -> Option<PathBuf> {
        let raw = self.workspace.root.as_ref()?.to_string_lossy().into_owned();
        let expanded = crate::util::expand_env(&raw);
        let home = paths::home()
            .map(|h| h.to_string_lossy().into_owned())
            .unwrap_or_default();
        Some(PathBuf::from(match expanded.strip_prefix("~/") {
            Some(rest) => format!("{}/{rest}", home.trim_end_matches('/')),
            None if expanded == "~" => home,
            None => expanded,
        }))
    }

    /// The Claude config dir the sync keeps in step.
    pub fn sync_root(&self) -> PathBuf {
        self.sync
            .root
            .as_ref()
            .map_or_else(crate::sync::collector::default_root, |p| {
                PathBuf::from(crate::util::expand_env(&p.to_string_lossy()))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_configs_keep_defaults() {
        let hub: HubConfig = toml::from_str("[http]\nlisten = [\"[::]:9000\"]\n").unwrap();
        assert_eq!(hub.http.listen, vec!["[::]:9000".parse().unwrap()]);
        assert_eq!((hub.store.retention_days, hub.store.text_days), (0, 0));
        let collector: CollectorConfig =
            toml::from_str("[hub]\nurl = \"wss://h/collect\"\n[agents]\ninterval_secs = 9\n")
                .unwrap();
        assert_eq!(collector.hub.url, "wss://h/collect");
        assert_eq!(collector.agents.interval_secs, 9);
        assert_eq!(collector.niri.enable, cfg!(unix));
        assert_eq!(collector.launch.command, ["claude"]);
        // NOTE: no terminal or editor is assumed: Open and Edit stay off until set
        assert!(collector.attach.command.is_empty());
        assert!(collector.edit.command.is_empty());
        assert!(!collector.workspace.enable);
        let off: CollectorConfig = toml::from_str("[launch]\ncommand = []\n").unwrap();
        assert!(off.launch.command.is_empty());
        assert_eq!(off.launch.stop, ["claude", "stop", "{id}"]);
        assert!(!off.sync.enable);
        assert!(off.sync.include.iter().any(|p| p == "history.jsonl"));
        let sync: CollectorConfig =
            toml::from_str("[sync]\nenable = true\nroot = \"/c\"\n").unwrap();
        assert_eq!(sync.sync_root(), PathBuf::from("/c"));
        assert_eq!(sync.sync.exclude, ["projects/-tmp-*"]);
        let hub: HubConfig = toml::from_str("[store]\npath = \"/s/h.db\"\n").unwrap();
        assert_eq!(hub.sync_dir(), PathBuf::from("/s/claude"));
        let ws: CollectorConfig = toml::from_str(
            "[workspace]\nenable = true\nroot = \"~/PB\"\ninclude = [\"a/*\"]\nsync_ignored = [\".env\", \".devenv/state/pg\"]\n",
        )
        .unwrap();
        assert!(ws.workspace.enable);
        assert!(ws.workspace_root().unwrap().ends_with("PB"));
        let starting = ws.workspace.starting();
        assert_eq!(starting.include, ["a/*"]);
        assert!(starting.always_exclude.contains(&"node_modules".to_owned()));
        assert!(
            starting
                .sync_ignored
                .iter()
                .any(|i| i.pattern == ".devenv/state/pg" && i.quiescent)
        );
        assert!(
            toml::from_str::<HubConfig>("[workspace]\nenable = true\n")
                .unwrap()
                .workspace
                .enable
        );
        assert!(!off.power.suspend);
        #[cfg(unix)]
        assert_eq!(off.power.suspend_command, ["systemctl", "suspend"]);
        #[cfg(windows)]
        assert_eq!(off.power.suspend_command[3], WINDOWS_SUSPEND);
        let power: CollectorConfig = toml::from_str("[power]\nsuspend = true\n").unwrap();
        assert!(power.power.suspend);
        assert!(!power.power.lock);
        #[cfg(unix)]
        assert_eq!(
            power.power.lock_command,
            ["loginctl", "lock-session", "{session}"]
        );
        #[cfg(windows)]
        assert_eq!(
            power.power.lock_command,
            ["rundll32.exe", "user32.dll,LockWorkStation"]
        );
        let wake: HubConfig =
            toml::from_str("[wake.via]\nkrupikbundle = \"192.168.31.136\"\n").unwrap();
        assert_eq!(wake.wake.via["krupikbundle"], "192.168.31.136");
    }

    #[test]
    fn unknown_keys_are_kept_by_name_and_do_not_stop_the_daemon() {
        // a misspelt key, a key in the wrong table, a table of the other daemon
        let hub: HubConfig = parse(
            "host = \"h\"\n[http]\nlisen = []\nretention_days = 3\n[store]\nretention_days = 5\n\
            [agents]\ninterval_secs = 1\n[collect.tokens]\nnavi = \"/t\"\n[wake.via]\nkrup = \"1.2.3.4\"\n",
        )
        .unwrap();
        assert_eq!(hub.unknown, ["agents", "http.lisen", "http.retention_days"]);
        // NOTE: what it does know is read as ever, and a map's keys are data
        assert_eq!(hub.host.as_deref(), Some("h"));
        assert_eq!(hub.store.retention_days, 5);
        assert_eq!(hub.collect.tokens.len(), 1);
        assert_eq!(hub.wake.via["krup"], "1.2.3.4");
        let collector: CollectorConfig =
            parse("[store]\npath = \"x\"\n[hub]\nurl = \"ws://h/collect\"\ntoken = 1\n").unwrap();
        assert_eq!(collector.unknown, ["hub.token", "store"]);
        assert_eq!(collector.hub.url, "ws://h/collect");
        let clean: CollectorConfig = parse("[hub]\nurl = \"ws://h/collect\"\n").unwrap();
        assert!(clean.unknown.is_empty());
        assert!(unknown_warning::<HubConfig>("http.lisen").contains("`http.lisen` in the hub"));
    }

    #[test]
    fn a_value_of_the_wrong_type_is_still_an_error() {
        let wrong = parse::<HubConfig>("[store]\nretention_days = \"soon\"\n").unwrap_err();
        assert!(wrong.to_string().contains("retention_days"), "{wrong}");
        assert!(parse::<CollectorConfig>("[hub]\nurl = 7\n").is_err());
        assert!(parse::<CollectorConfig>("[hub\nurl = 7\n").is_err());
        // NOTE: a table where a value belongs is a type error, not an unknown key
        assert!(parse::<HubConfig>("[http.listen]\nx = 1\n").is_err());
    }

    #[test]
    fn the_check_fails_on_what_the_daemon_only_warns_of() {
        let dir = std::env::temp_dir().join(format!("ccdash-config-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str, text: &str| {
            let path = dir.join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        let good = file("good.toml", "[http]\nlisten = [\"127.0.0.1:1\"]\n");
        assert!(check::<HubConfig>(&good).is_ok());
        let typo = file("typo.toml", "[http]\nlisen = []\n[stor]\npath = \"x\"\n");
        let said = format!("{:#}", check::<HubConfig>(&typo).unwrap_err());
        assert!(
            said.contains("keys the hub does not know: `http.lisen`, `stor`"),
            "{said}"
        );
        // NOTE: the daemon itself starts on the same file
        assert_eq!(load::<HubConfig>(Some(typo)).unwrap().unknown.len(), 2);
        let wrong = file("wrong.toml", "[queue]\nmax_bytes = \"many\"\n");
        let said = format!("{:#}", check::<CollectorConfig>(&wrong).unwrap_err());
        assert!(
            said.contains("parsing") && said.contains("max_bytes"),
            "{said}"
        );
        assert!(load::<CollectorConfig>(Some(wrong)).is_err());
        assert!(check::<CollectorConfig>(&dir.join("missing.toml")).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
