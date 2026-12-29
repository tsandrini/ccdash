//! The knowledge layer (`/notes`, `/projects`, `/graph`): list, search,
//! read, write, verify, export.

use anyhow::{Context, Result};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, App, MAX_EXPORT, Seen, unknown_workspace};
use crate::{
    TS,
    hub::{
        projects::{self as registry, Standing},
        reports::{REPORTS, ReportList, list as list_reports},
    },
    knowledge::{
        self, Hit, NoteKind, NoteOp, Status, Upsert,
        export::NoteRef,
        lists::{self, Covers},
        projects::{self, Graph, Projects},
    },
    list::{ListParams, Page, Refused, values},
    permissions::Permission,
    time_range::RangeParams,
    util::now_ms,
    workspace::Workspaces,
};

// --- knowledge --------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct ProjectsQuery {
    /// Comma-separated workspace names; every workspace in sight when empty.
    workspace: Option<String>,
}

/// What narrows a list of notes; every list may be given several of each,
/// comma-separated.
#[derive(Deserialize)]
pub(super) struct NotesQuery {
    /// Workspace names; every workspace in sight when empty.
    workspace: Option<String>,
    /// Projects: a name, or `workspace/project`, with `workspace/` for the
    /// notes of the whole workspace.
    project: Option<String>,
    kind: Option<String>,
    /// Default active and stale.
    status: Option<String>,
}

impl NotesQuery {
    /// The notes it covers, among what the caller sees.
    fn covers(&self, app: &App, seen: &Seen) -> Result<Covers, ApiError> {
        let workspaces = values(self.workspace.as_deref());
        if !workspaces.is_empty() {
            asked_workspaces(self.workspace.as_deref(), &app.workspaces, seen)?;
        }
        Ok(Covers {
            among: seen.workspaces(app.workspaces.names()),
            workspaces,
            projects: values(self.project.as_deref()),
            kinds: values(self.kind.as_deref())
                .iter()
                .map(|k| {
                    NoteKind::parse(k).ok_or_else(|| Refused(format!("unknown kind {k:?}")).into())
                })
                .collect::<Result<_, ApiError>>()?,
            statuses: parse_statuses(self.status.as_deref())?,
        })
    }
}

/// The workspaces a `workspace=` names (comma-separated), or every one in
/// sight without it. 400 for one the hub does not have, and the same for
/// one out of sight.
fn asked_workspaces(
    names: Option<&str>,
    all: &Workspaces,
    seen: &Seen,
) -> Result<Vec<String>, ApiError> {
    match names.filter(|w| !w.is_empty()) {
        None => Ok(seen.workspaces(all.names())),
        Some(names) => names
            .split(',')
            .map(|name| {
                all.dir(name)
                    .filter(|_| seen.sight.sees_workspace(name))
                    .map(|_| name.to_owned())
                    .ok_or_else(|| unknown_workspace(name))
            })
            .collect(),
    }
}

