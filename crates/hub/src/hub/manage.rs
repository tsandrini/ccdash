//! Managing projects from the panel: making one (a directory and `git
//! init` on a machine), and removing one with what goes with it: its
//! notes (archived, moved or deleted), its settings, and its directory
//! (kept, deleted on one machine, or everywhere, with the workspace sync's
//! copy). A removal shows first what each machine would lose, and archives
//! of the notes and of the repository can be taken before.

use std::collections::BTreeMap;

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tracing::{info, warn};

use super::{
    core::Cmd,
    http::{ApiError, App, Caller, Seen},
    projects::{self as registry, Origin, Standing},
    removals,
    routes::Routes,
};
use crate::{
    TS,
    knowledge::{self, ProjectNotes, export::NoteRef},
    model::Activity,
    permissions::Permission,
    projects::{self, ProjectFacts, ProjectOp, ProjectReply},
    settings::{self, Scope},
    util::now_ms,
    visibility,
    workspace::{UnitOverride, hub as wshub},
};

/// The API's routes, behind its token check: all of them part of making,
/// renaming or removing a project, what a removal shows and takes along
/// first included.
pub(crate) fn api() -> Routes {
    use Permission::ProjectsManage;
    Routes::new()
        .post("/manage/projects", ProjectsManage, create)
        .get(
            "/manage/directories/{workspace}",
            ProjectsManage,
            directories,
        )
        .post(
            "/manage/projects/{workspace}/{name}/restore",
            ProjectsManage,
            restore,
        )
        .get(
            "/manage/projects/{workspace}/{name}",
            ProjectsManage,
            removal,
        )
        .post(
            "/manage/projects/{workspace}/{name}/remove",
            ProjectsManage,
            remove,
        )
        .post(
            "/manage/projects/{workspace}/{name}/rename",
            ProjectsManage,
            rename,
        )
        .get(
            "/manage/projects/{workspace}/{name}/bundle",
            ProjectsManage,
            bundle,
        )
        .get(
            "/manage/projects/{workspace}/{name}/notes",
            ProjectsManage,
            notes_zip,
        )
}

fn refuse(status: StatusCode, why: impl Into<String>) -> ApiError {
    ApiError(status, why.into())
}

/// A project of a workspace the hub has, out of no viewer's sight. A
/// workspace out of the caller's sight is answered as one the hub does
/// not have.
fn checked(app: &App, seen: &Seen, workspace: &str, name: &str) -> Result<(), ApiError> {
    if app.workspaces.dir(workspace).is_none() || !seen.sight.sees_workspace(workspace) {
        return Err(refuse(
            StatusCode::NOT_FOUND,
            format!("unknown workspace {workspace:?}"),
        ));
    }
    if !projects::valid_name(name) || !seen.sight.sees(workspace, Some(name)) {
        return Err(refuse(StatusCode::NOT_FOUND, "no such project"));
    }
    Ok(())
}

#[derive(Debug, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct NewProject {
    workspace: String,
    name: String,
    /// The machine that makes the directory; with the workspace sync on,
    /// it travels to the others.
    host: String,
    /// Private from the start: marked before the directory exists.
    #[serde(default)]
    #[ts(optional)]
    private: Option<bool>,
    /// The directory is there on `host` already: nothing is made, it
    /// becomes a project as it is (a git repository or not), and the
    /// workspace sync carries it or not as before.
    #[serde(default)]
    #[ts(optional)]
    existing: Option<bool>,
}

/// How `name` stands in `workspace`.
async fn standing_of(app: &App, workspace: &str, name: &str) -> Result<Standing, ApiError> {
    let (store, ws, n) = (app.store.clone(), workspace.to_owned(), name.to_owned());
    Ok(
        tokio::task::spawn_blocking(move || registry::standing(&store.reader()?, &ws, &n))
            .await
            .map_err(anyhow::Error::from)??,
    )
}

/// A project of the workspace: for what is done to one (removed, renamed).
/// A directory that is none answers as one that does not exist.
async fn listed(app: &App, workspace: &str, name: &str) -> Result<(), ApiError> {
    match standing_of(app, workspace, name).await? {
        Standing::Listed => Ok(()),
        Standing::Removed | Standing::None => Err(refuse(StatusCode::NOT_FOUND, "no such project")),
    }
}

