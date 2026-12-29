use rusqlite::params;

use super::*;

#[test]
fn what_claude_code_sent_is_summed_for_the_workspaces_in_scope() {
    let conn = crate::store::memory();
    let clock = Clock {
        offset_ms: 0,
        bucket_ms: 100,
        origin_ms: 0,
        first: 0,
        count: 2,
    };
    let scope = Scope {
        since: 0,
        until: 200,
        now: 200,
        workspaces: Some(vec!["w".into()]),
        host: None,
    };
    let sums = |buckets: &mut [Bucket], uses: &mut Uses| {
        telemetry(&conn, &scope, &clock, buckets, uses).unwrap()
    };
    let mut buckets = vec![Bucket::default(), Bucket::default()];
    conn.execute_batch(
        "INSERT INTO sessions (id, host, cwd, kind, started_at)
            VALUES ('in', 'desk', '/w/app', 'interactive', 1),
                ('out', 'desk', '/x', 'interactive', 1)",
    )
    .unwrap();
    crate::store::put_in(&conn, "in", "w", Some("app"));
    crate::store::put_in(&conn, "out", "x", None);
    let mut uses = Uses::of(&conn).unwrap();
    assert!(sums(&mut buckets, &mut uses).is_none(), "nothing was sent");
    let request = |cost: f64, ms: i64| {
        serde_json::json!({ "input": 1, "output": 2, "cache_read": 3, "cache_write": 4,
            "cost": cost, "ms": ms, "ttft": 5, "model": "opus", "source": "main" })
        .to_string()
    };
    for (ts, session, name, data) in [
        (10, "in", "api_request", request(0.5, 100)),
        (110, "in", "api_request", request(1.0, 300)),
        (120, "out", "api_request", request(9.0, 1)),
        (130, "in", "api_error", r#"{"status":"529"}"#.into()),
        (140, "in", "commit", r#"{"n":2}"#.into()),
        (150, "in", "commit", "no JSON".into()),
        (500, "in", "commit", r#"{"n":1}"#.into()),
    ] {
        conn.execute(
            "INSERT INTO telemetry (ts, host, session, name, data) VALUES (?1, 'desk', ?2, ?3, ?4)",
            params![ts, session, name, data],
        )
        .unwrap();
    }
    let out = sums(&mut buckets, &mut uses).unwrap();
    assert_eq!(out.last_at, 500, "of any range");
    assert_eq!((out.requests, out.errors, out.commits), (2, 1, 2));
    assert_eq!((out.tokens_input, out.tokens_cache_write), (2, 8));
    assert!((out.cost_usd - 1.5).abs() < 1e-9);
    assert_eq!(out.errors_by_status, [("529".to_owned(), 1)]);
    assert_eq!(out.models[0].model, "opus");
    assert_eq!(out.models[0].ttft_p50_ms, Some(5));
    assert_eq!((buckets[0].api_requests, buckets[1].api_requests), (1, 1));
}
