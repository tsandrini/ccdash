use super::*;

#[test]
fn paths_resolve_against_cwd_and_stay_under_root() {
    let root = "/ws/repo";
    let claim = new(
        "  the hub's  reply path ",
        &[
            "src/hub/".into(),
            "./src/protocol.rs".into(),
            "/ws/repo/web".into(),
        ],
        Some(30),
        Some(" repo--reply-path "),
        "/ws/repo",
        root,
        1_000,
    )
    .unwrap();
    assert_eq!(claim.what, "the hub's reply path");
    assert_eq!(
        claim.paths,
        [
            "/ws/repo/src/hub",
            "/ws/repo/src/protocol.rs",
            "/ws/repo/web"
        ]
    );
    assert_eq!(claim.until, Some(1_000 + 30 * MINUTE_MS));
    assert!(covers(&claim, "/ws/repo/src/hub/core.rs"));
    assert!(covers(&claim, "/ws/repo/src/protocol.rs"));
    assert!(!covers(&claim, "/ws/repo/src/hubs/x.rs"));
    assert!(!covers(&claim, "/ws/repo/src/protocol.rs.bak"));
    assert_eq!(claim.issue.as_deref(), Some("repo--reply-path"));
    assert_eq!(
        describe(&claim, root, 1_000 + 5 * MINUTE_MS),
        "\"the hub's reply path\" (src/hub, src/protocol.rs, web; on issue repo--reply-path; \
                lapses in 25 min)"
    );

    assert!(new("x", &["../other".into()], None, None, "/ws/repo", root, 0).is_err());
    assert!(new("x", &["/ws/other".into()], None, None, "/ws/repo", root, 0).is_err());
    assert!(new("", &[], None, None, "/ws/repo", root, 0).is_err());
    assert!(new("x", &[], Some(0), None, "/ws/repo", root, 0).is_err());
    assert!(new("x", &[], None, Some("Not A Slug"), "/ws/repo", root, 0).is_err());
    let bare = new(
        "just thinking",
        &[],
        None,
        Some(" "),
        "/ws/repo/sub",
        root,
        0,
    )
    .unwrap();
    assert_eq!(bare.issue, None);
    assert_eq!(describe(&bare, root, 0), "\"just thinking\"");
    assert_eq!(relative("/ws/repo/web", ""), "/ws/repo/web");
    assert_eq!(relative("/ws/repo", "/ws/repo/"), "/ws/repo");
    let capped = new("x", &[], Some(10_000), None, "/ws/repo", root, 0).unwrap();
    assert_eq!(capped.until, Some(MAX_UNTIL_MIN * MINUTE_MS));
}

#[test]
fn windows_paths_resolve_and_compare_in_any_case() {
    let root = "C:/Users/u/ws/repo";
    let claim = new(
        "x",
        &[
            r"src\hub".into(),
            r"C:\Users\u\ws\repo\web".into(),
            "c:/users/u/ws/repo/README.md".into(),
            r"\Users\u\ws\repo\docs".into(),
        ],
        None,
        None,
        root,
        root,
        0,
    )
    .unwrap();
    assert_eq!(
        claim.paths,
        [
            "C:/Users/u/ws/repo/src/hub",
            "C:/Users/u/ws/repo/web",
            "c:/users/u/ws/repo/README.md",
            "C:/Users/u/ws/repo/docs"
        ]
    );
    assert!(covers(&claim, r"C:\Users\u\ws\repo\src\hub\core.rs"));
    assert!(covers(&claim, r"C:\USERS\u\ws\repo\README.md"));
    assert!(!covers(&claim, r"C:\Users\u\ws\repo\src\hubs\x.rs"));
    assert!(within(r"C:\Účty\repo\Src", "c:/účty/repo"));
    assert_eq!(relative("C:/Účty/repo/Src", "c:/účty/repo"), "Src");
    assert_eq!(
        describe(&claim, root, 0),
        "\"x\" (src/hub, web, README.md, docs)"
    );
    assert!(new("x", &[r"D:\elsewhere".into()], None, None, root, root, 0).is_err());
    assert!(new("x", &[r"..\other".into()], None, None, root, root, 0).is_err());
    let raw = new("x", &["a".into()], None, None, r"C:\tmp\p", r"C:\tmp\p", 0).unwrap();
    assert_eq!(raw.paths, ["C:/tmp/p/a"]);
    let unc = new("x", &["a".into()], None, None, r"\\nas\p", r"\\nas\p", 0).unwrap();
    assert_eq!(unc.paths, ["//nas/p/a"]);
    // NOTE: `\x` is under the share's root, as under a drive's
    let share = r"\\nas\p\repo";
    let from_root = new("x", &[r"\repo\docs".into()], None, None, share, share, 0).unwrap();
    assert_eq!(from_root.paths, ["//nas/p/repo/docs"]);
    let bash = new(
        "x",
        &[
            "/c/Users/u/ws/repo/src".into(),
            "/cygdrive/c/Users/u/ws/repo/web".into(),
        ],
        None,
        None,
        root,
        root,
        0,
    )
    .unwrap();
    assert_eq!(
        bash.paths,
        ["C:/Users/u/ws/repo/src", "C:/Users/u/ws/repo/web"]
    );
    // NOTE: a Linux session's `//` is `/`
    let linux = new(
        "x",
        &["//ws/repo/a".into()],
        None,
        None,
        "/ws/repo",
        "/ws/repo",
        0,
    )
    .unwrap();
    assert_eq!(linux.paths, ["/ws/repo/a"]);
}

#[test]
fn stored_claims_lapse_and_prune() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::store::SCHEMA).unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    let claim = Claim {
        what: "x".into(),
        paths: vec!["/a".into()],
        issue: Some("i".into()),
        since: 1,
        until: Some(100),
    };
    save(&conn, "s", Some(&claim)).unwrap();
    assert_eq!(load(&conn, "s", 50).unwrap(), Some(claim.clone()));
    assert_eq!(load(&conn, "s", 100).unwrap(), None);
    save(
        &conn,
        "s",
        Some(&Claim {
            until: None,
            ..claim
        }),
    )
    .unwrap();
    assert!(load(&conn, "s", 1_000).unwrap().is_some());
    conn.execute(
        "INSERT INTO sessions (id, host, cwd, name, title, kind, started_at, ended_at) VALUES ('s', 'h', '/a', NULL, NULL, 'interactive', 0, 5)",
        [],
    )
    .unwrap();
    prune(&conn, 1_000).unwrap();
    assert!(load(&conn, "s", 1_000).unwrap().is_none());
    save(&conn, "s", None).unwrap();
}