/// Makes a project: its directory with an empty git repository on one
/// machine, or (`existing`) the directory a machine has already, as it is.
/// Either way the name becomes a row of the registry, and only then a
/// project. A name that is a project is refused, and so is a removed one
/// (it is restored); a new directory also where some machine has one of
/// that name; a workspace out of the caller's sight as one the hub does
/// not have.
async fn create(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Json(body): Json<NewProject>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let NewProject {
        workspace,
        name,
        host,
        private,
        existing,
    } = body;
    let existing = existing == Some(true);
    if app.workspaces.dir(&workspace).is_none() || !seen.sight.sees_workspace(&workspace) {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("unknown workspace {workspace:?}"),
        ));
    }
    projects::dir_of(std::path::Path::new("/"), &name)
        .map_err(|e| refuse(StatusCode::UNPROCESSABLE_ENTITY, e))?;
    // NOTE: a private project out of sight is taken as any name is: by its directory
    match standing_of(&app, &workspace, &name).await? {
        Standing::None => {}
        Standing::Listed => {
            return Err(refuse(
                StatusCode::CONFLICT,
                format!("{workspace} has a project {name} already"),
            ));
        }
        Standing::Removed => {
            return Err(refuse(
                StatusCode::CONFLICT,
                format!("{name} is a removed project of {workspace}: restore it instead"),
            ));
        }
    }
    let places = app.hub.project_places(&workspace, &name).await?;
    let there = places.hosts.iter().find(|h| h.has_dir == Some(true));
    if existing {
        if !places
            .hosts
            .iter()
            .any(|h| h.host == host && h.has_dir == Some(true))
        {
            return Err(refuse(
                StatusCode::CONFLICT,
                format!("{host} reports no directory {name} in {workspace}"),
            ));
        }
    } else if let Some(there) = there {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!(
                "{} has a directory {name} in {workspace} already: add it as an existing directory",
                there.host
            ),
        ));
    }
    let private = private == Some(true);
    let scope = Scope::project(&workspace, &name);
    // NOTE: private before it exists, so no device or session sees it for a moment
    if private {
        let s = scope.clone();
        app.store
            .exec(move |conn| {
                settings::set(conn, visibility::SETTING, &s, json!(true), None, now_ms())
            })
            .await??
            .map_err(|e| refuse(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:?}")))?;
        app.hub.settings_changed().await?;
    }
    let by = caller.signed();
    if existing {
        list(&app, &workspace, &name, &by, Origin::Existing).await?;
        info!("project {workspace}/{name} added from its directory on {host}");
        return Ok((
            StatusCode::CREATED,
            Json(json!({ "done": "added", "workspace": workspace, "name": name })),
        ));
    }
    let (ws, n) = (workspace.clone(), name.clone());
    app.store
        .exec(move |conn| removals::cancel(conn, &ws, &n))
        .await??;
    include_unit(&app, places.unit.as_deref()).await?;
    match app
        .hub
        .project_ask(&host, &workspace, &name, ProjectOp::Create)
        .await?
    {
        Ok(ProjectReply::Done(done)) => {
            list(&app, &workspace, &name, &by, Origin::Created).await?;
            info!("project {workspace}/{name} made on {host}");
            Ok((
                StatusCode::CREATED,
                Json(json!({ "done": done, "workspace": workspace, "name": name })),
            ))
        }
        Ok(ProjectReply::Facts(_)) => {
            Err(refuse(StatusCode::BAD_GATEWAY, "an odd answer came back"))
        }
        Err(why) => {
            if private {
                let s = scope.clone();
                let _ = app
                    .store
                    .exec(move |conn| settings::unset(conn, visibility::SETTING, &s))
                    .await;
                app.hub.settings_changed().await?;
            }
            Err(refuse(StatusCode::CONFLICT, why))
        }
    }
}

/// Lists `name` as a project of `workspace` and tells the open panels.
async fn list(
    app: &App,
    workspace: &str,
    name: &str,
    by: &str,
    origin: Origin,
) -> Result<(), ApiError> {
    let (ws, n, by) = (workspace.to_owned(), name.to_owned(), by.to_owned());
    app.store
        .exec(move |conn| -> anyhow::Result<()> {
            // NOTE: a directory made again where one was removed "everywhere" stays
            removals::cancel(conn, &ws, &n)?;
            registry::add(conn, &ws, &n, &by, origin, now_ms())?;
            Ok(())
        })
        .await??;
    app.hub.projects_changed(workspace).await?;
    Ok(())
}

#[derive(Debug, Deserialize)]
struct DirectoriesQuery {
    /// The machine whose directories are listed; the first connected one
    /// of the workspace without it.
    host: Option<String>,
}

/// A directory under a workspace on one machine.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Directory {
    name: String,
    standing: Standing,
}

/// A name that is taken under a workspace: by a project, a removed one, or
/// a directory on some machine.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct TakenName {
    name: String,
    standing: Standing,
    /// The connected machines that have a directory of this name.
    hosts: Vec<String>,
}

