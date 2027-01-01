//! What a machine is asked for on behalf of the panel: a shell, a
//! project's directory (made, removed, renamed; the removals that waited),
//! a worktree, the names in a directory.
//!
//! The methods that hold an `async` block stand first, in a block of their
//! own: a line added above one of them has the next build write the crate's
//! async code again, a line added below them does not
//! (`docs/development.md`, "Where a change lands in a file").

use anyhow::Result;
use tokio::sync::oneshot;
use tracing::{debug, info, warn};

use super::{Cmd, Core, PathAnswer};
use crate::{
    hub::removals,
    projects::{self, ProjectOp, ProjectReply},
    protocol::ToCollector,
    settings::Scope,
    terminal::TerminalAsk,
    util::now_ms,
    workspace::setup,
    worktrees::{HostWorktrees, UnitSync, WorktreeAsk, WorktreeReply, WorktreeView},
};

/// The shared setting: the idle hours after which a shell is ended that has
/// no time of its own; 0 is never.
const IDLE_HOURS: &str = "terminals.idle_hours";

impl Core {
    /// Carries out the removals of project directories that waited for
    /// `host` to come back (`project_removals`).
    pub(super) fn run_removals(&self, host: &str) {
        let (store, cmds, host) = (self.store.clone(), self.cmds.clone(), host.to_owned());
        tokio::spawn(async move {
            let at = host.clone();
            let pending = match store.exec(move |conn| removals::of_host(conn, &at)).await {
                Ok(Ok(pending)) => pending,
                Ok(Err(e)) => return warn!("project removals of {host}: {e:#}"),
                Err(_) => return,
            };
            let at = host.clone();
            let renames = match store
                .exec(move |conn| removals::renames_of_host(conn, &at))
                .await
            {
                Ok(Ok(renames)) => renames,
                Ok(Err(e)) => return warn!("project renames of {host}: {e:#}"),
                Err(_) => return,
            };
            for rename in renames {
                let (reply, rx) = oneshot::channel();
                let ask = Cmd::ProjectAsk {
                    host: host.clone(),
                    workspace: rename.workspace.clone(),
                    name: rename.from.clone(),
                    op: ProjectOp::Rename {
                        to: rename.to.clone(),
                    },
                    reply,
                };
                if cmds.send(ask).await.is_err() {
                    return;
                }
                let result = rx.await.unwrap_or_else(|_| Err("the hub stopped".into()));
                let (h, r) = (host.clone(), rename.clone());
                let settled = store
                    .exec(move |conn| removals::renamed(conn, &r, &h, result.err(), now_ms()))
                    .await;
                if let Ok(Ok(true)) = settled {
                    let _ = cmds
                        .send(Cmd::ProjectGone {
                            workspace: rename.workspace,
                            name: rename.from,
                        })
                        .await;
                }
            }
            for removal in pending {
                let (reply, rx) = oneshot::channel();
                let ask = Cmd::ProjectAsk {
                    host: host.clone(),
                    workspace: removal.workspace.clone(),
                    name: removal.project.clone(),
                    op: ProjectOp::Delete {
                        force: removal.force,
                    },
                    reply,
                };
                if cmds.send(ask).await.is_err() {
                    return;
                }
                let result = rx.await.unwrap_or_else(|_| Err("the hub stopped".into()));
                let (h, r) = (host.clone(), removal.clone());
                let settled = store
                    .exec(move |conn| removals::answered(conn, &r, &h, result.err(), now_ms()))
                    .await;
                if let Ok(Ok(true)) = settled {
                    let _ = cmds
                        .send(Cmd::ProjectGone {
                            workspace: removal.workspace,
                            name: removal.project,
                        })
                        .await;
                }
            }
        });
    }

