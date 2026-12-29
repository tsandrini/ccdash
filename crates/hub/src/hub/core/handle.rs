//! The handle the rest of the hub holds of the task: `Hub`, which starts
//! it (`Hub::spawn`) and sends it one `Cmd` per method.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    net::IpAddr,
    sync::Arc,
};

use anyhow::{Context, Result};
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tracing::{info, warn};

use super::{
    Cmd, Core, DirectoryAnswer, Dirs, LaunchReq, Located, Notes, PathAnswer, ProjectPlaces,
    WorkspaceCore, WorkspaceState, run,
};
use crate::{
    actors::Actor,
    ask::Answer,
    directory::DirectoryOp,
    drafts, harness,
    hub::chats,
    knowledge,
    model::{Draft, HubFeatures, HubStatus, Launch, Message, Session, Snapshot, Update},
    projects::{ProjectOp, ProjectReply},
    protocol::{MIN_COLLECTOR, ToCollector, VERSION, Who},
    push::Press,
    sessions,
    store::Store,
    sync::SyncHost,
    terminal::{TerminalAsk, hub::HostShells},
    util::now_ms,
    visibility::Private,
    workspace::{
        HeldAction, Kept, Workspaces,
        hub::{self as wshub, Repos},
    },
    worktrees::{HostWorktrees, WorktreeAsk, WorktreeReply},
};

#[derive(Clone)]
pub struct Hub {
    tx: mpsc::Sender<Cmd>,
    updates: broadcast::Sender<Update>,
    /// The private projects, as the settings last said.
    private: watch::Receiver<Private>,
    /// Every private chat seen since the start, by session id: their files
    /// never land in the sync's tree.
    chats: watch::Receiver<HashSet<String>>,
    /// Private chats that ended, for the purge of their synced files.
    chat_ended: broadcast::Sender<String>,
    /// What the machines said of the workspaces' directories.
    looks: Arc<crate::hub::workspaces::Looks>,
}

