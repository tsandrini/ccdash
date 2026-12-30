//! A workspace on the machines: which directory of each one it is, as the
//! owner said ([`rows::Standing`]) and as the machine says when it is asked.
//!
//! A directory at the usual place of a workspace is not the workspace by
//! that alone: it may be anything, so it waits for the owner's word. Two
//! things need none: the directory of a machine that was to be made when it
//! connects, with nothing there; and one that the workspace sync has as the
//! same directory of another machine ([`Sync::unit`]).

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use anyhow::Result;
use ccdash_data::hub::workspaces::{self as rows, Bound, Standing, WorkspaceRow};
use futures_util::future::join_all;
use serde::Serialize;
use tokio::sync::broadcast::{self, error::RecvError};
use tracing::{info, warn};

use crate::{
    TS,
    directory::{DirectoryFacts, DirectoryOp},
    hub::{
        core::{Cmd, DirectoryReply, Hub},
        http::App,
    },
    model::{HostStatus, Update},
    protocol::DIRECTORY_ASKS,
    sessions,
    store::Store,
    util::now_ms,
    workspace::{Clash, WorkspaceConfig, Workspaces, setup::load_config},
};

mod projects;

pub(crate) use projects::{ProjectMachine, ProjectMachines, ProjectState};

/// A machine answers about a directory within this, or it counts as not
/// answering.
const ANSWER_WAIT: Duration = Duration::from_secs(8);

/// What the machines said of their directories when they were last asked,
/// by workspace and machine, for as long as the hub runs.
#[derive(Debug, Default)]
pub(crate) struct Looks(Mutex<HashMap<(String, String), Look>>);

#[derive(Debug, Clone, PartialEq)]
struct Look {
    path: String,
    /// What is there, or why the machine did not say or could not make it.
    said: Result<DirectoryFacts, String>,
}

impl Looks {
    /// What `host` said of `path`, the place of the workspace `id` on it.
    fn at(&self, id: &str, host: &str, path: &str) -> Option<Result<DirectoryFacts, String>> {
        let looks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let look = looks.get(&(id.to_owned(), host.to_owned()))?;
        (look.path == path).then(|| look.said.clone())
    }

    /// Keeps what `host` said; whether it is other than before.
    fn keep(&self, id: &str, host: &str, look: Look) -> bool {
        let mut looks = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (id.to_owned(), host.to_owned());
        if looks.get(&key) == Some(&look) {
            return false;
        }
        looks.insert(key, look);
        true
    }
}

/// How a workspace stands on a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub(crate) enum MachineState {
    /// The directory is the workspace.
    InUse,
    /// It will be, once the workspace sync has brought it.
    Arriving,
    /// It was, and is gone from there.
    Missing,
    /// There is a directory at the usual place, and nobody said yet whether
    /// it is the workspace.
    Found,
    /// Nothing is at the usual place.
    NotThere,
    /// It is made when the machine connects, unless something is there.
    ToMake,
    /// The machine cannot be asked now.
    Waiting,
    /// The owner said that the workspace is not on it.
    LeftOut,
}

/// Whether the workspace sync carries a directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct MachineSync {
    /// Its path below the machine's workspace root: a directory with the
    /// same one on another machine is the same directory. None where it
    /// does not travel.
    unit: Option<String>,
    /// Why it does not travel.
    why: Option<String>,
}

/// What a directory that was found has in common with the workspace's on
/// another machine, by the names of what is in them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct InCommon {
    host: String,
    /// How many repositories that machine's has; directories, where it has
    /// no repository.
    of: usize,
    /// How many of them are here too.
    shared: usize,
}

/// A workspace on one machine.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct WorkspaceMachine {
    pub(super) host: String,
    pub(super) connected: bool,
    pub(super) state: MachineState,
    /// Where it is there, or would be; none for a machine that does not
    /// say where its home is.
    pub(super) path: Option<String>,
    /// What is there, as far as the machine was asked.
    pub(super) facts: Option<DirectoryFacts>,
    /// Why the machine cannot be asked, why the directory can be no
    /// workspace, or why it could not be made.
    pub(super) problem: Option<String>,
    /// None where no machine syncs its workspaces.
    sync: Option<MachineSync>,
    in_common: Option<InCommon>,
}

