use super::*;

#[test]
fn the_run_guide_follows_the_context_where_shells_are_kept() {
    assert_eq!(guided(None, false), None);
    assert_eq!(
        guided(Some("notes\n".into()), false).as_deref(),
        Some("notes\n")
    );
    assert_eq!(guided(None, true), Some(format!("{RUN_GUIDE}\n")));
    assert_eq!(
        guided(Some("notes\n".into()), true),
        Some(format!("notes\n{RUN_GUIDE}\n"))
    );
}

#[test]
fn control_frames_are_tagged_json() {
    let text = serde_json::to_string(&Control::Resize { cols: 80, rows: 24 }).unwrap();
    assert_eq!(text, r#"{"t":"resize","cols":80,"rows":24}"#);
    assert_eq!(
        serde_json::from_str::<Control>(r#"{"t":"ping"}"#).unwrap(),
        Control::Ping
    );
    let closed = serde_json::to_string(&Control::Closed {
        reason: Ended::Replaced,
        error: None,
    })
    .unwrap();
    assert_eq!(closed, r#"{"t":"closed","reason":"replaced","error":null}"#);
}

#[test]
fn ids_are_plain() {
    assert!(valid_id("a1b2c3d4e5f6"));
    assert!(!valid_id("short"));
    assert!(!valid_id("has-dash-in-it"));
    assert!(!valid_id("UPPERCASE12"));
    assert!(!valid_id("semi;colon12"));
}

#[test]
fn sizes_are_clamped() {
    assert_eq!(clamp(0, 0), (2, 1));
    assert_eq!(clamp(5000, 5000), (1000, 500));
    assert_eq!(clamp(120, 40), (120, 40));
}

#[test]
fn only_a_shell_idle_for_as_long_as_it_may_is_overdue() {
    const HOUR: i64 = 3_600_000;
    let shell = |doing, timeout_mins| Shell {
        id: "a1b2c3d4e5f6".into(),
        cwd: "/w".into(),
        command: "fish".into(),
        title: None,
        session: None,
        created_at: 0,
        attached: false,
        doing,
        timeout_mins,
    };
    let idle = Doing::Idle { since: 10 * HOUR };
    let day = 24 * 60;
    // as the setting says
    assert!(!shell(idle.clone(), None).is_overdue(day, 34 * HOUR - 1));
    assert!(shell(idle.clone(), None).is_overdue(day, 34 * HOUR));
    assert!(
        !shell(idle.clone(), None).is_overdue(0, 9_000 * HOUR),
        "never"
    );
    // as set for it, whatever the setting says
    assert!(shell(idle.clone(), Some(30)).is_overdue(day, 11 * HOUR));
    assert!(shell(idle.clone(), Some(30)).is_overdue(0, 11 * HOUR));
    assert!(!shell(idle.clone(), Some(0)).is_overdue(day, 9_000 * HOUR));
    // a command runs, or nobody knows
    let runs = Doing::Running {
        command: "cargo".into(),
    };
    assert!(!shell(runs, Some(1)).is_overdue(day, 9_000 * HOUR));
    assert!(!shell(Doing::Unknown, Some(1)).is_overdue(day, 9_000 * HOUR));
}

#[test]
fn a_shell_of_an_older_collector_does_something_unknown() {
    let shell: Shell = serde_json::from_str(
        r#"{"id":"a1b2c3d4e5f6","cwd":"/w","command":"fish","created_at":5,"attached":false}"#,
    )
    .unwrap();
    assert_eq!(shell.doing, Doing::Unknown);
    assert_eq!(shell.timeout_mins, None);
    assert_eq!(
        serde_json::to_string(&Doing::Idle { since: 5 }).unwrap(),
        r#"{"is":"idle","since":5}"#
    );
}
