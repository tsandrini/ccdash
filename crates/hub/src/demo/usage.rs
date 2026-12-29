//! Twelve weeks of made-up limit readings before the demo's sessions, so
//! Analytics › Limits has windows to compare: weeks that end with room to
//! spare and weeks that run out, Fable's weekly limit running out sooner,
//! 5-hour windows that reach 100 % on busy afternoons.

use anyhow::Result;
use ccdash_data::hub::machines;
use rusqlite::Connection;

use super::timeline::noise;
use crate::{
    limit_readings,
    model::{FIVE_HOUR, Limit, SEVEN_DAY},
};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
const WEEK: i64 = 7 * DAY;
const FIVE_H: i64 = 5 * HOUR;
/// How many weeks before the sessions the readings start.
const WEEKS: i64 = 12;
/// Points of the 7-day limit each week would spend, oldest first; past 100
/// it runs out.
const WEEK_POINTS: [f64; 13] = [
    58.0, 71.0, 44.0, 112.0, 66.0, 83.0, 52.0, 97.0, 125.0, 61.0, 74.0, 49.0, 30.0,
];
/// Points of a 5-hour window per point of the week (the demo's $8 a window
/// against $40 a week).
const FIVE_PER_POINT: f64 = 5.0;
/// Points of Fable's weekly limit per point of the week.
const FABLE_PER_POINT: f64 = 1.35;
/// Statusline readings within an active hour, minutes past it.
const READINGS: [i64; 4] = [5, 20, 35, 50];
/// How often `/usage` is read.
const USAGE_EVERY: i64 = 20 * 60_000;

/// The made-up readings, oldest first.
pub struct Made {
    /// `(ts, five_hour, seven_day)` as the statusline reported them.
    pub samples: Vec<(i64, f64, f64)>,
    /// `(ts, used_pct, resets_at in seconds)` of Fable from `/usage`.
    pub fable: Vec<(i64, f64, i64)>,
    /// The open week's 7-day reading at the end.
    pub week_pct: f64,
}

/// Where the window of `len` on the schedule through `anchor` that holds
/// `ts` opened.
fn start(anchor: i64, len: i64, ts: i64) -> i64 {
    anchor + (ts - anchor).div_euclid(len) * len
}

/// Fable's reading for a 7-day reading of `week_pct`.
pub fn fable(week_pct: f64) -> f64 {
    (week_pct * FABLE_PER_POINT).min(100.0).round()
}

/// Readings from `WEEKS` weeks before `until` up to it, on the weekly
/// schedule through `week_anchor` and the 5-hour one through `five_anchor`.
pub fn made_up(until: i64, five_anchor: i64, week_anchor: i64) -> Made {
    let first = start(week_anchor, WEEK, until) - WEEKS * WEEK;
    let mut made = Made {
        samples: Vec::new(),
        fable: Vec::new(),
        week_pct: 0.0,
    };
    let mut five = (i64::MIN, 0.0);
    let mut week: f64 = 0.0;
    let mut next_usage = first;
    for w in 0..=WEEKS {
        let from = first + w * WEEK;
        let hours: Vec<f64> = (0..7 * 24).map(|h| weight(from + h * HOUR)).collect();
        let total: f64 = hours.iter().sum();
        let points = WEEK_POINTS[w as usize % WEEK_POINTS.len()];
        week = 0.0;
        for (h, weight) in hours.iter().enumerate() {
            let hour = from + h as i64 * HOUR;
            if hour >= until {
                made.week_pct = week.round();
                return made;
            }
            for minute in READINGS {
                let ts = hour + minute * 60_000;
                if *weight == 0.0 || ts >= until {
                    break;
                }
                let window = start(five_anchor, FIVE_H, ts);
                if window != five.0 {
                    five = (window, 0.0);
                }
                let spent = points * weight / total / READINGS.len() as f64;
                let room = ((100.0 - five.1) / FIVE_PER_POINT).min(100.0 - week);
                let spent = spent.min(room.max(0.0));
                if spent <= 0.0 {
                    continue;
                }
                five.1 += spent * FIVE_PER_POINT;
                week += spent;
                made.samples
                    .push((ts, five.1.min(100.0).round(), week.min(100.0).round()));
            }
            while next_usage < (hour + HOUR).min(until) {
                made.fable
                    .push((next_usage, fable(week), (from + WEEK) / 1000));
                next_usage += USAGE_EVERY;
            }
        }
    }
    made.week_pct = week.round();
    made
}

