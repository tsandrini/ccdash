use super::*;

#[test]
fn a_rename_moves_what_the_hub_keeps() {
    let conn = crate::store::memory();
    conn.execute_batch(
        "INSERT INTO notes (workspace, slug, kind, project, title, created_at, updated_at, body)
            VALUES ('w', 'n', 'memory', 'old', 'N', 1, 1, 'x');
        INSERT INTO settings (scope, scope_id, key, value, updated_at)
            VALUES ('project', 'w/old', 'private.project', 'true', 1);
        INSERT INTO sessions (id, host, cwd, kind, started_at, workspace, place)
            VALUES ('s', 'navi', '/w/old', 'interactive', 1, 'w', 'old');",
    )
    .unwrap();
    assert_eq!(relabel(&conn, "w", "old", "mid", 2).unwrap(), 1);
    relabel(&conn, "w", "mid", "new", 3).unwrap();
    let one = |sql: &str| -> String { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(one("SELECT project FROM notes"), "new");
    assert_eq!(one("SELECT scope_id FROM settings"), "w/new");
    assert_eq!(one("SELECT place FROM sessions"), "new");
    assert_eq!(
        one("SELECT group_concat(old || '>' || new) FROM project_aliases ORDER BY old"),
        "old>new,mid>new"
    );
    // NOTE: renamed back, the name is no alias any more
    relabel(&conn, "w", "new", "old", 4).unwrap();
    assert_eq!(
        one("SELECT group_concat(old || '>' || new) FROM project_aliases ORDER BY old"),
        "mid>old,new>old"
    );
}

#[test]
fn a_removal_waits_for_each_machine() {
    let conn = crate::store::memory();
    add(&conn, "w", "p", "flat", true, 1).unwrap();
    add(&conn, "w", "p", "krup", false, 1).unwrap();
    let flat = of_host(&conn, "flat").unwrap();
    assert_eq!(
        flat,
        [Removal {
            workspace: "w".into(),
            project: "p".into(),
            force: true
        }]
    );
    let krup = of_host(&conn, "krup").unwrap().remove(0);
    assert!(
        !answered(
            &conn,
            &krup,
            "krup",
            Some("1 uncommitted file(s)".into()),
            2
        )
        .unwrap()
    );
    assert_eq!(
        of_project(&conn, "w", "p").unwrap(),
        [
            ("flat".into(), None),
            ("krup".into(), Some("1 uncommitted file(s)".into()))
        ]
    );
    assert!(!answered(&conn, &flat[0], "flat", None, 3).unwrap());
    assert!(answered(&conn, &krup, "krup", None, 4).unwrap());
    let moving = Rename {
        workspace: "w".into(),
        from: "old".into(),
        to: "new".into(),
    };
    add_rename(&conn, &moving, "flat", 5).unwrap();
    assert_eq!(
        renames_of_host(&conn, "flat").unwrap(),
        std::slice::from_ref(&moving)
    );
    assert!(!renamed(&conn, &moving, "flat", Some("it is open".into()), 6).unwrap());
    assert_eq!(
        renames_of(&conn, "w", "old").unwrap(),
        [("flat".into(), Some("it is open".into()))]
    );
    assert!(renamed(&conn, &moving, "flat", None, 7).unwrap());
    add(&conn, "w", "q", "flat", false, 5).unwrap();
    cancel(&conn, "w", "q").unwrap();
    assert!(of_host(&conn, "flat").unwrap().is_empty());
}