/// What the Projects pages show: every workspace's live notes grouped by
/// project, the issues with their derived state (from the live sessions'
/// claims and the recent writes), plus the notes the lifecycle pass
/// flagged; every project has its entry, one without notes too, and the
/// removed ones are listed to be restored. Which session works on an issue
/// or logged an entry is said only to a token that reads sessions, and so
/// are the projects sessions ask for: each on a session the caller sees,
/// for a name it sees.
pub(super) async fn projects_view(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<ProjectsQuery>,
) -> Result<Json<Projects>, ApiError> {
    let names = asked_workspaces(query.workspace.as_deref(), &app.workspaces, &seen)?;
    let (snapshot, _) = seen.snapshot(app.hub.snapshot().await?);
    let sessions = snapshot.sessions;
    let mut requests = app.hub.requests().await?;
    requests.retain(|r| {
        seen.may(Permission::SessionsRead)
            && names.contains(&r.workspace)
            && seen.sight.sees(&r.workspace, Some(&r.name))
            && sessions.iter().any(|s| s.id == r.session)
    });
    let store = app.store.clone();
    let now = now_ms();
    let workspaces = tokio::task::spawn_blocking(move || -> Result<_> {
        let conn = store.reader()?;
        let mut workspaces = names
            .iter()
            .map(|ws| projects::build(&conn, ws, &sessions, &seen.sight, now))
            .collect::<Result<Vec<_>>>()?;
        if !seen.may(Permission::SessionsRead) {
            workspaces
                .iter_mut()
                .for_each(projects::WorkspaceProjects::leave_out_sessions);
        }
        Ok(workspaces)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(Projects {
        workspaces,
        requests,
    }))
}

#[derive(Deserialize)]
pub(super) struct GraphQuery {
    workspace: String,
    /// Comma-separated statuses; default active and stale.
    status: Option<String>,
}

/// The notes of one workspace and the links between them.
pub(super) async fn graph(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<GraphQuery>,
) -> Result<Json<Graph>, ApiError> {
    app.workspaces
        .dir(&query.workspace)
        .filter(|_| seen.sight.sees_workspace(&query.workspace))
        .ok_or_else(|| unknown_workspace(&query.workspace))?;
    let statuses = parse_statuses(query.status.as_deref())?;
    let store = app.store.clone();
    let graph = tokio::task::spawn_blocking(move || {
        projects::graph(&store.reader()?, &query.workspace, &statuses, &seen.sight)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(graph))
}

/// `active,stale`; the default without a list.
fn parse_statuses(list: Option<&str>) -> Result<Vec<Status>, ApiError> {
    match list.filter(|s| !s.is_empty()) {
        None => Ok(vec![Status::Active, Status::Stale]),
        Some(list) => list
            .split(',')
            .map(|s| {
                Status::parse(s).ok_or(ApiError(
                    StatusCode::BAD_REQUEST,
                    format!("unknown status {s:?}"),
                ))
            })
            .collect(),
    }
}

/// The notes of the given workspaces, searched or by their last change;
/// the range is of that change.
pub(super) async fn notes(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<NotesQuery>,
    Query(params): Query<ListParams>,
    Query(range): Query<RangeParams>,
) -> Result<Json<Page<Hit>>, ApiError> {
    let list = params.check(&lists::NOTES)?;
    let range = range.resolve(now_ms())?;
    let covers = query.covers(&app, &seen)?;
    let store = app.store.clone();
    let page = tokio::task::spawn_blocking(move || {
        lists::notes(&store.reader()?, &covers, &range, &list, &seen.sight)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(page))
}

#[derive(Deserialize)]
pub(super) struct ProgressQuery {
    /// The slug of the issue the entries are on.
    issue: Option<String>,
}

/// The progress entries, the last logged first; the range is of the day
/// they were logged. Who logged one is said in full only to a token that
/// reads sessions.
pub(super) async fn progress(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<NotesQuery>,
    Query(only): Query<ProgressQuery>,
    Query(params): Query<ListParams>,
    Query(range): Query<RangeParams>,
) -> Result<Json<Page<projects::Entry>>, ApiError> {
    let list = params.check(&lists::PROGRESS)?;
    let range = range.resolve(now_ms())?;
    let covers = query.covers(&app, &seen)?;
    let (snapshot, _) = seen.snapshot(app.hub.snapshot().await?);
    let store = app.store.clone();
    let page = tokio::task::spawn_blocking(move || -> Result<_> {
        let mut page = lists::progress(
            &store.reader()?,
            &covers,
            only.issue.as_deref().filter(|i| !i.is_empty()),
            &range,
            &list,
            &snapshot.sessions,
            &seen.sight,
        )?;
        if !seen.may(Permission::SessionsRead) {
            page.items
                .iter_mut()
                .for_each(projects::Entry::leave_out_session);
        }
        Ok(page)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(page))
}

/// The reports of the given workspaces with what the hub keeps of their
/// files; the range is of when they were made.
pub(super) async fn reports_list(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<NotesQuery>,
    Query(params): Query<ListParams>,
    Query(range): Query<RangeParams>,
) -> Result<Json<ReportList>, ApiError> {
    let list = params.check(&REPORTS)?;
    let range = range.resolve(now_ms())?;
    let covers = query.covers(&app, &seen)?;
    let store = app.store.clone();
    let reports = tokio::task::spawn_blocking(move || {
        list_reports(&store.reader()?, &covers, &range, &list, &seen.sight)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(reports))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct ExportBody {
    notes: Vec<NoteRef>,
}

/// The picked notes as a `.zip` to hand to a colleague.
pub(super) async fn export_notes(
    State(app): State<App>,
    seen: Seen,
    Json(body): Json<ExportBody>,
) -> Result<Response, ApiError> {
    if body.notes.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "pick some notes".into()));
    }
    if body.notes.len() > MAX_EXPORT {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("at most {MAX_EXPORT} notes at a time"),
        ));
    }
    let store = app.store.clone();
    let reports_dir = app.reports.dir().to_path_buf();
    let zip = tokio::task::spawn_blocking(move || {
        knowledge::export::archive(
            &store.reader()?,
            &body.notes,
            &seen.sight,
            Some(&reports_dir),
        )
    })
    .await
    .map_err(anyhow::Error::from)??
    .ok_or(ApiError(
        StatusCode::NOT_FOUND,
        "one of the notes no longer exists".into(),
    ))?;
    let headers = [
        (header::CONTENT_TYPE, "application/zip"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"ccdash-notes.zip\"",
        ),
    ];
    Ok((headers, zip).into_response())
}

/// One note with its rendered body, links and backlinks.
pub(super) async fn note(
    State(app): State<App>,
    seen: Seen,
    Path((workspace, slug)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let store = app.store.clone();
    let view = tokio::task::spawn_blocking(move || {
        knowledge::view(&store.reader()?, &workspace, &slug, &seen.sight)
    })
    .await
    .map_err(anyhow::Error::from)??
    .ok_or(ApiError(StatusCode::NOT_FOUND, "no such note".into()))?;
    let html = knowledge::render_body(&view.note.body);
    let mut value = serde_json::to_value(&view).map_err(anyhow::Error::from)?;
    value["html"] = json!(html);
    Ok(Json(value))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct PutNote {
    kind: NoteKind,
    title: String,
    body: String,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    status: Option<Status>,
    #[serde(default)]
    #[ts(type = "Record<string, unknown> | null")]
    extra: Option<Value>,
    /// The version the edit is based on; refused when the note moved on.
    #[serde(default)]
    base_version: Option<u32>,
}

/// Creates or replaces a note from the panel's editor.
pub(super) async fn put_note(
    State(app): State<App>,
    seen: Seen,
    Path((workspace, slug)): Path<(String, String)>,
    Json(body): Json<PutNote>,
) -> Result<Json<Value>, ApiError> {
    seen.note_workspace(&workspace)?;
    app.workspaces
        .dir(&workspace)
        .ok_or_else(|| unknown_workspace(&workspace))?;
    let now = now_ms();
    let (ws, s) = (workspace.clone(), slug.clone());
    let result = app
        .store
        .exec(move |conn| -> Result<Result<knowledge::Note, ApiError>> {
            let old = knowledge::get(conn, &ws, &s)?;
            // NOTE: a note out of sight, or one moved out of it, is no note at all
            let project = body.project.as_deref().filter(|p| !p.is_empty());
            if old
                .as_ref()
                .is_some_and(|o| !seen.sight.sees(&ws, o.project.as_deref()))
                || !seen.sight.sees(&ws, project)
            {
                return Ok(Err(ApiError(StatusCode::NOT_FOUND, "no such note".into())));
            }
            // NOTE: a note keeps the project it has, a removed one too; a new one is a project
            if let Some(p) = project
                && old.as_ref().and_then(|o| o.project.as_deref()) != Some(p)
                && registry::standing(conn, &ws, p)? != Standing::Listed
            {
                return Ok(Err(ApiError(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    not_listed(p, &ws),
                )));
            }
            if let (Some(old), Some(base)) = (&old, body.base_version)
                && old.version != base
            {
                return Ok(Err(ApiError(
                    StatusCode::CONFLICT,
                    format!(
                        "someone changed this note (version {}, you edited {base}); reload and retry",
                        old.version
                    ),
                )));
            }
            let up = Upsert {
                slug: s.clone(),
                kind: body.kind,
                project: body.project.filter(|p| !p.is_empty()),
                title: body.title,
                summary: body.summary.filter(|p| !p.trim().is_empty()),
                status: body
                    .status
                    .or_else(|| old.as_ref().map(|o| o.status))
                    .unwrap_or(Status::Active),
                extra: body
                    .extra
                    .or_else(|| old.as_ref().map(|o| o.extra.clone()))
                    .unwrap_or_else(|| json!({})),
                body: body.body,
                links: Vec::new(),
                created_at: None,
                updated_at: None,
                verified: false,
            };
            if let Err(e) = knowledge::upsert(conn, &ws, &up, Some(knowledge::PANEL), now) {
                return Ok(Err(ApiError(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("{e:#}"),
                )));
            }
            Ok(Ok(knowledge::get(conn, &ws, &s)?.context("note vanished")?))
        })
        .await??;
    let note = result?;
    app.hub.notes_changed(vec![note.clone()]).await?;
    Ok(Json(json!({ "note": note })))
}

/// What the panel is told of a note filed under a name that is no project.
fn not_listed(project: &str, workspace: &str) -> String {
    format!("{project} is not a project of {workspace}: add it under Projects first")
}

/// Runs a tool operation (verify, issue_update, …) from the panel on the
/// note; `slug` in the path wins over one in the body.
pub(super) async fn note_op(
    State(app): State<App>,
    seen: Seen,
    Path((workspace, slug)): Path<(String, String)>,
    Json(mut op): Json<NoteOp>,
) -> Result<Json<Value>, ApiError> {
    seen.note_workspace(&workspace)?;
    app.workspaces
        .dir(&workspace)
        .ok_or_else(|| unknown_workspace(&workspace))?;
    match &mut op {
        NoteOp::Verify { slug: s }
        | NoteOp::IssueUpdate { slug: s, .. }
        | NoteOp::DocWrite { slug: s, .. } => *s = slug.clone(),
        NoteOp::Remember { slug: s, .. } => *s = Some(slug.clone()),
        NoteOp::IssueAdd { .. } | NoteOp::Progress { .. } => {}
    }
    let now = now_ms();
    let ws = workspace.clone();
    let result = app
        .store
        .exec(
            move |conn| -> Result<(knowledge::Written, Vec<knowledge::Note>)> {
                if let Some(p) = op.project().filter(|p| !p.is_empty())
                    && seen.sight.sees(&ws, Some(p))
                    && registry::standing(conn, &ws, p)? != Standing::Listed
                {
                    anyhow::bail!(not_listed(p, &ws));
                }
                let w = knowledge::apply(
                    conn,
                    &ws,
                    None,
                    Some(knowledge::PANEL),
                    &op,
                    &seen.sight,
                    now,
                )?;
                let mut notes = Vec::new();
                for s in [
                    Some(w.slug.clone()),
                    match &op {
                        NoteOp::Remember { supersedes, .. } => supersedes.clone(),
                        _ => None,
                    },
                ]
                .into_iter()
                .flatten()
                {
                    if let Some(n) = knowledge::get(conn, &ws, &s)? {
                        notes.push(n);
                    }
                }
                Ok((w, notes))
            },
        )
        .await?
        .map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")))?;
    let (written, notes) = result;
    app.hub.notes_changed(notes).await?;
    Ok(Json(json!({ "written": written })))
}
