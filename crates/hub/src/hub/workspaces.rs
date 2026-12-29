//! Managing workspaces from the panel: making one (a new directory, or one
//! that is there, on each machine that is to have it), calling it otherwise,
//! saying which directory of a machine it is, archiving and restoring it,
//! and deleting it with what the hub keeps of it. No machine's directory is
//! ever moved or deleted here: a deletion says where the copies are, for the
//! owner to clean up.
//!
//! The rows are the data crate's; this puts a change into the store and
//! hands the new table to the core ([`Hub::workspaces_changed`](super::core::Hub)).
//! What the machines have is [`machines`]'s.

use std::{collections::BTreeMap, sync::LazyLock};

use anyhow::Context as _;
use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use ccdash_data::hub::workspaces::{self as rows, Origin, Standing, WorkspaceRow, WorkspaceStakes};
use futures_util::future::join_all;
use rusqlite::named_params;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, MutexGuard};
use tracing::{info, warn};

use super::{
    core::Cmd,
    http::{ApiError, App, Caller, Seen},
    manage::LiveSession,
    projects as registry, reports,
    routes::Routes,
};
use crate::{
    TS,
    directory::DirectoryFacts,
    knowledge::{self, export::NoteRef},
    model::{Activity, HostStatus},
    permissions::Permission,
    projects,
    util::now_ms,
    visibility::SQL_NOTE_SEEN,
    workspace::{is_called, named_dir},
};

mod machines;
mod sync;

pub(crate) use machines::{Keeper, Looks, ProjectMachine, ProjectMachines, ProjectState};
use machines::{MachineState, Taken, WorkspaceMachine};
pub(crate) use sync::Carried;

/// How long a workspace's name may be, in characters.
const MAX_NAME: usize = 60;

/// The API's routes, behind its token check.
pub(crate) fn api() -> Routes {
    use Permission::WorkspacesManage;
    Routes::new()
        .get("/manage/workspaces", WorkspacesManage, list)
        .post("/manage/workspaces", WorkspacesManage, create)
        .get("/manage/workspace-check", WorkspacesManage, check)
        .get("/manage/directory", WorkspacesManage, look)
        .get("/manage/workspaces/{id}", WorkspacesManage, view)
        .post("/manage/workspaces/{id}/look", WorkspacesManage, look_again)
        .post("/manage/workspaces/{id}/rename", WorkspacesManage, rename)
        .post(
            "/manage/workspaces/{id}/machines/{host}",
            WorkspacesManage,
            on_machine,
        )
        .post("/manage/workspaces/{id}/archive", WorkspacesManage, archive)
        .post("/manage/workspaces/{id}/restore", WorkspacesManage, restore)
        .post("/manage/workspaces/{id}/delete", WorkspacesManage, delete)
        .get("/manage/workspaces/{id}/notes", WorkspacesManage, notes_zip)
}

fn refuse(status: StatusCode, why: impl Into<String>) -> ApiError {
    ApiError(status, why.into())
}

/// One change of the workspaces at a time: each reads the rows, asks
/// machines and writes, and the next one has to see what it wrote.
async fn turn() -> MutexGuard<'static, ()> {
    static TURN: LazyLock<Mutex<()>> = LazyLock::new(Mutex::default);
    TURN.lock().await
}

/// Refuses a token that is held to some workspaces: which ones there are
/// is about all of them.
fn whole(caller: &Caller) -> Result<(), ApiError> {
    match caller.limit() {
        None => Ok(()),
        Some(_) => Err(refuse(
            StatusCode::FORBIDDEN,
            caller.beyond("manage the workspaces").message,
        )),
    }
}

/// Reads the store, off the caller's thread.
async fn read<T: Send + 'static>(
    app: &App,
    f: impl FnOnce(&rusqlite::Connection) -> anyhow::Result<T> + Send + 'static,
) -> Result<T, ApiError> {
    let store = app.store.clone();
    Ok(tokio::task::spawn_blocking(move || f(&store.reader()?))
        .await
        .map_err(anyhow::Error::from)??)
}

/// The row of the workspace `id`, archived or not.
async fn row(app: &App, id: &str) -> Result<WorkspaceRow, ApiError> {
    let of = id.to_owned();
    read(app, move |conn| rows::find(conn, &of))
        .await?
        .ok_or_else(|| refuse(StatusCode::NOT_FOUND, "no such workspace"))
}

/// The live sessions of the workspace `id`.
async fn live(app: &App, id: &str) -> Result<Vec<LiveSession>, ApiError> {
    Ok(app
        .hub
        .snapshot()
        .await?
        .sessions
        .into_iter()
        .filter(|s| s.activity != Activity::Gone && s.workspace.as_deref() == Some(id))
        .map(|s| LiveSession {
            id: s.id,
            host: s.host,
            title: s.title,
        })
        .collect())
}

