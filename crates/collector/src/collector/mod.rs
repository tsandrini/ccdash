//! `ccdash collector`: the per-machine daemon. It takes what Claude Code
//! and the desktop report (hooks, statusline, `claude agents`, niri,
//! `/proc`, `/usage`, OpenTelemetry), forwards it to the hub, and carries
//! out what the hub sends back: channel replies, ask decisions, queued
//! titles, sessions to start, stop or open. The local API keeps serving a
//! mirror of this host's sessions for the CLI and the Windows tray.

mod api;
pub mod attachments;
mod completion;
mod found;
pub mod harness;
pub mod link;
pub mod purge;
pub mod queue;
pub mod reports;
mod skills;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use serde_json::Value;
use tokio::{
    net::TcpListener,
    sync::{Notify, mpsc, oneshot},
};
use tracing::{debug, info, warn};

use crate::{
    actions::{self, LaunchSpec},
    agents,
    channel::ToChannel,
    config::{CollectorConfig, Launch, Power},
    directory::{self, DirectoryOp},
    fsx, git, ipc,
    knowledge::{self, Note, Query},
    machine::{self, MachineReport, PowerAction, Sampler, display_session},
    media,
    model::{
        HostFeatures, HostModel, HostStatus, HubFeatures, HubStatus, Palette, RateLimits,
        ScopedLimit, Session, Skill, Snapshot, Update,
    },
    models, niri, otlp, palette, paths, procs,
    projects::{self, ProjectOp},
    protocol::{
        Call, Injection, Reply, TelemetryRecord, ToCollector, ToHub, Was, Who, WorkspaceDir,
    },
    state::{AgentEntry, NiriEvent, ProcPoll, StoreMsg, Window},
    sync::collector::{self as sync, Cmd as SyncCmd, Handle as SyncHandle},
    usage,
    util::{self, now_ms, pid_alive},
    visibility::Private,
    wire::{self, Envelope, Source},
    workspace::{
        Place, Workspaces,
        collector::{self as workspace, Cmd as WsCmd, Handle as WsHandle},
    },
    worktrees::{self, Worktree, WorktreeAsk, door::How},
};

/// Everything the local actor reacts to.
pub enum LocalCmd {
    Envelope(Envelope),
    Agents(Vec<AgentEntry>, i64),
    #[cfg_attr(not(unix), allow(dead_code))]
    Niri(NiriEvent),
    Procs(Vec<ProcPoll>, i64),
    Usage(Vec<ScopedLimit>, i64),
    /// The models Claude Code can run a session on here (`models::run`).
    Models(Vec<HostModel>),
    /// Time to look at the desktop's colours again.
    PaletteTick,
    /// How this machine is doing (`machine_loop`).
    Machine(Box<MachineReport>),
    /// What a scan of the worktrees found (`worktrees_loop`).
    Worktrees(Vec<Worktree>),
    /// A worktree was made or removed here: look again now.
    ScanWorktrees,
    Telemetry(Vec<StoreMsg>),
    Snapshot(oneshot::Sender<Snapshot>),
    Resolve(String, oneshot::Sender<Option<Session>>),
    Pids(oneshot::Sender<Vec<(String, u32)>>),
    /// Something only the hub can do; answered with its result.
    Call(Call, oneshot::Sender<Result<Reply, String>>),
    /// Whether the hub link is up right now.
    Connected(oneshot::Sender<bool>),
    /// A knowledge write made while the hub is unreachable: parked in the
    /// outbox, carried out when the link returns.
    Queue(Call),
    /// A read answered from the notes cache.
    Cached(Who, Query, oneshot::Sender<Result<Reply, String>>),
    /// A hook injection while the hub is unreachable: the session is
    /// marked for a catch-up, and a session start is served from the cache.
    OfflineInject(Who, Injection, oneshot::Sender<Option<String>>),
    /// Takes the catch-up mark of a session: since when it has been
    /// missing the hub, if it has.
    CatchUp(String, oneshot::Sender<Option<i64>>),
    /// The prompt hook of this session printed the hub's context.
    Injected(String),
    /// A `ccdash channel` connected for the Claude process `pid`; `u64`
    /// tells its connections apart.
    ChannelOpen(u32, u64, mpsc::Sender<ToChannel>),
    ChannelClosed(u32, u64),
    /// `ccdash ask` holds a prompt open: the first sender gets the ask id,
    /// the second the decision; dropping the second lets the hook go.
    Ask(
        Box<Envelope>,
        oneshot::Sender<String>,
        oneshot::Sender<Value>,
    ),
    /// The hook holding ask `id` went away.
    AskGone(String),
    /// A tool hook of the session asks whether an interrupt is pending
    /// (`i64`: the hook payload's time); taking it reports to the hub.
    /// A tool hook takes the pending interrupt; `keep` leaves it for the
    /// next hook as well.
    TakeInterrupt(String, i64, bool, oneshot::Sender<bool>),
    LinkUp,
    LinkDown,
    FromHub(Box<ToCollector>),
    /// A private chat's files are gone from this machine.
    Purged(String),
    /// A project's directory was made or deleted: report the directories.
    DirsChanged,
    /// Purge the private chats a former run left (the machine went down
    /// mid-chat): those no process runs.
    PurgeLeftovers,
}

#[derive(Clone)]
pub struct Local {
    tx: mpsc::Sender<LocalCmd>,
}

impl Local {
    pub fn sender(&self) -> mpsc::Sender<LocalCmd> {
        self.tx.clone()
    }

    pub async fn send(&self, cmd: LocalCmd) -> Result<()> {
        self.tx.send(cmd).await.ok().context("collector stopped")
    }

    pub async fn snapshot(&self) -> Result<Snapshot> {
        let (tx, rx) = oneshot::channel();
        self.send(LocalCmd::Snapshot(tx)).await?;
        rx.await.context("collector stopped")
    }

    pub async fn resolve(&self, key: &str) -> Result<Option<Session>> {
        let (tx, rx) = oneshot::channel();
        self.send(LocalCmd::Resolve(key.to_owned(), tx)).await?;
        rx.await.context("collector stopped")
    }

    /// `(session id, pid)` of live sessions on this host.
    pub async fn pids(&self) -> Result<Vec<(String, u32)>> {
        let (tx, rx) = oneshot::channel();
        self.send(LocalCmd::Pids(tx)).await?;
        rx.await.context("collector stopped")
    }

    pub async fn call(&self, call: Call) -> Result<Result<Reply, String>> {
        self.call_within(call, Duration::from_secs(15)).await
    }

    /// `call`, giving up after `limit`; the hub's late answer is dropped.
    pub async fn call_within(&self, call: Call, limit: Duration) -> Result<Result<Reply, String>> {
        let (tx, rx) = oneshot::channel();
        self.send(LocalCmd::Call(call, tx)).await?;
        match tokio::time::timeout(limit, rx).await {
            Ok(result) => result.context("collector stopped"),
            Err(_) => Ok(Err(TIMED_OUT.into())),
        }
    }

    pub async fn connected(&self) -> Result<bool> {
        let (tx, rx) = oneshot::channel();
        self.send(LocalCmd::Connected(tx)).await?;
        rx.await.context("collector stopped")
    }

    pub async fn cached(&self, who: Who, query: Query) -> Result<Result<Reply, String>> {
        let (tx, rx) = oneshot::channel();
        self.send(LocalCmd::Cached(who, query, tx)).await?;
        rx.await.context("collector stopped")
    }

    pub async fn offline_inject(&self, who: Who, what: Injection) -> Result<Option<String>> {
        let (tx, rx) = oneshot::channel();
        self.send(LocalCmd::OfflineInject(who, what, tx)).await?;
        rx.await.context("collector stopped")
    }

    pub async fn catch_up(&self, session: &str) -> Result<Option<i64>> {
        let (tx, rx) = oneshot::channel();
        self.send(LocalCmd::CatchUp(session.to_owned(), tx)).await?;
        rx.await.context("collector stopped")
    }

    /// Whether an interrupt from the panel waits for `session`'s next tool
    /// hook; true takes it, and the hook must stop the turn.
    pub async fn take_interrupt(&self, session: &str, at: i64, keep: bool) -> Result<bool> {
        let (tx, rx) = oneshot::channel();
        self.send(LocalCmd::TakeInterrupt(session.to_owned(), at, keep, tx))
            .await?;
        rx.await.context("collector stopped")
    }
}

pub const NOT_CONNECTED: &str = "the hub is not connected";
/// How long a stop waits for the sync pass that uploads the session's
/// last lines; the hub gives the whole stop 30 s.
const STOP_FLUSH_WAIT: Duration = Duration::from_secs(12);
/// How long a launch that continues a session waits for its transcript.
const LAUNCH_FLUSH_WAIT: Duration = Duration::from_secs(60);
/// A session that moves waits this long for the workspace sync, on each
/// of the two machines.
const SETTLE_WAIT: Duration = Duration::from_secs(20);
const DIRS_EVERY_MS: i64 = 60_000;
/// How often the skills on this machine are re-read.
const SKILLS_EVERY_MS: i64 = 300_000;
/// How often the desktop's colour files are looked at: two `stat`s, and the
/// theme follows a new wallpaper within this.
const PALETTE_EVERY: Duration = Duration::from_secs(3);
/// How often the fetched attachments nobody used lately are dropped.
const ATTACHMENTS_SWEEP_EVERY: Duration = Duration::from_secs(6 * 3600);
/// A pending interrupt that no tool hook took within this (a turn of text
/// alone, a lost hook) is dropped; the hub's mark went with the turn.
const INTERRUPT_KEEP_MS: i64 = 10 * 60_000;
/// How often the machine's report goes to the hub, and how often the
/// clocks are compared for a sleep in between.
const MACHINE_EVERY: Duration = Duration::from_secs(30);
const SLEEP_CHECK_EVERY: Duration = Duration::from_secs(5);
/// A sleep this long has most likely cost the hub link (the hub drops a
/// collector after 90 s of silence): reconnect at once instead of waiting
/// for the next ping to fail.
const RECONNECT_AFTER_SLEEP_MS: i64 = 30_000;
/// After a lock, the next report waits this long for the locker to say so.
const LOCKED_REPORT_AFTER: Duration = Duration::from_millis(1500);
pub const TIMED_OUT: &str = "the hub did not answer in time";

/// What the collector keeps on disk of the hub's notes.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct NotesCache {
    workspaces: Vec<WorkspaceDir>,
    /// Workspace → its live notes.
    notes: HashMap<String, Vec<Note>>,
}

/// What this collector does besides reporting, as its configuration says.
fn features(cfg: &CollectorConfig, terminal: bool) -> HostFeatures {
    HostFeatures {
        terminal,
        edit: !cfg.edit.command.is_empty(),
        attach: !cfg.attach.command.is_empty(),
        launch: !cfg.launch.command.is_empty(),
        channel: cfg.launch.channel,
        sync: cfg.sync.enable,
        workspace: cfg.workspace.enable,
        attachments: cfg.attachments.enable && cfg.hub.token_file.is_some(),
        transcribe: cfg.attachments.enable
            && cfg.hub.token_file.is_some()
            && !cfg.transcribe.command.is_empty(),
        worktrees: cfg.worktrees.enable,
        folder: cfg.worktrees.enable && !cfg.folder.command.is_empty() && actions::has_desktop(),
        worktree_files: cfg.worktrees.enable,
    }
}

