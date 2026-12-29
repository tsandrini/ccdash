//! Where the 5-hour and 7-day limits, and the weekly limits of one model
//! (Fable's, say), are heading, and how each went over the range: every
//! window, what was spent when, the turns a limit stopped. Rate limits are
//! account-wide, so the workspace filter does not apply.

mod history;

use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::{Connection, params};
use serde::Serialize;

use crate::{
    TS,
    model::{FIVE_HOUR, Limit, RateLimits, SEVEN_DAY},
    samples::HOST,
    workspace::Scope,
};

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 3_600_000;
const FIVE_HOURS_MS: i64 = 5 * HOUR_MS;
const SEVEN_DAYS_MS: i64 = 7 * 24 * HOUR_MS;
/// How far back the recent pace looks, per window.
const RECENT_FIVE_HOUR_MS: i64 = HOUR_MS;
const RECENT_SEVEN_DAY_MS: i64 = 24 * HOUR_MS;

use history::{LimitHistory, Reading, next_reset};

#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Limits {
    pub five_hour: Option<Forecast>,
    pub seven_day: Option<Forecast>,
    /// Each limit over the range, with a window in it: the 7-day one, the
    /// scoped ones by label, the 5-hour one.
    pub history: Vec<LimitHistory>,
    /// When a turn stopped on a usage limit, in the range.
    pub stops: Vec<i64>,
    /// API-equivalent cost per workspace since the 7-day window opened: a
    /// stand-in for each workspace's share of the limit. With a workspace
    /// filter, the workspaces it leaves out share one row.
    pub shares: Vec<Share>,
    /// Weekly limits of one model or surface, from `/usage`.
    pub scoped: Vec<ScopedForecast>,
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ScopedForecast {
    /// The server's label, e.g. `Fable`.
    pub label: String,
    /// The server's rating: `normal`, `warning` or `critical`.
    pub severity: String,
    pub forecast: Option<Forecast>,
}

/// `GET /api/v1/limits`.
#[derive(Debug, Default, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct LimitTracks {
    pub tracks: Vec<LimitTrack>,
}