    /// Forgets a removed project's unit in the workspace sync: its rows and
    /// the hub's repositories (its worktrees' too), once no machine has to
    /// delete a copy any more.
    pub(super) fn forget_project_unit(&mut self, workspace: &str, name: &str) {
        let Some(unit) = self.project_unit(workspace, name) else {
            return;
        };
        let Some(ws) = self.workspace.as_ref() else {
            return;
        };
        let repos = ws.repos.clone();
        let (store, cmds) = (self.store.clone(), self.cmds.clone());
        tokio::spawn(async move {
            let gone = unit.clone();
            match store
                .exec(move |conn| setup::forget_unit(conn, &gone, now_ms()))
                .await
            {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return warn!("forgetting {unit}: {e:#}"),
                Err(_) => return,
            }
            if let Err(e) = repos.forget(&unit) {
                warn!("forgetting {unit}'s repositories: {e:#}");
            }
            info!("workspace: {unit} forgotten, its project removed everywhere");
            let _ = cmds.send(Cmd::WorkspaceSetupChanged).await;
        });
    }

    /// Has the shells ended that sat idle for as long as they may: as set
    /// for the shell, else as the shared setting says. Worked out anew from
    /// the last reports each time, so nothing is owed to a machine that is
    /// away; the machine looks for itself first ([`TerminalAsk::Expire`]).
    pub(super) fn end_idle_shells(&mut self, now: i64) {
        let hours: u32 = self.settings.get(IDLE_HOURS, &Scope::everywhere());
        let default_mins = hours.saturating_mul(60);
        let due: Vec<(String, String, i64)> = self
            .terminals
            .iter()
            .filter(|(host, _)| self.terminal_host(host).is_ok())
            .flat_map(|(host, shells)| shells.iter().map(move |shell| (host, shell)))
            .filter(|(_, shell)| shell.is_overdue(default_mins, now))
            .filter_map(|(host, shell)| {
                Some((
                    host.clone(),
                    shell.id.clone(),
                    shell.may_idle(default_mins)?,
                ))
            })
            .collect();
        for (host, id, idle_ms) in due {
            let (tx, answer) = oneshot::channel();
            self.terminal_ask(&host, id.clone(), TerminalAsk::Expire { idle_ms }, tx);
            tokio::spawn(async move {
                match answer.await {
                    Ok(Ok(())) => info!("terminal {id}: ended on {host}, idle for too long"),
                    Ok(Err(why)) => debug!("terminal {id}: not ended on {host}: {why}"),
                    Err(_) => {}
                }
            });
        }
    }
}

impl Core {
    /// Why `host` cannot be asked for a shell now; nothing when it can.
    pub(super) fn terminal_host(&self, host: &str) -> Result<(), String> {
        match self.hosts.get(host) {
            None => Err(format!("no machine called {host}")),
            Some(s) if !s.connected || !self.links.contains_key(host) => {
                Err(format!("{host} is not connected"))
            }
            Some(s) if !s.features.terminal => Err(format!(
                "{host} keeps no shells: `[shells] enable` is off in its collector, or it has no tmux"
            )),
            Some(_) => Ok(()),
        }
    }

    /// Asks `host` for the shell `id`; refused at once for a machine that
    /// is offline or keeps no shells.
    pub(super) fn terminal_ask(
        &mut self,
        host: &str,
        id: String,
        what: TerminalAsk,
        answer: oneshot::Sender<Result<(), String>>,
    ) {
        if let Err(why) = self.terminal_host(host) {
            let _ = answer.send(Err(why));
            return;
        }
        // NOTE: a shell that came up never answers here: its wait goes once nobody listens
        self.terminal_waits
            .retain(|_, (_, answer)| !answer.is_closed());
        self.next_terminal_ask += 1;
        let ask = format!("terminal-{}", self.next_terminal_ask);
        self.terminal_waits
            .insert(ask.clone(), (host.to_owned(), answer));
        self.tell(host, ToCollector::Terminal { ask, id, what });
    }