/// What the workspace sync does, for whether two machines' directories are
/// one.
pub(super) struct Sync {
    on: bool,
    config: WorkspaceConfig,
}

impl Sync {
    /// Whether `path` on `host` travels; none where the hub does not sync.
    fn label(&self, workspaces: &Workspaces, host: &HostStatus, path: &str) -> Option<MachineSync> {
        if !self.on {
            return None;
        }
        let not = |why: String| MachineSync {
            unit: None,
            why: Some(why),
        };
        if !host.features.workspace {
            return Some(not("this machine does not sync its workspaces".into()));
        }
        Some(match workspaces.below_root(&host.name, path) {
            None => not(format!(
                "outside {}",
                host.place.root.as_deref().unwrap_or("its workspace root")
            )),
            Some(unit) if !self.config.selects(&unit) => not("left out of the sync".into()),
            Some(unit) => MachineSync {
                unit: Some(unit),
                why: None,
            },
        })
    }
}

/// The workspaces and machines as they are at one moment.
pub(super) struct Ground {
    pub(super) rows: Vec<WorkspaceRow>,
    bound: Vec<Bound>,
    pub(super) hosts: Vec<HostStatus>,
    sync: Sync,
}

impl Ground {
    pub(super) fn host(&self, name: &str) -> Option<&HostStatus> {
        self.hosts.iter().find(|h| h.name == name)
    }

    pub(super) fn standing(&self, id: &str, host: &str) -> Option<&Standing> {
        self.bound
            .iter()
            .find(|b| b.workspace == id && b.host == host)
            .map(|b| &b.standing)
    }

    /// `path` on `host` as the workspace sync knows it: below the machine's
    /// root. None where it does not travel.
    pub(super) fn unit(
        &self,
        workspaces: &Workspaces,
        host: &HostStatus,
        path: &str,
    ) -> Option<String> {
        self.sync.label(workspaces, host, path)?.unit
    }

    /// The units the workspace `id` travels as, from every machine that has
    /// it but `except`. One, unless two machines keep it at different places.
    pub(super) fn units(
        &self,
        workspaces: &Workspaces,
        id: &str,
        except: Option<&str>,
    ) -> Vec<String> {
        let mut units: Vec<String> = self
            .bound
            .iter()
            .filter(|b| b.workspace == id && Some(b.host.as_str()) != except)
            .filter_map(|b| match &b.standing {
                Standing::Used { path, .. } => self.unit(workspaces, self.host(&b.host)?, path),
                Standing::ToMake { .. } | Standing::LeftOut => None,
            })
            .collect();
        units.sort_unstable();
        units.dedup();
        units
    }

    /// Why a workspace that travels as `units` cannot be where `host` has
    /// the unit `own`: the sync brings it to its own place there, and this
    /// would be a second copy.
    pub(super) fn torn(
        &self,
        host: &HostStatus,
        own: Option<&str>,
        units: &[String],
    ) -> Option<String> {
        let unit = units.first()?;
        let syncs = self.sync.on && host.features.workspace;
        if !syncs || own.is_some_and(|own| units.iter().any(|unit| unit == own)) {
            return None;
        }
        let root = host.place.root.as_deref().unwrap_or_default();
        Some(format!(
            "the workspace sync keeps it at {} there: anywhere else it would be a second copy",
            crate::workspace::join(root, unit)
        ))
    }

    /// Whether the sync has `path` on `host` as the directory another
    /// machine keeps the workspace `id` in.
    fn carried(&self, workspaces: &Workspaces, id: &str, host: &HostStatus, path: &str) -> bool {
        let Some(unit) = self.unit(workspaces, host, path) else {
            return false;
        };
        self.units(workspaces, id, Some(&host.name)).contains(&unit)
    }
}

/// Why `host` cannot be asked about a directory now.
fn unasked(host: &HostStatus) -> Option<String> {
    if !host.connected {
        return Some("not connected".into());
    }
    (host.protocol.unwrap_or_default() < DIRECTORY_ASKS)
        .then(|| "its ccdash is too old to be asked: update it".into())
}

/// What asks the machines about the workspaces' directories and records
/// what follows from the answers.
#[derive(Clone)]
pub(crate) struct Keeper {
    hub: Hub,
    store: Store,
    workspaces: Workspaces,
    /// The hub carries workspaces between machines.
    units: bool,
}

