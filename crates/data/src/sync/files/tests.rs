use super::*;

#[test]
fn growth_is_counted_per_project_and_day() {
    let conn = crate::store::memory();
    let write = |path: &str, size: u64, appended: bool, mtime: Option<i64>, now: i64| {
        let written = Written {
            path,
            size,
            appended,
            host: "navi",
            mtime,
        };
        wrote(&conn, written, now).unwrap()
    };
    let t = "projects/-home-me-w-p/1ee78b00-59c7-4bf5-b462-ef39161f7d8d.jsonl";
    let day = 1_790_000_000_000; // a past day
    write(t, 10, false, Some(day), 1);
    write(t, 13, true, None, 2);
    write("plans/p.md", 4, false, None, 3);
    // a rewrite that shrank counts negative
    write(t, 5, false, None, 4);
    let rows: Vec<(String, String, i64, i64)> = conn
        .prepare("SELECT day, directory, bytes, files FROM sync_growth ORDER BY day, directory")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let today: String = conn
        .query_row(
            "SELECT date(?1 / 1000, 'unixepoch', 'localtime')",
            [2],
            |r| r.get(0),
        )
        .unwrap();
    let past: String = conn
        .query_row(
            "SELECT date(?1 / 1000, 'unixepoch', 'localtime')",
            [day],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        rows.contains(&(past, "projects/-home-me-w-p".into(), 10, 1)),
        "{rows:?}"
    );
    assert!(
        rows.contains(&(today.clone(), "projects/-home-me-w-p".into(), 3 - 8, 0)),
        "{rows:?}"
    );
    assert!(rows.contains(&(today, "plans".into(), 4, 1)), "{rows:?}");

    let session = "1ee78b00-59c7-4bf5-b462-ef39161f7d8d";
    crate::sessions::put(&conn, session, "navi", "/home/me/w/p", 1, "title = 'Work'");
    write("projects/-home-me-w-other/m.md", 1, false, None, 5);
    let labels = HashMap::from([
        (
            format!("projects/{}", dir_name("/home/me/w/p")),
            "w/p".to_owned(),
        ),
        (
            format!("projects/{}", dir_name("/home/me/w/p/sub")),
            "w/p".to_owned(),
        ),
    ]);
    write("projects/-home-me-w-p-sub/n.md", 2, false, None, 6);
    let stats = stats(&conn, &labels, &[(dir_name("/home/me/w"), "w".into())]).unwrap();
    // a directory no known session ran in is named after its workspace
    assert!(
        stats.projects.iter().any(|p| p.label == "w/other"),
        "{:?}",
        stats.projects
    );
    // a project's subdirectory counts as the project
    assert_eq!(
        stats.projects.iter().filter(|p| p.label == "w/p").count(),
        1
    );
    assert_eq!((stats.total.files, stats.total.bytes), (4, 12));
    assert_eq!(stats.projects[0].label, "w/p");
    assert_eq!(stats.projects[0].sessions, 1);
    assert_eq!(stats.sessions[0].title.as_deref(), Some("Work"));
    assert_eq!(stats.sessions[0].label.as_deref(), Some("w/p"));
    assert_eq!(
        stats
            .kinds
            .iter()
            .map(|k| k.key.as_str())
            .collect::<Vec<_>>(),
        ["projects", "plans"]
    );
    assert_eq!(directory_of("file-history/s/a@v1"), "file-history");
    assert_eq!(
        directory_of("projects/-w/s/subagents/a.jsonl"),
        "projects/-w"
    );
    assert_eq!(
        dir_name("/home/me/Project Bundle/x.y"),
        "-home-me-Project-Bundle-x-y"
    );
}

/// The machines ask for what came after the last version they have: one
/// that was given to a file that is deleted is given to no other.
#[test]
fn a_version_is_never_given_twice() {
    let conn = crate::store::memory();
    let private = "1ee78b00-59c7-4bf5-b462-ef39161f7d8d";
    let write = |path: &str, now: i64| {
        let written = Written {
            path,
            size: 3,
            appended: false,
            host: "navi",
            mtime: None,
        };
        wrote(&conn, written, now).unwrap().version
    };
    assert_eq!(write("plans/a.md", 1), 1);
    let theirs = format!("projects/-w/{private}.jsonl");
    assert_eq!(write(&theirs, 2), 2);
    assert_eq!(of_session(&conn, private).unwrap(), [theirs]);
    forget(&conn, private).unwrap();
    assert!(of_session(&conn, private).unwrap().is_empty());
    assert_eq!(write("plans/b.md", 3), 3);
    let after = changes(&conn, 2, 10).unwrap().rows;
    assert_eq!(after[0].path, "plans/b.md");
    // also where nothing is left of what there was
    conn.execute("DELETE FROM sync_files", []).unwrap();
    assert_eq!(write("plans/c.md", 4), 4);
}
