//! Starting a session (`/launches`): the launch itself, where one can
//! start (`/launch-targets`) and the skills of its `/` menu (`/skills`).

use std::collections::HashMap;

use anyhow::Result;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, App, STOP_WAIT, Seen, continues_elsewhere, ended, past_stub};
use crate::{
    TS,
    actions::{self, EFFORTS, MAX_PROMPT, PERMISSION_MODES},
    hub::core::{Cmd, Dirs, LaunchIssue, LaunchReq},
    knowledge::{self, NoteKind, Status, projects},
    model::{Activity, HostModel, Kind, LaunchTarget, TargetWorkspace},
    visibility::Sight,
    workspace::Workspaces,
};

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct LaunchBody {
    /// A connected host.
    host: String,
    workspace: String,
    /// A project of the workspace (as `/projects` lists them) the session
    /// is placed under; none leaves it workspace-wide. The directory is the
    /// workspace's either way.
    #[serde(default)]
    #[ts(optional)]
    project: Option<String>,
    prompt: String,
    /// A model alias or name; the host's default when absent.
    #[serde(default)]
    #[ts(optional)]
    model: Option<String>,
    /// `plan` or `acceptEdits`; the host's default when absent or `default`.
    #[serde(default)]
    #[ts(optional)]
    permission_mode: Option<String>,
    /// `low`, `medium`, `high`, `xhigh` or `max`; the session's own when
    /// absent.
    #[serde(default)]
    #[ts(optional)]
    effort: Option<String>,
    /// An ended session to continue (on its host, in its directory).
    #[serde(default)]
    #[ts(optional)]
    resume: Option<String>,
    /// `resume` may still be running: a background session is stopped
    /// first, then continued (as a copy, when anything about it changes).
    #[serde(default)]
    #[ts(optional)]
    restart: Option<bool>,
    /// An open issue of the workspace the session is started for: it
    /// claims it as soon as it reports, so the board shows it working.
    #[serde(default)]
    #[ts(optional)]
    issue: Option<String>,
    /// A private chat: kept in the hub's memory only, deleted from its
    /// machine when it ends. Never with `resume` or `issue`.
    #[serde(default)]
    #[ts(optional)]
    private: Option<bool>,
}

