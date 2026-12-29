//! Making a new project: its directory with an empty git repository on
//! the machines it is to be on (one, as a rule: each repository made is one
//! of its own), then its row in the registry. What the panel's New
//! project runs, and what the owner's "Make" on a session's request
//! (`project_request` for a name nothing has yet) runs: one path, so both
//! leave the same behind.

use std::{fmt, time::Duration};

use anyhow::{Context, Result};
use futures_util::future::join_all;
use serde_json::json;
use tokio::sync::{mpsc, oneshot};

use super::{
    core::Cmd,
    projects::{self as registry, Origin},
    removals,
};
use crate::{
    actors::Actor,
    projects::{ProjectOp, ProjectReply},
    settings::{self, Scope},
    store::Store,
    util::now_ms,
    visibility,
    workspace::{UnitOverride, hub as wshub},
};

/// A machine asked to make a directory answers within this, or the
/// project counts as not made.
const MAKE_WAIT: Duration = Duration::from_secs(60);

/// A project to make.
#[derive(Debug, Clone)]
pub(crate) struct NewDir {
    pub workspace: String,
    pub name: String,
    /// The machines that make the directory.
    pub hosts: Vec<String>,
    /// Who has it marked private before the directory exists; none where
    /// it is not to be.
    pub private: Option<Actor>,
    /// Who made it.
    pub by: Actor,
    /// Its unit in the workspace sync, when the sync is on: carried again
    /// if the owner had it left out (a removed project's unit stays so).
    pub unit: Option<String>,
}

/// Why a project was not made.
#[derive(Debug)]
pub(crate) enum Unmade {
    /// No machine made the directory: in its words, or why it could not
    /// be asked.
    Machine(String),
    /// The private mark was not taken.
    Setting(String),
    /// The machine answered something other than "done".
    Odd,
    /// The hub itself failed.
    Hub(anyhow::Error),
}

impl fmt::Display for Unmade {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Machine(why) | Self::Setting(why) => f.write_str(why),
            Self::Odd => f.write_str("an odd answer came back"),
            Self::Hub(e) => write!(f, "{e:#}"),
        }
    }
}

impl From<anyhow::Error> for Unmade {
    fn from(e: anyhow::Error) -> Self {
        Self::Hub(e)
    }
}

/// A machine's directory made: what it did, or why it did not, in its words.
pub(crate) type Made = (String, Result<String, String>);

/// Makes `new`'s directory on its machines (`git init`, no commit) and lists
/// it as a project once one of them has. The caller has checked that the
/// name is free: no project, no removed one, no other directory of the name
/// on a machine.
///
/// # Returns
///
/// What each machine did ("… made, with an empty git repository"), or why
/// it did not where another one did.
///
/// # Errors
///
/// [`Unmade`]: every machine is not connected, refused (the directory
/// exists, `git init` failed) or did not answer within [`MAKE_WAIT`], the
/// private mark was not taken, or the hub failed. The private mark set
/// for it is taken back; nothing is listed.
pub(crate) async fn make(
    cmds: &mpsc::Sender<Cmd>,
    store: &Store,
    new: &NewDir,
) -> Result<Vec<Made>, Unmade> {
    let send = |cmd: Cmd| async move { cmds.send(cmd).await.ok().context("hub stopped") };
    let send = &send;
    let scope = Scope::project(&new.workspace, &new.name);
    // NOTE: private before it exists, so no device or session sees it for a moment
    if let Some(by) = new.private.clone() {
        let s = scope.clone();
        store
            .exec(move |conn| {
                settings::set(conn, visibility::SETTING, &s, json!(true), &by, now_ms())
            })
            .await??
            .map_err(|e| Unmade::Setting(format!("{e:?}")))?;
        send(Cmd::SettingsChanged).await?;
    }
    let (ws, name) = (new.workspace.clone(), new.name.clone());
    store
        .exec(move |conn| removals::cancel(conn, &ws, &name))
        .await??;
    if let Some(unit) = new.unit.clone() {
        let op = wshub::UnitOp {
            op: "override".into(),
            value: Some(UnitOverride::default()),
        };
        if let Ok(Ok(true)) = store
            .exec(move |conn| wshub::unit_op(conn, &unit, &op, now_ms()))
            .await?
        {
            send(Cmd::WorkspaceSetupChanged).await?;
        }
    }
    let asks = new.hosts.iter().map(|host| async move {
        let (reply, answer) = oneshot::channel();
        send(Cmd::ProjectAsk {
            host: host.clone(),
            workspace: new.workspace.clone(),
            name: new.name.clone(),
            op: ProjectOp::Create,
            reply,
        })
        .await?;
        let answer = match tokio::time::timeout(MAKE_WAIT, answer).await {
            Ok(answer) => answer.context("hub stopped")?,
            Err(_) => Err(format!(
                "{host} did not answer in {} s: nothing was made as far as the hub knows",
                MAKE_WAIT.as_secs()
            )),
        };
        Ok::<_, anyhow::Error>((host.clone(), answer))
    });
    let mut made: Vec<Made> = Vec::new();
    let mut odd = false;
    for answered in join_all(asks).await {
        let (host, answer) = answered?;
        match answer {
            Ok(ProjectReply::Done(done)) => made.push((host, Ok(done))),
            Ok(ProjectReply::Facts(_)) => odd = true,
            Err(why) => made.push((host, Err(why))),
        }
    }
    if made.iter().any(|(_, said)| said.is_ok()) {
        let (ws, name, by) = (new.workspace.clone(), new.name.clone(), new.by.clone());
        store
            .exec(move |conn| -> Result<()> {
                // NOTE: a directory made again where one was removed "everywhere" stays
                removals::cancel(conn, &ws, &name)?;
                registry::add(conn, &ws, &name, &by, Origin::Created, now_ms())?;
                Ok(())
            })
            .await??;
        send(Cmd::ProjectsChanged {
            workspace: new.workspace.clone(),
            added: None,
        })
        .await?;
        return Ok(made);
    }
    let unmade = match made.as_slice() {
        [] if odd => Unmade::Odd,
        [(_, Err(why))] => Unmade::Machine(why.clone()),
        all => Unmade::Machine(
            all.iter()
                .filter_map(|(host, said)| Some(format!("{host}: {}", said.as_ref().err()?)))
                .collect::<Vec<_>>()
                .join("; "),
        ),
    };
    if new.private.is_some() {
        let _ = store
            .exec(move |conn| settings::unset(conn, visibility::SETTING, &scope))
            .await;
        send(Cmd::SettingsChanged).await?;
    }
    Err(unmade)
}