impl From<&App> for Keeper {
    fn from(app: &App) -> Self {
        Self::new(
            app.hub.clone(),
            app.store.clone(),
            Workspaces::clone(&app.workspaces),
            app.git.as_ref().is_some_and(|git| git.repos.travels.units),
        )
    }
}

impl Keeper {
    pub(crate) fn new(hub: Hub, store: Store, workspaces: Workspaces, units: bool) -> Self {
        Self {
            hub,
            store,
            workspaces,
            units,
        }
    }

    /// Looks at the workspaces' directories on every machine that connects,
    /// as `updates` say, for as long as the hub runs.
    pub(crate) async fn watch(self, mut updates: broadcast::Receiver<Update>) {
        let mut on: HashMap<String, i64> = HashMap::new();
        loop {
            let hosts = match updates.recv().await {
                Ok(Update::Hosts { hosts }) => hosts,
                Ok(_) => continue,
                Err(RecvError::Lagged(_)) => match self.hub.snapshot().await {
                    Ok(snapshot) => snapshot.hosts,
                    Err(_) => return,
                },
                Err(RecvError::Closed) => return,
            };
            // NOTE: `since` tells a machine that came back between two updates
            let now: HashMap<String, i64> = hosts
                .into_iter()
                .filter(|h| h.connected)
                .map(|h| (h.name, h.since))
                .collect();
            for (host, since) in &now {
                if on.get(host) != Some(since) {
                    let (keeper, host) = (self.clone(), host.clone());
                    tokio::spawn(async move {
                        if let Err(e) = keeper.tend(None, Some(&host)).await {
                            warn!("looking at the workspaces of {host}: {e:#}");
                        }
                    });
                }
            }
            on = now;
        }
    }

    pub(super) async fn ground(&self) -> Result<Ground> {
        let hosts = self.hub.snapshot().await?.hosts;
        let (store, on) = (self.store.clone(), self.units);
        tokio::task::spawn_blocking(move || {
            let conn = store.reader()?;
            Ok(Ground {
                rows: rows::all(&conn)?,
                bound: rows::bound(&conn)?,
                hosts,
                sync: Sync {
                    on,
                    config: load_config(&conn)?.0,
                },
            })
        })
        .await?
    }

    /// What `host` has at `path`, or why it did not say.
    pub(super) async fn ask(&self, host: &str, path: &str) -> Result<DirectoryFacts, String> {
        match self.asked(host, path, DirectoryOp::Look).await? {
            DirectoryReply::Facts(facts) => Ok(facts),
            DirectoryReply::Done(_) => Err("an odd answer came back".into()),
        }
    }

    async fn asked(
        &self,
        host: &str,
        path: &str,
        op: DirectoryOp,
    ) -> Result<DirectoryReply, String> {
        match tokio::time::timeout(ANSWER_WAIT, self.hub.directory_ask(host, path, op)).await {
            Ok(Ok(said)) => said,
            Ok(Err(e)) => Err(format!("{e:#}")),
            Err(_) => Err(format!("{host} did not answer")),
        }
    }

    /// Hands the store's workspaces to everything live, and places the past
    /// sessions that are in one now; how many.
    pub(crate) async fn changed(&self) -> Result<usize> {
        // NOTE: the store's own thread: it comes after what was sent there before
        let kept = self.store.exec(|conn| rows::kept(conn)).await??;
        self.hub.workspaces_changed(kept).await?;
        let known = self.workspaces.clone();
        self.store
            .exec(move |conn| sessions::place_sessions(conn, &known))
            .await?
    }

    /// Why `path` on `host`, which leads to `real`, cannot be the workspace
    /// `own`'s, or a new one's.
    pub(super) fn clash(
        &self,
        host: &str,
        path: &str,
        real: Option<&str>,
        own: Option<&str>,
    ) -> Option<String> {
        let of = |id: &str| match self.workspaces.is_archived(id) {
            true => format!("the archived workspace {}", self.workspaces.name_of(id)),
            false => format!("the workspace {}", self.workspaces.name_of(id)),
        };
        self.workspaces
            .clash(host, path, real, own)
            .map(|c| match c {
                Clash::Same(id) => format!("it is the directory of {}", of(&id)),
                Clash::Inside(id) => format!("it lies in {}", of(&id)),
                Clash::Around(id) => format!("{} lies in it", of(&id)),
            })
    }

