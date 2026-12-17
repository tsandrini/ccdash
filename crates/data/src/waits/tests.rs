use super::*;
use crate::store::SCHEMA;

const H: i64 = PARKED_AFTER_MS;

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn
}

fn event(conn: &Connection, ts: i64, kind: &str, data: &str) {
    conn.execute(
        "INSERT INTO events (ts, host, session, kind, data) VALUES (?1, 'h', 's', ?2, ?3)",
        params![ts, kind, data],
    )
    .unwrap();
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
    Close::new("prompt", ts, None)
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
        Close::new("tool", 320, Some(20)),
        Close::new("reply", 700, None),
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

#[test]
fn a_task_notification_resumes_rather_than_answers() {
    let conn = db();
    let mut segments = vec![(0, 100, Working), (100, 150, YourTurn)];
    let closes = [Close::new(crate::task_notification::KIND, 150, None)];
    let waits = run(&conn, &mut segments, &closes, (0, 150), false, 0);
    assert_eq!(waits[0].outcome, Outcome::Resumed);
}

#[test]
fn closed_or_left_open_is_parked() {
    let conn = db();
    let mut segments = vec![(0, 100, Working), (100, 150, YourTurn)];
    let closes = [Close::new("end", 150, None)];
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
    event(&conn, 10, "prompt", "{}");
    event(
        &conn,
        50,
        "activity",
        r#"{"from":"working","to":"your_turn"}"#,
    );
    event(&conn, 50, "reply", "{}");
    event(
        &conn,
        50 + H,
        "activity",
        r#"{"from":"your_turn","to":"parked"}"#,
    );
    event(&conn, 60 + H, "prompt", "{}");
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