/// `GET /manage/directories/{workspace}`: what New project offers to add,
/// and the names a new project cannot take.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Directories {
    workspace: String,
    /// The machine these are the directories of; none when no connected
    /// machine has the workspace.
    host: Option<String>,
    /// The connected machines that have the workspace.
    hosts: Vec<String>,
    /// The machine's directories directly under the workspace, by name:
    /// each a project, a removed one, or neither yet.
    directories: Vec<Directory>,
    /// Every name taken in the workspace, on whichever machine, by name:
    /// its projects, the removed ones, and the directories that are neither.
    taken: Vec<TakenName>,
}

/// The directories a machine has under a workspace, each with how it stands
/// in ccdash: what New project's "Existing directory" picks from, and with
/// them every name of the workspace a new project cannot have (`taken`). A
/// private project is left out of both for a device that hides them, whether
/// it is listed or removed; a workspace out of sight is one the hub lacks.
///
/// # Errors
///
/// 404 for a workspace the hub lacks or the caller does not see, 409 for a
/// `host` that is not connected or has no directory of the workspace.
async fn directories(
    State(app): State<App>,
    seen: Seen,
    Path(workspace): Path<String>,
    Query(query): Query<DirectoriesQuery>,
) -> Result<Json<Directories>, ApiError> {
    if app.workspaces.dir(&workspace).is_none() || !seen.sight.sees_workspace(&workspace) {
        return Err(refuse(
            StatusCode::NOT_FOUND,
            format!("unknown workspace {workspace:?}"),
        ));
    }
    let having: Vec<(String, Vec<String>)> = app
        .hub
        .host_dirs()
        .await?
        .into_iter()
        .filter_map(|(host, mut dirs)| Some((host, dirs.remove(&workspace)?)))
        .collect();
    let hosts: Vec<String> = having.iter().map(|(host, _)| host.clone()).collect();
    let host = match query.host {
        Some(host) if hosts.contains(&host) => Some(host),
        Some(host) => {
            return Err(refuse(
                StatusCode::CONFLICT,
                format!("{host} is not connected, or has no directory of {workspace}"),
            ));
        }
        None => hosts.first().cloned(),
    };
    let sees = |name: &str| projects::valid_name(name) && seen.sight.sees(&workspace, Some(name));
    let mut on: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (host, names) in having {
        for name in names.into_iter().filter(|name| sees(name)) {
            on.entry(name).or_default().push(host.clone());
        }
    }
    let (store, ws) = (app.store.clone(), workspace.clone());
    let rows = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let conn = store.reader()?;
        let removed = registry::removed(&conn, &ws)?;
        Ok((registry::listed(&conn, &ws)?, removed))
    })
    .await
    .map_err(anyhow::Error::from)??;
    let (listed, removed) = rows;
    let mut standing: BTreeMap<String, Standing> = BTreeMap::new();
    standing.extend(listed.into_iter().map(|name| (name, Standing::Listed)));
    standing.extend(removed.into_iter().map(|t| (t.name, Standing::Removed)));
    // NOTE: a project no connected machine has a directory of is taken all the same
    for name in standing.keys().filter(|name| sees(name)) {
        on.entry(name.clone()).or_default();
    }
    let taken: Vec<TakenName> = on
        .into_iter()
        .map(|(name, hosts)| TakenName {
            standing: standing.get(&name).copied().unwrap_or(Standing::None),
            name,
            hosts,
        })
        .collect();
    let directories = taken
        .iter()
        .filter(|t| host.as_ref().is_some_and(|host| t.hosts.contains(host)))
        .map(|t| Directory {
            name: t.name.clone(),
            standing: t.standing,
        })
        .collect();
    Ok(Json(Directories {
        workspace,
        host,
        hosts,
        directories,
        taken,
    }))
}

#[derive(Debug, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct RestoreProject {
    /// With the notes its removal archived, as far as they are still
    /// archived; false leaves them archived.
    notes: bool,
    /// A machine that makes the directory anew, when none has it any more.
    #[serde(default)]
    #[ts(optional)]
    host: Option<String>,
}

/// What a restore did.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Restored {
    /// How many notes came back.
    notes: usize,
    /// What the machine said of the directory it made, when it made one.
    directory: Option<String>,
}