/// Refuses what is not confirmed with the workspace's identifier typed by
/// hand.
fn confirmed(id: &str, confirm: &str, what: &str) -> Result<(), ApiError> {
    if confirm.trim() == id {
        return Ok(());
    }
    Err(refuse(
        StatusCode::UNPROCESSABLE_ENTITY,
        format!("type the workspace's identifier, {id}, to {what} it"),
    ))
}

/// The same, and refuses while anything works in the workspace or asks the
/// owner about it.
async fn guarded(app: &App, id: &str, confirm: &str, what: &str) -> Result<(), ApiError> {
    confirmed(id, confirm, what)?;
    let live = live(app, id).await?;
    if !live.is_empty() {
        let mut hosts: Vec<&str> = live.iter().map(|s| s.host.as_str()).collect();
        hosts.sort_unstable();
        hosts.dedup();
        return Err(refuse(
            StatusCode::CONFLICT,
            format!(
                "{} session(s) work in {id} on {}: stop them first",
                live.len(),
                hosts.join(" and ")
            ),
        ));
    }
    let asks = app.hub.requests().await?;
    match asks.iter().find(|r| r.workspace == id) {
        Some(ask) => Err(refuse(
            StatusCode::CONFLICT,
            format!(
                "a session asks for the project {} in {id}: answer it first",
                ask.name
            ),
        )),
        None => Ok(()),
    }
}

/// A workspace as the panel lists it.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct WorkspaceCard {
    #[serde(flatten)]
    row: WorkspaceRow,
    /// Its projects in the caller's sight.
    projects: usize,
    /// Its notes of every kind in the caller's sight, archived ones too.
    notes: u32,
    /// How it stands on every machine the hub knows, as each said last.
    machines: Vec<WorkspaceMachine>,
}

/// Every workspace, archived ones too, in the order they were added.
async fn list(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
) -> Result<Json<Vec<WorkspaceCard>>, ApiError> {
    whole(&caller)?;
    let keeper = Keeper::from(&app);
    let ground = keeper.ground().await?;
    let (sight, all) = (seen.sight.clone(), ground.rows.clone());
    let rows = read(&app, move |conn| {
        let mut notes = conn.prepare(&format!(
            "SELECT COUNT(*) FROM notes_named n WHERE n.workspace = :ws AND {SQL_NOTE_SEEN}"
        ))?;
        let json = sight.sql();
        all.into_iter()
            .map(|row| {
                let projects = registry::listed(conn, &row.id)?;
                let seen = projects.iter().filter(|p| sight.sees(&row.id, Some(p)));
                let params = named_params! { ":ws": row.id, ":sight": json };
                let notes = notes.query_row(params, |r| r.get(0))?;
                Ok((seen.count(), notes, row))
            })
            .collect::<anyhow::Result<Vec<_>>>()
    })
    .await?;
    let cards = rows
        .into_iter()
        .map(|(projects, notes, row)| WorkspaceCard {
            projects,
            notes,
            machines: keeper.machines(&ground, &row),
            row,
        });
    Ok(Json(cards.collect()))
}

#[derive(Debug, Deserialize)]
struct LookQuery {
    host: String,
    path: String,
}

/// What a machine has at a path, and whether it can be a workspace's.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct LookedAt {
    host: String,
    /// The path on that machine.
    path: String,
    /// As the hub would keep it: `~/…` where it is under the home, so it
    /// means the same on every machine.
    directory: String,
    /// The directory's own name: what a workspace there is identified by.
    name: String,
    facts: DirectoryFacts,
    /// Why no workspace can be there.
    problem: Option<String>,
}

/// The directory `typed` on `host`: as the hub keeps it, and where it is.
fn placed(app: &App, host: &str, typed: &str) -> Result<(String, String), ApiError> {
    let directory = app
        .workspaces
        .entry_on(host, typed)
        .map_err(|why| refuse(StatusCode::UNPROCESSABLE_ENTITY, why))?;
    let path = app.workspaces.resolve_on(host, &directory).ok_or_else(|| {
        refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{host} does not say where that is: name the whole path"),
        )
    })?;
    Ok((directory, path))
}

