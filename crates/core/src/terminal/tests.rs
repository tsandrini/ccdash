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