    /// `host` with the workspace `own` (none: one that is to be made) in
    /// its `usual` place, given what the machine `said` of it.
    fn describe(
        &self,
        ground: &Ground,
        host: &HostStatus,
        own: Option<&str>,
        usual: &str,
        said: impl Fn(&str) -> Option<Result<DirectoryFacts, String>>,
    ) -> WorkspaceMachine {
        let standing = own.and_then(|id| ground.standing(id, &host.name));
        let path = match standing {
            Some(Standing::Used { path, .. } | Standing::ToMake { path }) => Some(path.clone()),
            Some(Standing::LeftOut) | None => self.workspaces.resolve_on(&host.name, usual),
        };
        let said = path.as_deref().and_then(said);
        let facts = said.as_ref().and_then(|s| s.as_ref().ok()).cloned();
        let failed = said.and_then(Result::err);
        let there = facts.as_ref().map(|f| f.exists);
        let clash = || {
            let real = facts.as_ref().and_then(|f| f.real.as_deref());
            self.clash(&host.name, path.as_deref()?, real, own)
        };
        let (state, problem) = match (standing, &path) {
            (Some(Standing::LeftOut), _) => (MachineState::LeftOut, None),
            (Some(Standing::ToMake { .. }), _) => (MachineState::ToMake, failed),
            (Some(Standing::Used { seen_at, .. }), Some(path)) if there == Some(false) => {
                let arrives = seen_at.is_none()
                    && own.is_some_and(|id| ground.carried(&self.workspaces, id, host, path));
                match arrives {
                    true => (MachineState::Arriving, None),
                    false => (MachineState::Missing, None),
                }
            }
            (Some(Standing::Used { .. }), _) => (MachineState::InUse, failed),
            (None, None) => (
                MachineState::Waiting,
                Some("it does not say where its home is".into()),
            ),
            (None, Some(_)) => match (&facts, unasked(host).or(failed)) {
                (_, Some(why)) => (MachineState::Waiting, Some(why)),
                (None, None) => (MachineState::Waiting, Some("not asked yet".into())),
                (Some(f), None) if f.exists => (MachineState::Found, clash()),
                (Some(f), None) if f.other => {
                    (MachineState::NotThere, Some("a file is there".into()))
                }
                (Some(_), None) => (MachineState::NotThere, clash()),
            },
        };
        WorkspaceMachine {
            host: host.name.clone(),
            connected: host.connected,
            state,
            sync: path
                .as_deref()
                .and_then(|path| ground.sync.label(&self.workspaces, host, path)),
            path,
            facts,
            problem,
            in_common: None,
        }
    }

    /// The machines as a workspace that is to be made in `usual` finds
    /// them, each asked now. `on` is the one its directory was picked on.
    pub(super) async fn check(
        &self,
        usual: &str,
        on: Option<&str>,
    ) -> Result<Vec<WorkspaceMachine>> {
        let ground = self.ground().await?;
        let looks = join_all(ground.hosts.iter().map(|host| async move {
            if unasked(host).is_some() {
                return None;
            }
            let path = self.workspaces.resolve_on(&host.name, usual)?;
            Some(self.ask(&host.name, &path).await)
        }))
        .await;
        let mut machines: Vec<WorkspaceMachine> = ground
            .hosts
            .iter()
            .zip(looks)
            .map(|(host, said)| self.describe(&ground, host, None, usual, |_| said.clone()))
            .collect();
        compare(&mut machines, |m| Some(m.host.as_str()) == on);
        Ok(machines)
    }

    /// How the workspace `id` stands on every machine, as they said last.
    pub(super) fn machines(&self, ground: &Ground, row: &WorkspaceRow) -> Vec<WorkspaceMachine> {
        let mut machines: Vec<WorkspaceMachine> = ground
            .hosts
            .iter()
            .map(|host| {
                let said = |path: &str| self.hub.looks().at(&row.id, &host.name, path);
                self.describe(ground, host, Some(&row.id), &row.usual, said)
            })
            .collect();
        compare(&mut machines, |m| m.state == MachineState::InUse);
        machines
    }