/// Looks at a directory on a machine for the panel's directory picker, also
/// at one that can be no workspace's (the home) on the way to one that can.
/// No path at all is a 422, a machine that cannot be asked a 409.
async fn look(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Query(q): Query<LookQuery>,
) -> Result<Json<LookedAt>, ApiError> {
    whole(&caller)?;
    let (directory, path, refused) = match placed(&app, &q.host, &q.path) {
        Ok((directory, path)) => (directory, path, None),
        // NOTE: the home can be no workspace, but the way to one leads through it
        Err(why) => match app.workspaces.browse_on(&q.host, &q.path) {
            Some(path) => (q.path.trim().to_owned(), path, Some(why.1)),
            None => return Err(why),
        },
    };
    let keeper = Keeper::from(&app);
    let facts = keeper
        .ask(&q.host, &path)
        .await
        .map_err(|why| refuse(StatusCode::CONFLICT, why))?;
    let problem = refused
        .or_else(|| keeper.clash(&q.host, &path, facts.real.as_deref(), None))
        .or_else(|| facts.other.then(|| "it is a file, not a directory".into()));
    Ok(Json(LookedAt {
        host: q.host,
        path,
        name: identifier_of(&directory),
        directory,
        facts,
        problem,
    }))
}

/// Why `text`, a directory's name, can be no identifier, by its characters.
fn unfit_identifier(text: &str) -> Option<String> {
    (!projects::valid_name(text) || !reports::plain(text)).then(|| {
        format!(
            "a workspace is identified by its directory's name, and {text} can be no identifier: \
            it takes letters, digits, dots, dashes and underscores, and starts with a letter or a \
            digit"
        )
    })
}

/// What a workspace in `directory` is identified by.
fn identifier_of(directory: &str) -> String {
    named_dir(directory)
        .map(|(name, _)| name)
        .unwrap_or_default()
}

/// Why `text` can be no name.
fn unfit_name(text: &str) -> Option<String> {
    if text.is_empty() {
        return Some("a workspace needs a name".into());
    }
    if text.chars().any(char::is_control) {
        return Some("a name is one line of text".into());
    }
    (text.chars().count() > MAX_NAME).then(|| format!("a name has {MAX_NAME} characters at most"))
}

/// Why `text`, an identifier or a name, is taken by a workspace other than
/// `own`.
async fn taken(app: &App, text: &str, own: Option<&str>) -> Result<Option<String>, ApiError> {
    let (asked, own) = (text.to_owned(), own.map(str::to_owned));
    let by = read(app, move |conn| rows::taken(conn, &asked, own.as_deref())).await?;
    Ok(by.map(|by| match by.archived_at {
        Some(_) => format!("{} is an archived workspace: restore it instead", by.name),
        None => format!("there is a workspace {} already", by.name),
    }))
}

/// `text` as an identifier or a name that no workspace but `own` has.
async fn free(
    app: &App,
    text: &str,
    own: Option<&str>,
    unfit: impl Fn(&str) -> Option<String>,
) -> Result<String, ApiError> {
    let text = text.trim().to_owned();
    if let Some(why) = unfit(&text) {
        return Err(refuse(StatusCode::UNPROCESSABLE_ENTITY, why));
    }
    match taken(app, &text, own).await? {
        Some(why) => Err(refuse(StatusCode::CONFLICT, why)),
        None => Ok(text),
    }
}

#[derive(Debug, Deserialize)]
struct CheckQuery {
    name: Option<String>,
    /// The machine `directory` was typed or picked on.
    on: String,
    directory: Option<String>,
}

/// What stands in the way of a workspace that is being typed, and what
/// every machine has where it would be.
#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct WorkspaceCheck {
    /// Why the directory's name cannot be the workspace's identifier; none
    /// too while there is no directory.
    identifier: Option<String>,
    /// Why the name cannot be.
    name: Option<String>,
    /// The directory as the hub would keep it.
    usual: Option<String>,
    /// Why no workspace can be there, on any machine.
    directory: Option<String>,
    machines: Vec<WorkspaceMachine>,
}

/// Checks a workspace before it is made; nothing is made or kept here. Each
/// part is checked as far as it is given.
async fn check(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Query(q): Query<CheckQuery>,
) -> Result<Json<WorkspaceCheck>, ApiError> {
    whole(&caller)?;
    let typed = |text: Option<String>| {
        let text = text.map(|text| text.trim().to_owned());
        text.filter(|text| !text.is_empty())
    };
    let mut out = WorkspaceCheck::default();
    if let Some(name) = typed(q.name) {
        out.name = match unfit_name(&name) {
            Some(why) => Some(why),
            None => taken(&app, &name, None).await?,
        };
    }
    if let Some(directory) = typed(q.directory) {
        match app.workspaces.entry_on(&q.on, &directory) {
            Ok(usual) => {
                let id = identifier_of(&usual);
                out.identifier = match unfit_identifier(&id) {
                    Some(why) => Some(why),
                    None => taken(&app, &id, None).await?,
                };
                let keeper = Keeper::from(&app);
                out.machines = keeper.check(&usual, Some(&q.on)).await?;
                out.usual = Some(usual);
            }
            Err(why) => out.directory = Some(why),
        }
    }
    Ok(Json(out))
}

