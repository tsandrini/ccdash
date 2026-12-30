use serde_json::{Value, json};

use super::*;

const H: i64 = PARKED_AFTER_MS;

fn db() -> Connection {
    crate::store::memory()
}

fn event(conn: &Connection, ts: i64, kind: &str, data: Value) {
    crate::events::put_json(conn, "h", "s", ts, kind, data);
}

fn run(
    conn: &Connection,
    segments: &mut Vec<Segment>,
    closes: &[Close],
    (since, until): (i64, i64),
    live: bool,
    now: i64,
) -> Vec<Wait> {
    let edges = Edges {
        conn,
        session: "s",
        since,
        until,
        live,
        now,
    };
    settle(segments, closes, &edges).unwrap()
}

use Activity::{Idle, Parked, Working, YourTurn};

fn prompt(ts: i64) -> Close {
    Close::new(EventKind::Prompt, ts, None)
}

#[test]
fn a_quick_reply_is_a_wait_on_you_and_a_late_one_is_parked() {
    let conn = db();
    let mut segments = vec![
        (0, 100, Working),
        (100, 200, YourTurn),
        (200, 300, Working),
        (300, 300 + H + 1, YourTurn),
        (300 + H + 1, 400 + H, Working),
    ];
    let closes = [prompt(200), prompt(300 + H + 1)];
    let waits = run(&conn, &mut segments, &closes, (0, 400 + H), false, 0);
    let outcomes: Vec<_> = waits.iter().map(|w| w.outcome).collect();
    assert_eq!(outcomes, [Outcome::Answered, Outcome::CameBack]);
    assert_eq!(segments[1], (100, 200, YourTurn));
    assert_eq!(segments[3], (300, 300 + H + 1, Parked));
}

#[test]
fn working_without_a_prompt_stays_part_of_the_wait() {
    let conn = db();
    // An idle compaction (or a stale poll) at 150–400, the reply at 500.
    let mut segments = vec![
        (0, 100, Working),
        (100, 150, YourTurn),
        (150, 400, Working),
        (400, 500, YourTurn),
        (500, 600, Working),
    ];
    let waits = run(&conn, &mut segments, &[prompt(500)], (0, 600), false, 0);
    assert_eq!(
        waits,
        [Wait {
            start: 100,
            end: 500,
            outcome: Outcome::Answered
        }]
    );
    assert_eq!(
        segments,
        [(0, 100, Working), (100, 500, YourTurn), (500, 600, Working)]
    );
}

#[test]
fn claude_carrying_on_by_itself_never_waited_on_you() {
    let conn = db();
    // Turn ends at 100; a background task wakes Claude, whose tool runs
    // 300–320; a text-only reply at 700 starts a new wait, answered at 800.
    let mut segments = vec![
        (0, 100, Working),
        (100, 300, YourTurn),
        (300, 320, Working),
        (320, 800, YourTurn),
        (800, 900, Working),
    ];
    let closes = [
        Close::new(EventKind::Tool, 320, Some(20)),
        Close::new(EventKind::Reply, 700, None),
        prompt(800),
    ];
    let waits = run(&conn, &mut segments, &closes, (0, 900), false, 0);
    let outcomes: Vec<_> = waits.iter().map(|w| (w.start, w.end, w.outcome)).collect();
    assert_eq!(
        outcomes,
        [
            (100, 300, Outcome::Resumed),
            (320, 700, Outcome::Resumed),
            (700, 800, Outcome::Answered)
        ]
    );
    assert_eq!(segments[1], (100, 300, Idle));
    assert_eq!(segments[3], (320, 700, Idle));
    assert_eq!(segments[4], (700, 800, YourTurn));
}

/// A tool call from `at` to `ts`.
fn call(at: i64, ts: i64) -> Close {
    Close::new(EventKind::Tool, ts, Some(ts - at))
}

