use rusqlite::params;
use serde_json::json;

use super::*;
use crate::db::record::select;

#[test]
fn a_record_is_taken_apart() {
    let conn = crate::store::memory();
    // numbers come as floats, one that is not known as null
    put_json(
        &conn,
        "desk",
        "s",
        1,
        "api_request",
        json!({ "model": "claude-opus-5-5", "source": "compact", "ms": 2300.0, "ttft": null,
            "input": 120.0, "output": -1.0, "cache_read": 48000.0, "cost": 0.25 }),
    );
    put_json(
        &conn,
        "desk",
        "s",
        2,
        "api_error",
        json!({ "status": 529, "ms": 10.0 }),
    );
    let requests = select::<ApiRequestRecord>(&conn, "ORDER BY at", []).unwrap();
    let [answered, failed] = &requests[..] else {
        panic!("{requests:?}")
    };
    assert_eq!(answered.model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!((answered.ms, answered.ttft_ms), (Some(2300), None));
    assert_eq!(
        (
            answered.input_tokens,
            answered.output_tokens,
            answered.cache_read_tokens,
            answered.cache_write_tokens,
            answered.cost_usd,
        ),
        (120, 0, 48_000, 0, Some(0.25))
    );
    assert!(answered.ok && !failed.ok);
    assert_eq!(failed.status.as_deref(), Some("529"));

    for (at, name, data) in [
        (3, "active_time", json!({ "type": "user", "secs": 1.5 })),
        (4, "commit", json!({ "n": 2.0 })),
        (
            5,
            "tool_decision",
            json!({ "tool": "Bash", "decision": "reject", "source": "hook" }),
        ),
        (6, "of_a_newer_ccdash", json!({ "what": "ever" })),
    ] {
        put_json(&conn, "desk", "s", at, name, data);
    }
    let metrics = select::<MetricRecord>(&conn, "WHERE at < ?1 ORDER BY at", params![9]).unwrap();
    let told: Vec<_> = metrics
        .iter()
        .map(|m| (m.kind.as_str(), m.value, m.source.as_deref()))
        .collect();
    assert_eq!(
        told,
        [
            ("active_time", 1.5, Some("user")),
            ("commit", 2.0, None),
            ("tool_decision", 1.0, Some("hook")),
            ("of_a_newer_ccdash", 1.0, None),
        ]
    );
    assert_eq!(metrics[2].tool.as_deref(), Some("Bash"));
    assert_eq!(metrics[2].decision.as_deref(), Some("reject"));
}