/// What a machine is to do about a workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub(crate) enum MachineDo {
    /// Take the directory that is there.
    Use,
    /// Make the directory; one that is off does when it connects.
    Make,
    /// Go without it, and be asked about it no more.
    LeaveOut,
    /// Take back that it goes without it, or that it is to make it: it is
    /// looked at as if nothing had been said.
    Ask,
}

/// A machine's part in a workspace, as the owner says it.
#[derive(Debug, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct MachineChoice {
    #[serde(rename = "do")]
    what: MachineDo,
    /// Where on it: a whole path, or `~/…`, that ends in the workspace's
    /// identifier. The usual place without one.
    #[serde(default)]
    #[ts(optional)]
    path: Option<String>,
}

#[derive(Debug, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct NewWorkspace {
    /// What it is called; its identifier without one.
    #[serde(default)]
    #[ts(optional)]
    name: Option<String>,
    /// The machine `directory` was typed or picked on.
    on: String,
    /// Where it is, and where every other machine is looked at first: a
    /// whole path, or `~/…`. Its last component is the workspace's
    /// identifier, which never changes.
    directory: String,
    /// What each machine does. One that is not named is looked at, and the
    /// owner asked when there is something.
    machines: BTreeMap<String, MachineChoice>,
    /// Directories in it that become projects at once.
    #[serde(default)]
    #[ts(optional)]
    projects: Option<Vec<String>>,
}

/// What came of a machine's part in a new workspace.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct MachineResult {
    host: String,
    /// What the machine made or is to make, in words; none where it only
    /// took what was there or goes without.
    done: Option<String>,
    /// Why it does not have the workspace; the others do all the same.
    problem: Option<String>,
}

/// What making a workspace did.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct MadeWorkspace {
    #[serde(flatten)]
    row: WorkspaceRow,
    machines: Vec<MachineResult>,
    /// The projects listed with it.
    projects: Vec<String>,
    /// Past sessions that ran there and are its own now.
    sessions: usize,
    /// Notes the hub still had under the identifier.
    notes: u32,
}

/// The path a machine's part in the workspace `id` is about: its own, or
/// the `usual` place. It may lie anywhere on the machine; its name is the
/// workspace's identifier everywhere.
fn path_on(
    app: &App,
    host: &str,
    id: &str,
    choice: &MachineChoice,
    usual: &str,
) -> Result<String, ApiError> {
    let typed = choice.path.as_deref().unwrap_or(usual);
    let (_, path) = placed(app, host, typed)?;
    if is_called(&path, id) {
        return Ok(path);
    }
    Err(refuse(
        StatusCode::UNPROCESSABLE_ENTITY,
        format!(
            "{path} on {host} is not called {id}: a workspace's directory has its identifier as \
            its name on every machine"
        ),
    ))
}