/// Brings a removed project back: its row is a project again, with the
/// notes its removal archived when asked. What that removal moved or
/// deleted does not come back. A machine still waiting to delete its
/// directory keeps it; with `host`, and no machine holding the directory,
/// that machine makes it anew.
async fn restore(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Path((workspace, name)): Path<(String, String)>,
    Json(body): Json<RestoreProject>,
) -> Result<Json<Restored>, ApiError> {
    checked(&app, &seen, &workspace, &name)?;
    if standing_of(&app, &workspace, &name).await? != Standing::Removed {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!("{name} is not a removed project of {workspace}"),
        ));
    }
    let (ws, n) = (workspace.clone(), name.clone());
    app.store
        .exec(move |conn| removals::cancel(conn, &ws, &n))
        .await??;
    let places = app.hub.project_places(&workspace, &name).await?;
    let held = places.hosts.iter().any(|h| h.has_dir == Some(true));
    let mut directory = None;
    if let Some(host) = body.host.as_deref().filter(|_| !held) {
        include_unit(&app, places.unit.as_deref()).await?;
        match app
            .hub
            .project_ask(host, &workspace, &name, ProjectOp::Create)
            .await?
        {
            Ok(reply) => directory = Some(said(reply)),
            Err(why) => return Err(refuse(StatusCode::CONFLICT, format!("{host}: {why}"))),
        }
    }
    let (ws, n, by, notes) = (workspace.clone(), name.clone(), caller.signed(), body.notes);
    let back = app
        .store
        .exec(move |conn| -> anyhow::Result<usize> {
            let tx = conn.unchecked_transaction()?;
            let back = registry::restore(&tx, &ws, &n, notes, &by, now_ms())?;
            tx.commit()?;
            Ok(back)
        })
        .await?
        .map_err(|e| refuse(StatusCode::CONFLICT, format!("{e:#}")))?;
    app.hub.projects_changed(&workspace).await?;
    info!("project {workspace}/{name} restored: {back} note(s) back, directory {directory:?}");
    Ok(Json(Restored {
        notes: back,
        directory,
    }))
}

/// Has the workspace sync carry `unit` again: a removed project's unit
/// stays excluded, one made again travels.
async fn include_unit(app: &App, unit: Option<&str>) -> Result<(), ApiError> {
    let Some(unit) = unit else {
        return Ok(());
    };
    let (u, op) = (
        unit.to_owned(),
        wshub::UnitOp {
            op: "override".into(),
            value: Some(UnitOverride::default()),
        },
    );
    if let Ok(Ok(true)) = app
        .store
        .exec(move |conn| wshub::unit_op(conn, &u, &op, now_ms()))
        .await?
    {
        app.hub.send(Cmd::WorkspaceSetupChanged).await?;
    }
    Ok(())
}

/// One machine of a project's workspace, as the removal dialog shows it.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct MachineDir {
    host: String,
    connected: bool,
    /// What its directory holds; None when it could not be asked.
    facts: Option<ProjectFacts>,
    /// What would be lost with it, in words.
    at_stake: Vec<String>,
    error: Option<String>,
}

/// A live session working in the project.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct LiveSession {
    id: String,
    host: String,
    title: Option<String>,
}

/// What removing a project would touch (`GET /manage/projects/{ws}/{p}`).
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct RemovalView {
    workspace: String,
    name: String,
    /// Its notes by kind.
    notes: std::collections::BTreeMap<String, u32>,
    sessions: Vec<LiveSession>,
    machines: Vec<MachineDir>,
    /// Its unit in the workspace sync; the hub's copy can be taken as a
    /// git bundle.
    unit: Option<String>,
    /// Machines a former removal still waits for, with why it failed.
    pending: Vec<(String, Option<String>)>,
    /// The other projects its notes can move to.
    projects: Vec<String>,
}

async fn removal(
    State(app): State<App>,
    seen: Seen,
    Path((workspace, name)): Path<(String, String)>,
) -> Result<Json<RemovalView>, ApiError> {
    checked(&app, &seen, &workspace, &name)?;
    Ok(Json(view(&app, &seen, &workspace, &name).await?))
}