    /// Asks `host` about its worktree at `path`; refused for a machine
    /// that is offline, and for a path it did not report.
    pub(super) fn project_ask(
        &mut self,
        host: &str,
        workspace: String,
        name: String,
        op: ProjectOp,
        reply: oneshot::Sender<Result<ProjectReply, String>>,
    ) {
        let refusal = match self.hosts.get(host) {
            None => Some(format!("no machine called {host}")),
            Some(s) if !s.connected || !self.links.contains_key(host) => {
                Some(format!("{host} is not connected"))
            }
            Some(_) if !projects::valid_name(&name) => Some(format!("{name:?} is no project name")),
            Some(_) => None,
        };
        if let Some(why) = refusal {
            let _ = reply.send(Err(why));
            return;
        }
        self.next_project_ask += 1;
        let id = format!("project-{}", self.next_project_ask);
        match op {
            ProjectOp::Create => info!("{id}: making {workspace}/{name} on {host}"),
            ProjectOp::Delete { force } => {
                info!("{id}: deleting {workspace}/{name} on {host} (force: {force})");
            }
            ProjectOp::Rename { ref to } => {
                info!("{id}: renaming {workspace}/{name} to {to} on {host}")
            }
            ProjectOp::Inspect => {}
        }
        self.project_waits
            .insert(id.clone(), (host.to_owned(), reply));
        self.tell(
            host,
            ToCollector::ProjectAsk {
                id,
                workspace,
                name,
                op,
            },
        );
    }

    /// Asks `host` for the names in its directory `dir` that hold `name`;
    /// refused at once for a machine that is offline.
    pub(super) fn path_ask(
        &mut self,
        host: &str,
        dir: String,
        name: String,
        reply: oneshot::Sender<PathAnswer>,
    ) {
        let refusal = match self.hosts.get(host) {
            None => Some(format!("no machine called {host}")),
            Some(s) if !s.connected || !self.links.contains_key(host) => {
                Some(format!("{host} is not connected"))
            }
            Some(_) => None,
        };
        if let Some(why) = refusal {
            let _ = reply.send(Err(why));
            return;
        }
        // NOTE: whoever asked stopped listening at its deadline: those waits go here
        self.path_waits.retain(|_, (_, reply)| !reply.is_closed());
        self.next_path_ask += 1;
        let id = format!("path-{}", self.next_path_ask);
        self.path_waits.insert(id.clone(), (host.to_owned(), reply));
        self.tell(host, ToCollector::PathAsk { id, dir, name });
    }

    /// The workspace sync's unit of the project `name` of `workspace`: its
    /// directory below the root on a machine that has the workspace.
    pub(super) fn project_unit(&self, workspace: &str, name: &str) -> Option<String> {
        let ws = self.workspace.as_ref()?;
        if !ws.repos.travels.units {
            return None;
        }
        self.hosts.keys().find_map(|host| {
            let dir = self.workspaces.dir_on(host, workspace)?;
            self.workspaces
                .below_root(host, &crate::workspace::join(&dir, name))
        })
    }