    /// Asks the machines about the workspaces' directories (one of each
    /// where named) and records what follows without the owner's word.
    pub(super) async fn tend(&self, only: Option<&str>, on: Option<&str>) -> Result<()> {
        let ground = self.ground().await?;
        let asks = ground
            .rows
            .iter()
            .filter(|row| match only {
                Some(id) => id == row.id,
                None => row.archived_at.is_none(),
            })
            .flat_map(|row| ground.hosts.iter().map(move |host| (row, host)))
            .filter(|(_, host)| on.is_none_or(|on| on == host.name) && unasked(host).is_none())
            .filter_map(|(row, host)| {
                let path = match ground.standing(&row.id, &host.name) {
                    Some(Standing::Used { path, .. }) => path.clone(),
                    // NOTE: an archived workspace gets no directory it does not have
                    Some(Standing::LeftOut) => return None,
                    _ if row.archived_at.is_some() => return None,
                    Some(Standing::ToMake { path }) => path.clone(),
                    None => self.workspaces.resolve_on(&host.name, &row.usual)?,
                };
                Some(async move {
                    let said = self.ask(&host.name, &path).await;
                    (row.id.clone(), host.name.clone(), Look { path, said })
                })
            });
        let looked = join_all(asks).await;

        let _turn = super::turn().await;
        // NOTE: read again: the owner may have said something while the machines answered
        let mut ground = self.ground().await?;
        let (mut told, mut changed) = (false, false);
        for (id, host, look) in looked {
            let (standing, look) = self.follows(&ground, &id, &host, look).await;
            told |= self.hub.looks().keep(&id, &host, look);
            let Some(standing) = standing else { continue };
            let quiet = matches!(
                (&standing, ground.standing(&id, &host)),
                (
                    Some(Standing::Used { path, real, .. }),
                    Some(Standing::Used { path: own, real: led, seen_at: Some(_) }),
                ) if path == own && real == led
            );
            let (of, on) = (id.clone(), host.clone());
            self.store
                .exec(move |conn| rows::stand(conn, &of, &on, standing.as_ref(), now_ms()))
                .await??;
            changed |= !quiet;
            ground = self.ground().await?;
        }
        if changed {
            self.changed().await?;
        } else if told {
            self.hub.send(Cmd::WorkspacesLooked).await?;
        }
        Ok(())
    }

    /// What `look` of `host` means for the record of the workspace `id`:
    /// the new one (`Some(None)`: it goes), none when it stays; and the
    /// look, as it is after a directory was made.
    async fn follows(
        &self,
        ground: &Ground,
        id: &str,
        host: &str,
        mut look: Look,
    ) -> (Option<Option<Standing>>, Look) {
        let Some(status) = ground.host(host) else {
            return (None, look);
        };
        let (path, Ok(facts)) = (look.path.clone(), look.said.clone()) else {
            return (None, look);
        };
        let carried = || ground.carried(&self.workspaces, id, status, &path);
        let clash = || self.clash(host, &path, facts.real.as_deref(), Some(id));
        let used = |facts: &DirectoryFacts| Standing::Used {
            path: path.clone(),
            real: facts.real.clone(),
            seen_at: facts.exists.then(now_ms),
        };
        let next = match ground.standing(id, host) {
            Some(Standing::Used {
                path: own, seen_at, ..
            }) if *own == path => {
                if facts.exists {
                    Some(Some(used(&facts)))
                } else {
                    // NOTE: it counted as the workspace's from before the records, and is none
                    (seen_at.is_none() && !carried()).then_some(None)
                }
            }
            Some(Standing::ToMake { path: own }) if *own == path => {
                if facts.exists || facts.other || clash().is_some() {
                    Some(None)
                } else {
                    match self.make(host, &path).await {
                        Ok((facts, done)) => {
                            info!("{host}, back: {done}, for the workspace {id}");
                            let standing = used(&facts);
                            look.said = Ok(facts);
                            Some(Some(standing))
                        }
                        Err(why) => {
                            warn!("making {path} on {host} for the workspace {id}: {why}");
                            look.said = Err(why);
                            None
                        }
                    }
                }
            }
            None if !facts.other && carried() && clash().is_none() => {
                info!("{path} on {host} is the workspace {id}: the sync carries it");
                Some(Some(used(&facts)))
            }
            _ => None,
        };
        (next, look)
    }