/// Makes a workspace: its directory on each machine that is to have one,
/// or the one that is there, and its row. Every machine is asked, so
/// nothing counts as the workspace that is not there. Past sessions that
/// ran in it are placed in it.
///
/// A machine that fails does not keep the others from having it: the answer
/// says why. Where none has it, nothing is kept.
///
/// # Errors
///
/// 422 for a name or a path that can be none, for a directory whose name is
/// no identifier or is another one on some machine, and without a machine
/// that is to have it; 409 where the identifier or the name is taken, or no
/// machine could make or take its directory.
async fn create(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Json(body): Json<NewWorkspace>,
) -> Result<(StatusCode, Json<MadeWorkspace>), ApiError> {
    whole(&caller)?;
    let _turn = turn().await;
    let keeper = Keeper::from(&app);
    let (usual, _) = placed(&app, &body.on, &body.directory)?;
    let id = free(&app, &identifier_of(&usual), None, unfit_identifier).await?;
    let name = match body.name.as_deref().map(str::trim) {
        Some(name) if !name.is_empty() && name != id => free(&app, name, None, unfit_name).await?,
        _ => id.clone(),
    };
    let ground = keeper.ground().await?;
    let mut parts: Vec<(&HostStatus, &MachineChoice)> = Vec::new();
    for (host, choice) in &body.machines {
        parts.push((known(ground.host(host), host)?, choice));
    }
    parts.retain(|(_, choice)| choice.what != MachineDo::Ask);
    if parts.iter().all(|(_, c)| c.what == MachineDo::LeaveOut) {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            "a workspace needs a machine that has it",
        ));
    }
    // NOTE: where the directory was picked comes first: the sync's one place is its place
    parts.sort_by_key(|(host, _)| host.name != body.on);
    let mut unit: Option<String> = None;
    let mut asks = Vec::new();
    for (host, choice) in parts {
        if choice.what == MachineDo::LeaveOut {
            asks.push((host, None));
            continue;
        }
        let path = path_on(&app, &host.name, &id, choice, &usual)?;
        let own = ground.unit(&app.workspaces, host, &path);
        let torn = ground.torn(host, own.as_deref(), unit.as_slice());
        unit = unit.or(own);
        asks.push((host, Some((path, choice.what == MachineDo::Make, torn))));
    }
    let keeper = &keeper;
    let took = join_all(asks.into_iter().map(|(host, part)| async move {
        let taken = match part {
            None => Ok(None),
            Some((_, _, Some(torn))) => Err(torn),
            Some((path, make, None)) => keeper.take(host, &path, make, None).await.map(Some),
        };
        (host.name.clone(), taken)
    }))
    .await;

    let is_there = |t: &Taken| matches!(t.standing, Standing::Used { .. });
    let there: Vec<&Taken> = took
        .iter()
        .filter_map(|(_, taken)| taken.as_ref().ok()?.as_ref())
        .filter(|t| is_there(t))
        .collect();
    if there.is_empty() {
        let why: Vec<String> = took
            .iter()
            .filter_map(|(host, taken)| Some(format!("{host}: {}", taken.as_ref().err()?)))
            .collect();
        return Err(refuse(
            StatusCode::CONFLICT,
            match why.is_empty() {
                true => "no machine that is on has it: one of them must be connected".into(),
                false => why.join("; "),
            },
        ));
    }
    let picked = body.projects.unwrap_or_default();
    let has = |project: &String| {
        there.iter().any(|t| {
            let facts = t.facts.as_ref();
            facts.is_some_and(|f| f.directories.iter().any(|d| d.name == *project))
        })
    };
    if let Some(none) = picked.iter().find(|p| !has(p)) {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!("there is no directory {none} in it"),
        ));
    }
    let made = there.iter().any(|t| t.done.is_some());
    let origin = if made {
        Origin::Created
    } else {
        Origin::Existing
    };
    let standings: Vec<(String, Standing)> = took
        .iter()
        .filter_map(|(host, taken)| {
            let standing = match taken.as_ref().ok()? {
                Some(taken) => taken.standing.clone(),
                None => Standing::LeftOut,
            };
            Some((host.clone(), standing))
        })
        .collect();
    let (by, ws, list) = (caller.signed(), (id.clone(), name), picked.clone());
    let (row, notes, let_in) = app
        .store
        .exec(move |conn| -> anyhow::Result<_> {
            let now = now_ms();
            let tx = conn.unchecked_transaction()?;
            let id = ws.0.as_str();
            let notes = rows::notes_under(&tx, id)?;
            rows::add(&tx, (id, &ws.1), &usual, origin, &by, now)?;
            for (host, standing) in &standings {
                rows::stand(&tx, id, host, Some(standing), now)?;
            }
            for project in &list {
                registry::add(&tx, id, project, &by, registry::Origin::Existing, now)?;
            }
            let let_in = match unit {
                Some(unit) => sync::let_in(&tx, &unit, now)?,
                None => false,
            };
            let row = rows::find(&tx, id)?.context("the row that was just added")?;
            tx.commit()?;
            Ok((row, notes, let_in))
        })
        .await??;
    let results = took
        .into_iter()
        .map(|(host, taken)| match taken {
            Ok(taken) => {
                if let Some(taken) = &taken {
                    keeper.saw(&id, &host, taken);
                }
                MachineResult {
                    host,
                    done: taken.and_then(|t| match t.standing {
                        Standing::ToMake { path } => Some(format!("makes {path} when it connects")),
                        _ => t.done,
                    }),
                    problem: None,
                }
            }
            Err(why) => MachineResult {
                host,
                done: None,
                problem: Some(why),
            },
        })
        .collect::<Vec<_>>();
    let sessions = keeper.changed().await?;
    if let_in {
        app.hub.send(Cmd::WorkspaceSetupChanged).await?;
    }
    look_soon(&app, &id);
    info!(
        "workspace {id} made in {}, by {}: {}",
        row.usual,
        caller.signed(),
        results
            .iter()
            .map(|r| {
                let said = r.problem.as_deref().or(r.done.as_deref());
                format!("{}: {}", r.host, said.unwrap_or("as it was"))
            })
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok((
        StatusCode::CREATED,
        Json(MadeWorkspace {
            row,
            machines: results,
            projects: picked,
            sessions,
            notes,
        }),
    ))
}