/// Starts a background session at the workspace's directory under a known
/// project, or continues an ended one (with `restart`, a running background
/// one, stopped first); `202 { launch }`, followed by
/// `launch` updates on the stream. The directory is the workspace's (the
/// harness and direnv live there), never the client's; the project is the
/// session's label.
pub(super) async fn launch(
    State(app): State<App>,
    seen: Seen,
    Json(body): Json<LaunchBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let refuse = |message: String| ApiError(StatusCode::UNPROCESSABLE_ENTITY, message);
    if !seen.sight.sees(&body.workspace, body.project.as_deref()) {
        return Err(refuse(format!(
            "{:?} is not a project of {}",
            body.project.as_deref().unwrap_or_default(),
            body.workspace
        )));
    }
    let prompt = body.prompt.trim().to_owned();
    if prompt.is_empty() {
        return Err(refuse("the prompt is empty".into()));
    }
    if prompt.chars().count() > MAX_PROMPT {
        return Err(refuse(format!(
            "prompts are at most {MAX_PROMPT} characters"
        )));
    }
    let model = body.model.filter(|m| !m.trim().is_empty());
    if let Some(m) = &model
        && !actions::valid_model(m)
    {
        return Err(refuse(format!("unknown model {m:?}")));
    }
    let permission_mode = body
        .permission_mode
        .filter(|m| !m.is_empty() && m != "default");
    if let Some(m) = &permission_mode
        && !PERMISSION_MODES.contains(&m.as_str())
    {
        return Err(refuse(format!("permission mode {m:?} is not offered")));
    }
    let effort = body.effort.filter(|e| !e.is_empty());
    if let Some(e) = &effort
        && !EFFORTS.contains(&e.as_str())
    {
        return Err(refuse(format!("effort {e:?} is not offered")));
    }
    if !app.workspaces.names().contains(&body.workspace) {
        return Err(refuse(format!("unknown workspace {:?}", body.workspace)));
    }
    // NOTE: the machine's own directory of the workspace; its collector looks again
    let ws_dir = app
        .workspaces
        .dir_on(&body.host, &body.workspace)
        .or_else(|| app.workspaces.dir(&body.workspace))
        .ok_or_else(|| {
            refuse(format!(
                "{} has no directory of the workspace {:?}",
                body.host, body.workspace
            ))
        })?;
    // The running session to stop before it is continued.
    let mut restart = None;
    let (cwd, resume) = match &body.resume {
        Some(key) => {
            // NOTE: before anything is said of it: a session out of sight is none
            seen.check(&app, key).await?;
            let live = app.hub.resolve(key).await?;
            if let Some(s) = live.as_ref().filter(|s| s.activity != Activity::Gone) {
                if body.restart != Some(true) {
                    return Err(ApiError(
                        StatusCode::CONFLICT,
                        "the session is still running".into(),
                    ));
                }
                if s.kind != Kind::Background {
                    return Err(refuse(
                        "only a background session restarts from here: change it in its terminal"
                            .into(),
                    ));
                }
                if s.host != body.host {
                    return Err(refuse(format!(
                        "the session runs on {}: it restarts there",
                        s.host
                    )));
                }
                restart = Some(s.id.clone());
            }
            let s = match live {
                Some(s) => s,
                None => match ended(&app, key).await? {
                    Some(s) => s,
                    None => past_stub(&app, key)
                        .await?
                        .ok_or(ApiError(StatusCode::NOT_FOUND, "no such session".into()))?,
                },
            };
            if s.workspace.is_none() {
                return Err(refuse(format!(
                    "the session ran outside every workspace ({}): resume it in a terminal there",
                    s.cwd
                )));
            }
            if s.host != body.host && !continues_elsewhere(&app, &s.id, &body.host).await? {
                if !app
                    .hub
                    .sync_hosts()
                    .await?
                    .iter()
                    .any(|h| h.host == body.host && h.connected)
                {
                    return Err(ApiError(
                        StatusCode::CONFLICT,
                        format!("{} is not connected", body.host),
                    ));
                }
                return Err(refuse(format!(
                    "the session ran on {}, and {} does not get its transcript through the hub",
                    s.host, body.host
                )));
            }
            if (s.workspace.as_ref(), &s.project) != (Some(&body.workspace), &body.project) {
                return Err(refuse("the session ran in another project".into()));
            }
            // NOTE: where the session ran, as the machine it continues on has it
            let cwd = app.workspaces.on(&body.host, &s.cwd).unwrap_or(s.cwd);
            (cwd, Some(s.id))
        }
        None => {
            let targets = targets_of(&app, &seen.sight).await?;
            let host = targets
                .iter()
                .find(|t| t.host == body.host)
                .ok_or_else(|| {
                    ApiError(
                        StatusCode::CONFLICT,
                        format!("{} is not connected", body.host),
                    )
                })?;
            let ws = host
                .workspaces
                .iter()
                .find(|w| w.name == body.workspace)
                .ok_or_else(|| refuse(format!("{} has no directory {ws_dir}", body.host)))?;
            // NOTE: always the workspace root; the project is metadata, applied when the session reports
            match &body.project {
                Some(project) if !ws.projects.contains(project) => {
                    return Err(refuse(format!(
                        "{project:?} is not a known project of {} on {}",
                        body.workspace, body.host
                    )));
                }
                _ => (ws_dir, None),
            }
        }
    };
    let issue = match &body.issue {
        Some(slug) => Some(open_issue(&app, &body.workspace, slug).await?),
        None => None,
    };
    let private = body.private == Some(true);
    if private && (resume.is_some() || issue.is_some()) {
        return Err(refuse(
            "a private chat starts afresh: it continues no session and works on no issue".into(),
        ));
    }
    // NOTE: last, so a refused request leaves the session running
    if let Some(id) = restart {
        tokio::time::timeout(
            STOP_WAIT,
            app.hub.session_cmd(|reply| Cmd::Stop { key: id, reply }),
        )
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::GATEWAY_TIMEOUT,
                "the host did not answer the stop: the session was not restarted".into(),
            )
        })??
        .map_err(|e| {
            ApiError(
                StatusCode::CONFLICT,
                format!("the session was not stopped, so nothing changed: {e}"),
            )
        })?;
    }
    let launch = app
        .hub
        .launch(LaunchReq {
            host: body.host,
            workspace: body.workspace,
            project: body.project,
            cwd,
            prompt,
            model,
            permission_mode,
            effort,
            resume,
            issue,
            private,
        })
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "launch": launch }))))
}

/// Where sessions can start: connected hosts, the workspaces whose
/// directory they have, the projects with a directory there, and the
/// models each host's Claude Code runs.
pub(super) async fn launch_targets(
    State(app): State<App>,
    seen: Seen,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "hosts": targets_of(&app, &seen.sight).await? }),
    ))
}