async fn view(
    app: &App,
    seen: &Seen,
    workspace: &str,
    name: &str,
) -> Result<RemovalView, ApiError> {
    let places = app.hub.project_places(workspace, name).await?;
    let asks = places.hosts.iter().map(|h| async {
        if !h.connected {
            return MachineDir {
                host: h.host.clone(),
                connected: false,
                facts: None,
                at_stake: Vec::new(),
                error: Some("not connected: asked when it comes back".into()),
            };
        }
        match app
            .hub
            .project_ask(&h.host, workspace, name, ProjectOp::Inspect)
            .await
        {
            Ok(Ok(ProjectReply::Facts(facts))) => MachineDir {
                host: h.host.clone(),
                connected: true,
                at_stake: facts.at_stake(),
                facts: Some(facts),
                error: None,
            },
            Ok(Ok(ProjectReply::Done(_))) => MachineDir {
                host: h.host.clone(),
                connected: true,
                facts: None,
                at_stake: Vec::new(),
                error: Some("an odd answer came back".into()),
            },
            Ok(Err(why)) => MachineDir {
                host: h.host.clone(),
                connected: true,
                facts: None,
                at_stake: Vec::new(),
                error: Some(why),
            },
            Err(e) => MachineDir {
                host: h.host.clone(),
                connected: true,
                facts: None,
                at_stake: Vec::new(),
                error: Some(format!("{e:#}")),
            },
        }
    });
    let machines = join_all(asks).await;
    let sessions = live_sessions(app, workspace, name).await?;
    let (ws, n, sight) = (workspace.to_owned(), name.to_owned(), seen.sight.clone());
    let (notes, pending, projects) = app
        .store
        .exec(move |conn| -> anyhow::Result<_> {
            let names = knowledge::projects::names(conn, &ws, &sight)?;
            Ok((
                knowledge::project_counts(conn, &ws, &n)?,
                removals::of_project(conn, &ws, &n)?,
                names.into_iter().filter(|p| *p != n).collect::<Vec<_>>(),
            ))
        })
        .await??;
    Ok(RemovalView {
        workspace: workspace.to_owned(),
        name: name.to_owned(),
        notes,
        sessions,
        machines,
        unit: places.unit,
        pending,
        projects,
    })
}

async fn live_sessions(
    app: &App,
    workspace: &str,
    name: &str,
) -> Result<Vec<LiveSession>, ApiError> {
    Ok(app
        .hub
        .snapshot()
        .await?
        .sessions
        .into_iter()
        .filter(|s| {
            s.activity != Activity::Gone
                && s.workspace.as_deref() == Some(workspace)
                && s.project.as_deref() == Some(name)
        })
        .map(|s| LiveSession {
            id: s.id,
            host: s.host,
            title: s.title,
        })
        .collect())
}

/// Where the directory goes.
#[derive(Debug, Clone, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "where", rename_all = "snake_case")]
pub(crate) enum DirectoryAction {
    /// It stays on every machine.
    Keep,
    /// Deleted on this one machine.
    Here { host: String },
    /// Deleted on every machine (an offline one when it comes back), and
    /// the workspace sync forgets its unit and the hub's copy.
    Everywhere,
}

#[derive(Debug, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct RemoveProject {
    /// The project's name, typed by hand.
    confirm: String,
    notes: ProjectNotes,
    directory: DirectoryAction,
    /// Delete also what would be lost (uncommitted files, commits on no
    /// remote, stashes, worktrees outside it), as the dialog showed it.
    #[serde(default)]
    force: bool,
}

/// What a removal did.
#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Removed {
    /// Per machine, what it did with its directory.
    directories: Vec<(String, String)>,
    /// Machines that still have to delete theirs.
    pending: Vec<String>,
    notes: usize,
}

/// Removes a project. Nothing is touched while a session works in it, or
/// while a machine would lose work the owner did not accept to lose; the
/// directory goes first (it is what can refuse), then the notes and the
/// settings.
async fn remove(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Path((workspace, name)): Path<(String, String)>,
    Json(body): Json<RemoveProject>,
) -> Result<Json<Removed>, ApiError> {
    checked(&app, &seen, &workspace, &name)?;
    listed(&app, &workspace, &name).await?;
    if body.confirm.trim() != name {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("type the project's name, {name}, to remove it"),
        ));
    }
    let live = live_sessions(&app, &workspace, &name).await?;
    if !live.is_empty() {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!("{} session(s) work in {name}: stop them first", live.len()),
        ));
    }
    if let ProjectNotes::Move { to: Some(to) } = &body.notes
        && (!projects::valid_name(to) || !seen.sight.sees(&workspace, Some(to)))
    {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{to:?} is no project to move the notes to"),
        ));
    }
    if let ProjectNotes::Move { to: Some(to) } = &body.notes
        && standing_of(&app, &workspace, to).await? != Standing::Listed
    {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{to:?} is no project to move the notes to"),
        ));
    }
    let mut out = Removed::default();
    match &body.directory {
        DirectoryAction::Keep => {}
        DirectoryAction::Here { host } => {
            let done = app
                .hub
                .project_ask(
                    host,
                    &workspace,
                    &name,
                    ProjectOp::Delete { force: body.force },
                )
                .await?
                .map_err(|why| refuse(StatusCode::CONFLICT, format!("{host}: {why}")))?;
            out.directories.push((host.clone(), said(done)));
        }
        DirectoryAction::Everywhere => {
            everywhere(&app, &workspace, &name, body.force, &mut out).await?;
        }
    }
    let (ws, n, action) = (workspace.clone(), name.clone(), body.notes.clone());
    let by = caller.signed();
    let retired = app
        .store
        .exec(move |conn| -> anyhow::Result<_> {
            let now = now_ms();
            let tx = conn.unchecked_transaction()?;
            let retired = knowledge::retire_project(&tx, &ws, &n, &action, &by, now)?;
            // NOTE: the private mark stays with the tombstone: its name and its
            // archived notes stay out of sight, and it comes back private
            tx.execute(
                "DELETE FROM settings WHERE scope = 'project' AND scope_id = ?1 AND key != ?2",
                [format!("{ws}/{n}").as_str(), visibility::SETTING],
            )?;
            registry::remove(&tx, &ws, &n, &retired.archived, now)?;
            tx.commit()?;
            Ok(retired)
        })
        .await?
        .map_err(|e| refuse(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")))?;
    out.notes = retired.notes;
    for slug in retired.reports {
        if let Some(file) = app.reports.path(&workspace, &slug)
            && let Err(e) = std::fs::remove_file(&file)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            warn!("removing the report {}: {e}", file.display());
        }
    }
    app.hub.settings_changed().await?;
    app.hub
        .send(Cmd::NotesResync {
            workspace: Some(workspace.clone()),
        })
        .await?;
    info!(
        "project {workspace}/{name} removed: {} note(s), directories {:?}, pending {:?}",
        out.notes, out.directories, out.pending
    );
    Ok(Json(out))
}