/// The machine `name`, or a 404.
fn known<'a>(host: Option<&'a HostStatus>, name: &str) -> Result<&'a HostStatus, ApiError> {
    host.ok_or_else(|| refuse(StatusCode::NOT_FOUND, format!("no machine {name}")))
}

/// Looks at the workspace `id` on every machine once this request is done.
fn look_soon(app: &App, id: &str) {
    let (keeper, id) = (Keeper::from(app), id.to_owned());
    tokio::spawn(async move {
        if let Err(e) = keeper.tend(Some(&id), None).await {
            warn!("looking for the workspace {id} on the machines: {e:#}");
        }
    });
}

/// Asks the machines about a workspace again, and says how it stands.
async fn look_again(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
) -> Result<Json<Vec<WorkspaceMachine>>, ApiError> {
    whole(&caller)?;
    let row = row(&app, &id).await?;
    let keeper = Keeper::from(&app);
    keeper.tend(Some(&id), None).await?;
    Ok(Json(keeper.machines(&keeper.ground().await?, &row)))
}

/// Says what a machine does about a workspace: which of its directories it
/// is, that it is to be made, or that the machine goes without. A directory
/// that is there is never given up for another one: a workspace does not
/// move, it is only found again where it was moved to by hand.
///
/// # Errors
///
/// 404 for a workspace or a machine the hub does not have; 422 for a
/// directory that is not called as the workspace's identifier; 409 for an
/// archived workspace, while sessions work in it there (`leave_out`), where
/// the recorded directory is still there (all but `leave_out`), where the machine cannot make or
/// take the directory, and where the workspace sync has it at another place.
async fn on_machine(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Path((id, host)): Path<(String, String)>,
    Json(body): Json<MachineChoice>,
) -> Result<Json<Vec<WorkspaceMachine>>, ApiError> {
    whole(&caller)?;
    let held = turn().await;
    let conflict = |why: String| refuse(StatusCode::CONFLICT, why);
    let row = row(&app, &id).await?;
    if row.archived_at.is_some() {
        return Err(conflict(format!("{id} is archived: restore it first")));
    }
    let keeper = Keeper::from(&app);
    let ground = keeper.ground().await?;
    let status = known(ground.host(&host), &host)?;
    let own = match ground.standing(&id, &host) {
        Some(Standing::Used { path, .. }) => Some(path.clone()),
        _ => None,
    };
    let standing = if body.what == MachineDo::Ask {
        if let Some(own) = &own {
            return Err(conflict(format!("it is in {own} on {host}")));
        }
        None
    } else if body.what == MachineDo::LeaveOut {
        let here = live(&app, &id).await?;
        let here = here.iter().filter(|s| s.host == host).count();
        if here > 0 {
            return Err(conflict(format!(
                "{here} session(s) work in {id} on {host}: stop them first"
            )));
        }
        Some(Standing::LeftOut)
    } else {
        if let Some(own) = &own
            && keeper.ask(&host, own).await.map_err(conflict)?.exists
        {
            return Err(conflict(format!("it is in {own} on {host}")));
        }
        let path = path_on(&app, &host, &id, &body, &row.usual)?;
        let unit = ground.unit(&app.workspaces, status, &path);
        let units = ground.units(&app.workspaces, &id, Some(&host));
        if let Some(torn) = ground.torn(status, unit.as_deref(), &units) {
            return Err(conflict(torn));
        }
        let make = body.what == MachineDo::Make;
        let taken = keeper
            .take(status, &path, make, Some(&id))
            .await
            .map_err(|why| conflict(format!("{host}: {why}")))?;
        keeper.saw(&id, &host, &taken);
        Some(taken.standing)
    };
    info!(
        "workspace {id} on {host}: {standing:?}, by {}",
        caller.signed()
    );
    let (of, on) = (id.clone(), host.clone());
    app.store
        .exec(move |conn| rows::stand(conn, &of, &on, standing.as_ref(), now_ms()))
        .await??;
    keeper.changed().await?;
    drop(held);
    // NOTE: another machine's directory may be this one, by the sync
    keeper.tend(Some(&id), None).await?;
    Ok(Json(keeper.machines(&keeper.ground().await?, &row)))
}