/// Fable's `/usage` readings from where `made` ends up to `now`, every
/// `USAGE_EVERY`, following the 7-day readings of the demo's sessions
/// (`(ts, pct)`, oldest first): the latest one scaled, 0 once its week is
/// over.
pub fn follow(made: &mut Made, weeks: &[(i64, f64)], now: i64, week_anchor: i64) {
    let Some(&(last, ..)) = made.fable.last() else {
        return;
    };
    let mut latest = (last, made.week_pct);
    let mut weeks = weeks.iter().peekable();
    let mut ts = last + USAGE_EVERY;
    while ts < now {
        while let Some(&week) = weeks.next_if(|(t, _)| *t <= ts) {
            latest = week;
        }
        let from = start(week_anchor, WEEK, ts);
        let pct = if latest.0 >= from {
            fable(latest.1)
        } else {
            0.0
        };
        made.fable.push((ts, pct, (from + WEEK) / 1000));
        ts += USAGE_EVERY;
    }
}

/// How busy an hour is: working days by day, a little in the evening and
/// at weekends, a day off now and then.
fn weight(ts: i64) -> f64 {
    let day = ts.div_euclid(DAY);
    let weekday = (day + 3).rem_euclid(7);
    let hour = ts.rem_euclid(DAY) / HOUR;
    let busy = noise(day as u64);
    let day_factor = match weekday {
        _ if busy < 0.08 => 0.0,
        5 => 0.35,
        6 => 0.2,
        _ => 0.5 + busy,
    };
    let hour_factor = match hour {
        8 | 18 => 0.5,
        9..=11 => 1.0,
        12 => 0.6,
        13..=17 => 1.3,
        20..=22 => 0.4,
        _ => 0.0,
    };
    let jitter = noise((ts / HOUR) as u64 ^ 0x5EED);
    // NOTE: a crunch now and then, so a 5-hour window can run out
    let crunch = if jitter > 0.94 { 6.0 } else { 1.0 };
    day_factor * hour_factor * (0.4 + jitter) * crunch
}

/// Writes `made` as `host` told of it: the limits of the status line and
/// Fable's from `/usage`.
pub fn keep(conn: &Connection, made: &Made, host: &str, now: i64) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    let machine = machines::reserve_any(&tx, host, now)?;
    let put = |at: i64, key: &str, used_pct: f64, resets_at: i64| {
        let limit = Limit {
            used_pct,
            resets_at,
        };
        limit_readings::put(&tx, machine, at, key, &limit)
    };
    for &(at, five, week) in &made.samples {
        put(at, FIVE_HOUR, five, 0)?;
        put(at, SEVEN_DAY, week, 0)?;
    }
    for &(at, pct, resets_at) in &made.fable {
        put(at, "Fable", pct, resets_at)?;
    }
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weeks_run_out_and_the_open_one_carries_on() {
        let now = 20_440 * DAY + 13 * HOUR;
        let made = made_up(now - 7 * HOUR, now - 130 * 60_000, now - 5 * DAY);
        assert!(made.samples.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(
            made.samples.iter().any(|s| s.1 == 100.0),
            "a 5-hour window runs out"
        );
        assert!(made.samples.iter().any(|s| s.2 == 100.0), "a week runs out");
        assert!(made.fable.iter().any(|f| f.1 == 100.0));
        assert!(
            made.week_pct > 0.0 && made.week_pct < 40.0,
            "{}",
            made.week_pct
        );
        assert_eq!(made.samples.last().unwrap().2, made.week_pct);
    }

    #[test]
    fn fable_follows_the_sessions_weeks_up_to_now() {
        let anchor = 20_440 * DAY;
        let now = anchor + 2 * DAY;
        let until = anchor - DAY;
        let mut made = made_up(until, anchor, anchor);
        let last = made.fable.len();
        let week = made.week_pct;
        follow(
            &mut made,
            &[(anchor + HOUR, 10.0), (anchor + 5 * HOUR, 20.0)],
            now,
            anchor,
        );
        let after = &made.fable[last..];
        assert_eq!(
            after.len() as i64,
            (now - made.fable[last - 1].0 - 1) / USAGE_EVERY
        );
        let at = |ts: i64| after.iter().rev().find(|f| f.0 <= ts).unwrap();
        assert_eq!(
            at(anchor - HOUR).1,
            fable(week),
            "the made-up week carries on"
        );
        assert_eq!(at(anchor - HOUR).2, anchor / 1000);
        assert_eq!(at(anchor + 30 * 60_000).1, 0.0, "the week reset");
        assert_eq!(
            at(anchor + 2 * HOUR),
            &(anchor + 2 * HOUR, fable(10.0), (anchor + WEEK) / 1000)
        );
        assert_eq!(after.last().unwrap().1, fable(20.0));
    }
}
