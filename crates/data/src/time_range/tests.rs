use super::*;

/// A moment in UTC, in ms.
fn utc(text: &str) -> i64 {
    text.parse::<Timestamp>().unwrap().as_millisecond()
}

/// `text` as a lower bound at `now`, in `tz`.
fn from_at(text: &str, now: &str, tz: Option<&str>) -> Result<i64, Refused> {
    let params = RangeParams {
        datetime_from: Some(text.into()),
        tz: tz.map(str::to_owned),
        ..RangeParams::default()
    };
    Ok(params.resolve(utc(now))?.from.unwrap())
}

const PRAGUE: Option<&str> = Some("Europe/Prague");

#[track_caller]
fn resolves(text: &str, now: &str, tz: Option<&str>, to: &str) {
    assert_eq!(from_at(text, now, tz), Ok(utc(to)), "{text} at {now}");
}

#[test]
fn a_range_is_open_where_nothing_is_said() {
    let range = RangeParams::default().resolve(5).unwrap();
    assert_eq!((range.from, range.to), (None, None));
    let empty = RangeParams {
        datetime_from: Some(String::new()),
        datetime_to: Some("now".into()),
        tz: Some(String::new()),
    };
    let range = empty.resolve(5).unwrap();
    assert_eq!((range.from, range.to), (None, Some(5)));
}

#[test]
fn a_moment_has_its_offset_or_is_read_in_the_zone() {
    let now = "2026-10-21T10:00:00Z";
    resolves("2026-07-01T12:00:00Z", now, PRAGUE, "2026-07-01T12:00:00Z");
    resolves(
        "2026-07-01T12:00:00+02:00",
        now,
        None,
        "2026-07-01T10:00:00Z",
    );
    resolves("2026-07-01T12:00:00", now, PRAGUE, "2026-07-01T10:00:00Z");
    resolves("2026-07-01T12:00:00", now, None, "2026-07-01T12:00:00Z");
}

#[test]
fn an_offset_is_taken_from_now() {
    let now = "2026-10-21T10:00:00Z";
    for (text, to) in [
        ("now", "2026-10-21T10:00:00Z"),
        ("now-30s", "2026-10-21T09:59:30Z"),
        ("now-15m", "2026-10-21T09:45:00Z"),
        ("now-24h", "2026-10-20T10:00:00Z"),
        ("now-7d", "2026-10-14T10:00:00Z"),
        ("now-2w", "2026-10-07T10:00:00Z"),
        ("now-1M", "2026-09-21T10:00:00Z"),
        ("now-5y", "2021-10-21T10:00:00Z"),
    ] {
        resolves(text, now, None, to);
    }
    // a month back from the 31st is the last day of the month before
    resolves(
        "now-1M",
        "2026-03-31T10:00:00Z",
        None,
        "2026-02-28T10:00:00Z",
    );
}

#[test]
fn a_unit_starts_on_the_zones_wall_clock() {
    let now = "2026-10-21T10:45:30.250Z";
    for (text, to) in [
        ("now/s", "2026-10-21T10:45:30Z"),
        ("now/m", "2026-10-21T10:45:00Z"),
        ("now/h", "2026-10-21T10:00:00Z"),
        ("now/d", "2026-10-21T00:00:00Z"),
        ("now/w", "2026-10-19T00:00:00Z"),
        ("now/M", "2026-10-01T00:00:00Z"),
        ("now/y", "2026-01-01T00:00:00Z"),
        ("now-1d/d", "2026-10-20T00:00:00Z"),
        ("now-1M/M", "2026-09-01T00:00:00Z"),
    ] {
        resolves(text, now, None, to);
    }
    // 00:30 on 2 July in Prague
    let now = "2026-07-01T22:30:00Z";
    resolves("now/d", now, PRAGUE, "2026-07-01T22:00:00Z");
    resolves("now-1d/d", now, PRAGUE, "2026-06-30T22:00:00Z");
    // 00:30 on Sunday 1 November in Prague, still October in UTC
    let now = "2026-10-31T23:30:00Z";
    resolves("now/M", now, PRAGUE, "2026-10-31T23:00:00Z");
    resolves("now/M", now, None, "2026-10-01T00:00:00Z");
    resolves("now/w", now, PRAGUE, "2026-10-25T23:00:00Z");
    // an hour starts at the half in a zone half an hour off
    let kolkata = Some("Asia/Kolkata");
    resolves(
        "now/h",
        "2026-10-21T10:45:00Z",
        kolkata,
        "2026-10-21T10:30:00Z",
    );
}

