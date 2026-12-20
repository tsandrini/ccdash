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
    let week_start = out
        .seven_day
        .as_ref()
        .map_or(now - SEVEN_DAYS_MS, |f| f.resets_at - f.window_ms);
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
            forecast,
        });
    }
    out.history = histories(conn, scope, tz_min, live)?;
    out.stops = stops(conn, scope.since, scope.until)?;
    out.shares = shares(conn, scope, week_start, workspaces)?;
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
    let fetched = readings(conn, from, to)?;
    let seven: Vec<Reading> = fetched
        .iter()
        .filter_map(|r| {
            Some(Reading {
                ts: r.0,
                pct: r.2?,
                ends: anchor.map(|a| next_reset(a, r.0, SEVEN_DAYS_MS)),
            })
        })
        .collect();
    let five: Vec<Reading> = fetched
        .iter()
        .filter_map(|r| {
            Some(Reading {
                ts: r.0,
                pct: r.1?,
                ends: five_ends.filter(|&e| (e - FIVE_HOURS_MS..e).contains(&r.0)),
            })
        })
        .collect();
    let mut out = Vec::new();
    out.extend(history::history(
        "seven_day",
        SEVEN_DAYS_MS,
        &seven,
        span,
        tz_min,
    ));
    for (label, readings) in scoped_history(conn, from, to)? {
        // NOTE: scoped rows are weekly ones (`weekly_scoped` in `/usage`)
        out.extend(history::history(
            &label,
            SEVEN_DAYS_MS,
            &readings,
            span,
            tz_min,
        ));
    }
    out.extend(history::history(
        "five_hour",
        FIVE_HOURS_MS,
        &five,
        span,
        tz_min,
    ));
    Ok(out)
}

/// Every scoped limit's readings, highest per minute, by label.
fn scoped_history(
    conn: &Connection,
    since: i64,
    until: i64,
) -> Result<BTreeMap<String, Vec<Reading>>> {
    let mut stmt = conn.prepare_cached(
        "SELECT label, ts / ?3 * ?3 AS minute, max(used_pct), max(resets_at) FROM limit_samples
            WHERE ts >= ?1 AND ts < ?2 GROUP BY label, minute ORDER BY label, minute",
    )?;
    let rows = stmt.query_map(params![since, until, MINUTE_MS], |r| {
        Ok((
            r.get::<_, String>(0)?,
            Reading {
                ts: r.get(1)?,
                pct: r.get(2)?,
                ends: Some(r.get::<_, i64>(3)? * 1000).filter(|&e| e > 0),
            },
        ))
    })?;
    let mut out: BTreeMap<String, Vec<Reading>> = BTreeMap::new();
    for row in rows {
        let (label, reading) = row?;
        out.entry(label).or_default().push(reading);
    }
    Ok(out)
}

/// When a turn ended on a usage limit (Claude Code's `StopFailure` with
/// `rate_limit`). The error's text lives in `events` only, so a stop older
/// than `store.text_days` is not counted.
fn stops(conn: &Connection, since: i64, until: i64) -> Result<Vec<i64>> {
    let mut stmt = conn.prepare_cached(
        "SELECT f.ts FROM event_facts f JOIN events e ON e.rowid = f.event
            WHERE f.kind = 'error' AND f.ts >= ?1 AND f.ts < ?2
                AND json_extract(e.data, '$.error') = 'rate_limit'
            ORDER BY f.ts",
    )?;
    let rows = stmt.query_map(params![since, until], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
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
type Minute = (i64, Option<f64>, Option<f64>);

/// The 5-hour and 7-day readings of `since..until`, highest per minute.
/// A statusline repeats the numbers of its session's last request, so a
/// sample counts only when its session asked the server something since
/// its sample before (the cost rose) or its numbers changed: an idle
/// session's would otherwise pull a window down, or after a reset back up
/// to the window before. A session's first sample in the span has nothing
/// to compare with and is left out.
fn readings(conn: &Connection, since: i64, until: i64) -> Result<Vec<Minute>> {
    let mut stmt = conn.prepare_cached(
        "SELECT ts / ?3 * ?3 AS minute, max(five_hour), max(seven_day) FROM (
            SELECT ts, five_hour, seven_day,
                lag(ts) OVER w IS NOT NULL AND (cost_usd > lag(cost_usd) OVER w
                    OR five_hour IS NOT lag(five_hour) OVER w
                    OR seven_day IS NOT lag(seven_day) OVER w) AS fresh
            FROM samples
            WHERE ts >= ?1 AND ts < ?2 AND (five_hour IS NOT NULL OR seven_day IS NOT NULL)
            WINDOW w AS (PARTITION BY session ORDER BY ts)
        ) WHERE fresh GROUP BY minute ORDER BY minute",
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
