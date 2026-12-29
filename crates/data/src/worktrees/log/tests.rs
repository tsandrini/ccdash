use super::*;
use crate::hub::projects;

/// With the workspace `w` and its project `app`.
fn db() -> Connection {
    let conn = crate::store::memory();
    projects::reserve(&conn, "w", "app", 1).unwrap();
    conn
}

fn seen(name: &str, files: u32, ahead: u32, sessions: &[&str]) -> Seen {
    Seen {
        path: format!("/w/app/.claude/worktrees/{name}"),
        workspace: "w".into(),
        project: Some("app".into()),
        name: name.into(),
        branch: Some(name.into()),
        files,
        ahead,
        made_by: None,
        made_at: None,
        sessions: sessions.iter().map(|s| (*s).to_owned()).collect(),
        travels: false,
    }
}

type Row = (String, i64, bool, Option<i64>, u32, u32, u32, String);

fn rows(conn: &Connection) -> Vec<Row> {
    conn.prepare(
        "SELECT name, first_at, known_start, gone_at, peak_files, peak_ahead, last_files,
                    sessions FROM worktree_log ORDER BY rowid",
    )
    .unwrap()
    .query_map([], |r| {
        Ok((
            r.get(0)?,
            r.get(1)?,
            r.get(2)?,
            r.get(3)?,
            r.get(4)?,
            r.get(5)?,
            r.get(6)?,
            r.get(7)?,
        ))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

#[test]
fn a_life_is_followed_from_the_first_report_to_the_last() {
    let conn = db();
    // what is there at a machine's first report was made before
    record(&conn, "navi", 1_000, &[seen("old", 2, 0, &[])]).unwrap();
    // a new one, worked in, committed, merged, removed
    record(
        &conn,
        "navi",
        2_000,
        &[seen("old", 2, 0, &[]), seen("fix", 0, 0, &["s1"])],
    )
    .unwrap();
    record(
        &conn,
        "navi",
        3_000,
        &[seen("old", 2, 0, &[]), seen("fix", 5, 0, &["s1"])],
    )
    .unwrap();
    record(
        &conn,
        "navi",
        4_000,
        &[seen("old", 2, 0, &[]), seen("fix", 0, 1, &["s2"])],
    )
    .unwrap();
    record(
        &conn,
        "navi",
        5_000,
        &[seen("old", 2, 0, &[]), seen("fix", 0, 0, &[])],
    )
    .unwrap();
    record(&conn, "navi", 6_000, &[seen("old", 2, 0, &[])]).unwrap();
    assert_eq!(
        rows(&conn),
        [
            ("old".into(), 1_000, false, None, 2, 0, 2, "[]".into()),
            (
                "fix".into(),
                2_000,
                true,
                Some(6_000),
                5,
                1,
                0,
                r#"["s1","s2"]"#.into()
            ),
        ]
    );
}

#[test]
fn a_report_that_changes_nothing_writes_nothing() {
    let conn = db();
    record(&conn, "navi", 1_000, &[seen("fix", 3, 0, &["s1"])]).unwrap();
    let before = conn.total_changes();
    record(&conn, "navi", 2_000, &[seen("fix", 3, 0, &["s1"])]).unwrap();
    // a session that is no longer seen in it stays on its row
    record(&conn, "navi", 3_000, &[seen("fix", 3, 0, &[])]).unwrap();
    assert_eq!(conn.total_changes(), before);
}

#[test]
fn one_missing_for_a_moment_is_the_same_one_and_machines_are_apart() {
    let conn = db();
    // a machine with none at its first report: what comes later is new
    record(&conn, "navi", 0, &[]).unwrap();
    record(&conn, "navi", 100, &[seen("by-hand", 0, 0, &[])]).unwrap();
    record(&conn, "navi", 200, &[]).unwrap();
    assert!(rows(&conn)[0].2, "made after the log began");
    conn.execute("DELETE FROM worktree_log", []).unwrap();
    let made = Seen {
        made_by: Some("s9".into()),
        made_at: Some(500),
        ..seen("fix", 1, 0, &[])
    };
    record(&conn, "navi", 1_000, std::slice::from_ref(&made)).unwrap();
    // a scan that found nothing, then the worktree again
    record(&conn, "navi", 2_000, &[]).unwrap();
    record(&conn, "navi", 3_000, std::slice::from_ref(&made)).unwrap();
    // the same path on another machine is that machine's own
    record(&conn, "flat", 3_500, std::slice::from_ref(&made)).unwrap();
    let all = rows(&conn);
    assert_eq!(all.len(), 2, "{all:?}");
    // made when its maker said, by the session that made it
    assert_eq!(
        all[0],
        ("fix".into(), 500, true, None, 1, 0, 1, r#"["s9"]"#.into())
    );
    // gone for longer than a moment, a worktree of that name is a new one
    record(&conn, "navi", 4_000, &[]).unwrap();
    record(
        &conn,
        "navi",
        4_000 + SAME_WITHIN_MS + 1,
        &[seen("fix", 0, 0, &[])],
    )
    .unwrap();
    assert_eq!(rows(&conn).len(), 3);
}