#[test]
fn a_day_across_a_change_of_the_clocks_is_not_24_hours() {
    // 29 March 2026: 23 hours
    let now = "2026-03-29T10:00:00Z";
    resolves("now/d", now, PRAGUE, "2026-03-28T23:00:00Z");
    resolves("now-1d", now, PRAGUE, "2026-03-28T11:00:00Z");
    resolves("now-24h", now, PRAGUE, "2026-03-28T10:00:00Z");
    // 25 October 2026: 25 hours
    let now = "2026-10-25T12:00:00Z";
    resolves("now/d", now, PRAGUE, "2026-10-24T22:00:00Z");
    resolves("now-1d", now, PRAGUE, "2026-10-24T11:00:00Z");
    resolves("now-1d/d", now, PRAGUE, "2026-10-23T22:00:00Z");
    // the second of the two hours that read 2:30
    resolves(
        "now/h",
        "2026-10-25T01:30:00Z",
        PRAGUE,
        "2026-10-25T01:00:00Z",
    );
    resolves(
        "now-1M/M",
        "2026-11-15T12:00:00Z",
        PRAGUE,
        "2026-09-30T22:00:00Z",
    );
}

#[test]
fn what_is_no_bound_is_refused_by_name() {
    for text in [
        "now+1h",
        "now-h",
        "now-5",
        "yesterday",
        "1h",
        "now/x",
        "now-1x",
        "now/d/d",
        "now-1d-1d",
        "now/",
        "now-",
        "now -1d",
        "nowhere",
        "now--1d",
        "now-+1d",
        "now-99999999999999999999d",
        "now-9999999y",
        "now-1é",
        "2026-13-45T00:00:00Z",
    ] {
        let refused = from_at(text, "2026-10-21T10:00:00Z", None).unwrap_err();
        assert!(refused.0.starts_with("datetime_from is "), "{refused}");
    }
    let long = "2".repeat(200);
    assert!(from_at(&long, "2026-10-21T10:00:00Z", None).is_err());
}

#[test]
fn what_is_no_zone_is_refused() {
    for tz in [
        "Nope/Zone",
        "Europe",
        "../etc/passwd",
        "/etc/localtime",
        "+02:00",
    ] {
        let refused = from_at("now/d", "2026-10-21T10:00:00Z", Some(tz)).unwrap_err();
        assert!(
            refused.0.starts_with("tz is an IANA time zone"),
            "{refused}"
        );
    }
}

#[test]
fn a_day_has_its_start_and_a_moment_its_day() {
    let prague = TimeZone::get("Europe/Prague").unwrap();
    assert_eq!(
        day_start("2026-07-02", &prague),
        Some(utc("2026-07-01T22:00:00Z"))
    );
    assert_eq!(
        day_start("2026-07-02", &TimeZone::UTC),
        Some(utc("2026-07-02T00:00:00Z"))
    );
    for none in [
        "2026-13-45",
        "2026-02-30",
        "2026-7-2",
        "2026-07-02T10:00",
        "",
        "soon",
    ] {
        assert_eq!(day_start(none, &prague), None, "{none}");
    }
    assert_eq!(
        day_of(utc("2026-07-01T22:30:00Z"), &prague).as_deref(),
        Some("2026-07-02")
    );
}