impl Hub {
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        host: String,
        public_url: String,
        workspaces: Workspaces,
        store: Store,
        notes: Option<Notes>,
        tool_output_bytes: usize,
        repos: Option<Arc<Repos>>,
        wake_via: BTreeMap<String, String>,
        attachments: bool,
    ) -> Self {
        let (tx, rx) = mpsc::channel(1024);
        let (updates, _) = broadcast::channel(256);
        let (private_tx, private) = watch::channel(Private::default());
        let (chats_tx, chats) = watch::channel(HashSet::new());
        let (chat_ended, _) = broadcast::channel(64);
        let reader = store
            .reader()
            .inspect_err(|e| warn!("store reader: {e:#}"))
            .ok();
        let workspace = repos.map(|repos| {
            let (setup, waiting) = reader
                .as_ref()
                .map(|conn| {
                    let setup = wshub::setup(conn).unwrap_or_default();
                    let waiting = wshub::new_dirs(conn, &setup.config)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|n| n.state == "waiting")
                        .collect();
                    (setup, waiting)
                })
                .unwrap_or_default();
            WorkspaceCore {
                repos,
                setup,
                reports: HashMap::new(),
                waiting,
                started: now_ms(),
                traffic: HashMap::new(),
                cost_last: HashMap::new(),
                cost_acc: HashMap::new(),
                last_flush: now_ms(),
                held_waits: HashMap::new(),
            }
        });
        let started = now_ms();
        // NOTE: a host connected when the hub stopped is offline from now on until it reconnects
        let hosts = reader
            .as_ref()
            .map(ccdash_data::hub::machines::all)
            .transpose()
            .unwrap_or_else(|e| {
                warn!("reading the kept hosts: {e:#}");
                None
            })
            .unwrap_or_default()
            .into_iter()
            .map(|mut h| {
                if h.connected {
                    h.connected = false;
                    h.since = started;
                }
                h.rtt_ms = None;
                // NOTE: an offline machine's directories stay known
                workspaces.place(&h.name, h.place.clone());
                (h.name.clone(), h)
            })
            .collect();
        let drafts = reader
            .as_ref()
            .map(drafts::all)
            .transpose()
            .unwrap_or_else(|e| {
                warn!("reading the kept drafts: {e:#}");
                None
            })
            .unwrap_or_default()
            .into_iter()
            .map(|d| (d.key.clone(), d))
            .collect();
        let mut core = Core {
            hub: HubStatus {
                name: host.clone(),
                started_at: started,
                machine: None,
                features: HubFeatures {
                    workspace: workspace.is_some(),
                    worktree_sync: workspace
                        .as_ref()
                        .is_some_and(|ws: &WorkspaceCore| ws.repos.travels.worktrees),
                    attachments,
                },
                protocol: VERSION,
                min_collector: MIN_COLLECTOR,
                unknown_keys: Vec::new(),
            },
            host,
            public_url,
            workspaces,
            states: HashMap::new(),
            links: HashMap::new(),
            hosts,
            drafts,
            cancelled_edits: HashSet::new(),
            channels: HashSet::new(),
            store,
            reader,
            published: HashMap::new(),
            shown: HashMap::new(),
            sync: HashMap::new(),
            pending: HashMap::new(),
            acks: HashSet::new(),
            updates: updates.clone(),
            notes,
            settings: Arc::default(),
            private: private_tx,
            desktops: Vec::new(),
            pictures: (false, Vec::new()),
            chats: chats::Chats::default(),
            chat_ids: chats_tx,
            chats_ended: HashSet::new(),
            chat_ended: chat_ended.clone(),
            tool_output_bytes,
            cmds: tx.clone(),
            launches: HashMap::new(),
            stops: HashMap::new(),
            on: HashMap::new(),
            refused_projects: HashMap::new(),
            lost_notes: HashMap::new(),
            dirs: HashMap::new(),
            requests: HashMap::new(),
            added: Vec::new(),
            worktrees: HashMap::new(),
            worktree_waits: HashMap::new(),
            next_worktree_ask: 0,
            project_waits: HashMap::new(),
            adopt_wanted: HashSet::new(),
            next_project_ask: 0,
            path_waits: HashMap::new(),
            next_path_ask: 0,
            directory_waits: HashMap::new(),
            next_directory_ask: 0,
            terminals: HashMap::new(),
            terminal_waits: HashMap::new(),
            next_terminal_ask: 0,
            skills: HashMap::new(),
            models: HashMap::new(),
            found_parts: HashMap::new(),
            harness_keeper: None,
            proposed: Vec::new(),
            found_keeper: None,
            workspace,
            wake_via,
            power_waits: HashMap::new(),
            next_power: 0,
            transcribe_waits: HashMap::new(),
            next_transcribe: 0,
        };
        let names: Vec<String> = core.hosts.keys().cloned().collect();
        for name in names {
            core.refresh_wake(&name);
        }
        core.apply_settings();
        core.load_requests();
        core.harness_proposals();
        let (placing, known) = (core.store.clone(), core.workspaces.clone());
        tokio::spawn(async move {
            match placing
                .exec(move |conn| sessions::place_sessions(conn, &known))
                .await
            {
                Ok(Ok(0)) | Err(_) => {}
                Ok(Ok(n)) => info!("placed {n} stored sessions in their workspace and project"),
                Ok(Err(e)) => warn!("placing the stored sessions: {e:#}"),
            }
        });
        tokio::spawn(run(core, rx));
        Self {
            tx,
            updates,
            private,
            chats,
            chat_ended,
            looks: Arc::default(),
        }
    }

    /// What the machines said of the workspaces' directories.
    pub(crate) fn looks(&self) -> &crate::hub::workspaces::Looks {
        &self.looks
    }

    /// Whether `session` is a private chat (seen since the hub started).
    pub fn is_private_chat(&self, session: &str) -> bool {
        self.chats.borrow().contains(session)
    }

    /// Wakes with each private chat that ended.
    pub fn chats_ended(&self) -> broadcast::Receiver<String> {
        self.chat_ended.subscribe()
    }

    /// The memory of the private chat `session`, while it runs.
    pub async fn chat(&self, session: &str) -> Result<Option<chats::ChatStore>> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(Cmd::Chat {
                session: session.to_owned(),
                reply,
            })
            .await
            .context("hub gone")?;
        rx.await.context("hub gone")
    }

    /// The private projects, as the settings last said.
    pub fn private(&self) -> Private {
        self.private.borrow().clone()
    }

    /// Wakes when the private projects change.
    pub fn private_changes(&self) -> watch::Receiver<Private> {
        let mut rx = self.private.clone();
        rx.mark_unchanged();
        rx
    }

    /// The live part of the Workspace page; None when the workspace sync
    /// is off on the hub.
    pub async fn workspace_state(&self) -> Result<Option<WorkspaceState>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::WorkspaceState(reply)).await?;
        rx.await.context("hub stopped")
    }

    /// Tells collectors and the panel that `notes` changed.
    pub async fn notes_changed(&self, notes: Vec<knowledge::Note>) -> Result<()> {
        self.send(Cmd::NotesChanged { notes }).await
    }

    /// Tells every open panel that a shared setting changed.
    pub async fn settings_changed(&self) -> Result<()> {
        self.send(Cmd::SettingsChanged).await
    }

    /// Tells the hub's core what a write to the harness changed: the
    /// open panels are told that an entry of that scope did.
    pub async fn harness_changed(&self, change: harness::Change) -> Result<()> {
        self.send(Cmd::HarnessChanged(change)).await
    }

    pub fn sender(&self) -> mpsc::Sender<Cmd> {
        self.tx.clone()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Update> {
        self.updates.subscribe()
    }

    pub async fn snapshot(&self) -> Result<Snapshot> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Snapshot(tx)).await?;
        rx.await.context("hub stopped")
    }

    pub async fn rename(&self, key: &str, title: &str) -> Result<Result<Session, String>> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Rename(key.to_owned(), title.to_owned(), tx))
            .await?;
        rx.await.context("hub stopped")
    }

    pub async fn reply(&self, key: &str, text: &str) -> Result<Result<Session, String>> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Reply(key.to_owned(), text.to_owned(), tx))
            .await?;
        rx.await.context("hub stopped")
    }

    /// Pins the session's project, or with None lets its directory decide.
    pub async fn set_project(
        &self,
        key: &str,
        project: Option<String>,
    ) -> Result<Result<Session, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::SetProject {
            key: key.to_owned(),
            project,
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Leaves the owner's message for the session's next prompt.
    pub async fn message(
        &self,
        key: &str,
        text: &str,
        by: Actor,
    ) -> Result<Result<Message, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Message {
            key: key.to_owned(),
            text: text.to_owned(),
            by,
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// The owner's answer to a prompt the hub itself holds on a session
    /// (a project request); the session as it is afterwards.
    pub async fn answer_request(
        &self,
        ask: &str,
        answer: Answer,
        by: Actor,
    ) -> Result<Result<Session, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::AnswerRequest {
            ask: ask.to_owned(),
            answer,
            by,
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// The project requests the owner has not answered, the oldest first.
    pub async fn requests(&self) -> Result<Vec<crate::hub::projects::ProjectRequest>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Requests(reply)).await?;
        rx.await.context("hub stopped")
    }

    /// Tells the core that the projects of `workspace` changed: the open
    /// panels read the board again.
    pub async fn projects_changed(&self, workspace: &str) -> Result<()> {
        self.send(Cmd::ProjectsChanged {
            workspace: workspace.to_owned(),
            added: None,
        })
        .await
    }

    pub async fn answer(
        &self,
        key: &str,
        ask: &str,
        answer: Answer,
    ) -> Result<Result<Session, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Answer {
            key: key.to_owned(),
            ask: ask.to_owned(),
            answer,
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Answers the prompt the pressed button's key was made for. The inner
    /// error says why not (for the log; the device is told nothing of it):
    /// no open prompt has that key, the device's token does not see the
    /// session or lacks the button's permission, or the prompt does not
    /// take that button.
    pub async fn button(&self, press: Press) -> Result<Result<(), String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Button {
            press: Box::new(press),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    pub async fn send(&self, cmd: Cmd) -> Result<()> {
        self.tx.send(cmd).await.ok().context("hub stopped")
    }

    /// Where commands for the core go: for a task that outlives the caller
    /// and a function the core's own tasks run too (`hub::make`).
    pub(crate) fn cmds(&self) -> &mpsc::Sender<Cmd> {
        &self.tx
    }

    pub async fn resolve(&self, key: &str) -> Result<Option<Session>> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::Resolve(key.to_owned(), tx)).await?;
        rx.await.context("hub stopped")
    }

    pub async fn launch(&self, req: LaunchReq) -> Result<Result<Launch, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Launch { req, reply }).await?;
        rx.await.context("hub stopped")
    }

    /// Asks `host` to make, look at or delete the directory of the project
    /// `name` of `workspace`. The inner error is the machine's refusal, or
    /// why it could not be asked.
    pub async fn project_ask(
        &self,
        host: &str,
        workspace: &str,
        name: &str,
        op: ProjectOp,
    ) -> Result<Result<ProjectReply, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::ProjectAsk {
            host: host.to_owned(),
            workspace: workspace.to_owned(),
            name: name.to_owned(),
            op,
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Reads the directory `dir` of `host` for the names that hold `name`:
    /// none when there is no such directory. The inner error is the
    /// machine's refusal, or why it could not be asked.
    pub async fn path_ask(&self, host: &str, dir: &str, name: &str) -> Result<PathAnswer> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::PathAsk {
            host: host.to_owned(),
            dir: dir.to_owned(),
            name: name.to_owned(),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Looks at the directory `dir` of `host`, an absolute path, or makes
    /// it. The inner error is the machine's refusal, or why it could not be
    /// asked.
    pub async fn directory_ask(
        &self,
        host: &str,
        dir: &str,
        op: DirectoryOp,
    ) -> Result<DirectoryAnswer> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::DirectoryAsk {
            host: host.to_owned(),
            dir: dir.to_owned(),
            op,
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Takes `kept` as the workspaces there are, for everything that is
    /// live: the sessions, the open panels, the connected machines.
    pub async fn workspaces_changed(&self, kept: Vec<Kept>) -> Result<()> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::WorkspacesChanged { kept, reply }).await?;
        rx.await.context("hub stopped")
    }

    /// Where the project `name` of `workspace` lives: its unit in the
    /// workspace sync, and every machine that serves the workspace.
    pub async fn project_places(&self, workspace: &str, name: &str) -> Result<ProjectPlaces> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::ProjectPlaces {
            workspace: workspace.to_owned(),
            name: name.to_owned(),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Asks `host` about its worktree at `path`: what it holds, or to
    /// remove it. The inner error is the machine's refusal, or why it
    /// could not be asked.
    pub async fn worktree_ask(
        &self,
        host: &str,
        path: &str,
        what: WorktreeAsk,
    ) -> Result<Result<WorktreeReply, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::WorktreeAsk {
            host: host.to_owned(),
            path: path.to_owned(),
            what,
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// The worktrees every machine last reported, by machine.
    /// Every machine's shells as last reported.
    pub async fn terminals(&self) -> Result<Vec<HostShells>> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::TerminalList(tx)).await?;
        rx.await.context("hub stopped")
    }

    /// Whether `host` can be asked for a shell now; why not otherwise.
    pub async fn terminal_host(&self, host: &str) -> Result<Result<(), String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::TerminalHost {
            host: host.to_owned(),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Asks `host` for the shell `id`; the receiver hears the machine's
    /// refusal, or that an ending or a naming is done.
    pub async fn terminal_ask(
        &self,
        host: &str,
        id: &str,
        what: TerminalAsk,
    ) -> Result<oneshot::Receiver<Result<(), String>>> {
        let (answer, rx) = oneshot::channel();
        self.send(Cmd::TerminalAsk {
            host: host.to_owned(),
            id: id.to_owned(),
            what,
            answer,
        })
        .await?;
        Ok(rx)
    }

    pub async fn worktrees(&self) -> Result<Vec<HostWorktrees>> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::WorktreeList(tx)).await?;
        rx.await.context("hub stopped")
    }

    /// Connected hosts and the project directories they reported.
    pub async fn host_dirs(&self) -> Result<Vec<(String, Dirs)>> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::HostDirs(tx)).await?;
        rx.await.context("hub stopped")
    }

    /// The models each host's Claude Code can run a session on, by host.
    pub async fn host_models(&self) -> Result<HashMap<String, Vec<crate::model::HostModel>>> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::HostModels(tx)).await?;
        rx.await.context("hub stopped")
    }

    /// The workspace, project and session of a caller on `host`, as the
    /// knowledge tools place it; or why it cannot be placed.
    pub async fn locate(&self, host: &str, who: &Who) -> Result<Result<Located, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Locate {
            host: host.to_owned(),
            who: who.clone(),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// The session a caller on `host` is, while that machine has it.
    pub async fn session_of(&self, host: &str, who: &Who) -> Result<Option<Session>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::SessionOf {
            host: host.to_owned(),
            who: who.clone(),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// The skills `host`'s collector reported, as the composer offers them.
    pub async fn host_skills(&self, host: &str) -> Result<Vec<crate::model::Skill>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::HostSkills {
            host: host.to_owned(),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    pub async fn launch_of(&self, id: &str) -> Result<Option<Launch>> {
        let (tx, rx) = oneshot::channel();
        self.send(Cmd::LaunchOf(id.to_owned(), tx)).await?;
        rx.await.context("hub stopped")
    }

    /// The connected host whose collector links from `addr`.
    pub async fn here(&self, addr: IpAddr) -> Result<Option<String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Here { addr, reply }).await?;
        rx.await.context("hub stopped")
    }

    /// Writes a draft (an empty text drops it); the draft as kept.
    pub async fn draft(&self, key: &str, text: &str) -> Result<Result<Draft, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Draft {
            key: key.to_owned(),
            text: text.to_owned(),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Opens a draft in `host`'s editor.
    pub async fn edit_draft(
        &self,
        key: &str,
        host: &str,
        text: &str,
    ) -> Result<Result<Draft, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Edit {
            key: key.to_owned(),
            host: host.to_owned(),
            text: text.to_owned(),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Closes the editor open on a draft.
    pub async fn cancel_edit(&self, key: &str) -> Result<Result<Draft, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::EditCancel {
            key: key.to_owned(),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Sends a session command (`Stop`, `Forget`, `Open`) and waits for it.
    /// Every host with its sync status.
    pub async fn sync_hosts(&self) -> Result<Vec<SyncHost>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::SyncHosts(reply)).await?;
        rx.await.context("hub stopped")
    }

    /// The host holding `session` when that is not `host`: another
    /// machine opened it first and has it open.
    pub async fn holder(&self, host: &str, session: &str) -> Result<Option<String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::Holder {
            host: host.to_owned(),
            session: session.to_owned(),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Hands `msg` to `host`'s collector.
    pub async fn send_to(&self, host: &str, msg: ToCollector) -> Result<Result<(), String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::SendTo {
            host: host.to_owned(),
            msg: Box::new(msg),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    /// Asks `host`'s collector to apply or drop a held snapshot; the
    /// answer is the collector's (taken, or why not).
    pub async fn workspace_held(
        &self,
        host: &str,
        unit: &str,
        action: HeldAction,
        commit: Option<String>,
    ) -> Result<oneshot::Receiver<Result<(), String>>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::WorkspaceHeld {
            host: host.to_owned(),
            unit: unit.to_owned(),
            action,
            commit,
            reply,
        })
        .await?;
        Ok(rx)
    }

    /// Asks `host`'s collector to compare everything again.
    pub async fn sync_resync(&self, host: &str) -> Result<Result<(), String>> {
        let (reply, rx) = oneshot::channel();
        self.send(Cmd::SyncResync {
            host: host.to_owned(),
            reply,
        })
        .await?;
        rx.await.context("hub stopped")
    }

    pub async fn session_cmd(
        &self,
        make: impl FnOnce(oneshot::Sender<Result<Session, String>>) -> Cmd,
    ) -> Result<Result<Session, String>> {
        let (reply, rx) = oneshot::channel();
        self.send(make(reply)).await?;
        rx.await.context("hub stopped")
    }
}
