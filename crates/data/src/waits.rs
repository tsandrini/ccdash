//! Your-turn waits, from the hand-over to what ended it. A reply within
//! `PARKED_AFTER_MS` makes it a wait on you. Replying later, closing the
//! session or leaving it open makes it parked. Claude carrying on by itself
//! (a background task finished, a wakeup) means it never waited on you.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{
    TS,
    event::EventKind,
    model::{Activity, PARKED_AFTER_MS},
};

/// `[from, to, activity]`, as in history lanes.
pub type Segment = (i64, i64, Activity);

/// Event kinds that can end a wait, for SQL `IN (…)`; a task notification
/// or a subagent's message is Claude carrying on.
pub const CLOSERS: &str = "'prompt', 'task_notification', 'agent_message', 'tool', 'permission',
    'reply', 'error', 'end'";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "WaitOutcome")]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// You prompted within `PARKED_AFTER_MS`.
    Answered,
    /// Claude carried on by itself before you prompted.
    Resumed,
    /// Still open, for less than `PARKED_AFTER_MS` so far.
    Waiting,
    /// You prompted, after more than `PARKED_AFTER_MS`.
    CameBack,
    /// The session ended without another prompt.
    Finished,
    /// Still open, for more than `PARKED_AFTER_MS`.
    LeftOpen,
}

impl Outcome {
    /// Waits on you; the rest were parked or never needed you.
    pub fn on_you(self) -> bool {
        matches!(self, Self::Answered | Self::Waiting)
    }

    pub fn parked(self) -> bool {
        matches!(self, Self::CameBack | Self::Finished | Self::LeftOpen)
    }

