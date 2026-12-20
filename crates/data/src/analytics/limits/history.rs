//! A limit over a range: its windows one by one (how high each got,
//! whether and when it reached 100 %, how it climbed) and, for a weekly
//! limit, how much of it went on each day and each hour of the week.
//!
//! The readings are those of sessions that asked the server something
//! since their last one (`readings` in the parent): an idle session's
//! statusline repeats its last numbers. What slips through is handled
//! here: a fall counts as a reset only when the readings after it climb
//! from it instead of leaping back, and the first readings of a window
//! that turn out to repeat the window before's are dropped.

use serde::Serialize;

use super::super::Clock;
use crate::TS;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;
/// A rise of more than this many points between readings is a leap, not
/// a climb; a reset falls by more than this and by more than half.
const STEP: f64 = 3.0;
/// How long after a fall the readings tell whether it was a reset; the
/// next one when there is none that soon.
const SETTLE_MS: i64 = HOUR_MS;
/// An echo of the window before is at most this much above its highest,
/// and comes at most this long after the reset (a session idle overnight),
/// or a quarter of a shorter window.
const ECHO: f64 = 0.5;
const ECHO_MS: i64 = 12 * HOUR_MS;
/// Two resets the server names this close are the same one.
const SAME_RESET_MS: i64 = HOUR_MS;
/// A weekly window's curve keeps one point per this much of it.
const CURVE_STEP_MS: i64 = 2 * HOUR_MS;
/// A reading this high is the limit reached (the server rounds).
const FULL: f64 = 99.5;

/// One limit over the range.
#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct LimitHistory {
    /// `five_hour`, `seven_day`, or a scoped limit's label.
    pub key: String,
    /// How long a window of it runs.
    pub window_ms: i64,
    /// Every window that overlaps the range, oldest first.
    pub windows: Vec<LimitWindow>,
    /// What was spent when; weekly limits only.
    pub spent: Option<Spent>,
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct LimitWindow {
    /// When it opened: from the server's reset when known, else its first
    /// reading.
    pub start: i64,
    /// When it reset or resets: the server's time when known, else its
    /// length after `start`; earlier when the next window opened first.
    pub end: i64,
    /// Its last reading.
    pub last: i64,
    /// Its highest reading.
    pub peak: f64,
    /// Its first reading at 100 %.
    pub full_at: Option<i64>,
    /// `end` is still ahead.
    pub open: bool,
    /// Its readings start where it opened: false for the window already
    /// running when the readings begin, whose `curve` starts at its first
    /// reading rather than at 0.
    pub from_start: bool,
    /// `(ms since start, highest so far)`, the last reading of every two
    /// hours; weekly limits only.
    pub curve: Vec<(i64, f64)>,
}

/// Points of a limit spent in the range: the rise of each window's highest
/// reading, at the reading that showed it.
#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Spent {
    /// `(local midnight, points)` for every day of the range.
    pub days: Vec<(i64, f64)>,
    /// Points by weekday (Monday first) and local hour.
    pub heatmap: [[f64; 24]; 7],
}

/// One reading of a limit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Reading {
    /// When it was taken (the minute's start).
    pub ts: i64,
    /// Percent of the limit used.
    pub pct: f64,
    /// When its window resets, when known.
    pub ends: Option<i64>,
}

/// The first reset after `ts` of a window `window_ms` long that resets at
/// `anchor` (and every `window_ms` before and after it).
pub(super) fn next_reset(anchor: i64, ts: i64, window_ms: i64) -> i64 {
    ts + (anchor - ts - 1).rem_euclid(window_ms) + 1
}

