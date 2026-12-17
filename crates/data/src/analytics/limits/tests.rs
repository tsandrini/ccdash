use super::*;

#[test]
fn forecasts_both_paces() {
    let now = 100 * HOUR_MS;
    // Opened 2 h ago, resets in 3 h; 20 % used, 10 points in the last hour.
    let limit = Limit {
        used_pct: 20.0,
        resets_at: (now + 3 * HOUR_MS) / 1000,
    };
    let readings = [(now - 2 * HOUR_MS, 0.0), (now - HOUR_MS, 10.0)];
    let f = forecast(&limit, now, now, FIVE_HOURS_MS, HOUR_MS, &readings).unwrap();
    assert_eq!(f.pace_avg, Some(10.0));
    assert_eq!(f.pace_recent, Some(10.0));
    assert_eq!(f.at_reset_recent, Some(50.0));
    assert_eq!(f.full_at, None);

    let hot = Limit {
        used_pct: 80.0,
        ..limit
    };
    let readings = [(now - HOUR_MS, 40.0)];
    let f = forecast(&hot, now, now, FIVE_HOURS_MS, HOUR_MS, &readings).unwrap();
    assert_eq!(f.pace_recent, Some(40.0));
    assert_eq!(f.full_at, Some(now + 30 * MINUTE_MS));

    let stale = Limit {
        used_pct: 5.0,
        resets_at: (now - 1000) / 1000,
    };
    assert!(forecast(&stale, now, now, FIVE_HOURS_MS, HOUR_MS, &[]).is_none());
}

#[test]
fn a_workspace_filter_folds_the_rest_into_one_share() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::store::SCHEMA).unwrap();
    let now = 1_000 * HOUR_MS;
    for (id, cwd, cost) in [
        ("a", "/ws/one/repo", 3.0),
        ("b", "/ws/two", 2.0),
        ("c", "/elsewhere", 1.0),
    ] {
        conn.execute(
            "INSERT INTO sessions (id, host, cwd, name, title, kind, started_at, ended_at) VALUES (?1, 'h', ?2, NULL, NULL, 'interactive', ?3, NULL)",
            params![id, cwd, now - HOUR_MS],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO samples (ts, host, session, cost_usd) VALUES (?1, 'h', ?2, ?3)",
            params![now - 1000, id, cost],
        )
        .unwrap();
    }
    let ws = Workspaces::new(&["/ws/one".into(), "/ws/two".into()], "/home/u");
    let scope = |dirs: Option<Vec<String>>| Scope {
        since: now - HOUR_MS,
        until: now,
        now,
        dirs,
        except: Vec::new(),
        host: None,
    };
    let rows = |dirs| {
        shares(&conn, &scope(dirs), now - 2 * HOUR_MS, &ws)
            .unwrap()
            .into_iter()
            .map(|s| (s.workspace, s.other, s.cost_usd))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        rows(None),
        [
            (Some("one".into()), false, 3.0),
            (Some("two".into()), false, 2.0),
            (None, false, 1.0),
        ]
    );
    assert_eq!(
        rows(Some(vec!["/ws/one".into()])),
        [(Some("one".into()), false, 3.0), (None, true, 3.0)]
    );
}

#[test]
fn scoped_limits_get_a_forecast_and_a_week() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::store::SCHEMA).unwrap();
    let now = 1_000 * HOUR_MS;
    // Opened 2 days ago, resets in 5; 40 % after 2 days, 30 % a day ago.
    let resets_at = now + 5 * 24 * HOUR_MS;
    for (ts, pct) in [(now - 24 * HOUR_MS, 30.0), (now, 40.0)] {
        conn.execute(
            "INSERT INTO limit_samples VALUES (?1, 'Fable', ?2, ?3)",
            params![ts, pct, resets_at / 1000],
        )
        .unwrap();
    }
    let live = RateLimits {
        scoped: vec![crate::model::ScopedLimit {
            label: "Fable".into(),
            used_pct: 40.0,
            resets_at: resets_at / 1000,
            severity: "normal".into(),
            read_at: now,
        }],
        ..RateLimits::default()
    };
    let scope = Scope {
        since: now - 24 * HOUR_MS,
        until: now,
        now,
        dirs: None,
        except: Vec::new(),
        host: None,
    };
    let l = limits(&conn, &scope, Some(&live), &Workspaces::default()).unwrap();
    let fable = &l.scoped[0];
    let f = fable.forecast.as_ref().unwrap();
    assert_eq!(
        (f.pace_avg, f.pace_recent),
        (Some(40.0 / 48.0), Some(10.0 / 24.0))
    );
    assert_eq!(f.at_reset_recent, Some(90.0));
    assert_eq!(
        fable.week.len(),
        1,
        "the reading at `now` is past the range"
    );

    let tracks = tracks(&conn, &live, now + 1).unwrap().tracks;
    assert_eq!(tracks.len(), 1, "no 5-hour or 7-day reading yet");
    assert_eq!(tracks[0].key, "Fable");
    assert_eq!(tracks[0].points.len(), 2);
    assert!(tracks[0].forecast.is_some());
}

#[test]
fn tracks_cover_the_open_window_only() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::store::SCHEMA).unwrap();
    let now = 1_000 * HOUR_MS;
    // Opened 2 h ago: the reading before that is the previous window's.
    for (ts, five, seven) in [
        (now - 3 * HOUR_MS, 90.0, 10.0),
        (now - HOUR_MS, 5.0, 11.0),
        (now - 10 * MINUTE_MS, 20.0, 12.0),
    ] {
        conn.execute(
            "INSERT INTO samples (ts, host, session, five_hour, seven_day) VALUES (?1, 'h', 's', ?2, ?3)",
            params![ts, five, seven],
        )
        .unwrap();
    }
    let live = RateLimits {
        five_hour: Some(Limit {
            used_pct: 20.0,
            resets_at: (now + 3 * HOUR_MS) / 1000,
        }),
        seven_day: Some(Limit {
            used_pct: 12.0,
            resets_at: (now + 6 * 24 * HOUR_MS) / 1000,
        }),
        updated_at: now,
        ..RateLimits::default()
    };
    let tracks = tracks(&conn, &live, now).unwrap().tracks;
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0].key, "five_hour");
    assert_eq!(
        tracks[0].points,
        [(now - HOUR_MS, 5.0), (now - 10 * MINUTE_MS, 20.0)]
    );
    let week: Vec<f64> = tracks[1].points.iter().map(|p| p.1).collect();
    assert_eq!(
        week,
        [10.0, 12.0],
        "hourly peaks: the last two share an hour"
    );

    let stale = RateLimits {
        five_hour: Some(Limit {
            used_pct: 80.0,
            resets_at: (now - HOUR_MS) / 1000,
        }),
        ..RateLimits::default()
    };
    let reset = super::tracks(&conn, &stale, now).unwrap().tracks;
    assert!(reset[0].forecast.is_none());
    assert!(
        reset[0].points.is_empty(),
        "a reset window has no readings yet"
    );
}

#[test]
fn windows_split_on_resets_and_gaps() {
    let h = HOUR_MS;
    let w = windows(&[
        (0, 10.0),
        (h, 60.0),
        (2 * h, 5.0),
        (3 * h, 30.0),
        (10 * h, 40.0),
    ]);
    let peaks: Vec<(i64, f64)> = w.iter().map(|w| (w.start, w.peak)).collect();
    assert_eq!(peaks, [(0, 60.0), (2 * h, 30.0), (10 * h, 40.0)]);
}
