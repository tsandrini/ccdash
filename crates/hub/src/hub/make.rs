//! Making a new project: its directory with an empty git repository on
//! one machine, then its row in the registry. What the panel's New
//! project runs, and what the owner's "Make" on a session's request
//! (`project_request` for a name nothing has yet) runs: one path, so both
//! leave the same behind.

use std::{fmt, time::Duration};

use anyhow::{Context, Result};
use serde_json::json;
use tokio::sync::{mpsc, oneshot};

use super::{
    core::Cmd,
    projects::{self as registry, Origin},
    removals,
};
use crate::{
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
    /// The machine that makes the directory.
    pub host: String,
    /// Marked private before the directory exists.
    pub private: bool,
    /// Who made it, as the registry keeps it (`panel:<label>`,
    /// `session:<id>`).
    pub by: String,
    /// Its unit in the workspace sync, when the sync is on: carried again
    /// if the owner had it left out (a removed project's unit stays so).
    pub unit: Option<String>,
}

/// Why a project was not made.
#[derive(Debug)]
pub(crate) enum Unmade {
    /// The machine did not make the directory, in its words, or could not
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

/// Makes `new`'s directory on its machine (`git init`, no commit) and lists
/// it as a project. The caller has checked that the name is free: no
/// project, no removed one, no directory on a machine.
///
/// # Returns
///
/// What the machine did, in its words ("… made, with an empty git
/// repository").
///
/// # Errors
///
/// [`Unmade`]: the machine is not connected, refused (the directory
/// exists, `git init` failed) or did not answer within [`MAKE_WAIT`], the
/// private mark was not taken, or the hub failed. The private mark set
/// for it is taken back; nothing is listed.
pub(crate) async fn make(
    cmds: &mpsc::Sender<Cmd>,
    store: &Store,
    new: &NewDir,
) -> Result<String, Unmade> {
    let send = |cmd: Cmd| async move { cmds.send(cmd).await.ok().context("hub stopped") };
    let scope = Scope::project(&new.workspace, &new.name);
    // NOTE: private before it exists, so no device or session sees it for a moment
    if new.private {
        let s = scope.clone();
        store
            .exec(move |conn| {
                settings::set(conn, visibility::SETTING, &s, json!(true), None, now_ms())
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
    let (reply, answer) = oneshot::channel();
    send(Cmd::ProjectAsk {
        host: new.host.clone(),
        workspace: new.workspace.clone(),
        name: new.name.clone(),
        op: ProjectOp::Create,
        reply,
    })
    .await?;
    let answer = match tokio::time::timeout(MAKE_WAIT, answer).await {
        Ok(answer) => answer.context("hub stopped")?,
        Err(_) => Err(format!(
            "{} did not answer in {} s: nothing was made as far as the hub knows",
            new.host,
            MAKE_WAIT.as_secs()
        )),
    };
    let unmade = match answer {
        Ok(ProjectReply::Done(done)) => {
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
            return Ok(done);
        }
        Ok(ProjectReply::Facts(_)) => Unmade::Odd,
        Err(why) => Unmade::Machine(why),
    };
    if new.private {
        let _ = store
            .exec(move |conn| settings::unset(conn, visibility::SETTING, &scope))
            .await;
        send(Cmd::SettingsChanged).await?;
    }
    Err(unmade)
}