/// How long `background` watches the new collector for an early exit.
#[cfg(windows)]
const BACKGROUND_SETTLE: Duration = Duration::from_secs(2);

/// Starts `ccdash collector` again with no console window (the helpers it
/// runs share that hidden console; editors and attaches get their own), its
/// output in `<state dir>\collector.log`, rewritten at each start.
///
/// # Errors
///
/// A collector already listens, or the new one could not start or exited
/// at once.
#[cfg(windows)]
pub fn background(config: Option<PathBuf>) -> Result<()> {
    use std::{
        io::Write,
        os::windows::{fs::OpenOptionsExt, process::CommandExt},
    };
    let dir = paths::state_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    // NOTE: one start at a time, from the check to the settled child: two at logon would
    // both truncate the log
    let _starting = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(dir.join("collector.start"))
        .map_err(|_| anyhow::anyhow!("another ccdash collector is starting"))?;
    // NOTE: the log is truncated below: a running collector writes to it
    if ipc::serving(&paths::api_socket()) {
        bail!("a ccdash collector is already running");
    }
    let log_path = dir.join("collector.log");
    let log = std::fs::File::create(&log_path)
        .with_context(|| format!("creating {}", log_path.display()))?;
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.arg("collector");
    if let Some(config) = config {
        command.arg("--config").arg(config);
    }
    // NOTE: or the collector holds the pipe of whoever reads this start's output, for good
    crate::win::keep_std_handles();
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .spawn()
        .context("starting the collector")?;
    // NOTE: past the checks, a window opened for this start alone (the Run key's) goes,
    // not to stand through the settling; what follows is in the log as well
    crate::win::leave_own_console();
    std::thread::sleep(BACKGROUND_SETTLE);
    if let Some(status) = child.try_wait()? {
        let message = format!("the collector exited at once ({status})");
        if let Ok(mut log) = std::fs::OpenOptions::new().append(true).open(&log_path) {
            let _ = writeln!(log, "ccdash collector --background: {message}");
        }
        bail!("{message}; see {}", log_path.display());
    }
    let _ = writeln!(
        std::io::stdout(),
        "collector running (pid {}), its log in {}",
        child.id(),
        log_path.display()
    );
    Ok(())
}

/// Where this machine keeps its workspaces: the user's home and the
/// workspace root (`[workspace] root`), under which the hub's `~/…` and
/// relative workspaces are directories here.
fn place(cfg: &CollectorConfig) -> Place {
    let text = |path: PathBuf| path.to_string_lossy().into_owned();
    Place {
        home: paths::home().map(text),
        root: cfg.workspace_root().map(text),
    }
}

pub fn run(cfg: CollectorConfig) -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(serve(Arc::new(cfg)))
}

async fn serve(cfg: Arc<CollectorConfig>) -> Result<()> {
    let dir = paths::runtime_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    fsx::set_mode(&dir, 0o700)?;
    let state_dir = paths::state_dir();
    std::fs::create_dir_all(&state_dir)?;
    fsx::set_mode(&state_dir, 0o700)?;
    let (ingest_path, api_path) = (paths::ingest_socket(), paths::api_socket());
    if ipc::serving(&api_path) {
        bail!(
            "another ccdash collector is listening on {}",
            api_path.display()
        );
    }
    let host = cfg.host();
    for key in &cfg.unknown {
        warn!("{}", crate::config::unknown_warning::<CollectorConfig>(key));
    }
    let (hub_tx, hub_rx) = mpsc::unbounded_channel();
    let (local, rx) = Local::spawn();
    let report_now = Arc::new(Notify::new());
    let worktree_scans = cfg.worktrees.enable.then(|| {
        let (asks, asked) = mpsc::channel(1);
        let (touches, touched) = mpsc::unbounded_channel();
        tokio::spawn(worktrees_loop(asked, touched, local.sender()));
        tokio::spawn(tryout_loop(local.sender()));
        (asks, touches)
    });
    let sync = start_sync(&cfg, &host, &hub_tx);
    let written = harness::Written::default();
    let record = paths::state_dir().join("harness").join("written.json");
    let writer = harness::Writer::start(record, written.clone(), hub_tx.clone());
    let workspace = start_workspace(&cfg, &host, &hub_tx, &local, written);
    #[cfg(unix)]
    let shells = crate::terminal::machine::Machine::start(&cfg, hub_tx.clone()).await;
    #[cfg(unix)]
    let features = features(&cfg, shells.is_some());
    #[cfg(not(unix))]
    let features = features(&cfg, false);
    let waits_to_go = Arc::new(Notify::new());
    tokio::spawn(media::send_loop(cfg.clone(), waits_to_go.clone()));
    tokio::spawn(run_actor(
        Actor::new(host.clone(), hub_tx, paths::notes_cache())
            .with_commands(
                cfg.launch.clone(),
                cfg.attach.command.clone(),
                cfg.edit.command.clone(),
            )
            .with_features(features)
            .with_config(cfg.clone())
            .with_media(waits_to_go)
            .with_skills(cfg.skills.plugin_dirs.clone())
            .with_harness(writer)
            .with_sync(sync.clone())
            .with_self(local.sender())
            .with_workspace(workspace.clone())
            .with_worktrees(
                worktree_scans,
                Duration::from_secs(cfg.worktrees.interval_secs.max(5)),
            )
            .with_power(cfg.power.clone(), report_now.clone())
            .with_shells(
                #[cfg(unix)]
                shells,
            ),
        rx,
    ));
    let resumed = Arc::new(Notify::new());
    tokio::spawn(link::run(
        link::Link {
            cfg: cfg.hub.clone(),
            host: host.clone(),
            terminals: cfg.niri.terminals.clone(),
            features,
            place: place(&cfg),
            unknown_keys: cfg.unknown.clone(),
            min_hub: crate::protocol::MIN_HUB,
            queue: queue::Queue::open(paths::outbox_file(), cfg.queue.max_bytes),
            resumed: resumed.clone(),
        },
        hub_rx,
        local.sender(),
    ));
    let mut disks = vec![machine::root_disk()];
    disks.extend(paths::home());
    tokio::spawn(machine_loop(
        Sampler::new(disks).collector(cfg.power.suspend, cfg.power.lock),
        local.sender(),
        resumed,
        report_now,
    ));

    let ingest = ipc::Ingest::bind(replace(&ingest_path)?)
        .with_context(|| format!("binding {}", ingest_path.display()))?;
    let api = ipc::Listener::bind(replace(&api_path)?)
        .with_context(|| format!("binding {}", api_path.display()))?;
    for addr in &cfg.telemetry.listen {
        if !addr.ip().is_loopback() {
            bail!("telemetry.listen takes loopback addresses only (it has no token): {addr}");
        }
        let listener = TcpListener::bind(addr)
            .await
            .with_context(|| format!("binding telemetry {addr}"))?;
        info!("telemetry listening on {addr}");
        let (sink, mut records) = mpsc::channel(64);
        let tx = local.sender();
        tokio::spawn(async move {
            while let Some(batch) = records.recv().await {
                if tx.send(LocalCmd::Telemetry(batch)).await.is_err() {
                    return;
                }
            }
        });
        tokio::spawn(otlp::serve(listener, sink));
    }
    let palette_tick = local.sender();
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(PALETTE_EVERY);
        // NOTE: not on the `agents` poll: that needs a working `claude`, a wallpaper does not
        while palette_tick.send(LocalCmd::PaletteTick).await.is_ok() {
            ticks.tick().await;
        }
    });
    tokio::spawn({
        let cfg = cfg.clone();
        async move {
            let mut ticks = tokio::time::interval(ATTACHMENTS_SWEEP_EVERY);
            loop {
                ticks.tick().await;
                let cfg = cfg.clone();
                match tokio::task::spawn_blocking(move || attachments::sweep(&cfg)).await {
                    Ok(0) | Err(_) => {}
                    Ok(n) => info!("attachments: dropped {n} fetched files nobody used lately"),
                }
            }
        }
    });
    tokio::spawn(ingest_loop(ingest, local.sender()));
    tokio::spawn(api::serve(api, local.clone(), cfg.clone(), sync, workspace));
    tokio::spawn(agents::run(
        cfg.agents.command.clone(),
        Duration::from_secs(cfg.agents.interval_secs.max(1)),
        local.sender(),
    ));
    if !cfg.usage.command.is_empty() {
        tokio::spawn(usage::run(
            cfg.usage.command.clone(),
            Duration::from_secs(cfg.usage.interval_secs.max(60)),
            local.sender(),
        ));
    }
    if !cfg.launch.command.is_empty() {
        tokio::spawn(models::run(
            cfg.launch.command.clone(),
            models::EVERY,
            local.sender(),
        ));
    }
    if cfg.niri.enable {
        tokio::spawn(niri::run(local.sender()));
    }
    if cfg.procs.enable {
        tokio::spawn(procs::run(
            local.clone(),
            Duration::from_secs(cfg.procs.interval_secs.max(1)),
        ));
    }
    info!(
        "ccdash collector up on {host}, sockets {} and {}, hub {}",
        ipc::address(&api_path),
        ipc::address(&ingest_path),
        cfg.hub.url
    );

    util::shutdown().await?;
    info!("shutting down");
    let _ = std::fs::remove_file(&ingest_path);
    let _ = std::fs::remove_file(&api_path);
    Ok(())
}

/// Looks at the worktrees under the workspaces it is handed, one scan at
/// a time, and gives the actor what it found.
/// How often a base checkout is brought in step with the worktree tried
/// in it.
const TRYOUT_EVERY: Duration = Duration::from_secs(2);

/// Keeps what is tried in a base checkout in step with its worktree
/// (`worktrees::tryout`), and has the worktrees looked at again when a
/// tryout ended because its worktree went.
async fn tryout_loop(tx: mpsc::Sender<LocalCmd>) {
    let dir = worktrees::tryout::dir();
    let mut tick = tokio::time::interval(TRYOUT_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        // NOTE: nothing was ever tried on most machines: no directory, no work
        if !dir.is_dir() {
            continue;
        }
        let followed = worktrees::tryout::follow(&dir).await;
        if followed.ended > 0 && tx.send(LocalCmd::ScanWorktrees).await.is_err() {
            return;
        }
    }
}

/// How long a touched worktree is left to settle before its repository is
/// read again, and the longest that waits while touches keep coming.
const TOUCH_SETTLE: Duration = Duration::from_secs(1);
const TOUCH_MAX: Duration = Duration::from_secs(3);

