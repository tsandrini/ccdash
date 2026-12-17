use super::*;

fn lane(segments: Vec<(i64, i64, Activity)>) -> Lane {
    Lane {
        id: "x".into(),
        label: "x".into(),
        host: "h".into(),
        cwd: "/w".into(),
        live: false,
        background: false,
        segments,
        waits: Vec::new(),
    }
}

#[test]
fn counts_overlap_and_time_blocked_on_you() {
    let m = 60_000;
    let lanes = [
        lane(vec![
            (0, 10 * m, Activity::Working),
            (10 * m, 20 * m, Activity::YourTurn),
        ]),
        lane(vec![
            (5 * m, 15 * m, Activity::Working),
            (15 * m, 20 * m, Activity::Permission),
        ]),
    ];
    let p = parallel(&lanes, 0, 30 * m);
    assert_eq!(p.peak_working, 2);
    assert_eq!(p.working_time[..2], [10 * m, 5 * m]);
    assert_eq!(p.busy_ms, 15 * m);
    assert_eq!(p.working_ms, 20 * m);
    // 10–15 one waits while one works; 15–20 both wait, none work.
    assert_eq!(
        (p.waiting_ms, p.blocked_ms, p.peak_waiting),
        (10 * m, 5 * m, 2)
    );
    assert_eq!(p.series.len(), 30);
    assert_eq!(p.series[7], (7 * m, 2.0, 2, 0.0, 0));
    assert_eq!(p.series[25], (25 * m, 0.0, 0, 0.0, 0));

    let parked = [lane(vec![(0, 120 * m, Activity::Parked)])];
    assert_eq!(parallel(&parked, 0, 120 * m).waiting_ms, 0);
}
