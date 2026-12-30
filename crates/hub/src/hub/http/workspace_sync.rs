//! The workspace sync (`/workspace`): the view, the figures, the
//! configuration and its preview, and what is done to a unit, a held
//! snapshot or a conflict.

use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result};
use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, App, Caller, Seen};
use crate::{
    TS,
    hub::core::Cmd,
    list::{ListParams, Page},
    util::now_ms,
    workspace::{
        self as ws, Coverage, HeldAction, HeldView, HistoryEntry, Preview, Side, UnitView,
        WorkspaceStats, WorkspaceView, conflicts, coverage,
        hub::{self as wshub, GitState},
        setup::{self, Standing, UnitOp},
        traffic,
    },
};

// ---- the workspace sync ----

impl App {
    pub(crate) fn git(&self) -> Result<&GitState, ApiError> {
        self.git.as_ref().ok_or_else(|| {
            ApiError(
                StatusCode::NOT_FOUND,
                "nothing is synced through this hub (workspace.enable, worktrees.sync)".into(),
            )
        })
    }
}

/// The Workspace page: hosts, units × hosts, new directories, conflicts,
/// held snapshots, the configuration.
pub(super) async fn workspace_view(
    State(app): State<App>,
    seen: Seen,
) -> Result<Json<WorkspaceView>, ApiError> {
    let git = app.git()?.clone();
    let Some(state) = app.hub.workspace_state().await? else {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "the workspace sync is off".into(),
        ));
    };
    let store = app.store.clone();
    let seen = Arc::new(seen);
    let (within, workspaces) = (seen.clone(), app.workspaces.clone());
    let (rows, refs, conflicts, new_dirs, bytes, known_hosts, growth) =
        tokio::task::spawn_blocking(move || -> Result<_> {
            let conn = store.reader()?;
            let in_sight = |unit: &str| !within.limited() || within.unit(&workspaces, unit);
            // NOTE: a limited token's sizes are of its units only
            let bytes = git
                .repos
                .sizes()
                .iter()
                .filter(|r| in_sight(&r.unit))
                .map(|r| r.bytes)
                .sum::<u64>();
            Ok((
                setup::units(&conn)?,
                setup::refs(&conn)?,
                conflicts::open(&conn)?,
                setup::new_dirs(&conn, &state.config)?,
                bytes,
                setup::hosts(&conn)?,
                traffic::growth(&conn, 30, &in_sight)?,
            ))
        })
        .await
        .context("workspace view")??;
    let Some(mut state) = app.hub.workspace_state().await? else {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "the workspace sync is off".into(),
        ));
    };
    // NOTE: a host that pushed before the hub restarted has no report yet
    for host in known_hosts {
        if !state.hosts.iter().any(|h| h.host == host) {
            state.hosts.push(ws::WorkspaceHost {
                host,
                connected: false,
                rtt_ms: None,
                status: None,
            });
        }
    }
    state.hosts.sort_by(|a, b| a.host.cmp(&b.host));
    for host in &mut state.hosts {
        if let Some(status) = &mut host.status {
            status.error = seen.sync_error(status.error.take());
        }
    }
    let mut held = Vec::new();
    let mut units: Vec<UnitView> = rows
        .into_iter()
        .filter(|u| u.state == Standing::Included)
        .map(|u| {
            let hosts: std::collections::BTreeMap<String, ws::UnitStatus> = state
                .reports
                .iter()
                .filter_map(|(h, units)| units.get(&u.unit).map(|s| (h.clone(), s.clone())))
                .collect();
            for (h, s) in &hosts {
                if let Some(hd) = &s.held {
                    held.push(HeldView {
                        unit: u.unit.clone(),
                        host: h.clone(),
                        held: hd.clone(),
                    });
                }
            }
            UnitView {
                paused: state.config.units.get(&u.unit).is_some_and(|o| o.paused),
                refs: refs.get(&u.unit).cloned().unwrap_or_default(),
                hosts,
                workspace: ws::WorkspaceConfig::bundle_of(&u.unit).to_owned(),
                unit: u.unit,
                kind: u.kind,
                state: u.state.name().to_owned(),
                size: u.size,
                version: u.version,
                at: u.at,
            }
        })
        .collect();
    units.sort_by(|a, b| a.unit.cmp(&b.unit));
    // NOTE: a unit is a project's repository: out of sight with the project
    let workspaces = &app.workspaces;
    units.retain(|u| seen.unit(workspaces, &u.unit));
    held.retain(|h| seen.unit(workspaces, &h.unit));
    let new_dirs: Vec<ws::NewDir> = new_dirs
        .into_iter()
        .filter(|d| seen.unit(workspaces, &d.unit))
        .collect();
    let conflicts: Vec<_> = conflicts
        .into_iter()
        .filter(|c| seen.unit(workspaces, &c.unit))
        .collect();
    let mut removed = state.removed;
    removed.retain(|u, _| seen.unit(workspaces, u));
    Ok(Json(WorkspaceView {
        enabled: true,
        hosts: state.hosts,
        units,
        new_dirs,
        removed,
        conflicts,
        held,
        config: seen.config(workspaces, state.config),
        config_version: state.version,
        bytes,
        growth,
    }))
}