fn said(reply: ProjectReply) -> String {
    match reply {
        ProjectReply::Done(done) => done,
        ProjectReply::Facts(_) => "looked at".into(),
    }
}

/// Deletes the directory on every machine of the workspace: looks at every
/// connected one first and refuses as a whole when one would lose work not
/// accepted (or has a session in it); then the sync stops carrying the
/// unit, the connected machines delete theirs, the others when they come
/// back, and the sync forgets the unit once none is left.
async fn everywhere(
    app: &App,
    workspace: &str,
    name: &str,
    force: bool,
    out: &mut Removed,
) -> Result<(), ApiError> {
    let places = app.hub.project_places(workspace, name).await?;
    for h in places.hosts.iter().filter(|h| h.connected) {
        let facts = match app
            .hub
            .project_ask(&h.host, workspace, name, ProjectOp::Inspect)
            .await?
        {
            Ok(ProjectReply::Facts(facts)) => facts,
            Ok(ProjectReply::Done(_)) => continue,
            Err(why) => return Err(refuse(StatusCode::CONFLICT, format!("{}: {why}", h.host))),
        };
        if facts.sessions > 0 {
            return Err(refuse(
                StatusCode::CONFLICT,
                format!("{}: {} session(s) work in it", h.host, facts.sessions),
            ));
        }
        let stake = facts.at_stake();
        if !force && !stake.is_empty() {
            return Err(refuse(
                StatusCode::CONFLICT,
                format!(
                    "{} holds {}: confirm that it may go",
                    h.host,
                    stake.join(", ")
                ),
            ));
        }
    }
    // NOTE: no copy travels while the machines delete theirs
    if let Some(unit) = &places.unit {
        let (u, op) = (
            unit.clone(),
            wshub::UnitOp {
                op: "exclude".into(),
                value: None,
            },
        );
        app.store
            .exec(move |conn| wshub::unit_op(conn, &u, &op, now_ms()))
            .await??
            .map_err(|e| refuse(StatusCode::CONFLICT, e))?;
        app.hub.send(Cmd::WorkspaceSetupChanged).await?;
    }
    for h in &places.hosts {
        let answer = if h.connected {
            app.hub
                .project_ask(&h.host, workspace, name, ProjectOp::Delete { force })
                .await?
        } else {
            Err("not connected".into())
        };
        match answer {
            Ok(done) => out.directories.push((h.host.clone(), said(done))),
            Err(why) => {
                // NOTE: a connected machine's refusal is kept with the waiting removal
                let refusal = h.connected.then_some(why);
                let (ws, n, host) = (workspace.to_owned(), name.to_owned(), h.host.clone());
                app.store
                    .exec(move |conn| -> anyhow::Result<()> {
                        removals::add(conn, &ws, &n, &host, force, now_ms())?;
                        if refusal.is_some() {
                            let removal = removals::Removal {
                                workspace: ws.clone(),
                                project: n.clone(),
                                force,
                            };
                            removals::answered(conn, &removal, &host, refusal, now_ms())?;
                        }
                        Ok(())
                    })
                    .await??;
                out.pending.push(h.host.clone());
            }
        }
    }
    if out.pending.is_empty() {
        app.hub
            .send(Cmd::ProjectGone {
                workspace: workspace.to_owned(),
                name: name.to_owned(),
            })
            .await?;
    }
    Ok(())
}