    /// How history draws the wait.
    fn shown(self) -> Activity {
        if self.on_you() {
            Activity::YourTurn
        } else if self.parked() {
            Activity::Parked
        } else {
            Activity::Idle
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Wait {
    /// The hand-over, possibly before the loaded range.
    pub start: i64,
    /// When it ended (now, while open), possibly after the loaded range.
    pub end: i64,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closer {
    Prompt,
    /// A tool call, permission prompt, reply or error.
    Claude,
    End,
}

/// An event that ends a wait open before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Close {
    /// When the event was recorded.
    pub ts: i64,
    /// When the wait ended: a tool call's start, otherwise `ts`.
    pub at: i64,
    pub by: Closer,
}

impl Close {
    /// From an event row of one of the `CLOSERS` kinds; `ms` is a tool call's.
    pub fn new(kind: EventKind, ts: i64, ms: Option<i64>) -> Self {
        let by = match kind {
            EventKind::Prompt => Closer::Prompt,
            EventKind::End => Closer::End,
            _ => Closer::Claude,
        };
        Self {
            ts,
            at: ts - ms.unwrap_or(0).max(0),
            by,
        }
    }
}

/// One session's surroundings, to finish waits cut by the loaded range.
pub struct Edges<'a> {
    pub conn: &'a Connection,
    pub session: &'a str,
    /// Start of the loaded range; a wait open there began earlier.
    pub since: i64,
    /// End of the loaded range; a wait open there ends later.
    pub until: i64,
    /// Whether the session still runs.
    pub live: bool,
    pub now: i64,
}

/// Finds the waits in one session's `segments` and redraws them by outcome:
/// your turn, parked, or idle when Claude carried on by itself. Working
/// stretches inside a wait (an idle compaction, a stale poll) count as
/// the wait. A tool call that already ran at the hand-over (a subagent's,
/// in the background) is Claude at work: idle, and the wait begins at its
/// end. `closes` are the session's events in the range, in order.
///
/// The waits come in order and do not overlap.
///
/// # Errors
///
/// Fails when a lookup past the range edges fails.
pub fn settle(segments: &mut Vec<Segment>, closes: &[Close], edges: &Edges) -> Result<Vec<Wait>> {
    let mut waits = Vec::new();
    let mut drawn: Vec<Stretch> = Vec::new();
    let mut scanned = i64::MIN;
    let mut next = 0;
    let last = segments.last().map_or(edges.until, |s| s.1);
    let mut i = 0;
    // NOTE: a wait can end inside a segment; its rest starts the next one
    while let Some(&(from, to, activity)) = segments.get(i) {
        if to <= scanned || !matches!(activity, Activity::YourTurn | Activity::Parked) {
            i += 1;
            continue;
        }
        let from = from.max(scanned);
        while closes.get(next).is_some_and(|c| c.ts <= from) {
            next += 1;
        }
        let close = match closes.get(next) {
            Some(c) => Some(*c),
            None => close_after(edges)?,
        };
        if let Some(c) = close.filter(|c| c.at <= from && c.ts > from) {
            drawn.push((from, c.ts, Outcome::Resumed));
            scanned = c.ts;
            continue;
        }
        let start = if from == edges.since {
            handed_over_before(edges)?.unwrap_or(from)
        } else {
            from
        };
        let long = |end: i64| end - start >= PARKED_AFTER_MS;
        let (end, outcome) = match close {
            Some(c) => {
                let end = c.at.max(from);
                let outcome = match c.by {
                    Closer::Prompt if long(end) => Outcome::CameBack,
                    Closer::Prompt => Outcome::Answered,
                    Closer::Claude => Outcome::Resumed,
                    Closer::End => Outcome::Finished,
                };
                (end, outcome)
            }
            None if edges.live && long(edges.now) => (edges.now, Outcome::LeftOpen),
            None if edges.live => (edges.now, Outcome::Waiting),
            None => (last.max(from), Outcome::Finished),
        };
        drawn.push((start, end, outcome));
        waits.push(Wait {
            start,
            end,
            outcome,
        });
        scanned = end.max(from + 1);
    }
    if !drawn.is_empty() {
        paint(segments, &drawn);
    }
    Ok(waits)
}

/// `[from, to, outcome]`: what is drawn as a wait of that outcome.
type Stretch = (i64, i64, Outcome);

/// Redraws the parts of `segments` inside `drawn`; both are in order and
/// neither overlaps itself.
fn paint(segments: &mut Vec<Segment>, drawn: &[Stretch]) {
    let mut out: Vec<Segment> = Vec::with_capacity(segments.len() + 2 * drawn.len());
    let mut first = 0;
    for &(mut a, b, activity) in segments.iter() {
        while drawn.get(first).is_some_and(|d| d.1 <= a) {
            first += 1;
        }
        for &(from, to, outcome) in drawn[first..].iter().take_while(|d| d.0 < b) {
            let (lo, hi) = (a.max(from), b.min(to));
            let redrawn = match activity {
                Activity::YourTurn | Activity::Parked => true,
                Activity::Working => outcome != Outcome::Resumed,
                _ => false,
            };
            if lo >= hi || !redrawn {
                continue;
            }
            if a < lo {
                out.push((a, lo, activity));
            }
            out.push((lo, hi, outcome.shown()));
            a = hi;
        }
        if a < b {
            out.push((a, b, activity));
        }
    }
    out.dedup_by(|next, prev| {
        let joined = prev.2 == next.2 && prev.1 == next.0;
        if joined {
            prev.1 = next.1;
        }
        joined
    });
    *segments = out;
}

/// When a wait still open at `since` began: the first hand-over after the
/// last event that ended a wait (a reply that Claude sent by itself starts
/// one too).
fn handed_over_before(edges: &Edges) -> Result<Option<i64>> {
    let last: Option<(i64, EventKind)> = edges
        .conn
        .prepare_cached(&format!(
            "SELECT at, kind FROM events WHERE session_id = (SELECT id FROM sessions WHERE uuid = ?1)
                AND at < ?2 AND kind IN ({CLOSERS}) ORDER BY at DESC, id DESC LIMIT 1"
        ))?
        .query_row(params![edges.session, edges.since], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    let after = last.map_or(i64::MIN, |l| l.0);
    let handed: Option<i64> = edges
        .conn
        .prepare_cached(
            "SELECT min(at) FROM events WHERE session_id = (SELECT id FROM sessions WHERE uuid = ?1)
                AND kind = 'activity' AND at >= ?2 AND at < ?3 AND state = 'your_turn'",
        )?
        .query_row(params![edges.session, after, edges.since], |r| r.get(0))?;
    Ok(handed.or_else(|| {
        last.filter(|(_, kind)| matches!(kind, EventKind::Reply | EventKind::Error))
            .map(|(at, _)| at)
    }))
}

/// The first event at or after `until` that ends a wait.
fn close_after(edges: &Edges) -> Result<Option<Close>> {
    Ok(edges
        .conn
        .prepare_cached(&format!(
            "SELECT kind, at, ms FROM events
                WHERE session_id = (SELECT id FROM sessions WHERE uuid = ?1) AND at >= ?2
                    AND kind IN ({CLOSERS})
                ORDER BY at, id LIMIT 1"
        ))?
        .query_row(params![edges.session, edges.until], |r| {
            Ok(Close::new(r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?)
}

#[cfg(test)]
mod tests;