#[derive(Deserialize)]
pub(super) struct StatsQuery {
    /// Milliseconds; the last 30 days when missing.
    #[serde(default)]
    since: Option<i64>,
    /// Milliseconds; now when missing.
    #[serde(default)]
    until: Option<i64>,
}

/// Traffic, cost and growth of the workspace sync over a span (the last
/// 30 days by default, a year at most). Transfers, pushes, conflicts and
/// repositories are those of the units in sight; for a token limited to
/// some workspaces the repositories' size in all is theirs too.
pub(super) async fn workspace_stats(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<StatsQuery>,
) -> Result<Json<WorkspaceStats>, ApiError> {
    let git = app.git()?.clone();
    let store = app.store.clone();
    let now = now_ms();
    let until = query.until.unwrap_or(now);
    let since = query.since.unwrap_or(until - 30 * 86_400_000);
    if since >= until {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "since must be before until".into(),
        ));
    }
    let workspaces = app.workspaces.clone();
    let stats = tokio::task::spawn_blocking(move || -> Result<_> {
        // NOTE: traffic and cost stay the machines' own: they are counted with no unit
        let in_sight = |unit: &str| seen.unit(&workspaces, unit);
        let mut repos = git.repos.sizes();
        if seen.limited() {
            repos.retain(|r| in_sight(&r.unit));
        }
        traffic::stats(&store.reader()?, since, until, repos, now, &in_sight)
    })
    .await
    .context("workspace stats")??;
    Ok(Json(stats))
}

/// What travels and what stays home, per machine and per directory: of
/// the units in sight, the totals too.
pub(super) async fn workspace_coverage(
    State(app): State<App>,
    seen: Seen,
) -> Result<Json<Coverage>, ApiError> {
    let git = app.git()?.clone();
    let Some(state) = app.hub.workspace_state().await? else {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "the workspace sync is off".into(),
        ));
    };
    let (store, workspaces) = (app.store.clone(), app.workspaces.clone());
    let coverage = tokio::task::spawn_blocking(move || -> Result<_> {
        let in_sight = |unit: &str| seen.unit(&workspaces, unit);
        let hub_bytes = git
            .repos
            .sizes()
            .iter()
            .filter(|r| !seen.limited() || in_sight(&r.unit))
            .map(|r| r.bytes)
            .sum();
        coverage::coverage(
            &store.reader()?,
            &state.config,
            &state.reports,
            hub_bytes,
            &in_sight,
        )
    })
    .await
    .context("workspace coverage")??;
    Ok(Json(coverage))
}

