use super::*;

const MINUTE_MS: i64 = 60_000;
const WEEK_MS: i64 = 7 * DAY_MS;
/// A Thursday, 01:00 UTC: the weekly reset of the real readings below.
const RESET: i64 = 20_440 * DAY_MS + HOUR_MS;

/// 7-day readings `(ms, percent)` on the weekly schedule through `RESET`.
fn weekly(points: &[(i64, f64)]) -> Vec<Reading> {
    points
        .iter()
        .map(|&(ts, pct)| Reading {
            ts,
            pct,
            ends: Some(next_reset(RESET, ts, WEEK_MS)),
        })
        .collect()
}

fn spans(h: &LimitHistory) -> Vec<(i64, i64, f64, bool)> {
    h.windows
        .iter()
        .map(|w| (w.start, w.end, w.peak, w.open))
        .collect()
}

#[test]
fn the_next_reset_is_on_the_schedule() {
    assert_eq!(next_reset(RESET, RESET - 1, WEEK_MS), RESET);
    assert_eq!(next_reset(RESET, RESET, WEEK_MS), RESET + WEEK_MS);
    assert_eq!(
        next_reset(RESET, RESET - 3 * WEEK_MS + 5, WEEK_MS),
        RESET - 2 * WEEK_MS
    );
    assert_eq!(
        next_reset(RESET, RESET + 9 * DAY_MS, WEEK_MS),
        RESET + 2 * WEEK_MS
    );
}

#[test]
fn weeks_follow_the_schedule_and_leave_stale_readings_out() {
    let prev = RESET - WEEK_MS;
    let readings = weekly(&[
        (prev + 2 * HOUR_MS, 5.0),
        (prev + 2 * DAY_MS, 30.0),
        (prev + 4 * DAY_MS, 50.0),
        // an idle session's older number, then fresh ones again
        (prev + 4 * DAY_MS + 5 * MINUTE_MS, 20.0),
        (prev + 4 * DAY_MS + 10 * MINUTE_MS, 50.0),
        (prev + 4 * DAY_MS + 20 * MINUTE_MS, 51.0),
        (RESET - HOUR_MS, 60.0),
        // the week before's number, from a session idle across the reset
        (RESET + 8 * HOUR_MS, 58.0),
        (RESET + 8 * HOUR_MS + 4 * MINUTE_MS, 1.0),
        (RESET + 8 * HOUR_MS + 10 * MINUTE_MS, 2.0),
        (RESET + DAY_MS, 10.0),
    ]);
    let now = RESET + DAY_MS + HOUR_MS;
    let h = history("seven_day", WEEK_MS, &readings, (prev, now, now), 0).unwrap();
    assert_eq!(
        spans(&h),
        [
            (prev, RESET, 60.0, false),
            (RESET, RESET + WEEK_MS, 10.0, true)
        ]
    );
    assert_eq!(h.windows[0].last, RESET - HOUR_MS);
    assert_eq!(h.windows[0].full_at, None);
    assert_eq!(
        h.windows[1].curve,
        [
            (0, 0.0),
            (8 * HOUR_MS + 10 * MINUTE_MS, 2.0),
            (DAY_MS, 10.0)
        ],
        "a window opened at a reset climbs from nothing, one point per two hours"
    );
    assert_eq!(
        h.windows[0].curve[0],
        (2 * HOUR_MS, 5.0),
        "the first window of the readings starts at its first one"
    );

    let spent = h.spent.unwrap();
    let total: f64 = spent.days.iter().map(|d| d.1).sum();
    // 25 + 20 + 1 + 9 in the first week (its first 5 came before the
    // readings), 1 + 1 + 8 in the second.
    assert_eq!(total, 65.0);
    assert_eq!(spent.days.len(), 9, "every local day of the range");
    assert_eq!(spent.days[0].0, prev - HOUR_MS, "local midnight");
    assert_eq!(spent.heatmap.iter().flatten().sum::<f64>(), 65.0);
}

