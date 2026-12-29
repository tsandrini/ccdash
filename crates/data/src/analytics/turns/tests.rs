use serde_json::json;

use super::*;
use crate::{db::Id, events::Happened};

fn ev(at: i64, kind: &str, fields: serde_json::Value) -> Happened {
    Happened {
        id: Id::new(at),
        at,
        event: serde_json::from_value(json!({ kind: fields })).unwrap(),
    }
}

#[test]
fn union_of_spans() {
    assert_eq!(covered(vec![(0, 10), (5, 15), (20, 25)]), 20);
    assert_eq!(covered(vec![(0, 10), (2, 3)]), 10);
    assert_eq!(covered(vec![]), 0);
}

#[test]
fn turns_split_into_claude_tools_and_permission() {
    let clock = Clock {
        offset_ms: 0,
        bucket_ms: 1_000_000,
        origin_ms: 0,
        first: 0,
        count: 1,
    };
    let mut buckets = vec![Bucket::default()];
    let session = SessionEvents {
        id: "a".into(),
        host: "h".into(),
        cwd: "/w".into(),
        label: "a".into(),
        events: vec![
            ev(0, "prompt", json!({})),
            // Two parallel reads, 10–30 and 20–40.
            ev(
                30,
                "tool",
                json!({"tool": "Read", "summary": "x", "ms": 20, "ok": true}),
            ),
            ev(
                40,
                "tool",
                json!({"tool": "Read", "summary": "y", "ms": 20, "ok": true}),
            ),
            ev(
                50,
                "activity",
                json!({"from": "working", "state": "permission"}),
            ),
            ev(
                70,
                "activity",
                json!({"from": "permission", "state": "working"}),
            ),
            ev(
                90,
                "tool",
                json!({
                    "tool": "Bash", "summary": "direnv exec . cargo test", "ms": 20, "ok": false
                }),
            ),
            ev(100, "reply", json!({})),
        ],
    };
    let a = anatomy(&[session], &clock, &mut buckets);
    assert_eq!(a.turns, 1);
    // Tools 10–40 and 70–90 (50 ms), permission 50–70, Claude the rest.
    assert_eq!((a.claude_ms, a.tools_ms, a.permission_ms), (30, 50, 20));
    assert_eq!(buckets[0].turn_tools_ms, 50);
    assert_eq!(a.failing[0].name, "cargo test");
    assert_eq!(a.commands[0].failed, 1);
    assert_eq!(a.tools[0].name, "Read");
    assert_eq!(a.slowest.len(), 3);
}

#[test]
fn a_task_notification_starts_a_turn() {
    let clock = Clock {
        offset_ms: 0,
        bucket_ms: 1_000_000,
        origin_ms: 0,
        first: 0,
        count: 1,
    };
    let mut buckets = vec![Bucket::default()];
    let session = SessionEvents {
        id: "a".into(),
        host: "h".into(),
        cwd: "/w".into(),
        label: "a".into(),
        events: vec![
            ev(0, "prompt", json!({})),
            ev(10, "reply", json!({})),
            ev(100, "task_notification", json!({})),
            ev(130, "reply", json!({})),
        ],
    };
    let a = anatomy(&[session], &clock, &mut buckets);
    assert_eq!((a.turns, a.claude_ms), (2, 40));
}

#[test]
fn the_last_failure_is_the_latest_of_all_the_sessions() {
    let clock = Clock {
        offset_ms: 0,
        bucket_ms: 1_000_000,
        origin_ms: 0,
        first: 0,
        count: 1,
    };
    let mut buckets = vec![Bucket::default()];
    let failed = |id: &str, at: i64| SessionEvents {
        id: id.into(),
        host: "h".into(),
        cwd: "/w".into(),
        label: id.into(),
        events: vec![ev(
            at,
            "tool",
            json!({"tool": "Read", "summary": "x", "ms": 1, "ok": false}),
        )],
    };
    let a = anatomy(
        &[failed("later", 70), failed("earlier", 30)],
        &clock,
        &mut buckets,
    );
    assert_eq!(a.tools[0].last_failed_at, Some(70));
}