/// The windows of one limit that overlap `since..until`, from `readings`
/// (oldest first, from a window's length before `since` to one past
/// `until`), and for a weekly limit what was spent in the range when, in
/// local time `tz_min` east of UTC. None without a window in the range.
pub(super) fn history(
    key: &str,
    window_ms: i64,
    readings: &[Reading],
    (since, until, now): (i64, i64, i64),
    tz_min: i64,
) -> Option<LimitHistory> {
    let runs = split(readings, window_ms);
    let weekly = window_ms >= DAY_MS;
    let mut windows = Vec::new();
    for (i, run) in runs.iter().enumerate() {
        let (Some(first), Some(last)) = (run.readings.first(), run.readings.last()) else {
            continue;
        };
        let mut end = run.bound(window_ms);
        if let Some(next) = runs.get(i + 1) {
            end = end.min(next.start);
        }
        let end = end.max(last.0);
        let start = run.start.min(first.0);
        if end <= since || start >= until {
            continue;
        }
        windows.push(LimitWindow {
            start,
            end,
            last: last.0,
            peak: run.level,
            full_at: run.readings.iter().find(|p| p.1 >= FULL).map(|p| p.0),
            open: end > now,
            from_start: run.from_zero,
            curve: if weekly { curve(run) } else { Vec::new() },
        });
    }
    if windows.is_empty() {
        return None;
    }
    Some(LimitHistory {
        key: key.to_owned(),
        window_ms,
        windows,
        spent: weekly.then(|| spent(&runs, since, until, tz_min)),
    })
}

/// A window as the readings show it.
#[derive(Debug, PartialEq)]
struct Run {
    start: i64,
    ends: Option<i64>,
    /// Opened at a reset: its first reading was spent in it.
    from_zero: bool,
    /// The highest reading taken.
    level: f64,
    /// `(ts, percent)` of each reading taken.
    readings: Vec<(i64, f64)>,
}

/// Where a reading belongs, against the open window.
enum Place {
    /// In the open window.
    Same,
    /// A window over already: a stale reading.
    Older,
    /// A later window, which opened at `start`.
    Newer { start: i64 },
}

impl Run {
    fn opened(start: i64, ends: Option<i64>) -> Self {
        Self {
            start,
            ends,
            from_zero: true,
            level: 0.0,
            readings: Vec::new(),
        }
    }

    /// The window of the first reading: what it used before is not known.
    fn first(r: &Reading, window_ms: i64) -> Self {
        Self {
            start: r.ends.map_or(r.ts, |e| (e - window_ms).min(r.ts)),
            ends: r.ends,
            from_zero: false,
            level: r.pct,
            readings: vec![(r.ts, r.pct)],
        }
    }

    fn take(&mut self, r: &Reading) {
        self.level = self.level.max(r.pct);
        self.readings.push((r.ts, r.pct));
    }

    /// `(ts, highest so far, points spent)` of each reading taken.
    fn points(&self) -> Vec<(i64, f64, f64)> {
        let mut level = match (self.from_zero, self.readings.first()) {
            (false, Some(&(_, pct))) => pct,
            _ => 0.0,
        };
        self.readings
            .iter()
            .map(|&(ts, pct)| {
                let spent = (pct - level).max(0.0);
                level = level.max(pct);
                (ts, level, spent)
            })
            .collect()
    }

    /// When its time is up, as far as is known.
    fn bound(&self, window_ms: i64) -> i64 {
        self.ends.unwrap_or(self.start + window_ms)
    }

    fn place(&self, r: &Reading, window_ms: i64) -> Place {
        match (r.ends, self.ends) {
            (Some(e), Some(c)) if e < c - SAME_RESET_MS => Place::Older,
            (Some(e), Some(c)) if e > c + SAME_RESET_MS => Place::Newer {
                start: (e - window_ms).min(r.ts),
            },
            (Some(e), None) if e - window_ms > self.start + SAME_RESET_MS => Place::Newer {
                start: (e - window_ms).min(r.ts),
            },
            (Some(_), _) => Place::Same,
            (None, _) if r.ts >= self.bound(window_ms) => Place::Newer { start: r.ts },
            (None, _) => Place::Same,
        }
    }

    /// The readings of `after` in this window.
    fn later<'a>(
        &'a self,
        after: &'a [Reading],
        window_ms: i64,
    ) -> impl Iterator<Item = &'a Reading> + 'a {
        let bound = self.bound(window_ms);
        after
            .iter()
            .take_while(move |o| o.ts < bound)
            .filter(move |o| matches!(self.place(o, window_ms), Place::Same))
    }

    fn next<'a>(&'a self, after: &'a [Reading], window_ms: i64) -> Option<&'a Reading> {
        self.later(after, window_ms).next()
    }

    /// Whether a fall to `r` is a reset: the readings after it in this
    /// window, over the next `SETTLE_MS` (else the next one), climb from it
    /// rather than leap back to where the window was. Not without any.
    fn falls_to(&self, r: &Reading, after: &[Reading], window_ms: i64) -> bool {
        let back = self.level - STEP;
        let mut same = self.later(after, window_ms);
        let Some(first) = same.next() else {
            return false;
        };
        let mut climbed = r.pct;
        for o in std::iter::once(first).chain(same.take_while(|o| o.ts < r.ts + SETTLE_MS)) {
            if o.pct >= back {
                return o.pct - climbed <= STEP;
            }
            climbed = climbed.max(o.pct);
        }
        true
    }
}