#[test]
fn a_real_week_with_an_early_reset_and_idle_sessions() {
    // The hub's 7-day readings on 16 and 17 December 2026, minutes from
    // the hour before the weekly reset: the limit fell from 53 to 4 in the
    // afternoon and reset on schedule in the night, while idle sessions
    // kept repeating 11, 13 and 15.
    let base = RESET - HOUR_MS;
    #[rustfmt::skip]
    let minutes: &[(i64, f64)] = &[
        (-706, 46.0), (-648, 46.0), (-642, 46.0), (-639, 46.0), (-616, 50.0), (-613, 50.0),
        (-610, 50.0), (-607, 51.0), (-593, 52.0), (-590, 52.0), (-587, 52.0), (-584, 53.0),
        (-581, 53.0), (-578, 53.0), (-575, 4.0), (-572, 4.0), (-569, 5.0), (-566, 6.0),
        (-563, 6.0), (-560, 6.0), (-558, 7.0), (-555, 7.0), (-552, 7.0), (-549, 7.0),
        (-546, 7.0), (-543, 8.0), (-540, 8.0), (-537, 8.0), (-534, 8.0), (-531, 8.0),
        (-528, 8.0), (-525, 4.0), (-517, 8.0), (-514, 8.0), (-511, 8.0), (-508, 8.0),
        (-505, 8.0), (-502, 9.0), (-499, 9.0), (-496, 9.0), (-493, 9.0), (-490, 9.0),
        (-488, 10.0), (-485, 10.0), (-482, 10.0), (-479, 9.0), (-476, 11.0), (-473, 11.0),
        (-470, 11.0), (-467, 12.0), (-464, 12.0), (-461, 12.0), (-458, 12.0), (-455, 12.0),
        (-453, 12.0), (-450, 13.0), (-447, 13.0), (-444, 13.0), (-441, 13.0), (-438, 13.0),
        (-435, 13.0), (-432, 13.0), (-423, 11.0), (-420, 13.0), (-418, 13.0), (-415, 13.0),
        (-409, 11.0), (-403, 13.0), (-394, 13.0), (-388, 13.0), (-385, 13.0), (-383, 13.0),
        (-380, 13.0), (-377, 13.0), (-374, 13.0), (-371, 14.0), (-368, 14.0), (-365, 15.0),
        (-356, 15.0), (-350, 13.0), (-339, 4.0), (-336, 17.0), (-321, 18.0), (-318, 19.0),
        (-315, 19.0), (-310, 19.0), (-304, 15.0), (-298, 15.0), (-289, 13.0), (-286, 20.0),
        (-283, 21.0), (-280, 21.0), (-278, 21.0), (-275, 21.0), (-269, 21.0), (-266, 21.0),
        (-263, 21.0), (-260, 21.0), (-254, 22.0), (-251, 22.0), (-248, 22.0), (-231, 15.0),
        (-225, 13.0), (-213, 25.0), (-196, 26.0), (-193, 26.0), (-190, 26.0), (-187, 26.0),
        (-184, 26.0), (-167, 15.0), (-161, 26.0), (-158, 27.0), (-152, 27.0), (-149, 27.0),
        (-146, 27.0), (-129, 11.0), (-120, 29.0), (-117, 29.0), (-114, 30.0), (-111, 30.0),
        (-108, 15.0), (-103, 13.0), (-97, 30.0), (-73, 11.0), (-53, 31.0), (-50, 31.0),
        (-47, 31.0), (-44, 31.0), (-41, 31.0), (-38, 31.0), (-35, 32.0), (-33, 32.0),
        (-30, 32.0), (-27, 32.0), (-18, 11.0), (11, 15.0), (17, 32.0), (32, 32.0),
        (58, 32.0), (70, 15.0), (84, 0.0), (93, 0.0), (96, 1.0), (99, 1.0),
    ];
    let points: Vec<(i64, f64)> = minutes
        .iter()
        .map(|&(m, v)| (base + m * MINUTE_MS, v))
        .collect();
    let now = base + 100 * MINUTE_MS;
    let since = base - 12 * HOUR_MS;
    let h = history("seven_day", WEEK_MS, &weekly(&points), (since, now, now), 0).unwrap();
    let early = base - 575 * MINUTE_MS;
    assert_eq!(
        spans(&h),
        [
            (RESET - WEEK_MS, early, 53.0, false),
            (early, RESET, 32.0, false),
            (RESET, RESET + WEEK_MS, 1.0, true),
        ]
    );
    let spent: f64 = h.spent.unwrap().days.iter().map(|d| d.1).sum();
    assert_eq!(spent, 7.0 + 32.0 + 1.0, "46 → 53, 0 → 32, 0 → 1");
}

