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
    let l = limits(&conn, &scope, 0, Some(&live), &Workspaces::default()).unwrap();
    let fable = &l.scoped[0];
    let f = fable.forecast.as_ref().unwrap();
    assert_eq!(
        (f.pace_avg, f.pace_recent),
        (Some(40.0 / 48.0), Some(10.0 / 24.0))
    );
    assert_eq!(f.at_reset_recent, Some(90.0));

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
    // Opened 2 h ago: the reading before that is the previous window's
    // (and the session's first sample has nothing to compare with).
    for (ts, five, seven) in [
        (now - 4 * HOUR_MS, 85.0, 9.0),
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
fn the_range_gets_every_limits_windows_and_the_turns_a_limit_stopped() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::store::SCHEMA).unwrap();
    let now = 10_000 * HOUR_MS;
    let resets = now + 2 * 24 * HOUR_MS;
    // a week ago, in the window before; then in this one, with the
    // 5-hour limit at 100 % in the 5-hour window before the last
    for (ts, five, seven) in [
        (now - 9 * 24 * HOUR_MS, 9.0, 39.0),
        (now - 8 * 24 * HOUR_MS, 10.0, 40.0),
        (now - 6 * HOUR_MS, 100.0, 20.0),
        (now - HOUR_MS, 5.0, 25.0),
    ] {
        conn.execute(
            "INSERT INTO samples (ts, host, session, five_hour, seven_day) VALUES (?1, 'h', 's', ?2, ?3)",
            params![ts, five, seven],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO limit_samples VALUES (?1, 'Fable', 50.0, ?2)",
        params![now - HOUR_MS, resets / 1000],
    )
    .unwrap();
    for (ts, error) in [
        (now - 3 * HOUR_MS, "rate_limit"),
        (now - 2 * HOUR_MS, "overloaded"),
        (now - 30 * 24 * HOUR_MS, "rate_limit"),
    ] {
        conn.execute(
            "INSERT INTO events (ts, host, session, kind, data) VALUES (?1, 'h', 's', 'error', ?2)",
            params![ts, serde_json::json!({ "error": error }).to_string()],
        )
        .unwrap();
    }
    let live = RateLimits {
        seven_day: Some(Limit {
            used_pct: 25.0,
            resets_at: resets / 1000,
        }),
        updated_at: now - HOUR_MS,
        ..RateLimits::default()
    };
    let scope = Scope {
        since: now - 7 * 24 * HOUR_MS,
        until: now,
        now,
        dirs: None,
        except: Vec::new(),
        host: None,
    };
    let l = limits(&conn, &scope, 0, Some(&live), &Workspaces::default()).unwrap();
    let keys: Vec<&str> = l.history.iter().map(|h| h.key.as_str()).collect();
    assert_eq!(keys, ["seven_day", "Fable", "five_hour"]);
    let seven = &l.history[0];
    assert_eq!(
        seven
            .windows
            .iter()
            .map(|w| (w.start, w.end, w.peak))
            .collect::<Vec<_>>(),
        [
            (resets - 14 * 24 * HOUR_MS, resets - 7 * 24 * HOUR_MS, 40.0),
            (resets - 7 * 24 * HOUR_MS, resets, 25.0)
        ],
        "on the live reading's weekly schedule"
    );
    assert!(seven.spent.is_some());
    let five = &l.history[2];
    assert_eq!(
        five.windows.len(),
        2,
        "the one a week ago is out of the range"
    );
    assert_eq!(five.windows[0].full_at, Some(now - 6 * HOUR_MS));
    assert_eq!(l.stops, [now - 3 * HOUR_MS]);
}

#[test]
fn readings_leave_out_an_idle_sessions_repeated_numbers() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::store::SCHEMA).unwrap();
    let m = MINUTE_MS;
    // `a` works (its cost rises), `b` sits idle on the numbers of its last
    // request, `c` has no cost but its numbers change
    for (ts, session, cost, seven) in [
        (0, "a", 1.0, 20.0),
        (0, "b", 5.0, 50.0),
        (0, "c", f64::NAN, 30.0),
        (m, "a", 1.5, 21.0),
        (m, "b", 5.0, 50.0),
        (2 * m, "a", 2.0, 21.0),
        (2 * m, "c", f64::NAN, 31.0),
        (3 * m, "b", 5.0, 50.0),
    ] {
        conn.execute(
            "INSERT INTO samples (ts, host, session, cost_usd, seven_day) VALUES (?1, 'h', ?2, ?3, ?4)",
            params![ts, session, (!cost.is_nan()).then_some(cost), seven],
        )
        .unwrap();
    }
    let seven: Vec<(i64, f64)> = readings(&conn, 0, 4 * m)
        .unwrap()
        .into_iter()
        .filter_map(|r| Some((r.0, r.2?)))
        .collect();
    assert_eq!(seven, [(m, 21.0), (2 * m, 31.0)]);
}

#[test]
fn a_range_that_ends_inside_a_week_sees_that_week_to_its_end() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::store::SCHEMA).unwrap();
    let week = 7 * 24 * HOUR_MS;
    let now = 10_000 * HOUR_MS;
    let resets = now + 2 * 24 * HOUR_MS;
    // the week before this one: 20 % by the range's end, 100 % after it
    let opened = resets - 2 * week;
    for (ts, seven) in [
        (opened + 30 * MINUTE_MS, 0.0),
        (opened + HOUR_MS, 1.0),
        (opened + 2 * 24 * HOUR_MS, 20.0),
        (opened + 5 * 24 * HOUR_MS, 100.0),
    ] {
        conn.execute(
            "INSERT INTO samples (ts, host, session, seven_day) VALUES (?1, 'h', 's', ?2)",
            params![ts, seven],
        )
        .unwrap();
    }
    let live = RateLimits {
        seven_day: Some(Limit {
            used_pct: 0.0,
            resets_at: resets / 1000,
        }),
        updated_at: now,
        ..RateLimits::default()
    };
    let scope = Scope {
        since: opened - week,
        until: opened + 3 * 24 * HOUR_MS,
        now,
        dirs: None,
        except: Vec::new(),
        host: None,
    };
    let l = limits(&conn, &scope, 0, Some(&live), &Workspaces::default()).unwrap();
    let seven = &l.history[0];
    assert_eq!(seven.windows.len(), 1);
    let w = &seven.windows[0];
    assert_eq!((w.start, w.end, w.peak), (opened, opened + week, 100.0));
    assert_eq!(w.full_at, Some(opened + 5 * 24 * HOUR_MS));
    let spent: f64 = seven.spent.as_ref().unwrap().days.iter().map(|d| d.1).sum();
    assert_eq!(spent, 19.0, "from its first reading, in the range only");
}