#[derive(Deserialize)]
pub(super) struct SkillsQuery {
    host: String,
    /// The session's workspace; without one only the host's own skills.
    workspace: Option<String>,
}

/// What `/` offers in a composer writing to a session on `host` in
/// `workspace`: the host's user and plugin skills plus that workspace's,
/// when it is in the caller's sight.
pub(super) async fn skills(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<SkillsQuery>,
) -> Result<Json<Value>, ApiError> {
    let all = app.hub.host_skills(&query.host).await?;
    let workspace = query.workspace.as_deref().filter(|w| !w.is_empty());
    let mut skills = skills_for(all, workspace);
    skills.retain(|s| {
        s.scope != crate::model::SkillScope::Workspace
            || seen
                .sight
                .sees_placed(s.workspace.as_deref().map(|ws| (ws, None)))
    });
    Ok(Json(json!({ "skills": skills })))
}

/// The host's skills for one workspace: other workspaces' drop, the rest
/// stays, sorted by command.
pub(super) fn skills_for(
    all: Vec<crate::model::Skill>,
    workspace: Option<&str>,
) -> Vec<crate::model::Skill> {
    let mut skills: Vec<_> = all
        .into_iter()
        .filter(|s| match s.scope {
            crate::model::SkillScope::Workspace => s.workspace.as_deref() == workspace,
            crate::model::SkillScope::User | crate::model::SkillScope::Plugin => true,
        })
        .collect();
    skills.sort();
    skills
}

async fn targets_of(app: &App, sight: &Sight) -> Result<Vec<LaunchTarget>, ApiError> {
    let hosts = app.hub.host_dirs().await?;
    let models = app.hub.host_models().await?;
    let mut names = app.workspaces.names();
    names.retain(|name| sight.sees_workspace(name));
    let (store, sight) = (app.store.clone(), sight.clone());
    let projects = tokio::task::spawn_blocking(move || -> Result<Vec<(String, Vec<String>)>> {
        let conn = store.reader()?;
        names
            .into_iter()
            .map(|ws| Ok((ws.clone(), projects::names(&conn, &ws, &sight)?)))
            .collect()
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(launch_targets_from(
        hosts,
        models,
        &projects,
        &app.workspaces,
    ))
}

/// Each host's workspaces (in the configured order) with the projects
/// that have a directory on that host, and the models it said it runs.
pub(super) fn launch_targets_from(
    hosts: Vec<(String, Dirs)>,
    mut models: HashMap<String, Vec<HostModel>>,
    projects: &[(String, Vec<String>)],
    workspaces: &Workspaces,
) -> Vec<LaunchTarget> {
    hosts
        .into_iter()
        .map(|(host, dirs)| LaunchTarget {
            workspaces: projects
                .iter()
                .filter_map(|(ws, names)| {
                    let here = dirs.get(ws)?;
                    Some(TargetWorkspace {
                        name: ws.clone(),
                        projects: names.iter().filter(|p| here.contains(p)).cloned().collect(),
                        dir: workspaces.known_dir(&host, ws),
                    })
                })
                .collect(),
            models: models.remove(&host).unwrap_or_default(),
            host,
        })
        .collect()
}

/// A launch while the hub keeps it (15 minutes); none out of sight.
pub(super) async fn launch_of(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let launch = app
        .hub
        .launch_of(&id)
        .await?
        .filter(|l| seen.sight.sees(&l.workspace, l.project.as_deref()))
        .ok_or(ApiError(StatusCode::NOT_FOUND, "no such launch".into()))?;
    Ok(Json(json!({ "launch": launch })))
}

/// The open issue a launch names; anything else is refused before the
/// session starts, which would cost a run.
async fn open_issue(app: &App, workspace: &str, slug: &str) -> Result<LaunchIssue, ApiError> {
    let store = app.store.clone();
    let (ws, wanted) = (workspace.to_owned(), slug.to_owned());
    let note = tokio::task::spawn_blocking(move || knowledge::get(&store.reader()?, &ws, &wanted))
        .await
        .map_err(anyhow::Error::from)??
        .filter(|n| n.kind == NoteKind::Issue)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no issue {slug}")))?;
    if !matches!(note.status, Status::Active | Status::Stale) {
        return Err(ApiError(
            StatusCode::CONFLICT,
            format!("{slug} is already closed"),
        ));
    }
    Ok(LaunchIssue {
        slug: note.slug,
        title: note.title,
    })
}
