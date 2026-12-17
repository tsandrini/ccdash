use super::*;
use crate::waits::Wait;

#[test]
fn waits_split_by_outcome() {
    let h = PARKED_AFTER_MS;
    let wait = |start, end, outcome| Wait {
        start,
        end,
        outcome,
    };
    let lane = Lane {
        id: "a".into(),
        label: "a".into(),
        host: "h".into(),
        cwd: "/w".into(),
        live: true,
        background: false,
        segments: vec![
            (0, 10, Activity::Permission),
            (10, 20, Activity::Working),
            (20, 80, Activity::YourTurn),
        ],
        waits: vec![
            wait(20, 80, Outcome::Answered),
            wait(100, 100 + 2 * h, Outcome::CameBack),
            wait(-h, 50, Outcome::Finished),
        ],
    };
    let clock = Clock {
        offset_ms: 0,
        bucket_ms: 10 * h,
        origin_ms: 0,
        first: 0,
        count: 1,
    };
    let mut buckets = vec![Bucket::default()];
    let (w, responses) = waiting(&[lane], (0, 10 * h), &clock, &mut buckets);
    assert_eq!(w.answered, Tally { waits: 1, ms: 60 });
    // Clipped to the range.
    assert_eq!(w.finished, Tally { waits: 1, ms: 50 });
    assert_eq!(w.late[0].ms, 2 * h);
    assert_eq!(w.answer_p50_ms, Some(60));
    assert_eq!(
        (buckets[0].answers, buckets[0].answer_p50_ms),
        (1, Some(60))
    );
    assert_eq!(responses, [10, 60]);
}