/// What an archive or a deletion of a workspace would touch.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct WorkspaceDetail {
    #[serde(flatten)]
    row: WorkspaceRow,
    stakes: WorkspaceStakes,
    /// How many of its projects are private and out of the caller's sight:
    /// counted in `stakes` all the same, since they go too.
    hidden: usize,
    /// The live sessions in it: they keep it from being archived or deleted.
    live: Vec<LiveSession>,
    /// How it stands on every machine, asked now.
    machines: Vec<WorkspaceMachine>,
    /// What the workspace sync carries of it; none when it carries nothing
    /// or is off.
    carried: Option<Carried>,
}

async fn view(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
) -> Result<Json<WorkspaceDetail>, ApiError> {
    whole(&caller)?;
    let row = row(&app, &id).await?;
    let keeper = Keeper::from(&app);
    keeper.tend(Some(&id), None).await?;
    let ground = keeper.ground().await?;
    let units = ground.units(&app.workspaces, &id, None);
    let (of, sight) = (id.clone(), seen.sight.clone());
    let (stakes, hidden, carried) = read(&app, move |conn| {
        let projects = registry::listed(conn, &of)?;
        let hidden = projects.iter().filter(|p| !sight.sees(&of, Some(p)));
        Ok((
            rows::stakes(conn, &of)?,
            hidden.count(),
            sync::carried(conn, &units)?,
        ))
    })
    .await?;
    Ok(Json(WorkspaceDetail {
        machines: keeper.machines(&ground, &row),
        row,
        stakes,
        hidden,
        live: live(&app, &id).await?,
        carried: (carried != Carried::default()).then_some(carried),
    }))
}

#[derive(Debug, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct RenameWorkspace {
    name: String,
}

/// Calls a workspace otherwise. Its identifier stays, and so does all that
/// holds it by that: the notes, the links, the directories, the sessions.
///
/// # Errors
///
/// 422 for a name that can be none, 409 for one another workspace has.
async fn rename(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    Json(body): Json<RenameWorkspace>,
) -> Result<Json<WorkspaceRow>, ApiError> {
    whole(&caller)?;
    let _turn = turn().await;
    row(&app, &id).await?;
    let name = free(&app, &body.name, Some(&id), unfit_name).await?;
    let (of, to) = (id.clone(), name.clone());
    app.store
        .exec(move |conn| rows::rename(conn, &of, &to, now_ms()))
        .await??;
    Keeper::from(&app).changed().await?;
    info!(
        "workspace {id} is called {name} now, by {}",
        caller.signed()
    );
    Ok(Json(row(&app, &id).await?))
}

#[derive(Debug, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct ConfirmWorkspace {
    /// The workspace's identifier, typed by hand.
    confirm: String,
}

/// Puts a workspace away: it is in no list, search or start any more, and
/// everything the hub keeps of it stays. A session started in it gets no
/// knowledge and is told why.
async fn archive(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    Json(body): Json<ConfirmWorkspace>,
) -> Result<Json<WorkspaceRow>, ApiError> {
    whole(&caller)?;
    let _turn = turn().await;
    row(&app, &id).await?;
    guarded(&app, &id, &body.confirm, "archive").await?;
    let (of, by) = (id.clone(), caller.signed());
    let tokens = app
        .store
        .exec(move |conn| -> anyhow::Result<_> {
            rows::archive(conn, &of, &by, now_ms())?;
            rows::tokens_of(conn, &of)
        })
        .await??;
    after(&app, tokens).await?;
    info!("workspace {id} archived, by {}", caller.signed());
    Ok(Json(row(&app, &id).await?))
}

/// The workspaces changed for the tokens `held` to one of them too.
async fn after(app: &App, held: Vec<(i64, String)>) -> Result<(), ApiError> {
    Keeper::from(app).changed().await?;
    let ids: Vec<i64> = held.into_iter().map(|(id, _)| id).collect();
    app.sight_changed(&ids);
    Ok(())
}

/// Brings an archived workspace back as it was, with everything in it:
/// confirmed as putting it away is.
async fn restore(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    Json(body): Json<ConfirmWorkspace>,
) -> Result<Json<WorkspaceRow>, ApiError> {
    whole(&caller)?;
    let _turn = turn().await;
    row(&app, &id).await?;
    confirmed(&id, &body.confirm, "restore")?;
    let of = id.clone();
    let (back, tokens) = app
        .store
        .exec(move |conn| -> anyhow::Result<_> {
            let back = rows::restore(conn, &of, now_ms())?;
            Ok((back, rows::tokens_of(conn, &of)?))
        })
        .await??;
    if !back {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!("{id} is not archived"),
        ));
    }
    after(&app, tokens).await?;
    look_soon(&app, &id);
    info!("workspace {id} restored, by {}", caller.signed());
    Ok(Json(row(&app, &id).await?))
}

