//! How the machines' copies of Claude Code's state stand (`/sync`): the
//! view, the figures, a resync, a conflict resolved or dismissed.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, App, Seen};
use crate::{
    TS,
    sync::{self, SyncHost, SyncView},
    util::now_ms,
};

/// Whether the machines' syncs alone say that `host` can continue a
/// session `open_on` has open: never without a sync of its own, and always
/// when `open_on` syncs too, which sends the transcript as it stops the
/// session. None: it depends on what the hub holds.
pub(super) fn fetches(hosts: &[SyncHost], host: &str, open_on: Option<&str>) -> Option<bool> {
    let syncs = |host: &str| {
        hosts
            .iter()
            .any(|h| h.host == host && h.connected && h.status.is_some())
    };
    if !syncs(host) {
        return Some(false);
    }
    open_on.is_some_and(syncs).then_some(true)
}

/// Whether `host` can continue `session` that ran elsewhere: it syncs,
/// and the hub holds the transcript (the collector pulls it first) or gets
/// it from `open_on`, the machine that has the session open.
pub(super) async fn continues_elsewhere(
    app: &App,
    session: &str,
    host: &str,
    open_on: Option<&str>,
) -> Result<bool> {
    if let Some(known) = fetches(&app.hub.sync_hosts().await?, host, open_on) {
        return Ok(known);
    }
    let (store, session) = (app.store.clone(), session.to_owned());
    tokio::task::spawn_blocking(move || sync::files::holds_transcript(&store.reader()?, &session))
        .await
        .context("transcript lookup")?
}

/// The machines' copies of Claude Code's state and the open conflicts.
pub(super) async fn sync_view(
    State(app): State<App>,
    seen: Seen,
) -> Result<Json<SyncView>, ApiError> {
    let hosts = app.hub.sync_hosts().await?;
    let store = app.store.clone();
    let ((files, bytes), conflicts) = tokio::task::spawn_blocking(move || -> Result<_> {
        let conn = store.reader()?;
        Ok((sync::files::totals(&conn)?, sync::conflicts::open(&conn)?))
    })
    .await
    .context("sync view")??;
    let live = app.hub.snapshot().await?.sessions;
    let store = app.store.clone();
    let seen = Arc::new(seen);
    let reading = seen.clone();
    let state = tokio::task::spawn_blocking(move || reading.state(&store.reader()?, &live))
        .await
        .context("sync view")??;
    let conflicts: Vec<_> = conflicts
        .into_iter()
        .filter(|c| state.sees(&c.path, c.session.as_deref()))
        .collect();
    let mut hosts = hosts;
    for host in &mut hosts {
        if let Some(status) = &mut host.status {
            status.error = seen.sync_error(status.error.take());
        }
    }
    Ok(Json(SyncView {
        hosts,
        files,
        bytes,
        conflicts,
    }))
}

pub(super) async fn sync_resync(
    State(app): State<App>,
    Path(host): Path<String>,
) -> Result<Json<Value>, ApiError> {
    app.hub
        .sync_resync(&host)
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct Resolve {
    keep: sync::Keep,
}

/// Sends the owner's choice to the machine holding the copy; the conflict
/// shows the resolution as pending until that machine answers.
pub(super) async fn sync_resolve(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<i64>,
    Json(body): Json<Resolve>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    seen_state_conflict(&app, seen, id).await?;
    let conflict = app
        .store
        .exec(move |conn| sync::conflicts::request(conn, id, body.keep, now_ms()))
        .await??
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    let sent = app
        .hub
        .send_to(
            &conflict.host,
            crate::protocol::ToCollector::SyncResolve {
                id,
                path: conflict.path.clone(),
                copy: conflict.copy.clone(),
                keep: body.keep,
            },
        )
        .await?;
    if let Err(e) = sent {
        let error = e.clone();
        let host = conflict.host.clone();
        app.store
            .exec(move |conn| {
                sync::conflicts::resolved(conn, &host, id, Some(&error), None, now_ms())
            })
            .await??;
        return Err(ApiError(StatusCode::CONFLICT, e));
    }
    Ok((StatusCode::ACCEPTED, Json(json!({ "ok": true }))))
}

/// Refuses the state sync's open conflict `id` as if there were none (404)
/// when its file is out of sight, or there is none.
async fn seen_state_conflict(app: &App, seen: Seen, id: i64) -> Result<(), ApiError> {
    let live = app.hub.snapshot().await?.sessions;
    let store = app.store.clone();
    let found = tokio::task::spawn_blocking(move || -> Result<bool> {
        let conn = store.reader()?;
        let state = seen.state(&conn, &live)?;
        Ok(sync::conflicts::open(&conn)?
            .iter()
            .any(|c| c.id == id && state.sees(&c.path, c.session.as_deref())))
    })
    .await
    .context("sync conflict")??;
    if found {
        Ok(())
    } else {
        Err(ApiError(
            StatusCode::NOT_FOUND,
            format!("no open conflict {id}"),
        ))
    }
}

/// Sizes and growth of Claude Code's state on the hub. The totals (all of
/// it, by kind of file, per day, the prompt history) are the hub's store
/// sizes; the projects and the sessions listed are those in sight.
pub(super) async fn sync_stats(
    State(app): State<App>,
    seen: Seen,
) -> Result<Json<sync::SyncStats>, ApiError> {
    let (store, workspaces) = (app.store.clone(), app.workspaces.clone());
    let stats = tokio::task::spawn_blocking(move || -> Result<_> {
        let conn = store.reader()?;
        let ran: Vec<(String, String, i64)> = conn
            .prepare(
                "SELECT host, cwd, max(started_at) FROM sessions_named GROUP BY host, cwd ORDER BY 3",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let labels: std::collections::HashMap<String, String> = ran
            .iter()
            .filter_map(|(host, cwd, at)| {
                let (ws, project) = workspaces.locate_at(host, cwd, *at)?;
                let label = project.map_or_else(|| ws.clone(), |p| format!("{ws}/{p}"));
                Some((format!("projects/{}", sync::dir_name(cwd)), label))
            })
            .collect();
        let roots: Vec<(String, String)> = workspaces
            .entries()
            .into_iter()
            .map(|w| (sync::dir_name(&w.dir), w.name))
            .collect();
        let mut stats = sync::files::stats(&conn, &labels, &roots)?;
        let state = seen.state(&conn, &[])?;
        stats
            .projects
            .retain(|g| seen.label(&g.label) && state.sees(&format!("{}/", g.key), None));
        stats.sessions.retain(|s| state.sees("", Some(&s.session)));
        Ok(stats)
    })
    .await
    .context("sync stats")??;
    Ok(Json(stats))
}

pub(super) async fn sync_dismiss(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    seen_state_conflict(&app, seen, id).await?;
    let found = app
        .store
        .exec(move |conn| sync::conflicts::dismiss(conn, id, now_ms()))
        .await??;
    if !found {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            format!("no open conflict {id}"),
        ));
    }
    Ok(Json(json!({ "ok": true })))
}