#[test]
fn five_hour_windows_run_their_length_when_the_reset_is_not_known() {
    let h5 = 5 * HOUR_MS;
    let t = RESET;
    let five = |points: &[(i64, f64)]| -> Vec<Reading> {
        points
            .iter()
            .map(|&(ts, pct)| Reading {
                ts,
                pct,
                ends: None,
            })
            .collect()
    };
    let readings = five(&[
        (t, 1.0),
        (t + HOUR_MS, 2.0),
        // the next window, without a fall to tell it
        (t + h5 + HOUR_MS, 1.0),
        (t + h5 + 2 * HOUR_MS, 40.0),
        (t + h5 + 2 * HOUR_MS + MINUTE_MS, 41.0),
        (t + h5 + 2 * HOUR_MS + 30 * MINUTE_MS, 70.0),
        (t + h5 + 2 * HOUR_MS + 50 * MINUTE_MS, 98.0),
        (t + h5 + 3 * HOUR_MS, 100.0),
        (t + h5 + 3 * HOUR_MS + 5 * MINUTE_MS, 100.0),
        // a stale reading as the last of the window: no window of its own
        (t + h5 + 4 * HOUR_MS, 12.0),
        (t + 3 * h5, 3.0),
    ]);
    let now = t + 3 * h5 + HOUR_MS;
    let h = history("five_hour", h5, &readings, (t, now, now), 0).unwrap();
    assert_eq!(
        spans(&h),
        [
            (t, t + h5, 2.0, false),
            (t + h5 + HOUR_MS, t + 2 * h5 + HOUR_MS, 100.0, false),
            (t + 3 * h5, t + 4 * h5, 3.0, true),
        ]
    );
    assert_eq!(h.windows[1].full_at, Some(t + h5 + 3 * HOUR_MS));
    assert!(h.spent.is_none(), "only weekly limits say when");
    assert!(h.windows.iter().all(|w| w.curve.is_empty()));
}

#[test]
fn a_five_hour_window_read_late_keeps_its_readings_at_an_early_fall() {
    let h5 = 5 * HOUR_MS;
    let t = RESET;
    for (a, b) in [(80.0, 50.0), (100.0, 100.0)] {
        let readings: Vec<Reading> = [
            (t, 10.0),
            (t + HOUR_MS, a / 2.0),
            (t + 2 * HOUR_MS, a),
            // the next window, first read 20 minutes after it opened
            (t + 6 * HOUR_MS + 20 * MINUTE_MS, 2.0),
            (t + 7 * HOUR_MS, b * 0.4),
            (t + 8 * HOUR_MS, b * 0.8),
            (t + 10 * HOUR_MS, b),
            // its reset, ahead of where its first reading puts it
            (t + 11 * HOUR_MS, 2.0),
            (t + 11 * HOUR_MS + 10 * MINUTE_MS, 4.0),
            (t + 11 * HOUR_MS + 30 * MINUTE_MS, 6.0),
        ]
        .into_iter()
        .map(|(ts, pct)| Reading {
            ts,
            pct,
            ends: None,
        })
        .collect();
        let now = t + 12 * HOUR_MS;
        let h = history("five_hour", h5, &readings, (t, now, now), 0).unwrap();
        assert_eq!(
            spans(&h),
            [
                (t, t + h5, a, false),
                (t + 6 * HOUR_MS + 20 * MINUTE_MS, t + 11 * HOUR_MS, b, false),
                (t + 11 * HOUR_MS, t + 11 * HOUR_MS + h5, 6.0, true),
            ],
            "peaks {a} and {b}"
        );
        assert_eq!(
            h.windows[1].full_at.is_some(),
            b >= 100.0,
            "peaks {a} and {b}"
        );
    }
}

#[test]
fn the_live_reset_places_the_open_five_hour_window() {
    let h5 = 5 * HOUR_MS;
    let ends = RESET + 3 * HOUR_MS;
    // the readings of the live window know its reset, the older ones not
    let readings: Vec<Reading> = [
        (RESET - 4 * HOUR_MS, 30.0, None),
        (RESET - 3 * HOUR_MS, 31.0, None),
        (RESET - 2 * HOUR_MS + 10 * MINUTE_MS, 2.0, Some(ends)),
        (RESET, 9.0, Some(ends)),
    ]
    .into_iter()
    .map(|(ts, pct, ends)| Reading { ts, pct, ends })
    .collect();
    let now = RESET + HOUR_MS;
    let h = history("five_hour", h5, &readings, (RESET - h5, now, now), 0).unwrap();
    assert_eq!(
        spans(&h),
        [
            (RESET - 4 * HOUR_MS, RESET - 2 * HOUR_MS, 31.0, false),
            (RESET - 2 * HOUR_MS, ends, 9.0, true),
        ]
    );
}