    pub(super) fn worktree_ask(
        &mut self,
        host: &str,
        path: String,
        what: WorktreeAsk,
        reply: oneshot::Sender<Result<WorktreeReply, String>>,
    ) {
        let reported = self
            .worktrees
            .get(host)
            .is_some_and(|(_, all)| all.iter().any(|w| w.path == path));
        let refusal = match self.hosts.get(host) {
            None => Some(format!("no machine called {host}")),
            Some(s) if !s.connected || !self.links.contains_key(host) => {
                Some(format!("{host} is not connected"))
            }
            Some(_) if !reported => Some(format!("{host} reports no worktree at {path}")),
            Some(s)
                if matches!(
                    what,
                    WorktreeAsk::File { .. } | WorktreeAsk::ShowFile { .. }
                ) && !s.features.worktree_files =>
            {
                Some(format!(
                    "{host} gives no single file of a worktree yet: its ccdash is older"
                ))
            }
            Some(s)
                if matches!(what, WorktreeAsk::Show | WorktreeAsk::ShowFile { .. })
                    && !s.features.folder =>
            {
                Some(format!(
                    "{host} opens no directory from the panel (no desktop, or `[folder] command` is off)"
                ))
            }
            Some(_) => None,
        };
        if let Some(why) = refusal {
            let _ = reply.send(Err(why));
            return;
        }
        self.next_worktree_ask += 1;
        let id = format!("worktree-{}", self.next_worktree_ask);
        match &what {
            WorktreeAsk::Remove => info!("{id}: removing {path} on {host}, for the panel"),
            WorktreeAsk::Try => info!("{id}: trying {path} in its repository on {host}"),
            WorktreeAsk::Back => info!("{id}: putting {path} back on {host}"),
            WorktreeAsk::Show => info!("{id}: opening {path} on {host}"),
            WorktreeAsk::ShowFile { file } => info!("{id}: showing {file} of {path} on {host}"),
            WorktreeAsk::Changes | WorktreeAsk::Summary | WorktreeAsk::File { .. } => {}
        }
        self.worktree_waits
            .insert(id.clone(), (host.to_owned(), reply));
        self.tell(host, ToCollector::WorktreeAsk { id, path, what });
    }

    /// Every machine's worktrees as last reported, each with the live
    /// sessions of that machine that run in it or changed a file in it in
    /// their current turn.
    /// The unit a worktree at `path` on `host` is where worktrees travel:
    /// its path below the machine's workspace root with the workspace
    /// sync, else below its workspace, the workspace's name first.
    pub(super) fn worktree_unit(&self, host: &str, path: &str) -> Option<String> {
        let travels = self.workspace.as_ref()?.repos.travels;
        if !travels.worktrees {
            return None;
        }
        let id = if travels.units {
            self.workspaces.below_root(host, path)?
        } else {
            let below = self.workspaces.below(host, path)?;
            format!("{}/{}", below.workspace, below.rest)
        };
        crate::workspace::units::worktree_of(&id)
            .is_some()
            .then_some(id)
    }

    /// Where the worktree unit `unit` stands on `host`: whether it
    /// travels, what the machine's collector last said of it, and the
    /// machine it was removed on while this copy stays.
    pub(super) fn unit_sync(&self, host: &str, unit: &str) -> Option<UnitSync> {
        let ws = self.workspace.as_ref()?;
        let said = ws.reports.get(host).and_then(|r| r.units.get(unit));
        let removal = ws.setup.removed.get(unit);
        let held = removal.and_then(|r| r.holders.get(host));
        Some(UnitSync {
            travels: ws.setup.units.contains_key(unit),
            state: said.map(|s| s.state),
            // NOTE: why a copy stays is the hub's to keep: the machine may be off
            detail: match held {
                Some(why) => why.clone(),
                None => said.and_then(|s| s.detail.clone()),
            },
            conflicts: said.map_or(0, |s| u32::try_from(s.conflicts.len()).unwrap_or(u32::MAX)),
            removed_on: removal.map(|r| r.by.clone()),
            copy: held.is_some(),
        })
    }

    pub(super) fn worktree_list(&self) -> Vec<HostWorktrees> {
        let mut all: Vec<HostWorktrees> = self
            .worktrees
            .iter()
            .map(|(host, (at, list))| HostWorktrees {
                host: host.clone(),
                at: *at,
                worktrees: list
                    .iter()
                    .map(|worktree| {
                        let unit = self.worktree_unit(host, &worktree.path);
                        WorktreeView {
                            sessions: self.sessions_in(host, &worktree.path),
                            sync: unit.as_deref().and_then(|unit| self.unit_sync(host, unit)),
                            unit,
                            worktree: worktree.clone(),
                        }
                    })
                    .collect(),
            })
            .collect();
        all.sort_by(|a, b| a.host.cmp(&b.host));
        all
    }
}
