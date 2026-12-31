use super::*;
use serde_json::{Value, json};

fn db() -> Connection {
    crate::store::memory()
}

fn event(conn: &Connection, session: &str, ts: i64, kind: &str, data: Value) {
    events::put_json(conn, "h", session, ts, kind, data);
}

#[test]
fn clock_buckets_in_local_time() {
    // UTC+2: 2026-10-11T23:30Z is Monday 01:30 local.
    let clock = Clock {
        offset_ms: 120 * MINUTE_MS,
        bucket_ms: DAY_MS,
        origin_ms: 0,
        first: 0,
        count: usize::MAX,
    };
    let ts = 1_791_761_400_000;
    assert_eq!(clock.slot(ts), (0, 1));
    assert_eq!(clock.start(clock.bucket(ts)), 1_791_756_000_000);
}

#[test]
fn splits_segments_at_midnight() {
    let clock = Clock {
        offset_ms: 0,
        bucket_ms: DAY_MS,
        origin_ms: 0,
        first: 0,
        count: 2,
    };
    let mut parts = Vec::new();
    split_buckets(&clock, DAY_MS - 1000, DAY_MS + 500, |i, ms| {
        parts.push((i, ms))
    });
    assert_eq!(parts, [(0, 1000), (1, 500)]);
}

#[test]
fn a_long_span_is_summed_by_weeks_from_monday() {
    let conn = db();
    // 2026-10-11, a Sunday, at midnight an hour east of UTC
    let sunday = 1_791_673_200_000;
    let tz = 60;
    crate::sessions::put(&conn, "a", "h", "/w", sunday, "");
    // Sunday 23:30 local, Monday 00:30 local, and a Tuesday 30 weeks on
    event(
        &conn,
        "a",
        sunday + 23 * HOUR_MS + 30 * MINUTE_MS,
        "prompt",
        json!({"text": "x"}),
    );
    event(
        &conn,
        "a",
        sunday + 24 * HOUR_MS + 30 * MINUTE_MS,
        "prompt",
        json!({"text": "x"}),
    );
    event(
        &conn,
        "a",
        sunday + 30 * WEEK_MS + 2 * DAY_MS,
        "prompt",
        json!({"text": "x"}),
    );
    let scope = Scope {
        since: sunday,
        until: sunday + 31 * WEEK_MS,
        now: sunday + 31 * WEEK_MS,
        workspaces: None,
        hosts: None,
    };
    let year = analytics(&conn, &scope, tz, &[], None).unwrap();
    assert_eq!(year.bucket_ms, WEEK_MS);
    // the span starts on a Sunday: its week began the Monday before
    assert_eq!(year.buckets[0].start, sunday - 6 * DAY_MS);
    assert_eq!(year.buckets[1].start, sunday + DAY_MS);
    let prompts: Vec<(usize, u32)> = year
        .buckets
        .iter()
        .enumerate()
        .filter(|(_, b)| b.prompts > 0)
        .map(|(i, b)| (i, b.prompts))
        .collect();
    assert_eq!(prompts, [(0, 1), (1, 1), (31, 1)]);
    assert_eq!(year.buckets.len(), 32);
    // a quarter still has a column per day
    let quarter = Scope {
        until: sunday + 93 * DAY_MS,
        ..scope
    };
    let quarter = analytics(&conn, &quarter, tz, &[], None).unwrap();
    assert_eq!((quarter.bucket_ms, quarter.buckets.len()), (DAY_MS, 93));
}

#[test]
fn workspace_scope_and_day_buckets() {
    let conn = db();
    let t0 = 20 * DAY_MS;
    for (id, workspace) in [("a", "one"), ("b", "two")] {
        crate::sessions::put(&conn, id, "h", "/w", t0, "");
        crate::store::put_in(&conn, id, workspace, None);
        event(&conn, id, t0 + 1000, "prompt", json!({"text": "x"}));
    }
    event(&conn, "a", t0 + 3 * DAY_MS, "prompt", json!({"text": "x"}));
    let scope = |one: Option<&str>| Scope {
        since: t0,
        until: t0 + 4 * DAY_MS,
        now: t0 + 4 * DAY_MS,
        workspaces: one.map(|ws| vec![ws.to_owned()]),
        hosts: None,
    };
    let all = analytics(&conn, &scope(None), 0, &[], None).unwrap();
    assert_eq!((all.bucket_ms, all.buckets.len()), (DAY_MS, 4));
    let prompts: Vec<u32> = all.buckets.iter().map(|b| b.prompts).collect();
    assert_eq!(prompts, [2, 0, 0, 1]);
    let one = analytics(&conn, &scope(Some("one")), 0, &[], None).unwrap();
    let prompts: Vec<u32> = one.buckets.iter().map(|b| b.prompts).collect();
    assert_eq!(prompts, [1, 0, 0, 1]);
}

