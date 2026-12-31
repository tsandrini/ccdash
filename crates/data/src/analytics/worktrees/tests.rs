use super::*;
use crate::worktrees::log::{self, Seen};

fn seen(name: &str, files: u32, ahead: u32) -> Seen {
    Seen {
        path: format!("/ws/app/.claude/worktrees/{name}"),
        workspace: "ws".into(),
        project: Some("app".into()),
        name: name.into(),
        branch: Some(name.into()),
        files,
        ahead,
        made_by: None,
        made_at: None,
        sessions: vec![format!("session-of-{name}")],
        travels: true,
    }
}

/// With the workspace `ws` and its project `app`.
fn db() -> Connection {
    let conn = crate::store::memory();
    crate::hub::projects::reserve(&conn, "ws", "app", 1).unwrap();
    conn
}

fn stats(conn: &Connection, since: i64, until: i64, host: Option<&str>) -> WorktreeStats {
    let scope = Scope {
        since,
        until,
        now: until,
        workspaces: None,
        hosts: host.map(|h| vec![h.to_owned()]),
    };
    let clock = Clock::spanning(since, until, 0);
    worktrees(conn, &scope, &clock).unwrap()
}

#[test]
fn worktrees_are_counted_once_with_how_they_ended() {
    let conn = db();
    let day = DAY_MS;
    let t = 100 * day;
    // what was there when the log began: counted as open, never as made
    log::record(&conn, "navi", t, &[seen("old", 1, 0)]).unwrap();
    log::record(&conn, "flat", t, &[]).unwrap();
    // day 1: three made on navi; "lands" travels to flat a minute later
    let d1 = t + day + HOUR_MS;
    log::record(
        &conn,
        "navi",
        d1,
        &[
            seen("old", 1, 0),
            seen("lands", 0, 0),
            seen("drops", 0, 0),
            seen("idle", 0, 0),
        ],
    )
    .unwrap();
    log::record(&conn, "flat", d1 + 60_000, &[seen("lands", 0, 0)]).unwrap();
    // work in two of them
    log::record(
        &conn,
        "navi",
        d1 + HOUR_MS,
        &[
            seen("old", 1, 0),
            seen("lands", 4, 0),
            seen("drops", 2, 0),
            seen("idle", 0, 0),
        ],
    )
    .unwrap();
    log::record(&conn, "flat", d1 + HOUR_MS, &[seen("lands", 4, 0)]).unwrap();
    // day 2: "lands" is committed and merged, then removed everywhere; "drops" goes with
    // its files; "idle" goes as it came
    let d2 = t + 2 * day + 3 * HOUR_MS;
    log::record(
        &conn,
        "navi",
        d2 - 1000,
        &[
            seen("old", 1, 0),
            seen("lands", 0, 0),
            seen("drops", 2, 0),
            seen("idle", 0, 0),
        ],
    )
    .unwrap();
    log::record(&conn, "navi", d2, &[seen("old", 1, 0)]).unwrap();
    // the copy follows the commit before it goes too
    log::record(&conn, "flat", d2 - 500, &[seen("lands", 0, 0)]).unwrap();
    log::record(&conn, "flat", d2 + 60_000, &[]).unwrap();

    let all = stats(&conn, t, t + 4 * day, None);
    assert_eq!(all.since, Some(t));
    assert_eq!(
        (all.made, all.landed, all.dropped, all.unused, all.open),
        (3, 1, 1, 1, 1)
    );
    let made: Vec<u32> = all.series.iter().map(|b| b.made).collect();
    let ended: Vec<u32> = all
        .series
        .iter()
        .map(|b| b.landed + b.dropped + b.unused)
        .collect();
    let open: Vec<u32> = all.series.iter().map(|b| b.open).collect();
    assert_eq!((made, ended), (vec![0, 3, 0, 0], vec![0, 0, 3, 0]));
    // "old" all along, the three over the first night
    assert_eq!(open, [1, 4, 1, 1]);
    // three lives of a day and two hours: "lands" as long as its last copy
    assert_eq!(all.lives, [0, 0, 0, 3, 0, 0]);
    assert_eq!(all.median_life_ms, Some(day + 2 * HOUR_MS));
    assert_eq!(all.sessions, 4);
    assert_eq!(all.repos.len(), 1);
    assert_eq!((all.repos[0].made, all.repos[0].files), (3, 1 + 4 + 2));
    let navi = all.hosts.iter().find(|h| h.host == "navi").unwrap();
    assert_eq!((navi.made, navi.open), (3, 1));
    assert_eq!(all.oldest.len(), 1);
    assert_eq!(
        (
            all.oldest[0].name.as_str(),
            all.oldest[0].known_start,
            all.oldest[0].files
        ),
        ("old", false, 1)
    );

    // one machine's view: its copy of "lands" alone, which ended clean
    let flat = stats(&conn, t, t + 4 * day, Some("flat"));
    assert_eq!((flat.made, flat.landed, flat.open), (1, 1, 0));
    // a range after it all: only what is still open
    let later = stats(&conn, t + 3 * day, t + 4 * day, None);
    assert_eq!((later.made, later.landed, later.open), (0, 0, 1));
}

#[test]
fn a_name_used_again_is_another_worktree() {
    let conn = db();
    let t = 100 * DAY_MS;
    log::record(&conn, "navi", t, &[]).unwrap();
    log::record(&conn, "navi", t + HOUR_MS, &[seen("fix", 1, 0)]).unwrap();
    log::record(&conn, "navi", t + 2 * HOUR_MS, &[]).unwrap();
    log::record(&conn, "navi", t + DAY_MS, &[seen("fix", 0, 1)]).unwrap();
    let all = stats(&conn, t, t + 2 * DAY_MS, None);
    assert_eq!((all.made, all.dropped, all.open), (2, 1, 1));
}
