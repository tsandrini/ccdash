//! A project on the machines: whether each one that has its workspace has
//! its directory, which is always `<the workspace there>/<name>`.
//!
//! Unlike a workspace's, nothing is recorded: within a workspace a name is
//! one project, and a machine has it when the directory is there. So what
//! the owner is asked is only whether a directory of that name, found on
//! another machine, is the same project ([`Alike`]); if it is not, the
//! project needs another name.

use futures_util::future::join_all;
use serde::Serialize;

use anyhow::Result;

use super::{Keeper, MachineSync, unasked};
use crate::{TS, directory::DirectoryFacts, model::HostStatus};

/// Whether a machine has a project's directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub(crate) enum ProjectState {
    /// A directory of its name is in the workspace there.
    There,
    /// None is.
    NotThere,
    /// The machine cannot be asked now.
    Waiting,
}

/// How a machine's directory stands to the one on another machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Alike {
    /// The other machine.
    host: String,
    /// Whether both are one repository, by their remotes or their first
    /// commit; none where that cannot be told.
    same: Option<bool>,
}

/// A project on one machine that has its workspace.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct ProjectMachine {
    pub(crate) host: String,
    connected: bool,
    pub(crate) state: ProjectState,
    /// Where it is there, or would be.
    path: String,
    /// What is there, as the machine says now; none where it cannot be
    /// asked and its last report is all there is.
    facts: Option<DirectoryFacts>,
    /// Why the machine cannot be asked, or why the project cannot be there.
    pub(crate) problem: Option<String>,
    /// Whether the workspace sync carries it; none where the hub does not
    /// sync.
    sync: Option<MachineSync>,
    alike: Option<Alike>,
}

impl ProjectMachine {
    /// Its path below the machine's workspace root, where the sync carries
    /// it: the same directory as another machine's with the same one.
    pub(crate) fn unit(&self) -> Option<&str> {
        self.sync.as_ref()?.unit.as_deref()
    }
}

/// A project on every machine.
#[derive(Debug, Clone, Default)]
pub(crate) struct ProjectMachines {
    /// The machines that have its workspace, by name.
    pub(crate) on: Vec<ProjectMachine>,
    /// Those that do not: nothing of it can be there.
    pub(crate) without: Vec<String>,
}

impl ProjectMachines {
    pub(crate) fn get(&self, host: &str) -> Option<&ProjectMachine> {
        self.on.iter().find(|m| m.host == host)
    }

    /// The machines that have a directory of the name.
    pub(crate) fn having(&self) -> impl Iterator<Item = &ProjectMachine> {
        self.on.iter().filter(|m| m.state == ProjectState::There)
    }

    /// Whether the workspace sync has the project on `a` and on `b` as one
    /// directory.
    pub(crate) fn synced(a: &ProjectMachine, b: &ProjectMachine) -> bool {
        a.unit().is_some() && a.unit() == b.unit()
    }
}

impl Keeper {
    /// The project `name` of `workspace` on every machine, each asked now:
    /// what they last reported is up to a minute old, and stands only for
    /// one that cannot be asked. The directories are
    /// compared with the one on `beside`, else with the first there is.
    pub(crate) async fn project(
        &self,
        workspace: &str,
        name: &str,
        beside: Option<&str>,
    ) -> Result<ProjectMachines> {
        let ground = self.ground().await?;
        let on = |host: &HostStatus| self.workspaces.dir_on(&host.name, workspace);
        let places: Vec<Option<String>> = (ground.hosts.iter())
            .map(|host| Some(crate::workspace::join(&on(host)?, name)))
            .collect();
        let last = self.hub.project_places(workspace, name).await?.hosts;
        let looks = join_all(
            ground
                .hosts
                .iter()
                .zip(&places)
                .map(|(host, path)| async move {
                    let path = path.as_deref().filter(|_| unasked(host).is_none())?;
                    Some(self.ask(&host.name, path).await)
                }),
        )
        .await;
        let mut all = ProjectMachines::default();
        for ((host, path), said) in ground.hosts.iter().zip(places).zip(looks) {
            let Some(path) = path else {
                all.without.push(host.name.clone());
                continue;
            };
            let reported = last
                .iter()
                .find(|h| h.host == host.name)
                .and_then(|h| h.has_dir);
            let (state, facts, problem) = match said {
                Some(Ok(facts)) if facts.exists => (ProjectState::There, Some(facts), None),
                Some(Ok(facts)) => {
                    let file = facts.other.then(|| "a file is there".to_owned());
                    (ProjectState::NotThere, Some(facts), file)
                }
                Some(Err(why)) => (ProjectState::Waiting, None, Some(why)),
                // NOTE: one that cannot be asked counts by its last report
                None => match reported {
                    Some(true) => (ProjectState::There, None, None),
                    Some(false) if host.connected => (ProjectState::NotThere, None, None),
                    _ => (ProjectState::Waiting, None, unasked(host)),
                },
            };
            all.on.push(ProjectMachine {
                host: host.name.clone(),
                connected: host.connected,
                state,
                sync: ground.sync.label(&self.workspaces, host, &path),
                path,
                facts,
                problem,
                alike: None,
            });
        }
        compare(&mut all.on, beside);
        Ok(all)
    }

    /// The directory of `workspace` on `host`, as the machine has it now;
    /// none where it does not have the workspace or cannot be asked.
    pub(crate) async fn below(
        &self,
        workspace: &str,
        host: &str,
    ) -> Result<Option<DirectoryFacts>> {
        let ground = self.ground().await?;
        let Some(path) = self.workspaces.dir_on(host, workspace) else {
            return Ok(None);
        };
        if ground.host(host).is_none_or(|h| unasked(h).is_some()) {
            return Ok(None);
        }
        Ok(self
            .ask(host, &path)
            .await
            .ok()
            .filter(|facts| facts.exists))
    }
}

/// Says of every directory how it stands to the one on `beside`.
fn compare(machines: &mut [ProjectMachine], beside: Option<&str>) {
    let there = |m: &&ProjectMachine| m.state == ProjectState::There;
    let picked = machines
        .iter()
        .find(|m| there(m) && Some(m.host.as_str()) == beside);
    let Some(own) = picked.or_else(|| machines.iter().find(there)).cloned() else {
        return;
    };
    let repo = |m: &ProjectMachine| m.facts.as_ref()?.repo.clone();
    for m in machines.iter_mut().filter(|m| m.host != own.host) {
        if m.state != ProjectState::There {
            continue;
        }
        m.alike = Some(Alike {
            host: own.host.clone(),
            same: match ProjectMachines::synced(m, &own) {
                true => Some(true),
                false => repo(m)
                    .zip(repo(&own))
                    .and_then(|(here, there)| here.same(&there)),
            },
        });
    }
}
