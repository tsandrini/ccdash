use serde_json::json;

use super::*;
use crate::telemetry::put_json;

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
        hosts: None,
    };
    let sums = |buckets: &mut [Bucket], uses: &mut Uses| {
        telemetry(&conn, &scope, &clock, buckets, uses).unwrap()
    };
    let mut buckets = vec![Bucket::default(), Bucket::default()];
    crate::sessions::put(&conn, "in", "desk", "/w/app", 1, "");
    crate::sessions::put(&conn, "out", "desk", "/x", 1, "");
    crate::store::put_in(&conn, "in", "w", Some("app"));
    crate::store::put_in(&conn, "out", "x", None);
    let mut uses = Uses::of(&conn).unwrap();
    assert!(sums(&mut buckets, &mut uses).is_none(), "nothing was sent");
    let request = |cost: f64, ms: i64| {
        json!({ "input": 1, "output": 2, "cache_read": 3, "cache_write": 4,
            "cost": cost, "ms": ms, "ttft": 5, "model": "opus", "source": "main" })
    };
    for (at, session, name, data) in [
        (10, "in", "api_request", request(0.5, 100)),
        (110, "in", "api_request", request(1.0, 300)),
        (120, "out", "api_request", request(9.0, 1)),
        (130, "in", "api_error", json!({ "status": "529" })),
        (140, "in", "commit", json!({ "n": 2 })),
        (150, "in", "of_a_newer_ccdash", json!({ "n": 7 })),
        (
            160,
            "in",
            "active_time",
            json!({ "type": "user", "secs": 1.5 }),
        ),
        (
            161,
            "in",
            "active_time",
            json!({ "type": "cli", "secs": 9 }),
        ),
        (
            170,
            "in",
            "edit_decision",
            json!({ "language": "Rust", "decision": "accept", "n": 3 }),
        ),
        (
            171,
            "in",
            "edit_decision",
            json!({ "language": "Rust", "decision": "reject", "n": 1 }),
        ),
        (
            180,
            "in",
            "tool_decision",
            json!({ "source": "config", "decision": "accept" }),
        ),
        (190, "in", "pull_request", json!({ "n": 1 })),
        (500, "in", "commit", json!({ "n": 1 })),
    ] {
        put_json(&conn, "desk", session, at, name, data);
    }
    let out = sums(&mut buckets, &mut uses).unwrap();
    assert_eq!(out.last_at, 500, "of any range");
    assert_eq!((out.requests, out.errors, out.commits), (2, 1, 2));
    assert_eq!(out.pull_requests, 1);
    assert_eq!((out.active_user_secs, out.active_cli_secs), (1.5, 9.0));
    assert_eq!((out.edits[0].accepted, out.edits[0].rejected), (3, 1));
    assert_eq!(
        (out.decisions.len(), out.decisions[0].source.as_str()),
        (1, "config")
    );
    assert_eq!((out.tokens_input, out.tokens_cache_write), (2, 8));
    assert!((out.cost_usd - 1.5).abs() < 1e-9);
    assert_eq!(out.errors_by_status, [("529".to_owned(), 1)]);
    assert_eq!(out.models[0].model, "opus");
    assert_eq!(out.models[0].ttft_p50_ms, Some(5));
    assert_eq!((buckets[0].api_requests, buckets[1].api_requests), (1, 1));
}