/// The hub's copy of the project's repository (the workspace sync's unit)
/// as a git bundle: every branch and snapshot it holds.
async fn bundle(
    State(app): State<App>,
    seen: Seen,
    Path((workspace, name)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    checked(&app, &seen, &workspace, &name)?;
    let git = app.git()?.clone();
    let unit = app
        .hub
        .project_places(&workspace, &name)
        .await?
        .unit
        .filter(|u| git.repos.exists(u))
        .ok_or_else(|| {
            refuse(
                StatusCode::NOT_FOUND,
                "the hub holds no copy of this project's repository",
            )
        })?;
    let path = git.repos.path(&unit);
    let out = tokio::process::Command::new("git")
        .arg("-C")
        .arg(&path)
        .args(["bundle", "create", "-", "--all"])
        .output()
        .await
        .map_err(|e| refuse(StatusCode::INTERNAL_SERVER_ERROR, format!("git: {e}")))?;
    if !out.status.success() {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!(
                "git bundle failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        ));
    }
    let disposition = format!("attachment; filename=\"{name}.bundle\"");
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        out.stdout,
    )
        .into_response())
}

/// Every note of the project as the Projects page's export (`.zip`).
async fn notes_zip(
    State(app): State<App>,
    seen: Seen,
    Path((workspace, name)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    checked(&app, &seen, &workspace, &name)?;
    let (store, reports_dir) = (app.store.clone(), app.reports.dir().to_path_buf());
    let (ws, n, sight) = (workspace.clone(), name.clone(), seen.sight.clone());
    let zip = tokio::task::spawn_blocking(move || -> anyhow::Result<Option<Vec<u8>>> {
        let conn = store.reader()?;
        let refs: Vec<NoteRef> = conn
            .prepare("SELECT slug FROM notes WHERE workspace = ?1 AND project = ?2")?
            .query_map([&ws, &n], |r| r.get::<_, String>(0))?
            .map(|slug| {
                slug.map(|slug| NoteRef {
                    workspace: ws.clone(),
                    slug,
                })
            })
            .collect::<rusqlite::Result<_>>()?;
        if refs.is_empty() {
            return Ok(None);
        }
        knowledge::export::archive(&conn, &refs, &sight, Some(&reports_dir))
    })
    .await
    .map_err(anyhow::Error::from)??
    .ok_or_else(|| refuse(StatusCode::NOT_FOUND, "the project has no notes"))?;
    let disposition = format!("attachment; filename=\"{name}-notes.zip\"");
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (header::CONTENT_DISPOSITION, disposition),
        ],
        zip,
    )
        .into_response())
}

#[derive(Debug, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct RenameProject {
    to: String,
}

/// What a rename did.
#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Renamed {
    /// Per machine, what it did with its directory.
    directories: Vec<(String, String)>,
    /// Machines that still have to move theirs.
    pending: Vec<String>,
    notes: usize,
    /// The workspace sync's unit, old and new: the new one is carried anew
    /// and adopted by the machines that did not seed it.
    units: Option<(String, String)>,
}