#[test]
fn sessions_that_tie_are_the_same_ones_at_every_request() {
    let conn = db();
    let t0 = 20 * DAY_MS;
    let ids: Vec<String> = (10..30).map(|n| format!("s{n}")).collect();
    for id in &ids {
        crate::sessions::put(&conn, id, "h", "/w", t0, "");
        event(&conn, id, t0 + 1000, "compact", json!({"trigger": "auto"}));
    }
    let scope = Scope {
        since: t0,
        until: t0 + DAY_MS,
        now: t0 + DAY_MS,
        workspaces: None,
        hosts: None,
    };
    let shown = analytics(&conn, &scope, 0, &[], None).unwrap().context;
    let shown: Vec<&str> = shown.sessions.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(shown, ids[..shown.len()], "of twenty alike, the first ones");
    assert!(shown.len() > 2);
}

#[test]
fn histogram_bins_and_median() {
    let h = histogram(vec![10_000, 60_000, 60_000, 4_000_000]);
    assert_eq!(h.counts, [1, 2, 0, 0, 0, 1]);
    assert_eq!(h.median_ms, Some(60_000));
}

#[test]
fn turns_responses_cost_and_lines() {
    let conn = db();
    let t0 = 10 * DAY_MS;
    crate::sessions::put(&conn, "a", "h", "/w", t0, "");
    event(
        &conn,
        "a",
        t0 + 1000,
        "activity",
        json!({"from": "idle", "state": "working"}),
    );
    event(&conn, "a", t0 + 1000, "prompt", json!({"text": "go"}));
    event(&conn, "a", t0 + 61_000, "reply", json!({"text": "ok"}));
    event(
        &conn,
        "a",
        t0 + 61_000,
        "activity",
        json!({"from": "working", "state": "your_turn"}),
    );
    event(
        &conn,
        "a",
        t0 + 180_000,
        "activity",
        json!({"from": "your_turn", "state": "working"}),
    );
    event(&conn, "a", t0 + 180_000, "prompt", json!({"text": "again"}));
    for (ts, cost, added, model) in [
        (t0 + 30_000, 0.5, 10, "Opus 5.5"),
        (t0 + 90_000, 1.25, 25, "Opus 5.5"),
        (t0 + 200_000, 1.5, 20, "Sonnet 5.5"),
    ] {
        let set = format!(
            "cost_usd = {cost}, model = '{model}', lines_added = {added}, lines_removed = 0"
        );
        crate::samples::put(&conn, "h", "a", ts, &set);
    }
    conn.execute(
        "INSERT INTO proc_samples (at, session_id, cpu_pct, mem_bytes, procs)
            SELECT ?1, id, 50.0, 1048576, 3 FROM sessions WHERE uuid = 'a'",
        [t0 + 60_000],
    )
    .unwrap();

    let scope = Scope {
        since: t0,
        until: t0 + 300_000,
        now: t0 + 300_000,
        workspaces: None,
        hosts: None,
    };
    let a = analytics(&conn, &scope, 0, &[], None).unwrap();
    assert_eq!((a.bucket_ms, a.buckets.len()), (HOUR_MS, 1));
    let day = &a.buckets[0];
    assert_eq!(day.prompts, 2);
    assert_eq!(a.turns.counts, [0, 1, 0, 0, 0, 0]);
    assert_eq!(a.responses.counts, [0, 1, 0, 0, 0, 0]);
    assert!((day.cost_usd - 1.5).abs() < 1e-9);
    assert_eq!(day.lines_added, 25);
    assert_eq!((day.working_ms, day.your_turn_ms), (60_000, 119_000));
    assert_eq!(a.models[0].model, "Opus 5.5");
    assert!((a.models[0].cost_usd - 1.25).abs() < 1e-9);
    assert!((day.cpu_secs - 30.0).abs() < 1e-9);
    assert_eq!(a.projects[0].tally.peak_mem_bytes, 1_048_576);
    assert_eq!(a.hosts.len(), 1);
    let host = &a.hosts[0];
    assert_eq!(
        (host.host.as_str(), host.tally.sessions, host.tally.prompts),
        ("h", 1, 2)
    );
    assert!((host.tally.cost_usd - 1.5).abs() < 1e-9);
    assert_eq!((host.answers, host.answer_p50_ms), (1, Some(119_000)));
    let json = serde_json::to_value(host).unwrap();
    assert_eq!(json["working_ms"], 60_000, "{json}");
}