/// One limit's window so far, for the Now page.
#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct LimitTrack {
    /// `five_hour`, `seven_day`, or a scoped limit's label.
    pub key: String,
    /// None once the window reset without a new reading.
    pub forecast: Option<Forecast>,
    /// `(ms, percent)` since the window opened: per minute for the 5-hour
    /// limit, hourly peaks for the weekly ones.
    pub points: Vec<(i64, f64)>,
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Forecast {
    pub used_pct: f64,
    /// When the window resets, in ms.
    pub resets_at: i64,
    pub window_ms: i64,
    /// Percent per hour since the window opened.
    pub pace_avg: Option<f64>,
    /// Percent per hour over the last `recent_ms`.
    pub pace_recent: Option<f64>,
    pub recent_ms: i64,
    /// Where each pace leaves the window when it resets; may pass 100.
    pub at_reset_avg: Option<f64>,
    pub at_reset_recent: Option<f64>,
    /// When the recent pace reaches 100 %, if before the reset.
    pub full_at: Option<i64>,
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Share {
    /// None for sessions outside every workspace, or for `other`.
    pub workspace: Option<String>,
    /// Everything the workspace filter leaves out.
    pub other: bool,
    pub cost_usd: f64,
}

/// The limits for `scope`, in local time `tz_min` east of UTC; `live` is
/// the latest reading.
pub fn limits(
    conn: &Connection,
    scope: &Scope,
    tz_min: i64,
    live: Option<&RateLimits>,
) -> Result<Limits> {
    let now = scope.now;
    let five = readings(conn, FIVE_HOUR, now - SEVEN_DAYS_MS, now)?;
    let seven = readings(conn, SEVEN_DAY, now - SEVEN_DAYS_MS, now)?;
    let mut out = Limits::default();
    if let Some(live) = live {
        out.five_hour = live.five_hour.as_ref().and_then(|l| {
            forecast(
                l,
                live.updated_at,
                now,
                FIVE_HOURS_MS,
                RECENT_FIVE_HOUR_MS,
                &five,
            )
        });
        out.seven_day = live.seven_day.as_ref().and_then(|l| {
            forecast(
                l,
                live.updated_at,
                now,
                SEVEN_DAYS_MS,
                RECENT_SEVEN_DAY_MS,
                &seven,
            )
        });
    }
    let week_start = out
        .seven_day
        .as_ref()
        .map_or(now - SEVEN_DAYS_MS, |f| f.resets_at - f.window_ms);
    for limit in live.map_or(&[][..], |l| &l.scoped) {
        let readings = readings(conn, &limit.label, now - SEVEN_DAYS_MS, now)?;
        // NOTE: scoped rows are weekly ones (`weekly_scoped` in `/usage`)
        let forecast = forecast(
            &Limit {
                used_pct: limit.used_pct,
                resets_at: limit.resets_at,
            },
            limit.read_at,
            now,
            SEVEN_DAYS_MS,
            RECENT_SEVEN_DAY_MS,
            &readings,
        );
        out.scoped.push(ScopedForecast {
            label: limit.label.clone(),
            severity: limit.severity.clone(),
            forecast,
        });
    }
    out.history = histories(conn, scope, tz_min, live)?;
    out.stops = stops(conn, scope.since, scope.until)?;
    out.shares = shares(conn, scope, week_start)?;
    Ok(out)
}

/// Every limit's windows over the range. The 7-day windows follow the live
/// reading's weekly reset; a scoped limit's readings name their own.
fn histories(
    conn: &Connection,
    scope: &Scope,
    tz_min: i64,
    live: Option<&RateLimits>,
) -> Result<Vec<LimitHistory>> {
    let span = (scope.since, scope.until, scope.now);
    // NOTE: a window's length either side, so the windows at the edges are whole
    let from = scope.since - SEVEN_DAYS_MS;
    let to = scope.until.saturating_add(SEVEN_DAYS_MS);
    let ends = |limit: Option<&Limit>| limit.map(|l| l.resets_at * 1000).filter(|&e| e > 0);
    let anchor = ends(live.and_then(|l| l.seven_day.as_ref()));
    let five_ends = ends(live.and_then(|l| l.five_hour.as_ref()));
    let mut told = told(conn, from, to)?;
    let mut five = told.remove(FIVE_HOUR).unwrap_or_default();
    let mut seven = told.remove(SEVEN_DAY).unwrap_or_default();
    // NOTE: older readings name no reset, so all of these two go by the live one
    for reading in &mut seven {
        reading.ends = anchor.map(|a| next_reset(a, reading.ts, SEVEN_DAYS_MS));
    }
    for reading in &mut five {
        reading.ends = five_ends.filter(|&e| (e - FIVE_HOURS_MS..e).contains(&reading.ts));
    }
    let mut out = Vec::new();
    // NOTE: the others are weekly ones (`weekly_scoped` in `/usage`)
    let weekly = std::iter::once((SEVEN_DAY.to_owned(), seven)).chain(told);
    let all = weekly
        .map(|(key, readings)| (key, readings, SEVEN_DAYS_MS))
        .chain([(FIVE_HOUR.to_owned(), five, FIVE_HOURS_MS)]);
    for (key, readings, len) in all {
        out.extend(history::history(&key, len, &readings, span, tz_min));
    }
    Ok(out)
}

/// Every limit's readings, highest per minute, by its key.
fn told(conn: &Connection, since: i64, until: i64) -> Result<BTreeMap<String, Vec<Reading>>> {
    let mut stmt = conn.prepare_cached(
        "SELECT key, at / ?3 * ?3 AS minute, max(used_pct), max(resets_at) FROM limit_readings
            WHERE at >= ?1 AND at < ?2 GROUP BY key, minute ORDER BY key, minute",
    )?;
    let rows = stmt.query_map(params![since, until, MINUTE_MS], |r| {
        Ok((
            r.get::<_, String>(0)?,
            Reading {
                ts: r.get(1)?,
                pct: r.get(2)?,
                ends: r.get(3)?,
            },
        ))
    })?;
    let mut out: BTreeMap<String, Vec<Reading>> = BTreeMap::new();
    for row in rows {
        let (key, reading) = row?;
        out.entry(key).or_default().push(reading);
    }
    Ok(out)
}

/// When a turn ended on a usage limit (Claude Code's `StopFailure` with
/// `rate_limit`).
fn stops(conn: &Connection, since: i64, until: i64) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare_cached(
        "SELECT at FROM events
            WHERE kind = 'error' AND at >= ?1 AND at < ?2 AND data ->> 'error' = 'rate_limit'
            ORDER BY at",
    )?;
    let rows = stmt.query_map(params![since, until], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Every live limit's current window, without what `limits` adds for a
/// range: cheap enough for a page that stays open.
pub fn tracks(conn: &Connection, live: &RateLimits, now: i64) -> Result<LimitTracks> {
    let five = readings(conn, FIVE_HOUR, now - SEVEN_DAYS_MS, now)?;
    let seven = readings(conn, SEVEN_DAY, now - SEVEN_DAYS_MS, now)?;
    let start = |f: &Forecast| f.resets_at - f.window_ms;
    let mut out = Vec::new();
    if let Some(limit) = &live.five_hour {
        let forecast = forecast(
            limit,
            live.updated_at,
            now,
            FIVE_HOURS_MS,
            RECENT_FIVE_HOUR_MS,
            &five,
        );
        let from = forecast.as_ref().map_or(now, start);
        let points = five.into_iter().filter(|p| p.0 >= from).collect();
        out.push(LimitTrack {
            key: FIVE_HOUR.into(),
            forecast,
            points,
        });
    }
    if let Some(limit) = &live.seven_day {
        let forecast = forecast(
            limit,
            live.updated_at,
            now,
            SEVEN_DAYS_MS,
            RECENT_SEVEN_DAY_MS,
            &seven,
        );
        let points = hourly_peaks(&seven, forecast.as_ref().map_or(now, start));
        out.push(LimitTrack {
            key: SEVEN_DAY.into(),
            forecast,
            points,
        });
    }
    for limit in &live.scoped {
        let readings = readings(conn, &limit.label, now - SEVEN_DAYS_MS, now)?;
        // NOTE: scoped rows are weekly ones (`weekly_scoped` in `/usage`)
        let forecast = forecast(
            &Limit {
                used_pct: limit.used_pct,
                resets_at: limit.resets_at,
            },
            limit.read_at,
            now,
            SEVEN_DAYS_MS,
            RECENT_SEVEN_DAY_MS,
            &readings,
        );
        let points = hourly_peaks(&readings, forecast.as_ref().map_or(now, start));
        out.push(LimitTrack {
            key: limit.label.clone(),
            forecast,
            points,
        });
    }
    Ok(LimitTracks { tracks: out })
}

/// Highest reading per hour from `from` on.
fn hourly_peaks(readings: &[(i64, f64)], from: i64) -> Vec<(i64, f64)> {
    let mut peaks: BTreeMap<i64, f64> = BTreeMap::new();
    for &(ts, v) in readings.iter().filter(|r| r.0 >= from) {
        let peak = peaks.entry(ts / HOUR_MS * HOUR_MS).or_insert(v);
        *peak = peak.max(v);
    }
    peaks.into_iter().collect()
}

/// `(minute, percent)` of the limit `key`, highest per minute.
fn readings(conn: &Connection, key: &str, since: i64, until: i64) -> Result<Vec<(i64, f64)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT at / ?4 * ?4 AS minute, max(used_pct) FROM limit_readings
            WHERE key = ?1 AND at >= ?2 AND at < ?3 GROUP BY minute ORDER BY minute",
    )?;
    let rows = stmt.query_map(params![key, since, until, MINUTE_MS], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `limit` read at `updated_at`; `readings` of the same limit, oldest first.
fn forecast(
    limit: &Limit,
    updated_at: i64,
    now: i64,
    window_ms: i64,
    recent_ms: i64,
    readings: &[(i64, f64)],
) -> Option<Forecast> {
    let resets_at = limit.resets_at * 1000;
    // NOTE: a reading whose window already reset says nothing about the new one
    if resets_at <= now {
        return None;
    }
    let hours = |ms: i64| ms as f64 / HOUR_MS as f64;
    let used = limit.used_pct;
    let start = resets_at - window_ms;
    let pace_avg = (now - start >= 10 * MINUTE_MS).then(|| used / hours(now - start));
    let from = start.max(now - recent_ms);
    let pace_recent = readings
        .iter()
        .find(|(ts, _)| *ts >= from)
        .filter(|(ts, _)| updated_at - ts >= recent_ms / 4)
        .map(|&(ts, v)| ((used - v) / hours(updated_at - ts)).max(0.0));
    let left = hours(resets_at - now);
    let at_reset = |pace: Option<f64>| pace.map(|p| used + p * left);
    let full_at = pace_recent
        .filter(|p| *p > 0.0 && used < 100.0 && used + p * left > 100.0)
        .map(|p| now + ((100.0 - used) / p * HOUR_MS as f64) as i64);
    Some(Forecast {
        used_pct: used,
        resets_at,
        window_ms,
        pace_avg,
        pace_recent,
        recent_ms,
        at_reset_avg: at_reset(pace_avg),
        at_reset_recent: at_reset(pace_recent),
        full_at,
    })
}

fn shares(conn: &Connection, scope: &Scope, since: i64) -> Result<Vec<Share>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT min(s.cost_usd), max(s.cost_usd), coalesce(x.started_at, 0), {HOST},
                (SELECT w.identifier FROM workspaces w WHERE w.id = x.workspace_id)
            FROM samples s JOIN sessions x ON x.id = s.session_id
            WHERE s.at >= ?1 AND s.at < ?2 AND s.cost_usd IS NOT NULL
            GROUP BY s.session_id"
    ))?;
    let rows = stmt.query_map(params![since, scope.now], |r| {
        Ok((
            r.get::<_, f64>(0)?,
            r.get::<_, f64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, Option<String>>(4)?,
        ))
    })?;
    let mut by: BTreeMap<(bool, Option<String>), f64> = BTreeMap::new();
    for row in rows {
        let (min, max, started_at, host, workspace) = row?;
        let cost = if started_at >= since { max } else { max - min };
        let key = if scope.covers(&host, workspace.as_deref()) {
            (false, workspace)
        } else {
            (true, None)
        };
        *by.entry(key).or_default() += cost.max(0.0);
    }
    let mut out: Vec<Share> = by
        .into_iter()
        .filter(|(_, cost)| *cost > 0.0)
        .map(|((other, workspace), cost_usd)| Share {
            workspace,
            other,
            cost_usd,
        })
        .collect();
    out.sort_by(|a, b| b.cost_usd.total_cmp(&a.cost_usd));
    Ok(out)
}

#[cfg(test)]
mod tests;