/// What a proposed configuration would decide for every directory the hub
/// knows: the panel shows it while the owner edits.
pub(super) async fn workspace_preview(
    State(app): State<App>,
    seen: Seen,
    Json(body): Json<WorkspaceConfigBody>,
) -> Result<Json<Preview>, ApiError> {
    app.git()?;
    let (store, workspaces) = (app.store.clone(), app.workspaces.clone());
    let preview = tokio::task::spawn_blocking(move || -> Result<_> {
        // NOTE: a glob is counted over the units in sight: no count tells of another
        coverage::preview(&store.reader()?, &body.config, &|unit| {
            seen.unit(&workspaces, unit)
        })
    })
    .await
    .context("workspace preview")??;
    Ok(Json(preview))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceConfigBody {
    config: ws::WorkspaceConfig,
}

/// Replaces the configuration; collectors get the new setup at once. It
/// is the hub's as a whole and a token limited to some workspaces reads
/// only its part of it: such a token does not replace it (403).
pub(super) async fn workspace_config(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Json(body): Json<WorkspaceConfigBody>,
) -> Result<Response, ApiError> {
    app.git()?;
    if caller.limit().is_some() {
        return Ok(caller
            .beyond("replace the workspace sync's configuration, which is every workspace's")
            .into_response());
    }
    if body.config.depth == 0 || body.config.depth > 6 {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "depth must be 1 to 6".into(),
        ));
    }
    let version = app
        .store
        .exec(move |conn| setup::save_config(conn, &body.config, now_ms()))
        .await??;
    app.hub.send(Cmd::WorkspaceSetupChanged).await?;
    Ok(Json(json!({ "version": version })).into_response())
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceUnitBody {
    /// `include`, `exclude`, `ignore`, `pause`, `resume`, `adopt`, `override`.
    op: String,
    /// For `adopt`: the host holding the copy.
    #[serde(default)]
    host: Option<String>,
    /// For `override`: the unit's overrides, whole (the defaults remove it).
    #[serde(default)]
    value: Option<ws::UnitOverride>,
}

/// Include, exclude, ignore, pause or resume a unit, set its overrides,
/// or make a host adopt its copy.
pub(super) async fn workspace_unit(
    State(app): State<App>,
    seen: Seen,
    Path(unit): Path<String>,
    Json(body): Json<WorkspaceUnitBody>,
) -> Result<Json<Value>, ApiError> {
    app.git()?;
    if !ws::valid_unit(&unit) {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("bad unit {unit:?}"),
        ));
    }
    seen.check_unit(&app.workspaces, &unit)?;
    if body.op == "adopt" {
        let host = body.host.clone().ok_or_else(|| {
            ApiError(
                StatusCode::UNPROCESSABLE_ENTITY,
                "adopt needs a host".into(),
            )
        })?;
        app.hub
            .send_to(
                &host,
                crate::protocol::ToCollector::WorkspaceAdopt { unit: Some(unit) },
            )
            .await?
            .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
        return Ok(Json(json!({ "ok": true })));
    }
    let op = UnitOp {
        op: body.op,
        value: body.value,
    };
    let unit2 = unit.clone();
    let changed = app
        .store
        .exec(move |conn| setup::unit_op(conn, &unit2, &op, now_ms()))
        .await??
        .map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, e))?;
    if changed {
        app.hub.send(Cmd::WorkspaceSetupChanged).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

/// A unit's snapshots across hosts, newest first.
pub(super) async fn workspace_history(
    State(app): State<App>,
    seen: Seen,
    Path(unit): Path<String>,
    Query(params): Query<ListParams>,
) -> Result<Json<Page<HistoryEntry>>, ApiError> {
    let list = params.check(&wshub::HISTORY)?;
    let git = app.git()?.clone();
    if !ws::valid_unit(&unit) {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("bad unit {unit:?}"),
        ));
    }
    seen.check_unit(&app.workspaces, &unit)?;
    let page = tokio::task::spawn_blocking(move || git.repos.history(&unit, &list))
        .await
        .context("history")??;
    Ok(Json(page))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceHeldBody {
    action: HeldAction,
    /// The held commit the panel showed; the host acts only on that one.
    #[serde(default)]
    commit: Option<String>,
}

/// Applies or drops a held snapshot on its host.
pub(super) async fn workspace_held(
    State(app): State<App>,
    seen: Seen,
    Path((host, unit)): Path<(String, String)>,
    Json(body): Json<WorkspaceHeldBody>,
) -> Result<Json<Value>, ApiError> {
    app.git()?;
    if !ws::valid_unit(&unit) {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("bad unit {unit:?}"),
        ));
    }
    seen.check_unit(&app.workspaces, &unit)?;
    let answer = app
        .hub
        .workspace_held(&host, &unit, body.action, body.commit)
        .await?;
    // NOTE: the collector answers at once (it queues the action between
    // passes); no answer in five seconds is a stalled collector
    match tokio::time::timeout(Duration::from_secs(5), answer).await {
        Ok(Ok(Ok(()))) => Ok(Json(json!({ "ok": true }))),
        Ok(Ok(Err(e))) => Err(ApiError(StatusCode::CONFLICT, e)),
        Ok(Err(_)) => Err(ApiError(
            StatusCode::CONFLICT,
            "the hub dropped the request".into(),
        )),
        Err(_) => Err(ApiError(
            StatusCode::GATEWAY_TIMEOUT,
            format!("{host} has not answered; it may be stalled: check its collector"),
        )),
    }
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceConflictBody {
    /// `mine`, `theirs` or `dismiss`.
    action: String,
}

