//! The sessions that ended, from the catalog of the synced transcripts
//! (`/past`, `/past/{id}`, `/past/{id}/conversation`).

use anyhow::Result;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::Deserialize;

use super::{ApiError, App, Seen, unknown_workspace};
use crate::{
    catalog,
    model::{Activity, Session},
    util::now_ms,
};

/// A session only the catalog knows (its transcript is on the hub, the
/// store never saw it run), as an ended session to continue.
pub(super) async fn past_stub(app: &App, id: &str) -> Result<Option<Session>, ApiError> {
    let (catalog, workspaces, id) = (app.catalog.clone(), app.workspaces.clone(), id.to_owned());
    let found = tokio::task::spawn_blocking(move || -> Result<_> {
        catalog::find(&catalog.reader()?, &workspaces, &Default::default(), &id)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(found.map(|p| {
        let mut s = Session::stub(&p.host, &p.id, &p.cwd);
        s.workspace = p.workspace;
        s.project = p.project;
        s.title = p.title;
        s.activity = Activity::Gone;
        s.activity_since = p.last_at;
        s.started_at = p.first_at;
        s.last_event_at = p.last_at;
        s
    }))
}

/// Ids of the sessions running now.
async fn open_ids(app: &App) -> Result<std::collections::HashSet<String>, ApiError> {
    Ok(app
        .hub
        .snapshot()
        .await?
        .sessions
        .into_iter()
        .filter(|s| s.activity != Activity::Gone)
        .map(|s| s.id)
        .collect())
}

#[derive(Deserialize)]
pub(super) struct PastQuery {
    /// Words to find in prompts, replies and titles.
    q: Option<String>,
    /// Machines, comma-separated: sessions any of them wrote to.
    host: Option<String>,
    /// The scope's workspaces, comma-separated.
    workspace: Option<String>,
    /// A facet key: `workspace/project`, `workspace/`, `-` (outside).
    project: Option<String>,
    /// Sessions active since then (ms).
    since: Option<i64>,
    sort: Option<catalog::Sort>,
    offset: Option<usize>,
    limit: Option<usize>,
}

fn list_param(raw: Option<&str>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Every past session, filtered, counted, searched and sorted (`PastPage`).
pub(super) async fn past(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<PastQuery>,
) -> Result<Json<catalog::Page>, ApiError> {
    let workspaces = list_param(query.workspace.as_deref());
    if let Some(unknown) = workspaces
        .iter()
        .find(|w| app.workspaces.dir(w).is_none() || !seen.sight.sees_workspace(w))
    {
        return Err(unknown_workspace(unknown));
    }
    let q = catalog::Query {
        text: query.q.filter(|q| !q.trim().is_empty()),
        hosts: list_param(query.host.as_deref()),
        workspaces,
        project: query.project.filter(|p| !p.is_empty()),
        since: query.since,
        sort: query.sort.unwrap_or_default(),
        offset: query.offset.unwrap_or(0),
        limit: query.limit.unwrap_or(50),
    };
    let open = open_ids(&app).await?;
    let (catalog, workspaces) = (app.catalog.clone(), app.workspaces.clone());
    let mut page = tokio::task::spawn_blocking(move || -> Result<_> {
        catalog::list(
            &catalog.reader()?,
            &workspaces,
            &open,
            &q,
            &seen.sight,
            now_ms(),
        )
    })
    .await
    .map_err(anyhow::Error::from)??;
    page.pending = app.catalog.progress.pending();
    page.ready = app.catalog.progress.ready();
    Ok(Json(page))
}

#[derive(Deserialize)]
pub(super) struct PastSessionQuery {
    /// The list's search, to show where it matched.
    q: Option<String>,
}

/// One past session's overview (`PastDetail`).
pub(super) async fn past_session(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Query(query): Query<PastSessionQuery>,
) -> Result<Json<catalog::PastDetail>, ApiError> {
    seen.past(&app, &id).await?;
    let open = open_ids(&app).await?;
    let (catalog, workspaces) = (app.catalog.clone(), app.workspaces.clone());
    tokio::task::spawn_blocking(move || -> Result<_> {
        catalog::detail(
            &catalog.reader()?,
            &workspaces,
            &open,
            &id,
            query.q.as_deref(),
        )
    })
    .await
    .map_err(anyhow::Error::from)??
    .map(Json)
    .ok_or(ApiError(StatusCode::NOT_FOUND, "no such session".into()))
}

#[derive(Deserialize)]
pub(super) struct PastConversationQuery {
    offset: Option<i64>,
    /// A text's id: the page starts a few texts before it.
    around: Option<i64>,
    limit: Option<i64>,
}

/// A page of a past session's prompts and Claude's text (`PastConversation`).
pub(super) async fn past_conversation(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Query(query): Query<PastConversationQuery>,
) -> Result<Json<catalog::Conversation>, ApiError> {
    seen.past(&app, &id).await?;
    let catalog = app.catalog.clone();
    tokio::task::spawn_blocking(move || -> Result<_> {
        catalog::conversation(
            &catalog.reader()?,
            &id,
            query.offset,
            query.around,
            query.limit.unwrap_or(60),
        )
    })
    .await
    .map_err(anyhow::Error::from)??
    .map(Json)
    .ok_or(ApiError(StatusCode::NOT_FOUND, "no such session".into()))
}
