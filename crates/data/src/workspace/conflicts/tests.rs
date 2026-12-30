use super::*;

#[test]
fn conflicts_follow_the_hosts_reports_and_the_panels_choices() {
    let c = crate::store::memory();
    let report = ConflictReport {
        path: "a.txt".into(),
        kind: "text".into(),
        ours: "1".repeat(40),
        theirs: "2".repeat(40),
        other_host: "flat".into(),
        at: 11,
    };
    follow(&c, "navi", "ts/small", std::slice::from_ref(&report), 11).unwrap();
    let listed = open(&c).unwrap();
    assert_eq!(listed.len(), 1);
    let id = listed[0].id;
    follow(&c, "navi", "ts/small", std::slice::from_ref(&report), 12).unwrap();
    assert_eq!(open(&c).unwrap().len(), 1, "no duplicate");
    assert!(request(&c, id, Side::Theirs, 13).unwrap().is_ok());
    assert!(request(&c, id, Side::Mine, 13).unwrap().is_err());
    resolved(&c, "navi", id, Some("gone"), 13).unwrap();
    assert_eq!(one(&c, id).unwrap().unwrap().error.as_deref(), Some("gone"));
    assert!(request(&c, id, Side::Theirs, 13).unwrap().is_ok());
    resolved(&c, "navi", id, None, 14).unwrap();
    assert!(one(&c, id).unwrap().is_none());
    follow(&c, "navi", "ts/small", &[report], 15).unwrap();
    let again = open(&c).unwrap();
    assert_eq!(again.len(), 1);
    follow(&c, "navi", "ts/small", &[], 16).unwrap();
    assert!(open(&c).unwrap().is_empty(), "the markers went");
    let dismissed = {
        follow(
            &c,
            "navi",
            "ts/small",
            &[ConflictReport {
                path: "b".into(),
                kind: "binary".into(),
                ours: String::new(),
                theirs: String::new(),
                other_host: "flat".into(),
                at: 17,
            }],
            17,
        )
        .unwrap();
        open(&c).unwrap()[0].id
    };
    assert!(dismiss(&c, dismissed, 18).unwrap());
    assert!(!dismiss(&c, dismissed, 19).unwrap());
}

/// How a conflict ended is kept, and so is when.
#[test]
fn a_conflict_that_ended_says_how() {
    let c = crate::store::memory();
    let report = |path: &str| ConflictReport {
        path: path.into(),
        kind: "text".into(),
        ours: "1".repeat(40),
        theirs: "2".repeat(40),
        other_host: String::new(),
        at: 1,
    };
    let paths = ["asked", "fixed", "mine", "theirs"];
    follow(&c, "navi", "ts/a", &paths.map(report), 1).unwrap();
    let id = |path: &str| {
        let open = open(&c).unwrap();
        assert!(
            open.iter()
                .all(|c| c.host == "navi" && c.other_host.is_empty())
        );
        open.iter().find(|c| c.path == path).unwrap().id
    };
    for (path, side) in [("mine", Side::Mine), ("theirs", Side::Theirs)] {
        let id = id(path);
        request(&c, id, side, 2).unwrap().unwrap();
        // another machine has no say in it
        resolved(&c, "flat", id, None, 3).unwrap();
        assert!(
            one(&c, id)
                .unwrap()
                .is_some_and(|c| c.pending == Some(side))
        );
        resolved(&c, "navi", id, None, 4).unwrap();
    }
    // the markers went before the answer came, and without being asked
    request(&c, id("asked"), Side::Mine, 5).unwrap().unwrap();
    follow(&c, "navi", "ts/a", &[], 6).unwrap();
    let ended: Vec<(String, String, i64, i64)> = c
        .prepare("SELECT path, resolution, resolved_at, updated_at FROM workspace_conflicts ORDER BY path")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let row = |path: &str, how: &str, at: i64| (path.to_owned(), how.to_owned(), at, at);
    assert_eq!(
        ended,
        [
            row("asked", "mine", 6),
            row("fixed", "fixed in the tree", 6),
            row("mine", "kept this host's version", 4),
            row("theirs", "took the other version", 4),
        ]
    );
}