    /// Makes `path` on `host`: what is there then, and what was done.
    pub(super) async fn make(
        &self,
        host: &str,
        path: &str,
    ) -> Result<(DirectoryFacts, String), String> {
        let done = match self.asked(host, path, DirectoryOp::Make).await? {
            DirectoryReply::Done(done) => done,
            DirectoryReply::Facts(_) => return Err("an odd answer came back".into()),
        };
        Ok((self.ask(host, path).await?, done))
    }

    /// Finds out whether `path` on `host` can be the workspace `own`'s (a
    /// new one's), making it where that is asked for, and gives the record
    /// for it. An offline machine is to make it when it connects.
    ///
    /// # Errors
    ///
    /// Why it cannot, in words that follow the machine's name.
    pub(super) async fn take(
        &self,
        host: &HostStatus,
        path: &str,
        make: bool,
        own: Option<&str>,
    ) -> Result<Taken, String> {
        let name = host.name.as_str();
        if let Some(why) = unasked(host) {
            if !make || host.connected {
                return Err(why);
            }
            if let Some(clash) = self.clash(name, path, None, own) {
                return Err(format!("{path} cannot be the workspace: {clash}"));
            }
            return Ok(Taken {
                standing: Standing::ToMake {
                    path: path.to_owned(),
                },
                facts: None,
                done: None,
            });
        }
        let facts = self.ask(name, path).await?;
        if facts.other {
            return Err(format!("{path} is a file"));
        }
        if let Some(clash) = self.clash(name, path, facts.real.as_deref(), own) {
            return Err(format!("{path} cannot be the workspace: {clash}"));
        }
        let (facts, done) = match (make, facts.exists) {
            (true, true) => return Err(format!("{path} is there already")),
            (false, false) => return Err(format!("there is no {path}")),
            (false, true) => (facts, None),
            (true, false) => {
                let (facts, done) = self.make(name, path).await?;
                (facts, Some(done))
            }
        };
        Ok(Taken {
            standing: Standing::Used {
                path: path.to_owned(),
                real: facts.real.clone(),
                seen_at: Some(now_ms()),
            },
            facts: Some(facts),
            done,
        })
    }

    /// Keeps what `host` was just seen to have for the workspace `id`.
    pub(super) fn saw(&self, id: &str, host: &str, taken: &Taken) {
        if let (Standing::Used { path, .. }, Some(facts)) = (&taken.standing, &taken.facts) {
            let look = Look {
                path: path.clone(),
                said: Ok(facts.clone()),
            };
            self.hub.looks().keep(id, host, look);
        }
    }
}

/// A directory that can be a workspace's.
pub(super) struct Taken {
    pub(super) standing: Standing,
    pub(super) facts: Option<DirectoryFacts>,
    /// What the machine made, in words; none for one that was there.
    pub(super) done: Option<String>,
}

/// Says of every directory that was found how much of it is in the
/// workspace's own on another machine, the fullest that `counts`.
fn compare(machines: &mut [WorkspaceMachine], counts: impl Fn(&WorkspaceMachine) -> bool) {
    let names = |facts: &DirectoryFacts, git: bool| -> Vec<String> {
        let dirs = facts.directories.iter().filter(|d| d.git || !git);
        dirs.map(|d| d.name.clone()).collect()
    };
    let own = machines
        .iter()
        .filter(|m| counts(m))
        .filter_map(|m| Some((m.host.clone(), m.facts.clone()?)))
        .max_by_key(|(_, facts)| names(facts, true).len());
    let Some((host, facts)) = own else { return };
    let git = !names(&facts, true).is_empty();
    let all = names(&facts, git);
    for m in machines.iter_mut().filter(|m| m.host != host) {
        if m.state != MachineState::Found || all.is_empty() {
            continue;
        }
        let here = m.facts.as_ref().map(|f| names(f, git)).unwrap_or_default();
        m.in_common = Some(InCommon {
            host: host.clone(),
            of: all.len(),
            shared: all.iter().filter(|name| here.contains(name)).count(),
        });
    }
}