/// Resolves a conflict on its host (one side wins) or dismisses it.
pub(super) async fn workspace_conflict(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<i64>,
    Json(body): Json<WorkspaceConflictBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    app.git()?;
    seen_conflict(&app, &seen, id).await?;
    let side = match body.action.as_str() {
        "mine" => Side::Mine,
        "theirs" => Side::Theirs,
        "dismiss" => {
            let found = app
                .store
                .exec(move |conn| conflicts::dismiss(conn, id, now_ms()))
                .await??;
            if !found {
                return Err(ApiError(
                    StatusCode::NOT_FOUND,
                    format!("no open conflict {id}"),
                ));
            }
            return Ok((StatusCode::OK, Json(json!({ "ok": true }))));
        }
        other => {
            return Err(ApiError(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("unknown action {other:?}"),
            ));
        }
    };
    let conflict = app
        .store
        .exec(move |conn| conflicts::request(conn, id, side, now_ms()))
        .await??
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    let blob = match side {
        Side::Mine => conflict.ours.clone(),
        Side::Theirs => conflict.theirs.clone(),
    };
    let sent = app
        .hub
        .send_to(
            &conflict.host,
            crate::protocol::ToCollector::WorkspaceResolve {
                id,
                unit: conflict.unit.clone(),
                path: conflict.path.clone(),
                blob,
            },
        )
        .await?;
    if let Err(e) = sent {
        let (error, host) = (e.clone(), conflict.host.clone());
        app.store
            .exec(move |conn| conflicts::resolved(conn, &host, id, Some(&error), now_ms()))
            .await??;
        return Err(ApiError(StatusCode::CONFLICT, e));
    }
    Ok((StatusCode::ACCEPTED, Json(json!({ "ok": true }))))
}

#[derive(Deserialize)]
pub(super) struct BlobQuery {
    side: Side,
}

/// One side of a conflict, as the hub's repository has it.
/// The open conflict `id` of the workspace sync; 404 for none, and the
/// same for one of a unit out of sight.
async fn seen_conflict(app: &App, seen: &Seen, id: i64) -> Result<ws::WorkspaceConflict, ApiError> {
    let store = app.store.clone();
    tokio::task::spawn_blocking(move || conflicts::one(&store.reader()?, id))
        .await
        .context("conflict")??
        .filter(|c| seen.unit(&app.workspaces, &c.unit))
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no open conflict {id}")))
}

pub(super) async fn workspace_blob(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<i64>,
    Query(q): Query<BlobQuery>,
) -> Result<Response, ApiError> {
    let git = app.git()?.clone();
    let conflict = seen_conflict(&app, &seen, id).await?;
    let oid = match q.side {
        Side::Mine => conflict.ours,
        Side::Theirs => conflict.theirs,
    };
    if oid.is_empty() {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "that side has no file".into(),
        ));
    }
    let unit = conflict.unit;
    let data = tokio::task::spawn_blocking(move || git.repos.blob(&unit, &oid))
        .await
        .context("blob")?
        .map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], data).into_response())
}

#[derive(Deserialize, TS, Default)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields, default)]
pub(crate) struct WorkspaceResyncBody {
    unit: Option<String>,
}

/// Asks a host to fetch and snapshot everything (or one unit) again.
pub(super) async fn workspace_resync(
    State(app): State<App>,
    seen: Seen,
    Path(host): Path<String>,
    Json(body): Json<WorkspaceResyncBody>,
) -> Result<Json<Value>, ApiError> {
    app.git()?;
    if let Some(unit) = &body.unit {
        seen.check_unit(&app.workspaces, unit)?;
    }
    app.hub
        .send_to(
            &host,
            crate::protocol::ToCollector::WorkspaceResync { unit: body.unit },
        )
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "ok": true })))
}
