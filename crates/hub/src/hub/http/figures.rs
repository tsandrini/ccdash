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
        let covered = scope_of(workspaces, seen, self.workspace.as_deref())?;
        Ok(Scope {
            since,
            until,
            now,
            workspaces: covered,
            host: self.host.clone().filter(|h| !h.is_empty()),
        })
    }
}

/// The workspaces a request's scope covers (`Scope::workspaces`): the
/// comma-separated `names`, or everything without them. For a token limited
/// to some workspaces, everything is those. 400 for one the hub does not
/// have, and the same for one out of the caller's sight.
pub(super) fn scope_of(
    workspaces: &Workspaces,
    seen: &Seen,
    names: Option<&str>,
) -> Result<Option<Vec<String>>, ApiError> {
    let Some(names) = names else {
        let own = || seen.workspaces(workspaces.names());
        return Ok(seen.limited().then(own));
    };
    let names: Vec<String> = names.split(',').map(str::to_owned).collect();
    let unknown = |id: &&String| !workspaces.is_active(id) || !seen.sight.sees_workspace(id);
    match names.iter().find(unknown) {
        Some(id) => Err(unknown_workspace(id)),
        None => Ok(Some(names)),
    }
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
    let store = app.store.clone();
    let analytics = tokio::task::spawn_blocking(move || {
        let conn = store.reader()?;
        from_the_start(&conn, &mut scope, tz)?;
        let mut analytics = analytics::analytics(
            &conn,
            &scope,
            tz,
            &snapshot.sessions,
            snapshot.rate_limits.as_ref(),
        )?;
        let hidden = seen.hidden_sessions(&conn, &snapshot.sessions)?;
        let directories = analytics::directories_in(&conn, &seen.sight)?;
        analytics.hide(&hidden, &seen.sight, &directories);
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