/// Looks at the worktrees when asked: every repository of the workspaces
/// (`asks`), or the one repository a tool just touched a worktree of
/// (`touches`), once it settled. What it finds goes to the actor, which
/// reports it when it differs from the last report.
async fn worktrees_loop(
    mut asks: mpsc::Receiver<Vec<WorkspaceDir>>,
    mut touches: mpsc::UnboundedReceiver<worktrees::RepoAt>,
    tx: mpsc::Sender<LocalCmd>,
) {
    use tokio::time::Instant;
    let mut scanner = worktrees::Scanner::default();
    let mut last: Option<Vec<Worktree>> = None;
    let mut touched: HashSet<worktrees::RepoAt> = HashSet::new();
    // The first touch still waiting, and when the touched are read.
    let mut due: Option<(Instant, Instant)> = None;
    loop {
        let settled = async {
            match due {
                Some((_, at)) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            asked = asks.recv() => {
                let Some(workspaces) = asked else { return };
                let found = scanner.scan(&workspaces).await;
                touched.clear();
                due = None;
                last = Some(found.clone());
                if tx.send(LocalCmd::Worktrees(found)).await.is_err() {
                    return;
                }
            }
            Some(repo) = touches.recv() => {
                touched.insert(repo);
                let now = Instant::now();
                let first = due.map_or(now, |(first, _)| first);
                due = Some((first, (now + TOUCH_SETTLE).min(first + TOUCH_MAX)));
            }
            () = settled => {
                due = None;
                let Some(all) = last.as_mut() else {
                    touched.clear();
                    continue;
                };
                for repo in touched.drain() {
                    scanner.rescan(all, &repo).await;
                }
                if tx.send(LocalCmd::Worktrees(all.clone())).await.is_err() {
                    return;
                }
            }
        }
    }
}

/// Reports the machine every `MACHINE_EVERY`, when asked (`report_now`),
/// and at once after a sleep, which also makes the link reconnect when the
/// sleep was long.
async fn machine_loop(
    mut sampler: Sampler,
    tx: mpsc::Sender<LocalCmd>,
    resumed: Arc<Notify>,
    report_now: Arc<Notify>,
) {
    let mut checks = tokio::time::interval(SLEEP_CHECK_EVERY);
    checks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut due = tokio::time::Instant::now();
    loop {
        tokio::select! {
            _ = checks.tick() => {}
            () = report_now.notified() => due = tokio::time::Instant::now(),
        }
        if let Some(slept) = sampler.woke() {
            info!("woke after {} s asleep", slept / 1000);
            if slept >= RECONNECT_AFTER_SLEEP_MS {
                resumed.notify_waiters();
            }
            due = tokio::time::Instant::now();
        }
        if tokio::time::Instant::now() < due {
            continue;
        }
        due += MACHINE_EVERY;
        let Ok((back, report)) = tokio::task::spawn_blocking(move || {
            let report = sampler.read();
            (sampler, report)
        })
        .await
        else {
            return;
        };
        sampler = back;
        if tx.send(LocalCmd::Machine(Box::new(report))).await.is_err() {
            return;
        }
    }
}

/// Starts keeping Claude Code's state in step with the hub (`[sync]`).
fn start_sync(
    cfg: &CollectorConfig,
    host: &str,
    hub: &mpsc::UnboundedSender<ToHub>,
) -> Option<SyncHandle> {
    if !cfg.sync.enable {
        return None;
    }
    let Some(token_file) = &cfg.hub.token_file else {
        warn!("sync is on but hub.token_file is not set: not syncing");
        return None;
    };
    let settings = sync::Settings {
        host: host.to_owned(),
        root: cfg.sync_root(),
        include: cfg.sync.include.clone(),
        exclude: cfg.sync.exclude.clone(),
        interval: Duration::from_secs(cfg.sync.interval_secs.max(1)),
        base_url: sync::base_url(&cfg.hub.url),
        token_file: PathBuf::from(util::expand_env(&token_file.to_string_lossy())),
        index: paths::state_dir().join("sync.db"),
    };
    info!(
        "syncing {} with the hub at {}",
        settings.root.display(),
        settings.base_url
    );
    sync::spawn(settings, hub.clone())
        .inspect_err(|e| warn!("sync: {e:#}"))
        .ok()
}

/// Starts keeping the workspace root in step with the hub (`[workspace]`).
fn start_workspace(
    cfg: &CollectorConfig,
    host: &str,
    hub: &mpsc::UnboundedSender<ToHub>,
    local: &Local,
    written: harness::Written,
) -> Option<WsHandle> {
    // NOTE: worktrees travel without the workspace too: the same engine,
    // with no root and only worktree units
    if !cfg.workspace.enable && !cfg.worktrees.sync {
        return None;
    }
    let what = if cfg.workspace.enable {
        "workspace sync"
    } else {
        "worktree sync"
    };
    let Some(token_file) = &cfg.hub.token_file else {
        warn!("the {what} is on but hub.token_file is not set: not syncing");
        return None;
    };
    let root = if cfg.workspace.enable {
        let Some(root) = cfg.workspace_root() else {
            warn!("the workspace sync is on but workspace.root is not set: not syncing");
            return None;
        };
        if !root.is_dir() {
            warn!(
                "the workspace sync is on but {} is not a directory: not syncing",
                root.display()
            );
            return None;
        }
        Some(root)
    } else {
        None
    };
    let settings = workspace::Settings {
        host: host.to_owned(),
        root: root.clone(),
        state: paths::state_dir().join("workspace"),
        hub_base: format!("{}/git/", sync::base_url(&cfg.hub.url)),
        token_file: PathBuf::from(util::expand_env(&token_file.to_string_lossy())),
        starting: cfg.workspace.starting(),
        written,
        worktree_sync: cfg.worktrees.sync,
        // NOTE: the hub's list of this machine's worktrees follows at once
        worktrees_changed: cfg.worktrees.enable.then(|| {
            let scans = local.sender();
            Box::new(move || {
                let _ = scans.try_send(LocalCmd::ScanWorktrees);
            }) as Box<dyn Fn() + Send>
        }),
    };
    match &root {
        Some(root) => info!(
            "syncing the workspace {} through the hub at {}",
            root.display(),
            settings.hub_base
        ),
        None => info!(
            "syncing the worktrees of this machine's workspaces through the hub at {}",
            settings.hub_base
        ),
    }
    workspace::spawn(settings, hub.clone())
        .inspect_err(|e| warn!("workspace: {e:#}"))
        .ok()
}

impl Local {
    fn spawn() -> (Self, mpsc::Receiver<LocalCmd>) {
        let (tx, rx) = mpsc::channel(1024);
        (Self { tx }, rx)
    }
}

/// Workspace name → the directories directly under it (hidden ones left
/// out), for the workspaces whose directory exists on this machine.
fn project_dirs(workspaces: &Workspaces) -> BTreeMap<String, Vec<String>> {
    workspaces
        .entries()
        .into_iter()
        .filter_map(|ws| {
            let mut names: Vec<String> = std::fs::read_dir(&ws.dir)
                .ok()?
                .filter_map(Result::ok)
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|name| !name.starts_with('.'))
                .collect();
            names.sort();
            Some((ws.name, names))
        })
        .collect()
}

fn replace(path: &Path) -> Result<&Path> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("removing stale {}", path.display()))
        }
        _ => Ok(path),
    }
}

async fn ingest_loop(mut socket: ipc::Ingest, tx: mpsc::Sender<LocalCmd>) {
    let mut buf = vec![0u8; wire::MAX_DATAGRAM + 1024];
    loop {
        let len = match socket.recv(&mut buf).await {
            Ok(len) => len,
            Err(e) => {
                warn!("ingest: {e}");
                continue;
            }
        };
        match serde_json::from_slice::<Envelope>(&buf[..len]) {
            Ok(env) if env.v == wire::VERSION => {
                if tx.send(LocalCmd::Envelope(env)).await.is_err() {
                    return;
                }
            }
            Ok(env) => debug!("ignoring envelope version {}", env.v),
            Err(e) => debug!("bad datagram: {e}"),
        }
    }
}

/// The collector's state: the mirror of this host's sessions, the live
/// channels, the held asks and pending calls.
struct Actor {
    host: String,
    /// Outbound messages, read by the link task.
    hub: mpsc::UnboundedSender<ToHub>,
    connected: bool,
    link_since: i64,
    hub_host: String,
    /// The protocol number of the hub's last welcome.
    hub_protocol: Option<u32>,
    web_url: String,
    workspaces: Workspaces,
    sessions: HashMap<String, Session>,
    rate_limits: Option<RateLimits>,
    /// The private projects, and whether this desktop leaves them out of
    /// what it shows (`snapshot`).
    private: Private,
    desktop_hides: bool,
    /// Whether the pictures Claude looks at are kept; None until a hub
    /// said (one before protocol 33 never does).
    keep_pictures: Option<media::Keep>,
    /// Tells the sender that a file waits in the spool.
    media: Arc<Notify>,
    /// Private chats of this machine not purged yet (ids only, kept on disk
    /// in `purge::pending_file`).
    private_chats: std::collections::BTreeSet<String>,
    /// Purges running, by session.
    purging: HashSet<String>,
    /// The actor's own queue, for work done off it that reports back.
    me: Option<mpsc::Sender<LocalCmd>>,
    channels: HashMap<u32, (u64, mpsc::Sender<ToChannel>)>,
    /// Held prompts by ask id: the envelope (for a resend) and the hook's
    /// decision slot.
    held: HashMap<String, (Envelope, oneshot::Sender<Value>)>,
    calls: HashMap<u64, oneshot::Sender<Result<Reply, String>>>,
    next_call: u64,
    windows: HashMap<u64, Window>,
    focused: Option<u64>,
    niri_seen: bool,
    /// The hub's live notes by workspace and slug, kept on disk too.
    notes: HashMap<String, HashMap<String, Note>>,
    cache_path: PathBuf,
    /// Sessions that asked while the hub was unreachable, with the moment
    /// the link went down; the next prompt after reconnecting catches up.
    offline: HashMap<String, i64>,
    /// When the link went down, until it comes back.
    down_at: Option<i64>,
    /// How sessions start and stop here (`[launch]`).
    launch: Launch,
    /// The whole configuration, for what works off the loop (attachments).
    cfg: Arc<CollectorConfig>,
    /// `[attach] command`, for the hub's `Open`.
    attach: Vec<String>,
    /// `[edit] command`, for the hub's `Edit`.
    edit: Vec<String>,
    /// What this collector does besides reporting, for the local snapshot.
    features: HostFeatures,
    /// The editors open for the hub's edits, by edit id: the pid of their
    /// process group, for `EditCancel`.
    edits: Arc<std::sync::Mutex<HashMap<String, u32>>>,
    /// The project directories last reported (`ToHub::Dirs`), and when
    /// they were last read.
    dirs: BTreeMap<String, Vec<String>>,
    dirs_at: i64,
    /// The skills last reported (`ToHub::Skills`), when they were read, and
    /// the plugin directories sessions start with (`[skills] plugin_dirs`).
    skills: Vec<Skill>,
    skills_at: i64,
    plugin_dirs: Vec<PathBuf>,
    /// The models last reported (`ToHub::Models`); None until Claude Code
    /// first answered.
    models: Option<Vec<HostModel>>,
    /// What walks the disk for the files Claude Code reads
    /// (`ToHub::HarnessFound`), and when it last set out.
    found: found::Reporter,
    found_at: i64,
    /// What writes the hub's instructions and skills to this disk, and
    /// when it was last told to look at them; None in the tests that need
    /// none.
    harness: Option<harness::Writer>,
    harness_at: i64,
    /// The desktop's colours last reported (`ToHub::Palette`) and their
    /// files' times when they were read.
    palette: Option<Palette>,
    palette_stamp: palette::Stamp,
    /// The sync thread, when `[sync]` is on.
    sync: Option<SyncHandle>,
    /// The workspace thread, when `[workspace]` is on.
    workspace: Option<WsHandle>,
    /// Interrupts the owner asked for, by session: when. The session's
    /// next tool hook takes one and stops the turn.
    interrupts: HashMap<String, i64>,
    /// Background jobs Claude Code lists on this machine: a session
    /// continued here keeps its saved options.
    jobs: HashSet<String>,
    /// What the panel may do to this machine's power (`[power]`).
    power: Power,
    /// The machine's last report, sent again after each welcome.
    machine: Option<MachineReport>,
    /// Asks `machine_loop` for a report now.
    report_now: Arc<Notify>,
    /// Asks `worktrees_loop` for a scan of these workspaces; None when
    /// worktrees are not reported (`[worktrees] enable`).
    worktree_scans: Option<mpsc::Sender<Vec<WorkspaceDir>>>,
    /// Tells `worktrees_loop` of a repository with a worktree a tool just
    /// touched: it is read again once it settled.
    worktree_touches: Option<mpsc::UnboundedSender<worktrees::RepoAt>>,
    /// The worktrees last reported (`ToHub::Worktrees`), None until the
    /// first scan after a welcome; when a scan was last asked for, and
    /// how far apart scans are.
    worktrees: Option<Vec<Worktree>>,
    worktrees_at: i64,
    worktrees_every_ms: i64,
    /// Reads a directory for a path typed in the panel.
    paths: completion::Reader,
    /// The shells of this machine; None when it keeps none
    /// (`[shells] enable`, or no tmux).
    #[cfg(unix)]
    shells: Option<Arc<crate::terminal::machine::Machine>>,
}