#[test]
fn a_call_that_runs_in_the_background_is_claude_at_work() {
    let conn = db();
    // Handed over at 100 while a subagent goes on: a call that ran already,
    // then two at once. You prompt long after the last.
    let mut segments = vec![
        (0, 100, Working),
        (100, 60_000, YourTurn),
        (60_000, 60_100, Working),
    ];
    let closes = [
        call(50, 20_000),
        call(20_500, 40_000),
        call(30_000, 45_000),
        prompt(60_000),
    ];
    let waits = run(&conn, &mut segments, &closes, (0, 60_100), false, 0);
    let outcomes: Vec<_> = waits.iter().map(|w| (w.start, w.end, w.outcome)).collect();
    assert_eq!(
        outcomes,
        [
            (20_000, 20_500, Outcome::Resumed),
            (45_000, 60_000, Outcome::Answered)
        ],
        "a wait for each time nothing ran, none for a call's milliseconds"
    );
    assert_eq!(
        segments,
        [
            (0, 100, Working),
            (100, 45_000, Idle),
            (45_000, 60_000, YourTurn),
            (60_000, 60_100, Working)
        ]
    );
}

#[test]
fn a_call_that_runs_over_an_edge_of_the_range_is_claude_at_work_there_too() {
    let conn = db();
    event(&conn, 100, "reply", json!({}));
    event(
        &conn,
        9_000,
        "tool",
        json!({"tool": "Bash", "summary": "ls", "ok": true, "ms": 7_000}),
    );
    // Range 1000..5000: a call from 500 to 1500, another from 2000 to 9000.
    let mut segments = vec![(1_000, 5_000, YourTurn)];
    let closes = [call(500, 1_500)];
    let waits = run(&conn, &mut segments, &closes, (1_000, 5_000), false, 0);
    assert_eq!(
        waits,
        [Wait {
            start: 1_500,
            end: 2_000,
            outcome: Outcome::Resumed
        }]
    );
    assert_eq!(segments, [(1_000, 5_000, Idle)]);
}

#[test]
fn a_task_notification_resumes_rather_than_answers() {
    let conn = db();
    let mut segments = vec![(0, 100, Working), (100, 150, YourTurn)];
    let closes = [Close::new(EventKind::TaskNotification, 150, None)];
    let waits = run(&conn, &mut segments, &closes, (0, 150), false, 0);
    assert_eq!(waits[0].outcome, Outcome::Resumed);
}

#[test]
fn closed_or_left_open_is_parked() {
    let conn = db();
    let mut segments = vec![(0, 100, Working), (100, 150, YourTurn)];
    let closes = [Close::new(EventKind::End, 150, None)];
    let waits = run(&conn, &mut segments, &closes, (0, 150), false, 0);
    assert_eq!(waits[0].outcome, Outcome::Finished);
    assert_eq!(segments[1], (100, 150, Parked));

    let open = |now| {
        let mut segments = vec![(0, 100, Working), (100, now, YourTurn)];
        run(&conn, &mut segments, &[], (0, now), true, now)[0].outcome
    };
    assert_eq!(open(100 + H - 1), Outcome::Waiting);
    assert_eq!(open(100 + H), Outcome::LeftOpen);
}

#[test]
fn waits_cut_by_the_range_look_past_it() {
    let conn = db();
    event(&conn, 10, "prompt", json!({}));
    event(
        &conn,
        50,
        "activity",
        json!({"from": "working", "state": "your_turn"}),
    );
    event(&conn, 50, "reply", json!({}));
    event(
        &conn,
        50 + H,
        "activity",
        json!({"from": "your_turn", "state": "parked"}),
    );
    event(&conn, 60 + H, "prompt", json!({}));
    // Range 1000..2000 sits inside the wait 50..60 + H.
    let mut segments = vec![(1_000, 2_000, YourTurn)];
    let waits = run(&conn, &mut segments, &[], (1_000, 2_000), true, 70 + H);
    assert_eq!(
        waits,
        [Wait {
            start: 50,
            end: 60 + H,
            outcome: Outcome::CameBack
        }]
    );
    assert_eq!(segments, [(1_000, 2_000, Parked)]);
}