/// Splits `readings` into windows: a new one opens where the server names
/// a later reset, where a window of unknown reset has run its length, or
/// where the readings fall and stay down (a reset ahead of time, another
/// account).
fn split(readings: &[Reading], window_ms: i64) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (i, r) in readings.iter().enumerate() {
        let Some(open) = runs.last_mut() else {
            runs.push(Run::first(r, window_ms));
            continue;
        };
        match open.place(r, window_ms) {
            Place::Older => continue,
            Place::Newer { start } => runs.push(Run::opened(start, r.ends)),
            Place::Same => open.ends = open.ends.or(r.ends),
        }
        let before = runs.len().checked_sub(2).map(|i| runs[i].level);
        let open = runs.last_mut().expect("a window is open");
        let after = &readings[i + 1..];
        let echo_until = open.start + ECHO_MS.min(window_ms / 4);
        let falls = r.pct < open.level - STEP && r.pct < open.level / 2.0;
        if !falls {
            // NOTE: a leap back to the window before's level, with the
            // next reading down again, is an echo of that window
            let echo = open.from_zero
                && r.ts < echo_until
                && r.pct > open.level + STEP
                && before.is_some_and(|b| r.pct <= b + ECHO)
                && open
                    .next(after, window_ms)
                    .is_some_and(|o| o.pct < r.pct - STEP);
            if !echo {
                open.take(r);
            }
            continue;
        }
        if !open.falls_to(r, after, window_ms) {
            continue;
        }
        // NOTE: a window opened at a reset that falls soon after had taken
        // echoes of the window before, unless it went past that one's peak
        let echoes = open.from_zero
            && before.is_some_and(|b| {
                open.readings
                    .iter()
                    .filter(|&&(_, p)| p > r.pct)
                    .all(|&(ts, p)| p <= b + ECHO && ts < echo_until)
            });
        if echoes {
            open.readings.retain(|&(_, p)| p <= r.pct);
            open.level = open.readings.iter().map(|&(_, p)| p).fold(0.0, f64::max);
            open.take(r);
        } else {
            let mut run = Run::opened(r.ts, open.ends);
            run.take(r);
            runs.push(run);
        }
    }
    runs
}

/// A weekly window's climb, one point per `CURVE_STEP_MS`.
fn curve(run: &Run) -> Vec<(i64, f64)> {
    let mut out = Vec::new();
    if run.from_zero {
        out.push((0, 0.0));
    }
    let mut step = None;
    for (ts, level, _) in run.points() {
        let at = (ts - run.start).max(0);
        let s = at / CURVE_STEP_MS;
        match out.last_mut() {
            Some(p) if step == Some(s) => *p = (at, level),
            _ => {
                out.push((at, level));
                step = Some(s);
            }
        }
    }
    out
}

/// The points `runs` spent in `since..until`, by local day and by weekday
/// and hour, in local time `tz_min` east of UTC.
fn spent(runs: &[Run], since: i64, until: i64, tz_min: i64) -> Spent {
    let clock = Clock::days(since, until, tz_min);
    let mut days: Vec<(i64, f64)> = (0..clock.count)
        .map(|i| (clock.start(clock.first + i as i64), 0.0))
        .collect();
    let mut heatmap = [[0.0; 24]; 7];
    for (ts, _, points) in runs.iter().flat_map(Run::points) {
        if points <= 0.0 || !(since..until).contains(&ts) {
            continue;
        }
        days[clock.index(ts)].1 += points;
        let (weekday, hour) = clock.slot(ts);
        heatmap[weekday][hour] += points;
    }
    Spent { days, heatmap }
}

#[cfg(test)]
mod tests;