/// Renames a project: its directory on every machine (an offline one when
/// it comes back, worktrees repaired), the workspace sync's unit (the old
/// one stops travelling and is forgotten once every machine moved; the new
/// one is seeded by one machine and adopted by the others), and what the
/// hub keeps under its name: notes, settings, sessions. Refused while a
/// session works in it, or a machine cannot move it.
async fn rename(
    State(app): State<App>,
    seen: Seen,
    Path((workspace, name)): Path<(String, String)>,
    Json(body): Json<RenameProject>,
) -> Result<Json<Renamed>, ApiError> {
    checked(&app, &seen, &workspace, &name)?;
    listed(&app, &workspace, &name).await?;
    let to = body.to.trim().to_owned();
    projects::dir_of(std::path::Path::new("/"), &to)
        .map_err(|e| refuse(StatusCode::UNPROCESSABLE_ENTITY, e))?;
    if to == name {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            "that is its name already",
        ));
    }
    let target = app.hub.project_places(&workspace, &to).await?;
    let (ws, t) = (workspace.clone(), to.clone());
    let noted = app
        .store
        .exec(move |conn| -> anyhow::Result<bool> {
            let settings: bool = conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM settings WHERE scope = 'project' AND scope_id = ?1)",
                [format!("{ws}/{t}")],
                |r| r.get(0),
            )?;
            // NOTE: a removed project holds its name too: it can be restored
            Ok(settings
                || knowledge::has_project(conn, &ws, &t)?
                || registry::standing(conn, &ws, &t)? != Standing::None)
        })
        .await??;
    if noted || target.hosts.iter().any(|h| h.has_dir == Some(true)) {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!("{workspace} has a project {to} already"),
        ));
    }
    let live = live_sessions(&app, &workspace, &name).await?;
    if !live.is_empty() {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!("{} session(s) work in {name}: stop them first", live.len()),
        ));
    }
    let places = app.hub.project_places(&workspace, &name).await?;
    // NOTE: every connected machine is looked at before any moves
    let mut holders = Vec::new();
    for h in places.hosts.iter().filter(|h| h.connected) {
        match app
            .hub
            .project_ask(&h.host, &workspace, &name, ProjectOp::Inspect)
            .await?
        {
            Ok(ProjectReply::Facts(facts)) if facts.sessions > 0 => {
                return Err(refuse(
                    StatusCode::CONFLICT,
                    format!("{}: {} session(s) work in it", h.host, facts.sessions),
                ));
            }
            Ok(ProjectReply::Facts(facts)) if facts.exists => holders.push(h.host.clone()),
            Ok(_) => {}
            Err(why) => return Err(refuse(StatusCode::CONFLICT, format!("{}: {why}", h.host))),
        }
    }
    let mut out = Renamed::default();
    if let (Some(old), Some(new)) = (&places.unit, &target.unit) {
        hand_over(&app, old, new).await?;
        let hosts: Vec<String> = places.hosts.iter().map(|h| h.host.clone()).collect();
        app.hub
            .send(Cmd::WantAdopt {
                unit: new.clone(),
                hosts,
            })
            .await?;
        out.units = Some((old.clone(), new.clone()));
    }
    let moving = removals::Rename {
        workspace: workspace.clone(),
        from: name.clone(),
        to: to.clone(),
    };
    for h in &places.hosts {
        let answer = if holders.contains(&h.host) {
            app.hub
                .project_ask(
                    &h.host,
                    &workspace,
                    &name,
                    ProjectOp::Rename { to: to.clone() },
                )
                .await?
        } else if h.connected {
            continue;
        } else {
            Err("not connected".into())
        };
        match answer {
            Ok(done) => out.directories.push((h.host.clone(), said(done))),
            Err(why) => {
                let refusal = h.connected.then_some(why);
                let (m, host) = (moving.clone(), h.host.clone());
                app.store
                    .exec(move |conn| -> anyhow::Result<()> {
                        removals::add_rename(conn, &m, &host, now_ms())?;
                        if refusal.is_some() {
                            removals::renamed(conn, &m, &host, refusal, now_ms())?;
                        }
                        Ok(())
                    })
                    .await??;
                out.pending.push(h.host.clone());
            }
        }
    }
    let (ws, from, t) = (workspace.clone(), name.clone(), to.clone());
    out.notes = app
        .store
        .exec(move |conn| removals::relabel(conn, &ws, &from, &t, now_ms()))
        .await??;
    app.hub.settings_changed().await?;
    app.hub
        .send(Cmd::NotesResync {
            workspace: Some(workspace.clone()),
        })
        .await?;
    if out.pending.is_empty() && places.unit.is_some() {
        app.hub
            .send(Cmd::ProjectGone {
                workspace: workspace.clone(),
                name: name.clone(),
            })
            .await?;
    }
    info!(
        "project {workspace}/{name} renamed to {to}: directories {:?}, pending {:?}",
        out.directories, out.pending
    );
    Ok(Json(out))
}

/// The workspace sync during a rename: the new unit takes the old one's
/// overrides and is included whatever its size; the old one stops
/// travelling (it is forgotten once every machine moved).
async fn hand_over(app: &App, old: &str, new: &str) -> Result<(), ApiError> {
    let (old, new) = (old.to_owned(), new.to_owned());
    app.store
        .exec(move |conn| -> anyhow::Result<Result<(), String>> {
            let (config, _) = wshub::load_config(conn)?;
            let mut carried = config.units.get(&old).cloned().unwrap_or_default();
            carried.include = Some(true);
            let now = now_ms();
            let carry = wshub::UnitOp {
                op: "override".into(),
                value: Some(carried),
            };
            if let Err(e) = wshub::unit_op(conn, &new, &carry, now)? {
                return Ok(Err(e));
            }
            let stop = wshub::UnitOp {
                op: "exclude".into(),
                value: None,
            };
            Ok(wshub::unit_op(conn, &old, &stop, now)?.map(|_| ()))
        })
        .await??
        .map_err(|e| refuse(StatusCode::CONFLICT, e))?;
    app.hub.send(Cmd::WorkspaceSetupChanged).await?;
    Ok(())
}
