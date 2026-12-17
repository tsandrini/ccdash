//! The figures of a span of the past: History (`/history`), Analytics
//! (`/analytics`), the limits (`/limits`) and what the store keeps
//! (`/store`).

use anyhow::Result;
use axum::{
    Json,
    extract::{Query, State},
};
use serde::Deserialize;

use super::{ApiError, App, DAY_MS, Seen, unknown_workspace};
use crate::{
    analytics::{self, Analytics, LimitTracks},
    history::{self, History},
    permissions::Permission,
    util::now_ms,
    workspace::{Scope, Workspaces},
};

/// The longest span History draws: its lanes are one per session.
const HISTORY_SPAN_MS: i64 = 31 * DAY_MS;
/// The longest span Analytics sums up: a leap year and a day.
const ANALYTICS_SPAN_MS: i64 = 367 * DAY_MS;

/// Time range and workspace of a history or analytics request.
#[derive(Deserialize)]
pub(super) struct RangeQuery {
    since: Option<i64>,
    /// Defaults to now; never later.
    until: Option<i64>,
    /// Comma-separated workspace names from the snapshot's list.
    workspace: Option<String>,
    /// One host name from the snapshot's list.
    host: Option<String>,
    /// Viewer's offset from UTC in minutes (east positive), for day buckets.
    tz: Option<i64>,
}

impl RangeQuery {
    /// Any span of the past, `longest_ms` long at most and a minute at
    /// least: when it ends is kept, its start gives way.
    fn scope(
        &self,
        workspaces: &Workspaces,
        seen: &Seen,
        default_ms: i64,
        longest_ms: i64,
    ) -> Result<Scope, ApiError> {
        let now = now_ms();
        let until = self.until.unwrap_or(now).clamp(60_000, now);
        let since = self
            .since
            .unwrap_or(until - default_ms)
            .clamp((until - longest_ms).max(0), until - 60_000);
        let (dirs, except) = scope_dirs(workspaces, seen, self.workspace.as_deref())?;
        Ok(Scope {
            since,
            until,
            now,
            dirs,
            except,
            host: self.host.clone().filter(|h| !h.is_empty()),
        })
    }
}

/// The directories a request's scope covers and those it leaves out below
/// them (`Scope::dirs`, `Scope::except`): those of the comma-separated
/// workspace `names`, or everything without them. For a token limited to
/// some workspaces, everything is the directories of those, and the
/// directories of the others are left out wherever they lie.
pub(super) fn scope_dirs(
    workspaces: &Workspaces,
    seen: &Seen,
    names: Option<&str>,
) -> Result<(Option<Vec<String>>, Vec<String>), ApiError> {
    let of = |names: Vec<String>| -> Vec<String> {
        names
            .iter()
            .flat_map(|name| workspaces.dirs(name))
            .collect()
    };
    let dirs = match names {
        Some(names) => Some(workspace_dirs(workspaces, seen, names)?),
        None if seen.limited() => Some(of(seen.workspaces(workspaces.names()))),
        None => None,
    };
    let except = if seen.limited() {
        let mut out = workspaces.names();
        out.retain(|name| !seen.sight.sees_workspace(name));
        of(out)
    } else {
        Vec::new()
    };
    Ok((dirs, except))
}

/// Every directory of the comma-separated workspace `names`: a workspace
/// may list one per machine. 400 for one the hub does not have, and the
/// same for one out of the caller's sight.
fn workspace_dirs(
    workspaces: &Workspaces,
    seen: &Seen,
    names: &str,
) -> Result<Vec<String>, ApiError> {
    let mut dirs = Vec::new();
    for name in names.split(',') {
        let of = workspaces.dirs(name);
        if of.is_empty() || !seen.sight.sees_workspace(name) {
            return Err(unknown_workspace(name));
        }
        dirs.extend(of);
    }
    Ok(dirs)
}

/// Starts `scope` where the history does, at the start of that day for a
/// viewer `tz_min` east of UTC: a span reaching back past it would be
/// mostly empty. One wholly before the history is left as asked.
fn from_the_start(conn: &rusqlite::Connection, scope: &mut Scope, tz_min: i64) -> Result<()> {
    if let Some(oldest) = crate::store::oldest(conn)? {
        let offset = tz_min * 60_000;
        let day = (oldest + offset).div_euclid(DAY_MS) * DAY_MS - offset;
        if scope.since < day && day < scope.until - 60_000 {
            scope.since = day;
        }
    }
    Ok(())
}

pub(super) async fn history(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<RangeQuery>,
) -> Result<Json<History>, ApiError> {
    let mut scope = query.scope(&app.workspaces, &seen, DAY_MS, HISTORY_SPAN_MS)?;
    let tz = query.tz.unwrap_or(0).clamp(-14 * 60, 14 * 60);
    let live = app.hub.snapshot().await?.sessions;
    let store = app.store.clone();
    let history = tokio::task::spawn_blocking(move || -> Result<History> {
        let conn = store.reader()?;
        from_the_start(&conn, &mut scope, tz)?;
        let mut history = history::history(&conn, &scope, &live)?;
        history.hide(&seen.hidden_sessions(&conn, &live)?);
        Ok(history)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(history))
}

#[derive(Deserialize)]
pub(super) struct KeptQuery {
    /// Read every table's size anew; it reads the whole database.
    #[serde(default)]
    measure: bool,
}

/// What the history holds, since when, and what it costs.
pub(super) async fn kept(
    State(app): State<App>,
    Query(query): Query<KeptQuery>,
) -> Result<Json<crate::store::Kept>, ApiError> {
    let store = app.store.clone();
    let kept = tokio::task::spawn_blocking(move || store.kept(query.measure))
        .await
        .map_err(anyhow::Error::from)??;
    Ok(Json(kept))
}

pub(super) async fn analytics(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<RangeQuery>,
) -> Result<Json<Analytics>, ApiError> {
    let mut scope = query.scope(&app.workspaces, &seen, 7 * DAY_MS, ANALYTICS_SPAN_MS)?;
    let tz = query.tz.unwrap_or(0).clamp(-14 * 60, 14 * 60);
    let snapshot = app.hub.snapshot().await?;
    let (store, workspaces) = (app.store.clone(), app.workspaces.clone());
    let analytics = tokio::task::spawn_blocking(move || {
        let conn = store.reader()?;
        from_the_start(&conn, &mut scope, tz)?;
        let mut analytics = analytics::analytics(
            &conn,
            &scope,
            tz,
            &snapshot.sessions,
            snapshot.rate_limits.as_ref(),
            &workspaces,
        )?;
        let hidden = seen.hidden_sessions(&conn, &snapshot.sessions)?;
        analytics.hide(&hidden, &seen.sight, &workspaces);
        if !seen.may(Permission::SessionsRead) {
            analytics.leave_out_sessions();
        }
        if !seen.may(Permission::WorktreesRead) {
            analytics.leave_out_worktrees();
        }
        Ok::<_, anyhow::Error>(analytics)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(analytics))
}

/// Each limit's current window, for the Now page's tiles.
pub(super) async fn limits(State(app): State<App>) -> Result<Json<LimitTracks>, ApiError> {
    let snapshot = app.hub.snapshot().await?;
    let Some(live) = snapshot.rate_limits else {
        return Ok(Json(LimitTracks::default()));
    };
    let store = app.store.clone();
    let now = snapshot.now;
    let tracks =
        tokio::task::spawn_blocking(move || analytics::limit_tracks(&store.reader()?, &live, now))
            .await
            .map_err(anyhow::Error::from)??;
    Ok(Json(tracks))
}
