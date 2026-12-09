//! Managing projects from the panel: making one (a directory and `git
//! init` on a machine), and removing one with what goes with it: its
//! notes (archived, moved or deleted), its settings, and its directory
//! (kept, deleted on one machine, or everywhere, with the workspace sync's
//! copy). A removal shows first what each machine would lose, and archives
//! of the notes and of the repository can be taken before.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tracing::{info, warn};
use ts_rs::TS;

use super::{
    core::Cmd,
    http::{ApiError, App, Seen},
    removals,
};
use crate::{
    knowledge::{self, ProjectNotes, export::NoteRef},
    model::Activity,
    projects::{self, ProjectFacts, ProjectOp, ProjectReply},
    settings::{self, Scope},
    util::now_ms,
    visibility,
    workspace::{UnitOverride, hub as wshub},
};

pub fn api() -> Router<App> {
    Router::new()
        .route("/manage/projects", post(create))
        .route("/manage/projects/{workspace}/{name}", get(removal))
        .route("/manage/projects/{workspace}/{name}/remove", post(remove))
        .route("/manage/projects/{workspace}/{name}/bundle", get(bundle))
        .route("/manage/projects/{workspace}/{name}/notes", get(notes_zip))
}

fn refuse(status: StatusCode, why: impl Into<String>) -> ApiError {
    ApiError(status, why.into())
}

/// A project of a workspace the hub has, out of no viewer's sight.
fn checked(app: &App, seen: &Seen, workspace: &str, name: &str) -> Result<(), ApiError> {
    if app.workspaces.dir(workspace).is_none() {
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
}

/// Makes a project: its directory with an empty git repository on one
/// machine. A name some machine has as a directory, or that notes carry,
/// is refused.
async fn create(
    State(app): State<App>,
    Json(body): Json<NewProject>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let NewProject {
        workspace,
        name,
        host,
        private,
    } = body;
    if app.workspaces.dir(&workspace).is_none() {
        return Err(refuse(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("unknown workspace {workspace:?}"),
        ));
    }
    projects::dir_of(std::path::Path::new("/"), &name)
        .map_err(|e| refuse(StatusCode::UNPROCESSABLE_ENTITY, e))?;
    let places = app.hub.project_places(&workspace, &name).await?;
    if let Some(there) = places.hosts.iter().find(|h| h.has_dir == Some(true)) {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!(
                "{} has a directory {name} in {workspace} already",
                there.host
            ),
        ));
    }
    let (ws, n) = (workspace.clone(), name.clone());
    let noted = app
        .store
        .exec(move |conn| knowledge::has_project(conn, &ws, &n))
        .await??;
    if noted {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!("notes of {workspace} carry the project {name} already: pick another name"),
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
    let (ws, n) = (workspace.clone(), name.clone());
    app.store
        .exec(move |conn| removals::cancel(conn, &ws, &n))
        .await??;
    // NOTE: a removed project's unit stays excluded; one made again travels
    if let Some(unit) = &places.unit {
        let (u, op) = (
            unit.clone(),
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
    }
    match app
        .hub
        .project_ask(&host, &workspace, &name, ProjectOp::Create)
        .await?
    {
        Ok(ProjectReply::Done(done)) => {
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
            let names = knowledge::projects::names(conn, &ws, &sight, now_ms())?;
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
    Path((workspace, name)): Path<(String, String)>,
    Json(body): Json<RemoveProject>,
) -> Result<Json<Removed>, ApiError> {
    checked(&app, &seen, &workspace, &name)?;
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
    let (count, reports) = app
        .store
        .exec(move |conn| -> anyhow::Result<_> {
            let retired = knowledge::retire_project(conn, &ws, &n, &action, "panel", now_ms())?;
            conn.execute(
                "DELETE FROM settings WHERE scope = 'project' AND scope_id = ?1",
                [format!("{ws}/{n}")],
            )?;
            Ok(retired)
        })
        .await?
        .map_err(|e| refuse(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")))?;
    out.notes = count;
    for slug in reports {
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
