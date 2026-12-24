//! A span of time as a list's request has it: from `datetime_from` until
//! just before `datetime_to` (so two days beside each other share no
//! moment), either left open, each an ISO 8601 moment (`2026-04-30T12:00:00Z`) or an expression resolved here, when
//! the request is answered (Grafana's grammar):
//!
//! - `now`: the hub's clock
//! - `now-<N><unit>`: that much earlier
//! - `now/<unit>`: the start of the unit now lies in
//! - `now-<N><unit>/<unit>`: earlier first, then the start
//!
//! Units: `s`, `m` minutes, `h`, `d`, `w` (from Monday), `M` months, `y`.
//!
//! Days and longer follow the wall clock of the caller's `tz` (an IANA
//! name, UTC without one): `now/d` is that zone's midnight, and a day
//! across a change of the clocks is 23 or 25 hours long. Seconds, minutes
//! and hours are exact. A moment without an offset is read in that zone.
//!
//! A page that asks with an expression keeps asking for the same thing:
//! its window moves with the hub's clock, never with the device's.

use jiff::{
    RoundMode, Span, Timestamp, ToSpan, Unit, ZonedDateTime, ZonedDateTimeRound, civil,
    tz::TimeZone,
};
use serde::Deserialize;

use crate::list::Refused;

/// The longest bound or zone name read.
const MAX_TEXT: usize = 64;

/// The span's parameters, as the query string has them.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RangeParams {
    pub datetime_from: Option<String>,
    pub datetime_to: Option<String>,
    pub tz: Option<String>,
}

/// The span, resolved: moments in ms, `from` in it and `to` not.
#[derive(Debug, Clone)]
pub struct Range {
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// The caller's zone: whose days a row's day is.
    pub zone: TimeZone,
}

impl RangeParams {
    /// The span at `now` (ms).
    ///
    /// # Errors
    ///
    /// [`Refused`] for a zone that is none and for a bound that is neither
    /// a moment nor an expression.
    pub fn resolve(&self, now: i64) -> Result<Range, Refused> {
        let zone = zone(self.tz.as_deref())?;
        let bound = |name: &str, text: &Option<String>| {
            text.as_deref()
                .filter(|t| !t.is_empty())
                .map(|t| moment(name, t, now, &zone))
                .transpose()
        };
        Ok(Range {
            from: bound("datetime_from", &self.datetime_from)?,
            to: bound("datetime_to", &self.datetime_to)?,
            zone,
        })
    }
}

/// The zone an IANA name has; UTC without one.
fn zone(name: Option<&str>) -> Result<TimeZone, Refused> {
    match name.filter(|n| !n.is_empty()) {
        None => Ok(TimeZone::UTC),
        Some(name) => Some(name)
            .filter(|n| n.len() <= MAX_TEXT)
            .and_then(|n| TimeZone::get(n).ok())
            .ok_or_else(|| {
                Refused(format!(
                    "tz is an IANA time zone such as Europe/Prague, not {name:?}"
                ))
            }),
    }
}

/// What the parameter `name` says, in ms.
fn moment(name: &str, text: &str, now: i64, zone: &TimeZone) -> Result<i64, Refused> {
    let refused = || {
        Refused(format!(
            "{name} is a moment (2026-04-30T12:00:00Z) or now, now-7d, now/d, now-1M/M \
            (units s m h d w M y), not {text:?}"
        ))
    };
    if text.len() > MAX_TEXT {
        return Err(refused());
    }
    let text = text.trim();
    let resolved = match text.strip_prefix("now") {
        Some(rest) => relative(rest, now, zone),
        None => text
            .parse::<Timestamp>()
            .ok()
            .or_else(|| {
                let local: civil::DateTime = text.parse().ok()?;
                Some(local.to_zoned_datetime(zone.clone()).ok()?.timestamp())
            })
            .map(|t| t.as_millisecond()),
    };
    resolved.ok_or_else(refused)
}

/// What follows `now` in an expression: `-<N><unit>` and `/<unit>`, both
/// optional, in this order.
fn relative(rest: &str, now: i64, zone: &TimeZone) -> Option<i64> {
    let (offset, floor) = match rest.split_once('/') {
        None => (rest, None),
        Some((offset, unit)) => (offset, Some(only(unit)?)),
    };
    let mut at = Timestamp::from_millisecond(now)
        .ok()?
        .to_zoned_datetime(zone.clone());
    if !offset.is_empty() {
        let digits = offset.strip_prefix('-')?;
        let unit = digits.chars().next_back()?;
        let count = &digits[..digits.len() - unit.len_utf8()];
        if count.is_empty() || !count.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        at = at.checked_sub(span(count.parse().ok()?, unit)?).ok()?;
    }
    if let Some(unit) = floor {
        at = start_of(&at, unit)?;
    }
    Some(at.timestamp().as_millisecond())
}

/// The one character of `text`.
fn only(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let one = chars.next()?;
    chars.next().is_none().then_some(one)
}

/// `n` of `unit`; None for a unit that is none, or more of them than the
/// calendar has.
fn span(n: i64, unit: char) -> Option<Span> {
    let none = Span::new();
    match unit {
        's' => none.try_seconds(n),
        'm' => none.try_minutes(n),
        'h' => none.try_hours(n),
        'd' => none.try_days(n),
        'w' => none.try_weeks(n),
        'M' => none.try_months(n),
        'y' => none.try_years(n),
        _ => return None,
    }
    .ok()
}

/// The start of the `unit` that `at` lies in, on its zone's wall clock.
fn start_of(at: &ZonedDateTime, unit: char) -> Option<ZonedDateTime> {
    let down = |unit| {
        at.round(
            ZonedDateTimeRound::new()
                .smallest(unit)
                .mode(RoundMode::Trunc),
        )
        .ok()
    };
    match unit {
        's' => down(Unit::Second),
        'm' => down(Unit::Minute),
        'h' => down(Unit::Hour),
        'd' => at.start_of_day().ok(),
        'w' => {
            let since = i64::from(at.weekday().to_monday_zero_offset());
            at.checked_sub(since.days()).ok()?.start_of_day().ok()
        }
        'M' => at.first_of_month().ok()?.start_of_day().ok(),
        'y' => at.first_of_year().ok()?.start_of_day().ok(),
        _ => None,
    }
}

/// The start of the day `text` names (`YYYY-MM-DD`) in `zone`, in ms;
/// None when the calendar has no such day.
pub fn day_start(text: &str, zone: &TimeZone) -> Option<i64> {
    let day: civil::Date = text.parse().ok().filter(|_| text.len() == 10)?;
    Some(
        day.to_zoned_datetime(zone.clone())
            .ok()?
            .timestamp()
            .as_millisecond(),
    )
}

/// The day `at` (ms) is in `zone`, as `YYYY-MM-DD`.
pub fn day_of(at: i64, zone: &TimeZone) -> Option<String> {
    let at = Timestamp::from_millisecond(at).ok()?;
    Some(at.to_zoned_datetime(zone.clone()).date().to_string())
}

#[cfg(test)]
mod tests;
