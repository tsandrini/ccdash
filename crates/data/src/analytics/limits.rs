//! Where the 5-hour and 7-day limits, and the weekly limits of one model
//! (Fable's, say), are heading. Rate limits are account-wide, so only the
//! 5-hour window peaks follow the selected range.

use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::{Connection, params};
use serde::Serialize;

use crate::{
    TS,
    model::{Limit, RateLimits},
    workspace::{Scope, Workspaces},
};

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 3_600_000;
const FIVE_HOURS_MS: i64 = 5 * HOUR_MS;
const SEVEN_DAYS_MS: i64 = 7 * 24 * HOUR_MS;
/// How far back the recent pace looks, per window.
const RECENT_FIVE_HOUR_MS: i64 = HOUR_MS;
const RECENT_SEVEN_DAY_MS: i64 = 24 * HOUR_MS;
/// A drop of this many points between readings starts a new 5-hour window.
const RESET_DROP: f64 = 3.0;

#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Limits {
    pub five_hour: Option<Forecast>,
    pub seven_day: Option<Forecast>,
    /// 7-day readings since the current window opened, hourly peaks.
    pub week: Vec<(i64, f64)>,
    /// Each 5-hour window seen in the range, with its highest reading.
    pub windows: Vec<Window>,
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
    /// Readings since its window opened, hourly peaks.
    pub week: Vec<(i64, f64)>,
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
pub struct Window {
    pub start: i64,
    pub end: i64,
    pub peak: f64,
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

pub fn limits(
    conn: &Connection,
    scope: &Scope,
    live: Option<&RateLimits>,
    workspaces: &Workspaces,
) -> Result<Limits> {
    let now = scope.now;
    let recent = readings(conn, now - SEVEN_DAYS_MS, now)?;
    let five: Vec<(i64, f64)> = recent.iter().filter_map(|r| Some((r.0, r.1?))).collect();
    let seven: Vec<(i64, f64)> = recent.iter().filter_map(|r| Some((r.0, r.2?))).collect();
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
    let window_start =
        |f: Option<&Forecast>| f.map_or(now - SEVEN_DAYS_MS, |f| f.resets_at - f.window_ms);
    let week_start = window_start(out.seven_day.as_ref());
    out.week = hourly_peaks(&seven, week_start);
    for limit in live.map_or(&[][..], |l| &l.scoped) {
        let readings = scoped_readings(conn, &limit.label, now - SEVEN_DAYS_MS, now)?;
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
            week: hourly_peaks(&readings, window_start(forecast.as_ref())),
            forecast,
        });
    }
    let in_range: Vec<(i64, f64)> = readings(conn, scope.since, scope.until)?
        .into_iter()
        .filter_map(|r| Some((r.0, r.1?)))
        .collect();
    out.windows = windows(&in_range);
    out.shares = shares(conn, scope, week_start, workspaces)?;
    Ok(out)
}

/// Every live limit's current window, without what `limits` adds for a
/// range: cheap enough for a page that stays open.
pub fn tracks(conn: &Connection, live: &RateLimits, now: i64) -> Result<LimitTracks> {
    let recent = readings(conn, now - SEVEN_DAYS_MS, now)?;
    let five: Vec<(i64, f64)> = recent.iter().filter_map(|r| Some((r.0, r.1?))).collect();
    let seven: Vec<(i64, f64)> = recent.iter().filter_map(|r| Some((r.0, r.2?))).collect();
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
            key: "five_hour".into(),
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
            key: "seven_day".into(),
            forecast,
            points,
        });
    }
    for limit in &live.scoped {
        let readings = scoped_readings(conn, &limit.label, now - SEVEN_DAYS_MS, now)?;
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

/// `(minute, percent)` of one scoped limit, highest per minute.
fn scoped_readings(
    conn: &Connection,
    label: &str,
    since: i64,
    until: i64,
) -> Result<Vec<(i64, f64)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT ts / ?4 * ?4 AS minute, max(used_pct) FROM limit_samples
            WHERE label = ?1 AND ts >= ?2 AND ts < ?3 GROUP BY minute ORDER BY minute",
    )?;
    let rows = stmt.query_map(params![label, since, until, MINUTE_MS], |r| {
        Ok((r.get(0)?, r.get(1)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `(minute, 5-hour, 7-day)`, highest per minute.
type Reading = (i64, Option<f64>, Option<f64>);

fn readings(conn: &Connection, since: i64, until: i64) -> Result<Vec<Reading>> {
    let mut stmt = conn.prepare_cached(
        "SELECT ts / ?3 * ?3 AS minute, max(five_hour), max(seven_day) FROM samples
            WHERE ts >= ?1 AND ts < ?2 AND (five_hour IS NOT NULL OR seven_day IS NOT NULL)
            GROUP BY minute ORDER BY minute",
    )?;
    let rows = stmt.query_map(params![since, until, MINUTE_MS], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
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

/// Splits 5-hour readings into windows: a new one starts after a drop or a
/// gap longer than a window.
fn windows(readings: &[(i64, f64)]) -> Vec<Window> {
    let mut out: Vec<Window> = Vec::new();
    let mut prev: Option<(i64, f64)> = None;
    for &(ts, v) in readings {
        let fresh = prev.is_none_or(|(pts, pv)| v + RESET_DROP < pv || ts - pts > FIVE_HOURS_MS);
        match out.last_mut() {
            Some(w) if !fresh => {
                w.end = ts;
                w.peak = w.peak.max(v);
            }
            _ => out.push(Window {
                start: ts,
                end: ts,
                peak: v,
            }),
        }
        prev = Some((ts, v));
    }
    out
}

fn shares(
    conn: &Connection,
    scope: &Scope,
    since: i64,
    workspaces: &Workspaces,
) -> Result<Vec<Share>> {
    let mut stmt = conn.prepare_cached(
        "SELECT min(s.cost_usd), max(s.cost_usd), coalesce(x.started_at, 0), coalesce(x.cwd, ''),
            coalesce(x.host, '')
            FROM samples s LEFT JOIN sessions x ON x.id = s.session
            WHERE s.ts >= ?1 AND s.ts < ?2 AND s.cost_usd IS NOT NULL
            GROUP BY s.session",
    )?;
    let rows = stmt.query_map(params![since, scope.now], |r| {
        Ok((
            r.get::<_, f64>(0)?,
            r.get::<_, f64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
        ))
    })?;
    let mut by: BTreeMap<(bool, Option<String>), f64> = BTreeMap::new();
    let covered = scope.matcher();
    for row in rows {
        let (min, max, started_at, cwd, host) = row?;
        let cost = if started_at >= since { max } else { max - min };
        let key = if covered.covers(&host, &cwd) {
            (false, workspaces.of(&cwd))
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