#[derive(Debug, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct DeleteWorkspace {
    /// The workspace's identifier, typed by hand.
    confirm: String,
    /// The workspace sync carries what is in it no more, and the hub's
    /// copies of its repositories go. The machines' stay.
    unsync: bool,
}

/// What a deletion did, and what it left for the owner to clean up.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct DeletedWorkspace {
    /// What was deleted on the hub.
    stakes: WorkspaceStakes,
    /// Repositories the workspace sync let go of.
    units: usize,
    /// The machines that have its directory, which stays there.
    left: Vec<WorkspaceMachine>,
}

/// Deletes a workspace with everything the hub keeps of it but the history
/// of its sessions. The machines' directories stay: the answer says where
/// they are.
async fn delete(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    Json(body): Json<DeleteWorkspace>,
) -> Result<Json<DeletedWorkspace>, ApiError> {
    whole(&caller)?;
    let keeper = Keeper::from(&app);
    let old = row(&app, &id).await?;
    // NOTE: before the turn, which it takes itself
    keeper.tend(Some(&id), None).await?;
    let _turn = turn().await;
    guarded(&app, &id, &body.confirm, "delete").await?;
    let ground = keeper.ground().await?;
    let mut left = keeper.machines(&ground, &old);
    left.retain(|m| m.state == MachineState::InUse);
    let prefixes = match body.unsync {
        true => ground.units(&app.workspaces, &id, None),
        false => Vec::new(),
    };
    let of = id.clone();
    let (stakes, tokens, units) = app
        .store
        .exec(move |conn| -> anyhow::Result<_> {
            let now = now_ms();
            let (stakes, tokens) = (rows::stakes(conn, &of)?, rows::tokens_of(conn, &of)?);
            rows::delete(conn, &of, now)?;
            let units: anyhow::Result<Vec<Vec<String>>> = prefixes
                .iter()
                .map(|unit| sync::leave_out(conn, unit, now))
                .collect();
            Ok((stakes, tokens, units))
        })
        .await??;
    after(&app, tokens).await?;
    if reports::plain(&id)
        && let Err(e) = std::fs::remove_dir_all(app.reports.dir().join(&id))
        && e.kind() != std::io::ErrorKind::NotFound
    {
        warn!("removing the reports of {id}: {e}");
    }
    let units = match units {
        Ok(units) => units.concat(),
        Err(e) => {
            warn!("taking {id} out of the workspace sync: {e:#}");
            Vec::new()
        }
    };
    if let Some(git) = &app.git
        && !units.is_empty()
    {
        app.hub.send(Cmd::WorkspaceSetupChanged).await?;
        for unit in &units {
            if let Err(e) = git.repos.forget(unit) {
                warn!("forgetting {unit}'s repositories: {e:#}");
            }
        }
    }
    info!(
        "workspace {id} deleted, by {}: {} note(s), {} project(s), {} unit(s); the directories \
        stay: {}",
        caller.signed(),
        stakes.notes.values().sum::<u32>(),
        stakes.projects,
        units.len(),
        left.iter()
            .filter_map(|m| Some(format!("{} on {}", m.path.as_deref()?, m.host)))
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(Json(DeletedWorkspace {
        stakes,
        units: units.len(),
        left,
    }))
}

/// Every note of the workspace as the Projects page's export (`.zip`),
/// archived workspaces' too: to keep before a deletion.
async fn notes_zip(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    whole(&caller)?;
    row(&app, &id).await?;
    let (reports_dir, sight) = (app.reports.dir().to_path_buf(), seen.sight.clone());
    let of = id.clone();
    let zip = read(&app, move |conn| {
        let refs: Vec<NoteRef> = conn
            .prepare("SELECT slug FROM notes_named WHERE workspace = ?1 ORDER BY slug")?
            .query_map([&of], |r| r.get::<_, String>(0))?
            .map(|slug| {
                slug.map(|slug| NoteRef {
                    workspace: of.clone(),
                    slug,
                })
            })
            .collect::<rusqlite::Result<_>>()?;
        if refs.is_empty() {
            return Ok(None);
        }
        knowledge::export::archive(conn, &refs, &sight, Some(&reports_dir))
    })
    .await?
    .ok_or_else(|| refuse(StatusCode::NOT_FOUND, "the workspace has no notes"))?;
    let disposition = format!("attachment; filename=\"{id}-notes.zip\"");
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        zip,
    )
        .into_response())
}

#[cfg(test)]
mod tests;