#[test]
fn scoped_windows_are_the_servers_resets() {
    let next = RESET + WEEK_MS;
    let readings: Vec<Reading> = [
        (RESET - 3 * DAY_MS, 40.0, RESET),
        (RESET - DAY_MS, 100.0, RESET),
        (RESET - HOUR_MS, 100.0, RESET),
        (RESET + 10 * MINUTE_MS, 0.0, next),
        (RESET + DAY_MS, 22.0, next),
    ]
    .into_iter()
    .map(|(ts, pct, e)| Reading {
        ts,
        pct,
        ends: Some(e),
    })
    .collect();
    let now = RESET + DAY_MS + HOUR_MS;
    // a range that starts after the first window ended leaves it out
    let h = history("Fable", WEEK_MS, &readings, (RESET, now, now), 0).unwrap();
    assert_eq!(spans(&h), [(RESET, next, 22.0, true)]);
    let h = history("Fable", WEEK_MS, &readings, (RESET - DAY_MS, now, now), 0).unwrap();
    assert_eq!(h.windows.len(), 2);
    assert_eq!(h.windows[0].full_at, Some(RESET - DAY_MS));
    assert_eq!(
        h.spent.unwrap().days.iter().map(|d| d.1).sum::<f64>(),
        60.0 + 22.0
    );
    assert!(
        history("Fable", WEEK_MS, &readings, (next, next + DAY_MS, now), 0).is_none(),
        "no window in the range"
    );
}

#[test]
fn days_and_hours_are_local() {
    // 23:30 UTC on a Thursday is 00:30 on Friday an hour east.
    let ts = RESET - HOUR_MS - 30 * MINUTE_MS + DAY_MS;
    let readings = weekly(&[(ts - 2 * HOUR_MS, 0.0), (ts, 6.0)]);
    let h = history(
        "seven_day",
        WEEK_MS,
        &readings,
        (RESET, RESET + 2 * DAY_MS, RESET),
        60,
    )
    .unwrap();
    let spent = h.spent.unwrap();
    assert_eq!(
        spent.days.iter().map(|d| d.1).collect::<Vec<_>>(),
        [0.0, 6.0, 0.0]
    );
    assert_eq!(spent.heatmap[4][0], 6.0, "Friday, 00:00 to 01:00");
}

#[test]
fn echoes_of_the_week_before_are_dropped_and_a_later_fall_is_a_reset() {
    let prev = RESET - WEEK_MS;
    let mut points = vec![(prev + HOUR_MS, 10.0), (RESET - HOUR_MS, 56.0)];
    // two sessions idle across the reset report 54 and 56 in the morning
    // before the first fresh reading
    points.extend([
        (RESET + MINUTE_MS, 54.0),
        (RESET + 8 * HOUR_MS, 56.0),
        (RESET + 9 * HOUR_MS, 0.0),
        (RESET + 9 * HOUR_MS + 10 * MINUTE_MS, 1.0),
    ]);
    // then the week climbs, short of the week before, and falls on day 5
    // (another account): a window of its own
    for h in 1..100 {
        points.push((
            RESET + 9 * HOUR_MS + h * HOUR_MS,
            1.0 + f64::from(h as u8) / 2.0,
        ));
    }
    let fall = RESET + 5 * DAY_MS;
    points.extend([
        (fall, 16.0),
        (fall + 10 * MINUTE_MS, 16.0),
        (fall + 2 * HOUR_MS, 20.0),
    ]);
    let now = fall + 3 * HOUR_MS;
    let h = history("seven_day", WEEK_MS, &weekly(&points), (prev, now, now), 0).unwrap();
    assert_eq!(
        spans(&h),
        [
            (prev, RESET, 56.0, false),
            (RESET, fall, 50.5, false),
            (fall, RESET + WEEK_MS, 20.0, true),
        ]
    );
    assert_eq!(
        h.windows[1].curve[..2],
        [(0, 0.0), (9 * HOUR_MS + 10 * MINUTE_MS, 1.0)]
    );
    let spent: f64 = h.spent.unwrap().days.iter().map(|d| d.1).sum();
    assert_eq!(spent, 46.0 + 50.5 + 20.0);
}
