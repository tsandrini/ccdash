use serde_json::json;

use super::*;
use crate::{events::put_json, sessions::put};

fn scope(since: i64, until: i64) -> Scope {
    Scope {
        since,
        until,
        now: until,
        workspaces: None,
        hosts: None,
    }
}

fn db() -> Connection {
    crate::store::memory()
}

fn session(conn: &Connection, id: &str, started_at: i64, ended_at: Option<i64>) {
    put(conn, id, "h", "/w", started_at, "title = 'title ' || uuid");
    conn.execute(
        "UPDATE sessions SET ended_at = ?2 WHERE uuid = ?1",
        params![id, ended_at],
    )
    .unwrap();
}

fn transition(conn: &Connection, id: &str, ts: i64, from: &str, to: &str) {
    let went = json!({ "from": from, "state": to });
    put_json(conn, "h", id, ts, "activity", went);
}

#[test]
fn lanes_follow_transitions_and_clip_to_window() {
    let conn = db();
    session(&conn, "a", 0, Some(500));
    transition(&conn, "a", 50, "idle", "working");
    transition(&conn, "a", 200, "working", "your_turn");
    transition(&conn, "a", 500, "your_turn", "gone");
    // Ended before the window starts.
    session(&conn, "old", 0, Some(90));

    let h = history(&conn, &scope(100, 1_000), &[]).unwrap();
    assert_eq!(h.lanes.len(), 1);
    // Closed without another prompt: parked.
    assert_eq!(
        h.lanes[0].segments,
        vec![(100, 200, Activity::Working), (200, 500, Activity::Parked)]
    );
    assert_eq!(h.lanes[0].label, "title a");
}

#[test]
fn quiet_sessions_show_in_past_windows() {
    let conn = db();
    session(&conn, "a", 0, None);
    transition(&conn, "a", 5_000, "idle", "working");
    let h = history(&conn, &scope(1_000, 2_000), &[]).unwrap();
    assert_eq!(h.lanes[0].segments, vec![(1_000, 2_000, Activity::Idle)]);
}

#[test]
fn background_sessions_never_wait_on_you() {
    let conn = db();
    let set = "title = 't', kind = 'background', ended_at = 500";
    put(&conn, "bg", "h", "/w", 0, set);
    transition(&conn, "bg", 0, "idle", "working");
    transition(&conn, "bg", 100, "working", "your_turn");
    transition(&conn, "bg", 500, "your_turn", "gone");
    // A 1 s session that never worked, like the resume picker.
    session(&conn, "stub", 600, Some(1600));
    transition(&conn, "stub", 1600, "idle", "gone");

    let h = history(&conn, &scope(0, 2_000), &[]).unwrap();
    assert_eq!(h.lanes.len(), 1);
    assert!(h.lanes[0].background);
    assert_eq!(
        h.lanes[0].segments,
        vec![(0, 100, Activity::Working), (100, 500, Activity::Idle)]
    );
}

#[test]
fn usage_buckets_and_cost() {
    let conn = db();
    session(&conn, "new", 150, None);
    session(&conn, "old", 0, None);
    for (ts, session, cost, five) in [
        (120, "old", 1.0, 10.0),
        (180, "old", 1.5, 12.0),
        (160, "new", 0.2, 11.0),
        (190, "new", 0.4, 13.0),
    ] {
        crate::samples::put(&conn, "h", session, ts, &format!("cost_usd = {cost}"));
        for (key, used_pct) in [(FIVE_HOUR, five), (SEVEN_DAY, 30.0), ("Fable", 90.0)] {
            let limit = crate::model::Limit {
                used_pct,
                resets_at: 0,
            };
            crate::limit_readings::put(&conn, None, ts, key, &limit).unwrap();
        }
    }
    for (ts, name, ok) in [
        (150, "Bash", true),
        (160, "Bash", false),
        (170, "Read", true),
    ] {
        let call = json!({ "tool": name, "summary": "", "ok": ok });
        put_json(&conn, "h", "new", ts, "tool", call);
    }
    let h = history(&conn, &scope(100, 100 + 288 * 60_000), &[]).unwrap();
    assert_eq!(
        h.tools,
        [
            ToolCount {
                name: "Bash".into(),
                calls: 2,
                failed: 1
            },
            ToolCount {
                name: "Read".into(),
                calls: 1,
                failed: 0
            },
        ]
    );
    assert!((h.cost_usd - 0.9).abs() < 1e-9);
    assert_eq!(h.usage.len(), 1);
    assert_eq!(
        (h.usage[0].five_hour, h.usage[0].seven_day),
        (Some(13.0), Some(30.0))
    );
    assert_eq!(h.hosts.len(), 1);
    assert_eq!(h.hosts[0].host, "h");
    assert!((h.hosts[0].cost_usd - 0.9).abs() < 1e-9);
}

#[test]
fn totals_split_by_host() {
    let conn = db();
    session(&conn, "a", 0, None);
    put(&conn, "b", "other", "/w", 0, "title = 'b'");
    transition(&conn, "a", 100, "idle", "working");
    let went = json!({ "from": "idle", "state": "working" });
    put_json(&conn, "other", "b", 100, "activity", went);
    put_json(&conn, "other", "b", 100, "prompt", json!({ "text": "x" }));
    let h = history(&conn, &scope(0, 1_000), &[]).unwrap();
    assert_eq!(h.lanes.len(), 2);
    assert_eq!(h.prompts, 1);
    let by: Vec<(&str, u32, i64)> = h
        .hosts
        .iter()
        .map(|x| (x.host.as_str(), x.sessions, x.prompts))
        .collect();
    assert_eq!(by, [("h", 1, 0), ("other", 1, 1)]);
    let one = history(
        &conn,
        &Scope {
            hosts: Some(vec!["other".into()]),
            ..scope(0, 1_000)
        },
        &[],
    )
    .unwrap();
    assert_eq!(one.lanes.len(), 1);
    assert_eq!(one.lanes[0].host, "other");
    assert_eq!(one.hosts.len(), 1);
    let both = Scope {
        hosts: Some(vec!["h".into(), "other".into()]),
        ..scope(0, 1_000)
    };
    let both = history(&conn, &both, &[]).unwrap();
    assert_eq!((both.lanes.len(), both.hosts.len()), (2, 2));
}