impl Actor {
    fn new(host: String, hub: mpsc::UnboundedSender<ToHub>, cache_path: PathBuf) -> Self {
        let cache: NotesCache = std::fs::read(&cache_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let notes = cache
            .notes
            .into_iter()
            .map(|(ws, notes)| (ws, notes.into_iter().map(|n| (n.slug.clone(), n)).collect()))
            .collect();
        Self {
            host,
            hub,
            connected: false,
            link_since: now_ms(),
            hub_host: String::new(),
            hub_protocol: None,
            web_url: String::new(),
            workspaces: Workspaces::from_entries(&cache.workspaces),
            sessions: HashMap::new(),
            rate_limits: None,
            private: Private::default(),
            desktop_hides: false,
            keep_pictures: None,
            media: Arc::default(),
            private_chats: purge::pending(&purge::pending_file()),
            purging: HashSet::new(),
            me: None,
            channels: HashMap::new(),
            held: HashMap::new(),
            calls: HashMap::new(),
            next_call: 0,
            windows: HashMap::new(),
            focused: None,
            niri_seen: false,
            notes,
            cache_path,
            offline: HashMap::new(),
            down_at: None,
            launch: Launch {
                command: Vec::new(),
                channel: false,
                stop: Vec::new(),
                remove: Vec::new(),
                direnv: Vec::new(),
                env: Vec::new(),
            },
            attach: Vec::new(),
            edit: Vec::new(),
            cfg: Arc::new(CollectorConfig::default()),
            features: HostFeatures::default(),
            edits: Arc::default(),
            dirs: BTreeMap::new(),
            dirs_at: 0,
            skills: Vec::new(),
            skills_at: 0,
            plugin_dirs: Vec::new(),
            models: None,
            found: found::Reporter::default(),
            found_at: 0,
            harness: None,
            harness_at: 0,
            palette: None,
            palette_stamp: (None, None),
            sync: None,
            workspace: None,
            interrupts: HashMap::new(),
            jobs: HashSet::new(),
            power: Power::default(),
            machine: None,
            report_now: Arc::new(Notify::new()),
            worktree_scans: None,
            worktree_touches: None,
            worktrees: None,
            worktrees_at: 0,
            worktrees_every_ms: 0,
            paths: completion::Reader::default(),
            #[cfg(unix)]
            shells: None,
        }
    }

    /// Takes the pending interrupt of `session` for the tool hook at `at`,
    /// telling the hub; false when none waits, or it waited too long.
    /// With `keep` it stays for the next tool hook too, until a turn
    /// boundary drops it.
    fn take_interrupt(&mut self, session: &str, at: i64, keep: bool) -> bool {
        let Some(asked) = self.interrupts.remove(session) else {
            return false;
        };
        if at - asked > INTERRUPT_KEEP_MS {
            info!("interrupt of {session} expired untaken");
            return false;
        }
        if keep {
            self.interrupts.insert(session.to_owned(), asked);
        }
        info!("interrupt of {session} taken by its hook");
        self.to_hub(ToHub::Interrupted {
            session: session.to_owned(),
            at,
        });
        true
    }

    /// A turn boundary drops a pending interrupt: the hub clears its mark
    /// on the same hooks.
    fn note_interrupt(&mut self, envelope: &Envelope) {
        let p = &envelope.payload;
        if matches!(
            p["hook_event_name"].as_str(),
            Some("UserPromptSubmit" | "Stop" | "StopFailure" | "SessionEnd")
        ) && let Some(session) = p["session_id"].as_str()
        {
            self.interrupts.remove(session);
        }
    }

    /// Tells the hub which project directories exist here: always after a
    /// welcome, else when they changed, read at most once a minute.
    fn report_dirs(&mut self, force: bool) {
        let now = now_ms();
        if !force && now - self.dirs_at < DIRS_EVERY_MS {
            return;
        }
        self.dirs_at = now;
        let dirs = project_dirs(&self.workspaces);
        if force || dirs != self.dirs {
            self.dirs = dirs.clone();
            self.to_hub(ToHub::Dirs { dirs });
        }
    }

    /// Tells the hub which skills Claude Code loads here: always after a
    /// welcome, else when they changed, read at most every five minutes.
    fn report_skills(&mut self, force: bool) {
        let now = now_ms();
        if !force && now - self.skills_at < SKILLS_EVERY_MS {
            return;
        }
        self.skills_at = now;
        let skills = skills::list(
            &crate::sync::collector::default_root(),
            &self.workspaces,
            &self.plugin_dirs,
        );
        if force || skills != self.skills {
            self.skills = skills.clone();
            self.to_hub(ToHub::Skills { skills });
        }
    }

    /// Tells the hub what lies on this disk of the files Claude Code
    /// reads, contents and all: always after a welcome, else when it
    /// changed, looked at as often as the skills are. The walk reads the
    /// disk on a thread of its own and sends what it found from there.
    fn report_found(&mut self, force: bool) {
        let now = now_ms();
        if !force && now - self.found_at < SKILLS_EVERY_MS {
            return;
        }
        // NOTE: an older hub reads none of it
        if self.hub_protocol.is_none_or(|hub| hub < found::SINCE) {
            return;
        }
        self.found_at = now;
        let roots = self.harness_roots();
        let (reporter, hub) = (self.found.clone(), self.hub.clone());
        tokio::task::spawn_blocking(move || {
            reporter.report(&roots, force, &|msg| {
                let _ = hub.send(msg);
            });
        });
    }

    /// Where instructions and skills are found and written here.
    fn harness_roots(&self) -> found::Roots {
        found::Roots::of(&crate::sync::collector::default_root(), &self.workspaces)
    }

    /// Looks whether what ccdash wrote is as it was, about every minute.
    fn check_harness(&mut self) {
        let now = now_ms();
        if now - self.harness_at < harness::EVERY_MS {
            return;
        }
        self.harness_at = now;
        if let Some(writer) = &self.harness {
            writer.check(self.harness_roots());
        }
    }

    /// Tells the hub the colours of this desktop: always after a welcome,
    /// else when their files changed.
    fn report_palette(&mut self, force: bool) {
        let cache = crate::paths::cache_dir();
        let stamp = palette::stamp(&cache);
        if !force && stamp == self.palette_stamp {
            return;
        }
        let read = palette::read(&cache);
        // NOTE: a file caught mid-write is no change: the next tick reads it
        if read.is_some() || stamp == (None, None) {
            self.palette_stamp = stamp;
            if read == self.palette && !force {
                return;
            }
            self.palette = read;
        } else if !force {
            return;
        }
        let palette = self.palette.clone();
        self.to_hub(ToHub::Palette { palette });
    }

    fn with_commands(mut self, launch: Launch, attach: Vec<String>, edit: Vec<String>) -> Self {
        self.launch = launch;
        self.attach = attach;
        self.edit = edit;
        self
    }

    fn with_config(mut self, cfg: Arc<CollectorConfig>) -> Self {
        self.cfg = cfg;
        self
    }

    fn with_features(mut self, features: HostFeatures) -> Self {
        self.features = features;
        self
    }

    fn with_skills(mut self, plugin_dirs: Vec<PathBuf>) -> Self {
        self.plugin_dirs = plugin_dirs;
        self
    }

    fn with_harness(mut self, writer: harness::Writer) -> Self {
        self.harness = Some(writer);
        self
    }

    fn with_power(mut self, power: Power, report_now: Arc<Notify>) -> Self {
        self.power = power;
        self.report_now = report_now;
        self
    }

    #[cfg(unix)]
    fn with_shells(mut self, shells: Option<Arc<crate::terminal::machine::Machine>>) -> Self {
        self.shells = shells;
        self
    }

    #[cfg(not(unix))]
    fn with_shells(self) -> Self {
        self
    }

    fn with_sync(mut self, sync: Option<SyncHandle>) -> Self {
        self.sync = sync;
        self
    }

    fn with_worktrees(
        mut self,
        scans: Option<(
            mpsc::Sender<Vec<WorkspaceDir>>,
            mpsc::UnboundedSender<worktrees::RepoAt>,
        )>,
        every: Duration,
    ) -> Self {
        let (scans, touches) = scans.unzip();
        self.worktree_scans = scans;
        self.worktree_touches = touches;
        self.worktrees_every_ms = i64::try_from(every.as_millis()).unwrap_or(i64::MAX);
        self
    }

    /// Has the worktrees looked at again: always after a welcome, else at
    /// most every `[worktrees] interval_secs`. What is found comes back
    /// as `LocalCmd::Worktrees`.
    fn scan_worktrees(&mut self, force: bool) {
        let Some(scans) = &self.worktree_scans else {
            return;
        };
        let now = now_ms();
        if force {
            self.worktrees = None;
        } else if now - self.worktrees_at < self.worktrees_every_ms {
            return;
        }
        self.worktrees_at = now;
        // NOTE: full while one scan runs and another waits: this one is skipped
        let _ = scans.try_send(self.workspaces.entries());
    }

    /// The directory of the repository a reported worktree belongs to.
    fn repo_dir(&self, worktree: &Worktree) -> Option<PathBuf> {
        let ws = self
            .workspaces
            .entries()
            .into_iter()
            .find(|ws| ws.name == worktree.workspace)?;
        Some(match &worktree.project {
            Some(project) => PathBuf::from(ws.dir).join(project),
            None => PathBuf::from(ws.dir),
        })
    }

    /// Has a worktree's repository read again a moment after a tool of a
    /// session touched it (ran in it, wrote one of its files, or named it
    /// in a command), so what the panel shows of its changes follows the
    /// session without asking again and again.
    fn note_touch(&self, envelope: &Envelope) {
        let (Some(touches), Some(all)) = (&self.worktree_touches, &self.worktrees) else {
            return;
        };
        let p = &envelope.payload;
        if !matches!(
            p["hook_event_name"].as_str(),
            Some("PostToolUse" | "PostToolUseFailure" | "Stop" | "SubagentStop")
        ) {
            return;
        }
        let input = &p["tool_input"];
        let places = [
            p["cwd"].as_str(),
            input["file_path"].as_str(),
            input["notebook_path"].as_str(),
        ];
        let command = input["command"].as_str();
        for w in all.iter().filter(|w| !w.missing) {
            let touched = places
                .iter()
                .flatten()
                .any(|place| Path::new(place).starts_with(&w.path))
                || command.is_some_and(|command| command.contains(&w.path));
            if touched && let Some(dir) = self.repo_dir(w) {
                let _ = touches.send(worktrees::RepoAt {
                    workspace: w.workspace.clone(),
                    project: w.project.clone(),
                    dir,
                });
            }
        }
    }

    /// Looks at a workspace's directory for the hub, or makes it, off the
    /// loop. What is in it is reported once the hub counts it as one.
    fn directory_ask(&self, id: String, dir: String, op: DirectoryOp) {
        let hub = self.hub.clone();
        tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let at = Path::new(&dir);
                if !at.is_absolute() {
                    return Err(format!("{dir} is no path of this machine"));
                }
                match op {
                    DirectoryOp::Look => directory::look(at).map(|facts| (Some(facts), None)),
                    DirectoryOp::Make => directory::make(at).map(|done| (None, Some(done))),
                }
            })
            .await
            .unwrap_or_else(|e| Err(format!("the machine's task failed: {e}")));
            let (facts, done, error) = match result {
                Ok((facts, done)) => (facts, done, None),
                Err(why) => (None, None, Some(why)),
            };
            if let Some(done) = &done {
                info!("workspace: {done}");
            }
            let _ = hub.send(ToHub::DirectoryAnswer {
                id,
                facts,
                done,
                error,
            });
        });
    }

    /// Makes, looks at or deletes a project's directory for the hub, off
    /// the loop; the directories are reported again after a change.
    fn project_ask(&mut self, id: String, workspace: &str, name: String, op: ProjectOp) {
        let root = self.workspaces.dir(workspace).map(PathBuf::from);
        let live: Vec<String> = self
            .sessions
            .values()
            .filter(|s| s.host == self.host && s.activity != crate::model::Activity::Gone)
            .map(|s| s.cwd.clone())
            .collect();
        let (hub, me, workspace) = (self.hub.clone(), self.me.clone(), workspace.to_owned());
        tokio::spawn(async move {
            let answer = |facts, done, error| ToHub::ProjectAnswer {
                id: id.clone(),
                facts,
                done,
                error,
            };
            let Some(root) = root else {
                let why = format!("this machine has no directory of {workspace}");
                let _ = hub.send(answer(None, None, Some(why)));
                return;
            };
            let changes = !matches!(op, ProjectOp::Inspect);
            let result = tokio::task::spawn_blocking(move || match op {
                ProjectOp::Create => projects::create(&root, &name).map(|d| (None, Some(d))),
                ProjectOp::Inspect => {
                    projects::inspect(&root, &name, &live).map(|f| (Some(f), None))
                }
                ProjectOp::Delete { force } => {
                    projects::delete(&root, &name, &live, force).map(|d| (None, Some(d)))
                }
                ProjectOp::Rename { to } => {
                    projects::rename(&root, &name, &to, &live).map(|d| (None, Some(d)))
                }
            })
            .await
            .unwrap_or_else(|e| Err(format!("the machine's task failed: {e}")));
            let msg = match result {
                Ok((facts, done)) => {
                    if let Some(done) = &done {
                        info!("project: {done}");
                    }
                    answer(facts, done, None)
                }
                Err(e) => answer(None, None, Some(e)),
            };
            let _ = hub.send(msg);
            if changes && let Some(me) = me {
                let _ = me.send(LocalCmd::DirsChanged).await;
            }
        });
    }

    /// Answers the hub about a worktree: what it holds, its removal, its
    /// directory or a file of it shown here.
    /// Only a worktree of the last report is looked at or touched, so the
    /// hub cannot point this machine at a path of its choosing.
    fn worktree_ask(&mut self, id: String, path: &str, what: WorktreeAsk) {
        let known = self
            .worktrees
            .as_ref()
            .and_then(|all| all.iter().find(|w| w.path == path))
            .cloned();
        let repo = known.as_ref().and_then(|w| self.repo_dir(w));
        let (hub, scans, entries) = (
            self.hub.clone(),
            self.worktree_scans.clone(),
            self.workspaces.entries(),
        );
        let sync = self.workspace.clone();
        let folder = self.cfg.folder.clone();
        let path = PathBuf::from(path);
        tokio::spawn(async move {
            let answer = |changes, done, error| ToHub::WorktreeAnswer {
                id: id.clone(),
                changes,
                done,
                error,
            };
            let (Some(_), Some(repo)) = (known, repo) else {
                let why = "this machine reports no worktree at that path".to_owned();
                let _ = hub.send(answer(None, None, Some(why)));
                return;
            };
            let message = match what {
                WorktreeAsk::Changes | WorktreeAsk::Summary => {
                    match worktrees::changes::of(&path, what == WorktreeAsk::Changes).await {
                        Ok(changes) => answer(Some(Box::new(changes)), None, None),
                        Err(why) => answer(None, None, Some(why)),
                    }
                }
                WorktreeAsk::File { file } => match worktrees::changes::file(&path, &file).await {
                    Ok(changes) => answer(Some(Box::new(changes)), None, None),
                    Err(why) => answer(None, None, Some(why)),
                },
                WorktreeAsk::Try | WorktreeAsk::Back => {
                    let dir = worktrees::tryout::dir();
                    let done = match what {
                        WorktreeAsk::Try => worktrees::tryout::start(&dir, &repo, &path).await,
                        _ => worktrees::tryout::stop(&dir, &repo).await,
                    };
                    match done {
                        Ok(done) => {
                            info!("{}: {done}, for the panel", repo.display());
                            // NOTE: the hub's list says so at once, and the base checkout
                            // travels where the workspace does
                            if let Some(scans) = scans {
                                let _ = scans.try_send(entries);
                            }
                            if let Some(sync) = &sync {
                                sync.send(WsCmd::Look);
                            }
                            answer(None, Some(done), None)
                        }
                        Err(why) => answer(None, None, Some(why)),
                    }
                }
                WorktreeAsk::Show | WorktreeAsk::ShowFile { .. } => {
                    let done = match &what {
                        WorktreeAsk::ShowFile { file } => {
                            actions::show_file(&folder, &path, file).await
                        }
                        _ => actions::show_dir(&folder.command, &path).await,
                    };
                    match done {
                        Ok(done) => answer(None, Some(done), None),
                        Err(why) => answer(None, None, Some(why)),
                    }
                }
                WorktreeAsk::Remove => {
                    match worktrees::door::remove_at(&repo, &path, How::default()).await {
                        Ok(done) => {
                            info!("{}: {done}, for the panel", repo.display());
                            // NOTE: the hub's list follows at once, and the
                            // removal travels where the worktree did
                            if let Some(scans) = scans {
                                let _ = scans.try_send(entries);
                            }
                            if let Some(sync) = &sync {
                                sync.send(WsCmd::Look);
                            }
                            answer(None, Some(done), None)
                        }
                        Err(e) => answer(None, None, Some(format!("{e:#}"))),
                    }
                }
            };
            let _ = hub.send(message);
        });
    }

    /// Tells the hub what a scan found, when it differs from the last
    /// report.
    fn report_worktrees(&mut self, found: Vec<Worktree>) {
        if self.worktrees.as_ref() != Some(&found) {
            self.worktrees = Some(found.clone());
            self.to_hub(ToHub::Worktrees { worktrees: found });
        }
    }

    fn with_workspace(mut self, workspace: Option<WsHandle>) -> Self {
        self.workspace = workspace;
        self
    }

    /// Gives the actor its own queue; a former run's private chats are
    /// purged a little after the start.
    fn with_self(mut self, me: mpsc::Sender<LocalCmd>) -> Self {
        if !self.private_chats.is_empty() {
            let later = me.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let _ = later.send(LocalCmd::PurgeLeftovers).await;
            });
        }
        self.me = Some(me);
        self
    }

    /// Tells `kick` whenever a file waits in the spool.
    fn with_media(mut self, kick: Arc<Notify>) -> Self {
        self.media = kick;
        self
    }

    /// A hook of a private chat: its files stay home from now on, and once
    /// it ends they go.
    fn note_private(&mut self, env: &Envelope) {
        if !env.private {
            return;
        }
        let Some(id) = env.payload["session_id"].as_str().map(str::to_owned) else {
            return;
        };
        if let Some(sync) = &self.sync {
            sync.keep_home(&id);
        }
        if self.private_chats.insert(id.clone()) {
            purge::keep_pending(&purge::pending_file(), &self.private_chats);
        }
        if env.payload["hook_event_name"] == "SessionEnd" {
            self.purge_chat(&id);
        }
    }

    /// Deletes the private chat `id` from this machine once no process
    /// writes to it: a background job is removed from Claude Code first.
    fn purge_chat(&mut self, id: &str) {
        if !paths::plain_session_id(id) || !self.purging.insert(id.to_owned()) {
            return;
        }
        let session = self.sessions.get(id).cloned();
        let short = session.as_ref().and_then(|s| s.short_id.clone());
        let pid = session.as_ref().and_then(|s| s.pid);
        let job = session
            .as_ref()
            .is_some_and(|s| s.kind == crate::model::Kind::Background);
        let remove = self.launch.remove.clone();
        let (me, id) = (self.me.clone(), id.to_owned());
        tokio::spawn(async move {
            if job
                && let Some(short) = &short
                && !remove.is_empty()
            {
                // NOTE: the job would keep its conversation to wake it from
                if let Err(e) = actions::run_with(&remove, short).await {
                    warn!("removing the private chat's job {short}: {e}");
                }
            }
            for _ in 0..60 {
                if !pid_alive(pid) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            // NOTE: Claude Code writes its last lines as it exits
            tokio::time::sleep(Duration::from_secs(1)).await;
            let (root, state, gone) = (
                crate::sync::collector::default_root(),
                paths::state_dir(),
                id.clone(),
            );
            let result = tokio::task::spawn_blocking(move || {
                purge::purge(&root, &state, &gone, short.as_deref())
            })
            .await;
            match result {
                Ok(Ok(purged)) => info!(
                    "private chat {} purged: {} files, {} prompt history lines",
                    &id[..8.min(id.len())],
                    purged.removed,
                    purged.history_lines
                ),
                Ok(Err(e)) => warn!("purging private chat {id}: {e:#}"),
                Err(e) => warn!("purging private chat {id}: {e}"),
            }
            if let Some(me) = me {
                let _ = me.send(LocalCmd::Purged(id)).await;
            }
        });
    }

    /// Purges the private chats left from a former run that no process
    /// runs now.
    fn purge_leftovers(&mut self) {
        // NOTE: Claude Code's own registry: the hub's mirror may not be here yet
        let mut running: HashSet<String> = HashSet::new();
        let registry = crate::sync::collector::default_root().join("sessions");
        for file in std::fs::read_dir(registry).into_iter().flatten().flatten() {
            let entry: Option<Value> = std::fs::read(file.path())
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok());
            if let Some(entry) = entry
                && let Some(id) = entry["sessionId"].as_str()
                && pid_alive(entry["pid"].as_u64().and_then(|p| u32::try_from(p).ok()))
            {
                running.insert(id.to_owned());
            }
        }
        let left: Vec<String> = self
            .private_chats
            .iter()
            .filter(|id| !running.contains(*id))
            .cloned()
            .collect();
        for id in left {
            self.purge_chat(&id);
        }
    }

    fn kick_sync(&self, cmd: SyncCmd) {
        if let Some(sync) = &self.sync {
            sync.send(cmd);
        }
    }

    fn kick_workspace(&self, cmd: WsCmd) {
        if let Some(ws) = &self.workspace {
            ws.send(cmd);
        }
    }

    /// Has the files a tool call left in the spool sent, or, where the
    /// pictures Claude looks at are not kept, takes them back out.
    fn note_media(&self, envelope: &mut Envelope) {
        if envelope.payload["hook_event_name"] != "PostToolUse" {
            return;
        }
        let pictures = crate::attachments::pictures(&envelope.payload);
        if !pictures.is_empty() && !self.keeps_pictures(&envelope.payload) {
            for one in &pictures {
                media::drop_job(&paths::state_dir(), &one.id);
            }
            if let Value::Object(map) = &mut envelope.payload {
                map.remove(crate::attachments::PICTURES_KEY);
            }
            return;
        }
        if !pictures.is_empty() || envelope.payload["tool_name"] == "SendUserFile" {
            self.media.notify_one();
        }
    }

    /// Whether the pictures of the session a hook's payload is from are kept.
    fn keeps_pictures(&self, payload: &Value) -> bool {
        if !self.features.attachments {
            return false;
        }
        let Some(keep) = &self.keep_pictures else {
            return true;
        };
        let session = payload["session_id"]
            .as_str()
            .and_then(|id| self.sessions.get(id));
        keep.at(
            session.and_then(|s| s.workspace.as_deref()),
            session.and_then(|s| s.project.as_deref()),
        )
    }

    /// Notes tool calls in flight (PreToolUse without PostToolUse yet), so
    /// the workspace sync does not apply under a running tool.
    fn note_tool(&self, envelope: &Envelope) {
        let Some(ws) = &self.workspace else {
            return;
        };
        let p = &envelope.payload;
        let (Some(session), Some(event)) =
            (p["session_id"].as_str(), p["hook_event_name"].as_str())
        else {
            return;
        };
        let key = match p["agent_id"].as_str() {
            Some(agent) => format!("{session}:{agent}"),
            None => session.to_owned(),
        };
        match event {
            "PreToolUse" => {
                if let Some(cwd) = p["cwd"].as_str() {
                    ws.busy.start(&key, cwd, envelope.ts);
                }
            }
            "PostToolUse" | "PostToolUseFailure" => ws.busy.end(&key),
            "SessionEnd" => ws.busy.end_session(session),
            _ => {}
        }
    }

    /// The git branch of a session's directory: the one the hub knows,
    /// else the one reported with it.
    fn branch_of(&self, session: Option<&str>, cwd: Option<&str>) -> Option<String> {
        let dir = session
            .and_then(|id| self.sessions.get(id))
            .map(|s| s.cwd.as_str())
            .filter(|c| !c.is_empty())
            .or(cwd)?;
        git::branch(Path::new(dir))
    }

    /// Whether job `id` can continue on its saved options here: Claude Code
    /// lists it, and the settings file a launched one names is still there.
    fn has_saved_options(&self, id: &str) -> bool {
        let from_a_terminal = self.sessions.get(id).is_some_and(|s| !s.launched);
        self.jobs.contains(id) && (from_a_terminal || actions::settings_kept(id))
    }

    /// Starts `spec` in the background and tells the hub what came of it;
    /// a session to continue is synced first (it may have run elsewhere).
    fn launch(&self, launch: String, mut spec: LaunchSpec) {
        let (hub, cfg) = (self.hub.clone(), self.launch.clone());
        let whole = self.cfg.clone();
        let jobs = self.jobs.clone();
        let inside = self.workspaces.locate(&self.host, &spec.cwd).is_some();
        let sync = self.sync.clone().filter(|_| spec.resume.is_some());
        tokio::spawn(async move {
            if let Some(sync) = sync
                && !sync.flush(LAUNCH_FLUSH_WAIT).await
            {
                warn!("launch {launch}: the sync pass did not finish in time");
            }
            let allow = if whole.attachments.enable {
                vec![attachments::read_rule(&whole)]
            } else {
                Vec::new()
            };
            let prompt = std::mem::take(&mut spec.prompt);
            spec.prompt = tokio::task::spawn_blocking({
                let (whole, prompt) = (whole.clone(), prompt.clone());
                move || attachments::materialize(&whole, &prompt)
            })
            .await
            .unwrap_or(prompt);
            let result = if inside {
                actions::launch(&cfg, &spec, &jobs, &allow).await
            } else {
                Err(format!("{} is outside every ccdash workspace", spec.cwd))
            };
            match &result {
                Ok(id) => info!("launch {launch}: started {id} in {}", spec.cwd),
                Err(e) => warn!("launch {launch} in {}: {e}", spec.cwd),
            }
            let _ = hub.send(ToHub::Launched {
                launch,
                session: result.as_ref().ok().cloned(),
                error: result.err(),
            });
        });
    }

    /// Tells the hub once both syncs are in step here, or what was not
    /// when the wait was over.
    fn settle(&self, launch: String) {
        let (hub, sync, workspace) = (self.hub.clone(), self.sync.clone(), self.workspace.clone());
        tokio::spawn(async move {
            if let Some(sync) = sync
                && !sync.flush(STOP_FLUSH_WAIT).await
            {
                warn!("launch {launch}: the sync pass did not finish in time");
            }
            let behind = match workspace {
                Some(ws) => ws.settle(SETTLE_WAIT).await,
                None => Vec::new(),
            };
            if !behind.is_empty() {
                warn!("launch {launch}: not in step yet: {}", behind.join(", "));
            }
            let _ = hub.send(ToHub::Settled { launch, behind });
        });
    }

    /// The session goes on on another machine: its job here goes.
    fn left(&self, id: String) {
        let remove = self.launch.remove.clone();
        tokio::spawn(async move {
            let claude_dir = crate::sync::collector::default_root();
            if actions::drop_job(&remove, &claude_dir, &id).await {
                info!("{id} went on on another machine: its job here is gone");
            }
        });
    }

    fn stop(&self, id: String) {
        let hub = self.hub.clone();
        let Some(session) = self.sessions.get(&id).cloned() else {
            let _ = hub.send(ToHub::Stopped {
                session: id,
                error: Some("this host does not know the session".into()),
            });
            return;
        };
        let (stop, remove) = (self.launch.stop.clone(), self.launch.remove.clone());
        let sync = self.sync.clone();
        tokio::spawn(async move {
            let result = actions::stop(&stop, &remove, &session).await;
            match &result {
                Ok(how) => info!("stopping {id}: {how}"),
                Err(e) => warn!("stopping {id}: {e}"),
            }
            // NOTE: the hub has the final bytes when the panel says stopped
            if result.is_ok()
                && let Some(sync) = sync
                && !sync.flush(STOP_FLUSH_WAIT).await
            {
                warn!("stopping {id}: the sync pass did not finish in time");
            }
            let _ = hub.send(ToHub::Stopped {
                session: id,
                error: result.err(),
            });
        });
    }

    /// Opens the draft in the machine's editor (`[edit] command`) and
    /// answers with `Edited` when it closes.
    fn edit(&self, id: String, key: String, text: String) {
        let (hub, cfg, edits) = (self.hub.clone(), self.edit.clone(), self.edits.clone());
        tokio::spawn(async move {
            let opened = {
                let (id, edits) = (id.clone(), edits.clone());
                move |pid: u32| {
                    edits
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(id, pid);
                }
            };
            let result = actions::edit(&cfg, &id, &text, opened).await;
            edits.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            match &result {
                Ok(_) => info!("edit {id}: the editor closed with text"),
                Err(e) => warn!("edit {id}: {e}"),
            }
            let _ = hub.send(ToHub::Edited {
                id,
                key,
                text: result.as_ref().ok().cloned(),
                error: result.err(),
            });
        });
    }

    /// Ends the editor of edit `id` (its process group): `edit` then
    /// reports it closed without text.
    fn cancel_edit(&self, id: &str) {
        let pid = self
            .edits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .copied();
        match pid {
            Some(pid) => {
                info!("edit {id}: cancelled, ending the editor ({pid})");
                actions::end_group(pid);
            }
            None => info!("edit {id}: cancelled, no editor open here"),
        }
    }

    fn open(&self, id: &str) {
        let Some(session) = self.sessions.get(id).cloned() else {
            warn!("open: no session {id} on this host");
            return;
        };
        let attach = self.attach.clone();
        tokio::spawn(async move {
            if let Err(e) = actions::open_session(&session, &attach).await {
                warn!("open {}: {e:#}", session.id);
            }
        });
    }

    /// Carries out the hub's `Power` `id` and answers with `PowerDone`.
    /// A suspend lets the state sync hand over what is pending first and
    /// answers before the freeze; a lock makes the machine report again at
    /// once, with the session locked.
    fn power(&self, id: String, action: PowerAction) {
        let hub = self.hub.clone();
        let allowed = match action {
            PowerAction::Suspend => self.power.suspend,
            PowerAction::Lock => self.power.lock,
        };
        if !allowed {
            let _ = hub.send(ToHub::PowerDone {
                id,
                error: Some(format!(
                    "this machine does not allow it (`[power] {}`)",
                    action.name()
                )),
            });
            return;
        }
        let power = self.power.clone();
        let sync = self.sync.clone();
        let report_now = self.report_now.clone();
        tokio::spawn(async move {
            let result = match action {
                PowerAction::Suspend => {
                    if let Some(sync) = sync
                        && !sync.flush(STOP_FLUSH_WAIT).await
                    {
                        warn!("suspend: the sync pass did not finish in time");
                    }
                    actions::suspend(&power.suspend_command).await
                }
                PowerAction::Lock => match tokio::task::spawn_blocking(display_session).await {
                    Ok(Some(session)) => actions::lock(&power.lock_command, &session.id).await,
                    _ => Err("no graphical session to lock on this machine".into()),
                },
            };
            match &result {
                Ok(()) => info!("{} for the panel", action.name()),
                Err(e) => warn!("{}: {e}", action.name()),
            }
            let _ = hub.send(ToHub::PowerDone {
                id,
                error: result.err(),
            });
            if action == PowerAction::Lock {
                // NOTE: the locker sets LockedHint once its surface is up
                tokio::time::sleep(LOCKED_REPORT_AFTER).await;
                report_now.notify_one();
            }
        });
    }

    fn to_hub(&self, msg: ToHub) {
        let _ = self.hub.send(msg);
    }

    /// Writes the notes cache; a torn file would only cost offline reads.
    fn save_cache(&self) {
        let cache = NotesCache {
            workspaces: self.workspaces.entries(),
            notes: self
                .notes
                .iter()
                .map(|(ws, notes)| (ws.clone(), notes.values().cloned().collect()))
                .collect(),
        };
        let tmp = self.cache_path.with_extension("json.tmp");
        let result = serde_json::to_vec(&cache)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(&tmp, bytes))
            .and_then(|()| fsx::set_mode(&tmp, 0o600))
            .and_then(|()| std::fs::rename(&tmp, &self.cache_path));
        if let Err(e) = result {
            warn!("notes cache: {e}");
        }
    }

    /// The cached live notes of the workspace holding `cwd`.
    fn cached_notes(&self, who: &Who) -> Result<(String, Option<String>, Vec<Note>), String> {
        let cwd = who
            .pid
            .and_then(|pid| self.sessions.values().find(|s| s.pid == Some(pid)))
            .map(|s| s.cwd.clone())
            .or_else(|| {
                who.session
                    .as_deref()
                    .and_then(|id| self.sessions.get(id))
                    .map(|s| s.cwd.clone())
            })
            .or_else(|| who.cwd.clone())
            .ok_or("cannot tell which session is asking")?;
        let (ws, project) = self
            .workspaces
            .locate(&self.host, &cwd)
            .ok_or_else(|| self.workspaces.outside(&self.host, &cwd))?;
        let notes = self
            .notes
            .get(&ws)
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        Ok((ws, project, notes))
    }

    fn cached(&self, who: &Who, query: &Query) -> Result<Reply, String> {
        let (_, _, notes) = self.cached_notes(who)?;
        if let Some(slug) = &query.slug {
            let note = notes
                .into_iter()
                .find(|n| &n.slug == slug)
                .ok_or_else(|| format!("no note {slug:?} in the offline cache"))?;
            return Ok(Reply::Note(Box::new(knowledge::NoteView {
                note,
                links: Vec::new(),
                backlinks: Vec::new(),
            })));
        }
        Ok(Reply::Hits(knowledge::search_cached(&notes, query)))
    }

    fn offline_inject(&mut self, who: &Who, what: &Injection) -> Option<String> {
        if let Some(session) = &who.session {
            self.offline
                .entry(session.clone())
                .or_insert(self.link_since);
        }
        match what {
            Injection::SessionStart => {
                let (ws, project, notes) = self.cached_notes(who).ok()?;
                let cards: Vec<knowledge::Card> = notes.iter().map(Note::card).collect();
                knowledge::session_start(&cards, &ws, project.as_deref(), now_ms()).map(|text| {
                    format!(
                        "{text}
(The ccdash hub is unreachable; this comes from the collector's cache and writes are queued.)
"
                    )
                })
            }
            _ => None,
        }
    }

    /// Whether this desktop shows `s`: not a private project's session
    /// on a machine whose desktop leaves them out.
    fn shown(&self, s: &Session) -> bool {
        !self.desktop_hides
            || !s
                .workspace
                .as_deref()
                .is_some_and(|ws| self.private.holds(ws, s.project.as_deref()))
    }

    fn snapshot(&self, now: i64) -> Snapshot {
        let mut sessions: Vec<Session> = self
            .sessions
            .values()
            .filter(|s| self.shown(s))
            .cloned()
            .collect();
        sessions.sort_by_key(|s| s.started_at);
        Snapshot {
            host: self.host.clone(),
            now,
            workspaces: self.workspaces.names(),
            workspace_names: BTreeMap::new(),
            hosts: vec![HostStatus {
                name: self.host.clone(),
                connected: self.connected,
                since: self.link_since,
                rtt_ms: None,
                palette: self.palette.clone(),
                machine: self.machine.clone(),
                power: None,
                wake: None,
                features: self.features,
                place: Place::default(),
                protocol: Some(crate::protocol::VERSION),
                refused: None,
                unknown_keys: self.cfg.unknown.clone(),
            }],
            sessions,
            rate_limits: self.rate_limits.clone(),
            // NOTE: of its hub a collector knows the name and the protocol number only
            hub: self.hub_protocol.map(|protocol| HubStatus {
                name: self.hub_host.clone(),
                started_at: 0,
                machine: None,
                features: HubFeatures::default(),
                protocol,
                min_collector: 0,
                unknown_keys: Vec::new(),
            }),
            drafts: Vec::new(),
        }
    }

    /// Finds a session by full id, background short id, or unique id prefix.
    fn resolve(&self, key: &str) -> Option<&Session> {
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

    fn take(&mut self, msg: ToCollector) {
        match msg {
            ToCollector::Welcome {
                v,
                host,
                web_url,
                workspaces,
            } => {
                self.hub_host = host;
                self.hub_protocol = Some(v);
                self.web_url = web_url;
                self.workspaces = Workspaces::from_entries(&workspaces);
                // NOTE: notes of a workspace this machine no longer serves leave its cache
                let served: Vec<String> = self.workspaces.names();
                let before = self.notes.len();
                self.notes.retain(|ws, _| served.contains(ws));
                if self.notes.len() != before {
                    self.save_cache();
                }
                self.kick_workspace(WsCmd::Workspaces(
                    workspaces
                        .iter()
                        .map(|w| (w.name.clone(), PathBuf::from(&w.dir)))
                        .collect(),
                ));
                self.report_dirs(true);
                self.report_skills(true);
                self.report_found(true);
                self.scan_worktrees(true);
                self.report_palette(true);
                if let Some(models) = self.models.clone() {
                    self.to_hub(ToHub::Models { models });
                }
                #[cfg(unix)]
                if let Some(shells) = &self.shells {
                    shells.report();
                }
                if let Some(report) = &self.machine {
                    self.to_hub(ToHub::Machine {
                        report: Box::new(report.clone()),
                    });
                }
            }
            ToCollector::Notes { workspace, notes } => {
                self.notes.insert(
                    workspace,
                    notes.into_iter().map(|n| (n.slug.clone(), n)).collect(),
                );
                self.save_cache();
            }
            ToCollector::NoteChanged { note } => {
                let live = matches!(
                    note.status,
                    knowledge::Status::Active | knowledge::Status::Stale
                );
                let map = self.notes.entry(note.workspace.clone()).or_default();
                if live {
                    map.insert(note.slug.clone(), *note);
                } else {
                    map.remove(&note.slug);
                }
                self.save_cache();
            }
            ToCollector::HarnessWanted { entries, gone } => {
                if let Some(writer) = &self.harness {
                    writer.wanted(self.harness_roots(), entries, gone);
                }
            }
            ToCollector::HarnessFiles(body) => {
                if let Some(writer) = &self.harness {
                    writer.files(self.harness_roots(), body);
                }
            }
            ToCollector::Purge { session } => self.purge_chat(&session),
            ToCollector::KeepPictures { on, places } => {
                self.keep_pictures = Some(media::Keep { on, places });
            }
            ToCollector::ProjectAsk {
                id,
                workspace,
                name,
                op,
            } => self.project_ask(id, &workspace, name, op),
            ToCollector::DirectoryAsk { id, dir, op } => self.directory_ask(id, dir, op),
            ToCollector::PathAsk { id, dir, name } => {
                self.paths
                    .answer(self.hub.clone(), &self.workspaces, id, dir, name);
            }
            ToCollector::Private { projects, hidden } => {
                self.private = Private::from_pairs(projects);
                self.desktop_hides = hidden;
            }
            ToCollector::Snapshot {
                sessions,
                rate_limits,
            } => {
                self.sessions = sessions.into_iter().map(|s| (s.id.clone(), s)).collect();
                self.rate_limits = rate_limits;
            }
            ToCollector::Update { update } => match *update {
                Update::Session { session } => {
                    if session.host == self.host {
                        self.sessions.insert(session.id.clone(), *session);
                    }
                }
                Update::Removed { id, .. } => {
                    self.sessions.remove(&id);
                }
                Update::RateLimits { rate_limits } => {
                    self.rate_limits = Some(rate_limits);
                }
                Update::Hosts { .. }
                | Update::Hub { .. }
                | Update::Notes { .. }
                | Update::Draft { .. }
                | Update::Worktrees { .. }
                | Update::Terminals { .. }
                | Update::Settings
                | Update::Workspaces { .. }
                | Update::Harness { .. }
                | Update::Launch { .. } => {}
            },
            ToCollector::Say { pid, text } => {
                if let Some((_, tx)) = self.channels.get(&pid) {
                    let (tx, cfg) = (tx.clone(), self.cfg.clone());
                    // NOTE: off the loop: a prompt's attachments are fetched first
                    tokio::spawn(async move {
                        let text = tokio::task::spawn_blocking(move || {
                            attachments::materialize(&cfg, &text)
                        })
                        .await;
                        let sent = match text {
                            Ok(text) => tx.send(ToChannel::Say { text }).await.is_ok(),
                            Err(_) => false,
                        };
                        if !sent {
                            warn!("channel of pid {pid} is not taking messages");
                        }
                    });
                }
            }
            ToCollector::Decision { id, decision } => {
                if let Some((_, decide)) = self.held.remove(&id) {
                    let _ = decide.send(decision);
                }
            }
            ToCollector::AskRelease { id } => {
                self.held.remove(&id);
            }
            ToCollector::Title { session, title } => {
                if let Some(path) = paths::pending_title(&session) {
                    let result = std::fs::create_dir_all(path.parent().expect("titles dir"))
                        .and_then(|()| std::fs::write(&path, &title));
                    if let Err(e) = result {
                        warn!("queueing a title: {e}");
                    }
                }
            }
            ToCollector::Result { id, result } => {
                if let Some(reply) = self.calls.remove(&id) {
                    let _ = reply.send(result);
                }
            }
            ToCollector::Launch {
                launch,
                cwd,
                prompt,
                model,
                permission_mode,
                effort,
                resume,
                private,
                name,
                was,
            } => {
                // NOTE: a session that starts idle or under a given title is a restart: never on old options
                let saved = !private
                    && name.is_none()
                    && !prompt.trim().is_empty()
                    && model.is_none()
                    && permission_mode.is_none()
                    && effort.is_none()
                    && resume
                        .as_deref()
                        .is_some_and(|id| self.has_saved_options(id));
                // NOTE: a session goes on without the directory it was in (a worktree not here)
                let cwd = if Path::new(&cwd).is_dir() || resume.is_none() {
                    cwd
                } else {
                    self.workspaces
                        .locate(&self.host, &cwd)
                        .and_then(|(ws, _)| self.workspaces.dir(&ws))
                        .unwrap_or(cwd)
                };
                let was = if saved || resume.is_none() {
                    Was::default()
                } else {
                    was
                };
                let spec = LaunchSpec {
                    cwd,
                    prompt,
                    model: model.or(was.model),
                    permission_mode,
                    effort: effort.or(was.effort),
                    resume,
                    name,
                    nonce: launch.clone(),
                    private,
                    saved,
                };
                self.launch(launch, spec);
            }
            ToCollector::Stop { session, .. } => self.stop(session),
            ToCollector::Settle { launch } => self.settle(launch),
            ToCollector::Left { session } => self.left(session),
            ToCollector::Interrupt { session, at } => {
                let call = self.sessions.get(&session).and_then(|s| {
                    let tool = s.tool.as_ref().filter(|t| t.name == "Bash")?;
                    Some((s.pid?, tool.started_at))
                });
                self.interrupts.insert(session, at);
                // NOTE: its exit fires the tool hook that takes the interrupt
                if let Some((pid, since)) = call {
                    tokio::spawn(async move {
                        let ended = procs::end_tool_shells(pid, since).await;
                        info!("interrupt: asked {ended} shell(s) of {pid} to stop");
                    });
                }
            }
            ToCollector::Open { session } => self.open(&session),
            ToCollector::Edit { id, key, text } => self.edit(id, key, text),
            ToCollector::EditCancel { id } => self.cancel_edit(&id),
            ToCollector::Power { id, action } => self.power(id, action),
            ToCollector::WorktreeAsk { id, path, what } => self.worktree_ask(id, &path, what),
            ToCollector::Terminal { ask, id, what } => {
                #[cfg(unix)]
                if let Some(shells) = &self.shells {
                    shells.ask(ask, id, what);
                    return;
                }
                let _ = (id, what);
                self.to_hub(ToHub::TerminalAnswer {
                    ask,
                    error: Some(format!("{} keeps no shells", self.host)),
                });
            }
            ToCollector::Transcribe { id, attachment } => {
                let (hub, cfg) = (self.hub.clone(), self.cfg.clone());
                tokio::spawn(async move {
                    let result = tokio::task::spawn_blocking(move || {
                        attachments::transcribe(&cfg, &attachment)
                    })
                    .await
                    .unwrap_or_else(|e| Err(format!("the transcription broke off: {e}")));
                    match &result {
                        Ok(text) => info!("{id}: {} characters heard", text.chars().count()),
                        Err(e) => warn!("{id}: {e}"),
                    }
                    let _ = hub.send(ToHub::Transcribed {
                        id,
                        text: result.as_ref().ok().cloned(),
                        error: result.err(),
                    });
                });
            }
            ToCollector::SyncChanged { .. } => self.kick_sync(SyncCmd::Changed),
            ToCollector::SyncResync => self.kick_sync(SyncCmd::Resync),
            ToCollector::WorkspaceSetup { setup } => self.kick_workspace(WsCmd::Setup(*setup)),
            ToCollector::WorkspaceChanged { unit, host, .. } => {
                self.kick_workspace(WsCmd::Changed { unit, host });
            }
            ToCollector::WorkspaceResync { unit } => self.kick_workspace(WsCmd::Resync(unit)),
            ToCollector::WorkspaceResolve {
                id,
                unit,
                path,
                blob,
            } => {
                if self.workspace.is_some() {
                    self.kick_workspace(WsCmd::Resolve {
                        id,
                        unit,
                        path,
                        blob,
                    });
                } else {
                    self.to_hub(ToHub::WorkspaceResolved {
                        id,
                        error: Some("this machine does not sync its workspace".into()),
                    });
                }
            }
            ToCollector::WorkspaceHeld {
                unit,
                action,
                commit,
            } => {
                self.kick_workspace(WsCmd::Held {
                    unit,
                    action,
                    commit,
                });
            }
            ToCollector::WorkspaceAdopt { unit } => {
                self.kick_workspace(WsCmd::Adopt { unit, prefer: None })
            }
            ToCollector::SyncResolve {
                id,
                path,
                copy,
                keep,
            } => {
                if self.sync.is_some() {
                    self.kick_sync(SyncCmd::Resolve {
                        id,
                        path,
                        copy,
                        keep,
                    });
                } else {
                    self.to_hub(ToHub::SyncResolved {
                        id,
                        error: Some("this machine does not sync".into()),
                        copy: None,
                    });
                }
            }
        }
    }

    /// Tells the hub what it lost while the link was down.
    fn resync(&self) {
        for pid in self.channels.keys() {
            self.to_hub(ToHub::ChannelOpen { pid: *pid });
        }
        if self.niri_seen {
            self.to_hub(ToHub::Niri {
                event: NiriEvent::Windows(self.windows.values().cloned().collect()),
            });
            self.to_hub(ToHub::Niri {
                event: NiriEvent::Focus(self.focused),
            });
        }
        for (id, (envelope, _)) in &self.held {
            self.to_hub(ToHub::Ask {
                id: id.clone(),
                envelope: envelope.clone(),
            });
        }
    }

    fn link_down(&mut self) {
        self.connected = false;
        self.link_since = now_ms();
        self.down_at.get_or_insert(self.link_since);
        // NOTE: a held hook would otherwise wait for a decision nobody can give
        self.held.clear();
        for (_, reply) in self.calls.drain() {
            let _ = reply.send(Err(NOT_CONNECTED.into()));
        }
    }
}

async fn run_actor(mut a: Actor, mut rx: mpsc::Receiver<LocalCmd>) {
    while let Some(cmd) = rx.recv().await {
        match cmd {
            LocalCmd::Envelope(mut envelope) => {
                if envelope.source == Source::Statusline {
                    let p = &envelope.payload;
                    envelope.branch = a.branch_of(p["session_id"].as_str(), p["cwd"].as_str());
                }
                if envelope.payload["hook_event_name"] == "SessionEnd" {
                    a.kick_sync(SyncCmd::Changed);
                }
                a.note_private(&envelope);
                a.note_media(&mut envelope);
                a.note_tool(&envelope);
                a.note_touch(&envelope);
                a.note_interrupt(&envelope);
                a.to_hub(ToHub::Envelope { envelope });
            }
            LocalCmd::Agents(mut list, at) => {
                for e in &mut list {
                    e.branch = a.branch_of(Some(&e.session_id), e.cwd.as_deref());
                }
                a.jobs = list
                    .iter()
                    .filter(|e| e.kind.as_deref() == Some("background"))
                    .map(|e| e.session_id.clone())
                    .collect();
                if a.connected {
                    a.report_dirs(false);
                    a.report_skills(false);
                    a.report_found(false);
                    a.check_harness();
                    a.scan_worktrees(false);
                }
                let dead: Vec<u32> = a
                    .sessions
                    .values()
                    .filter_map(|s| s.pid)
                    .filter(|pid| !pid_alive(Some(*pid)))
                    .collect();
                a.to_hub(ToHub::Agents { list, at, dead });
            }
            LocalCmd::Niri(event) => {
                match &event {
                    NiriEvent::Windows(list) => {
                        a.niri_seen = true;
                        a.focused = list.iter().find(|w| w.focused).map(|w| w.id);
                        a.windows = list.iter().map(|w| (w.id, w.clone())).collect();
                    }
                    NiriEvent::WindowChanged(w) => {
                        if w.focused {
                            a.focused = Some(w.id);
                        }
                        a.windows.insert(w.id, w.clone());
                    }
                    NiriEvent::WindowClosed(id) => {
                        a.windows.remove(id);
                        if a.focused == Some(*id) {
                            a.focused = None;
                        }
                    }
                    NiriEvent::Focus(id) => a.focused = *id,
                }
                a.to_hub(ToHub::Niri { event });
            }
            LocalCmd::Procs(polls, at) => a.to_hub(ToHub::Procs { polls, at }),
            LocalCmd::Usage(limits, at) => a.to_hub(ToHub::Usage { limits, at }),
            LocalCmd::Models(models) => {
                if a.models.as_ref() != Some(&models) {
                    a.models = Some(models.clone());
                    a.to_hub(ToHub::Models { models });
                }
            }
            LocalCmd::Worktrees(found) => a.report_worktrees(found),
            LocalCmd::ScanWorktrees => {
                a.scan_worktrees(true);
                // NOTE: one that travels is found, or reported as removed, at once
                a.kick_workspace(WsCmd::Look);
            }
            LocalCmd::Machine(report) => {
                a.machine = Some((*report).clone());
                a.to_hub(ToHub::Machine { report });
            }
            LocalCmd::PaletteTick if a.connected => a.report_palette(false),
            LocalCmd::PaletteTick => {}
            LocalCmd::Telemetry(records) => {
                let records: Vec<TelemetryRecord> = records
                    .into_iter()
                    .filter_map(|msg| match msg {
                        StoreMsg::Telemetry {
                            ts,
                            session,
                            name,
                            data,
                        } => Some(TelemetryRecord {
                            ts,
                            session,
                            name,
                            data,
                        }),
                        _ => None,
                    })
                    .collect();
                if !records.is_empty() {
                    a.to_hub(ToHub::Telemetry { records });
                }
            }
            LocalCmd::Snapshot(reply) => {
                let _ = reply.send(a.snapshot(now_ms()));
            }
            LocalCmd::Resolve(key, reply) => {
                let _ = reply.send(a.resolve(&key).cloned());
            }
            LocalCmd::TakeInterrupt(session, at, keep, reply) => {
                let _ = reply.send(a.take_interrupt(&session, at, keep));
            }
            LocalCmd::Pids(reply) => {
                let pids = a
                    .sessions
                    .values()
                    .filter(|s| s.activity != crate::model::Activity::Gone)
                    .filter_map(|s| Some((s.id.clone(), s.pid?)))
                    .collect();
                let _ = reply.send(pids);
            }
            LocalCmd::Call(call, reply) => {
                if !a.connected {
                    let _ = reply.send(Err(NOT_CONNECTED.into()));
                    continue;
                }
                let id = a.next_call;
                a.next_call += 1;
                a.calls.insert(id, reply);
                a.to_hub(ToHub::Call { id, call });
            }
            LocalCmd::Connected(reply) => {
                let _ = reply.send(a.connected);
            }
            LocalCmd::Queue(call) => a.to_hub(ToHub::Queued { call, at: now_ms() }),
            LocalCmd::Cached(who, query, reply) => {
                let _ = reply.send(a.cached(&who, &query));
            }
            LocalCmd::OfflineInject(who, what, reply) => {
                let _ = reply.send(a.offline_inject(&who, &what));
            }
            LocalCmd::CatchUp(session, reply) => {
                let _ = reply.send(a.offline.remove(&session));
            }
            LocalCmd::Injected(session) => {
                if a.connected {
                    a.to_hub(ToHub::Injected { session });
                }
            }
            LocalCmd::ChannelOpen(pid, conn, tx) => {
                a.channels.insert(pid, (conn, tx));
                a.to_hub(ToHub::ChannelOpen { pid });
            }
            LocalCmd::ChannelClosed(pid, conn) => {
                if a.channels.get(&pid).is_none_or(|(c, _)| *c != conn) {
                    continue;
                }
                a.channels.remove(&pid);
                a.to_hub(ToHub::ChannelClosed { pid });
            }
            LocalCmd::Ask(envelope, shown, decide) => {
                let id = util::random_hex(8).unwrap_or_else(|_| now_ms().to_string());
                let _ = shown.send(id.clone());
                if !a.connected {
                    continue;
                }
                a.to_hub(ToHub::Ask {
                    id: id.clone(),
                    envelope: (*envelope).clone(),
                });
                a.held.insert(id, (*envelope, decide));
            }
            LocalCmd::AskGone(id) => {
                if a.held.remove(&id).is_some() {
                    a.to_hub(ToHub::AskGone { id });
                }
            }
            LocalCmd::LinkUp => {
                a.connected = true;
                a.link_since = now_ms();
                // NOTE: every session that lived through the outage catches up at its next prompt
                if let Some(down) = a.down_at.take() {
                    let live: Vec<String> = a
                        .sessions
                        .values()
                        .filter(|s| s.activity != crate::model::Activity::Gone)
                        .map(|s| s.id.clone())
                        .collect();
                    for id in live {
                        a.offline.entry(id).or_insert(down);
                    }
                }
                a.resync();
                a.kick_sync(SyncCmd::Changed);
                a.kick_workspace(WsCmd::Connected(true));
            }
            LocalCmd::LinkDown => {
                a.link_down();
                a.kick_workspace(WsCmd::Connected(false));
            }
            LocalCmd::FromHub(msg) => a.take(*msg),
            LocalCmd::Purged(id) => {
                a.purging.remove(&id);
                if a.private_chats.remove(&id) {
                    purge::keep_pending(&purge::pending_file(), &a.private_chats);
                }
            }
            LocalCmd::PurgeLeftovers => a.purge_leftovers(),
            LocalCmd::DirsChanged => a.report_dirs(true),
        }
    }
}
