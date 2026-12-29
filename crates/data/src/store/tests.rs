use super::*;
use crate::{fsx::Scratch, hub::workspaces, model::TaskStatus};
use serde_json::{Value, json};

#[test]
fn a_resolved_mark_survives_a_restart_until_its_wrap_up_ends() {
    let dir = std::env::temp_dir().join(format!("ccdash-resolved-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let conn = open_writer(&dir.join("t.db")).unwrap();
    let add = |ts: i64, session: &str, kind: &str, data: Value| {
        events::put_json(&conn, "h", session, ts, kind, data);
    };
    let mark = json!({ "keep": false });
    let wrap = json!({ "text": wrap_up::PROMPT, "via": "ccdash" });
    let reply = json!({ "text": "done" });
    for s in ["asked", "wrapping", "wrapped", "typed", "kept", "ended"] {
        add(1, s, "resolved", mark.clone());
    }
    add(2, "wrapping", "reply", reply.clone());
    add(3, "wrapping", "prompt", wrap.clone());
    add(2, "wrapped", "prompt", wrap);
    add(3, "wrapped", "reply", reply);
    add(2, "typed", "prompt", json!({ "text": "one more" }));
    add(2, "kept", "resolved", json!({ "keep": true }));
    add(2, "ended", "end", json!({ "reason": "other" }));
    let at = |s: &str| {
        let session = sessions::reserve(&conn, s, 0).unwrap();
        last_resolved(&conn, session).unwrap()
    };
    assert_eq!(
        at("asked"),
        Some(Resolved {
            at: 1,
            wrapping_up: false
        })
    );
    assert_eq!(
        at("wrapping"),
        Some(Resolved {
            at: 1,
            wrapping_up: true
        })
    );
    for s in ["wrapped", "typed", "kept", "ended", "never"] {
        assert_eq!(at(s), None, "{s}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_first_large_clean_up_goes_in_passes() {
    let conn = memory();
    let now = 1_000 * 86_400_000;
    let tx = conn.unchecked_transaction().unwrap();
    for i in 0..=PRUNE_ROWS {
        tx.execute(
            "INSERT INTO samples (ts, host, session, cost_usd) VALUES (?1, 'h', 's', 1.0)",
            [i64::try_from(i).unwrap()],
        )
        .unwrap();
    }
    sessions::put(&tx, "s", "h", "/w", 0, "ended_at = 1");
    tx.commit().unwrap();
    let keep = Keep {
        days: 30,
        text_days: 0,
    };
    let left = |conn: &Connection| -> (i64, i64) {
        (
            conn.query_row("SELECT count(*) FROM samples", [], |r| r.get(0))
                .unwrap(),
            conn.query_row("SELECT count(*) FROM sessions", [], |r| r.get(0))
                .unwrap(),
        )
    };
    // the oldest first; the session waits for the last of its numbers
    assert!(prune(&conn, keep, now).unwrap(), "more is left");
    assert_eq!(left(&conn), (1, 1));
    assert!(!prune(&conn, keep, now).unwrap());
    assert_eq!(left(&conn), (0, 0));
}

#[test]
fn what_is_dropped_makes_the_file_smaller() {
    let dir = std::env::temp_dir().join(format!("ccdash-shrink-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("t.db");
    let conn = open_writer(&path).unwrap();
    let now = 1_000 * 86_400_000;
    let text = json!({ "text": "x".repeat(4000) });
    let tx = conn.unchecked_transaction().unwrap();
    for i in 0..2000 {
        events::put_json(&tx, "h", "s", i, "reply", text.clone());
    }
    tx.commit().unwrap();
    let pages = |conn: &Connection| -> i64 {
        conn.pragma_query_value(None, "page_count", |r| r.get(0))
            .unwrap()
    };
    let full = pages(&conn);
    let keep = Keep {
        days: 0,
        text_days: 30,
    };
    while prune(&conn, keep, now).unwrap() {}
    let free: i64 = conn
        .pragma_query_value(None, "freelist_count", |r| r.get(0))
        .unwrap();
    assert_eq!(free, 0, "every emptied page went back");
    assert!(
        pages(&conn) < full / 4,
        "{} of {full} pages left",
        pages(&conn)
    );
    drop(conn);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nothing_goes_by_age_unless_an_age_is_set() {
    const DAY: i64 = 86_400_000;
    let now = 1_000 * DAY;
    let filled = || {
        let conn = memory();
        for (ts, session) in [
            (now - 400 * DAY, "old"),
            (now - 40 * DAY, "mid"),
            (now - DAY, "new"),
        ] {
            let reply = json!({ "text": "words" });
            events::put_json(&conn, "h", session, ts, "reply", reply);
            conn.execute(
                "INSERT INTO samples (ts, host, session, cost_usd) VALUES (?1, 'h', ?2, 1.0)",
                params![ts, session],
            )
            .unwrap();
            sessions::put(&conn, session, "h", "/w", ts, "ended_at = started_at");
        }
        conn
    };
    let counts = |conn: &Connection| {
        ["event_texts", "events", "samples", "sessions"].map(|table| {
            conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
        })
    };

    let conn = filled();
    prune(&conn, Keep::default(), now).unwrap();
    assert_eq!(counts(&conn), [3, 3, 3, 3], "the default keeps everything");

    // the texts get an age: the words go, the numbers and the sessions stay
    let conn = filled();
    prune(
        &conn,
        Keep {
            days: 0,
            text_days: 30,
        },
        now,
    )
    .unwrap();
    assert_eq!(counts(&conn), [1, 3, 3, 3]);

    // everything gets one, the texts a shorter one
    let conn = filled();
    prune(
        &conn,
        Keep {
            days: 365,
            text_days: 30,
        },
        now,
    )
    .unwrap();
    assert_eq!(counts(&conn), [1, 2, 2, 2]);

    // an age for everything alone covers the texts too
    let conn = filled();
    prune(
        &conn,
        Keep {
            days: 30,
            text_days: 0,
        },
        now,
    )
    .unwrap();
    assert_eq!(counts(&conn), [1, 1, 1, 1]);
    let conn = filled();
    prune(
        &conn,
        Keep {
            days: 30,
            text_days: 365,
        },
        now,
    )
    .unwrap();
    assert_eq!(counts(&conn), [1, 1, 1, 1], "texts never outlive the rest");
}

#[test]
fn writes_and_restores() {
    let dir = std::env::temp_dir().join(format!("ccdash-store-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let t = now_ms();
    workspaces::reserve(&open_writer(&dir.join("t.db")).unwrap(), "w", t).unwrap();
    store.send(
        "testhost",
        StoreMsg::Session {
            id: "s1".into(),
            cwd: "/w".into(),
            name: None,
            title: Some("Fix it".into()),
            kind: Kind::Interactive,
            started_at: t,
            ended_at: None,
            branch: Some("main".into()),
            launched: true,
            workspace: Some("w".into()),
            project: Some("q".into()),
            pinned: true,
            continues: Some("s0".into()),
            parent: None,
            model: Some("Opus 5.5".into()),
            model_id: Some("claude-opus-5-5".into()),
            effort: None,
        },
    );
    store.send(
        "testhost",
        StoreMsg::Session {
            id: "s1".into(),
            cwd: "/w/p".into(),
            name: None,
            title: None,
            kind: Kind::Background,
            started_at: t,
            ended_at: Some(t + 9),
            branch: None,
            launched: false,
            workspace: Some("w".into()),
            project: Some("q".into()),
            pinned: true,
            continues: None,
            parent: None,
            model: None,
            model_id: None,
            effort: Some("xhigh".into()),
        },
    );
    for (dt, kind, data) in [
        (1, "prompt", json!({ "text": "first" })),
        (2, "reply", json!({ "text": "done" })),
        (3, "prompt", json!({ "text": "second" })),
        (
            4,
            "tool",
            json!({ "tool": "Edit", "summary": "a.rs", "ok": true }),
        ),
        (
            5,
            "task",
            json!({ "id": "1", "subject": "Ship", "status": "pending" }),
        ),
        (
            6,
            "task",
            json!({ "id": "2", "subject": "Test", "status": "pending" }),
        ),
        (
            7,
            "task",
            json!({ "id": "1", "subject": "Ship", "status": "completed" }),
        ),
        (
            8,
            "task",
            json!({ "id": "2", "subject": "Test", "status": "deleted" }),
        ),
    ] {
        store.send(
            "testhost",
            StoreMsg::Event {
                ts: t + dt,
                session: "s1".into(),
                event: serde_json::from_value(json!({ kind: data })).unwrap(),
            },
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(dir.join("t.db")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    let reader = store.reader().unwrap();
    let page_size: i64 = reader
        .pragma_query_value(None, "page_size", |r| r.get(0))
        .unwrap();
    assert_eq!(page_size, 8192);
    let host: String = {
        let mut host = String::new();
        for _ in 0..100 {
            if let Ok(h) = reader.query_row(
                "SELECT host FROM sessions_named WHERE uuid = 's1'",
                [],
                |r| r.get(0),
            ) {
                host = h;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        host
    };
    assert_eq!(host, "testhost");
    let mut saved = Restored::default();
    for _ in 0..100 {
        saved = restored(&reader, "testhost", "s1").unwrap();
        if saved.title.is_some()
            && saved.tasks.len() == 1
            && saved.tasks[0].status == TaskStatus::Completed
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        saved.prompt,
        Some(Stamped {
            at: t + 3,
            text: "second".into()
        })
    );
    assert_eq!(saved.reply.as_ref().unwrap().text, "done");
    assert_eq!(saved.title.as_deref(), Some("Fix it"));
    assert!(saved.hooked);
    let turn = saved.turn.unwrap();
    assert_eq!(
        (turn.started_at, turn.tools, turn.ended_at),
        (t + 3, 1, None)
    );
    assert_eq!(turn.files, ["a.rs"]);
    assert_eq!(saved.tasks[0].subject, "Ship");
    assert_eq!(saved.branch.as_deref(), Some("main"));
    assert!(saved.launched);
    assert_eq!(saved.place, Some(("w".into(), Some("q".into()))));
    assert!(saved.pinned);
    assert_eq!(
        saved.continues.as_deref(),
        Some("s0"),
        "a later row without the link leaves it"
    );
    assert_eq!(saved.continued_as, None);
    assert_eq!(
        saved.ran_on,
        RanOn {
            model: Some("Opus 5.5".into()),
            model_id: Some("claude-opus-5-5".into()),
            effort: Some("xhigh".into()),
        },
        "each as last known"
    );
    assert_eq!(
        brief(&reader, "s1").unwrap(),
        Some((Some("Fix it".into()), saved.ran_on.clone()))
    );
    assert_eq!(brief(&reader, "s0").unwrap(), None);
    assert_eq!(continued_as(&reader, "s0").unwrap().as_deref(), Some("s1"));

    let workspaces = Workspaces::new(&["/w".into()], "/home");
    let ended = ended_session(&reader, "s", &workspaces).unwrap().unwrap();
    assert_eq!(ended.activity, Activity::Gone);
    assert_eq!(
        (ended.kind, ended.activity_since),
        (Kind::Background, t + 9)
    );
    assert_eq!(ended.title.as_deref(), Some("Fix it"));
    assert_eq!(
        ended.project.as_deref(),
        Some("q"),
        "the pinned project, not the directory's"
    );
    assert!(ended.project_pinned);
    assert_eq!(ended.prompt.unwrap().text, "second");
    assert!(ended.launched);
    assert_eq!(ended.continues.as_deref(), Some("s0"));
    assert_eq!(
        (ended.model.as_deref(), ended.effort.as_deref()),
        (Some("Opus 5.5"), Some("xhigh"))
    );
    assert!(ended_session(&reader, "x", &workspaces).unwrap().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_session_s_own_times_are_read_past_what_the_hub_wrote_of_it() {
    const HOUR: i64 = 3_600_000;
    let conn = memory();
    let add = |ts: i64, session: &str, kind: &str, data: Value| {
        events::put_json(&conn, "h", session, ts, kind, data);
    };
    let to = |from: &str, to: &str| json!({ "from": from, "state": to });
    let (prompted, handed_over) = (10 * HOUR, 11 * HOUR);
    let turn = |session: &str| {
        add(prompted, session, "prompt", json!({ "text": "go" }));
        add(prompted, session, "activity", to("idle", "working"));
        add(handed_over, session, "reply", json!({ "text": "done" }));
        add(handed_over, session, "activity", to("working", "your_turn"));
    };
    let read = |session: &str| {
        let saved = restored(&conn, "h", session).unwrap();
        (saved.last_event_at, saved.waiting)
    };

    turn("handed");
    assert_eq!(
        read("handed"),
        (Some(handed_over), Some((Activity::YourTurn, handed_over)))
    );

    // as hubs wrote until 2026-12-19: at every start, the session found anew
    turn("stamped");
    let parked_at = handed_over + HOUR;
    add(parked_at, "stamped", "activity", to("your_turn", "parked"));
    let (first, second) = (500 * HOUR, 600 * HOUR);
    add(first, "stamped", "activity", to("idle", "parked"));
    add(second, "stamped", "activity", to("idle", "your_turn"));
    add(
        second + HOUR,
        "stamped",
        "activity",
        to("your_turn", "parked"),
    );
    // the owner's marks are not the session's doing either
    add(
        second + 2 * HOUR,
        "stamped",
        "resolved",
        json!({ "keep": true }),
    );
    assert_eq!(
        read("stamped"),
        (Some(handed_over), Some((Activity::Parked, handed_over)))
    );
    // the texts gone by age: the times are read from what outlives them
    conn.execute(
        "DELETE FROM event_texts WHERE id IN (SELECT e.id FROM events e
            JOIN sessions s ON s.id = e.session_id WHERE s.uuid = 'stamped')",
        [],
    )
    .unwrap();
    assert_eq!(
        read("stamped"),
        (Some(handed_over), Some((Activity::Parked, handed_over)))
    );

    // first seen waiting by a poll: that is all the store knows of its hand-over
    add(first, "found", "activity", to("idle", "parked"));
    add(second, "found", "activity", to("idle", "parked"));
    assert_eq!(read("found"), (None, Some((Activity::Parked, first))));

    turn("working");
    add(12 * HOUR, "working", "prompt", json!({ "text": "more" }));
    add(12 * HOUR, "working", "activity", to("your_turn", "working"));
    assert_eq!(read("working"), (Some(12 * HOUR), None));

    turn("ended");
    add(13 * HOUR, "ended", "activity", to("your_turn", "gone"));
    add(13 * HOUR, "ended", "end", json!({ "reason": "exited" }));
    assert_eq!(read("ended"), (Some(handed_over), None));
    assert_eq!(read("never"), (None, None));

    // resumed on another machine: this one's copy stays where it was
    turn("moved");
    for (kind, fields) in [("prompt", json!({})), ("activity", to("idle", "working"))] {
        events::put_json(&conn, "other", "moved", 20 * HOUR, kind, fields);
    }
    assert_eq!(
        read("moved"),
        (Some(handed_over), Some((Activity::YourTurn, handed_over)))
    );

    // a session only the store has left: its last own event, not the hub's last row
    sessions::put(&conn, "stamped", "h", "/w", prompted, "kind = 'background'");
    let workspaces = Workspaces::new(&["/w".into()], "/home");
    let left = ended_session(&conn, "stamped", &workspaces)
        .unwrap()
        .unwrap();
    assert_eq!(left.last_event_at, handed_over);
}

#[test]
fn the_sizes_give_the_harness_s_tables_as_a_part_of_their_own() {
    let conn = memory();
    let tables = table_sizes(&conn).unwrap();
    let part = |name: &str| {
        let table = tables.iter().find(|table| table.name == name);
        table.map(|table| table.part.as_str())
    };
    for table in [
        "harness_entries",
        "harness_versions",
        "harness_contents",
        "harness_files",
        "harness_log",
    ] {
        assert_eq!(part(table), Some("harness"), "{table}");
    }
    // the others where they were
    assert_eq!(part("notes"), Some("knowledge"));
    assert_eq!(part("sync_files"), Some("sync"));
    assert_eq!(part("ui_tokens"), Some("other"));
}

#[test]
fn a_session_is_on_the_machine_it_was_opened_on_last() {
    let dir = std::env::temp_dir().join(format!("ccdash-store-moved-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("t.db");
    let store = Store::open(&path, Default::default()).unwrap();
    let row = |ended_at: Option<i64>, model_id: Option<&str>| StoreMsg::Session {
        id: "s1".into(),
        cwd: "/w".into(),
        name: None,
        title: Some("Parser".into()),
        kind: Kind::Background,
        started_at: 1,
        ended_at,
        branch: None,
        launched: true,
        workspace: Some("w".into()),
        project: None,
        pinned: false,
        continues: None,
        parent: None,
        model: None,
        model_id: model_id.map(str::to_owned),
        effort: None,
    };
    let on = || {
        std::thread::sleep(std::time::Duration::from_millis(80));
        rusqlite::Connection::open(&path)
            .unwrap()
            .query_row(
                "SELECT host, ended_at, model_id FROM sessions_named",
                [],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<i64>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .unwrap()
    };
    let opus = Some("claude-opus-5-6".to_owned());
    store.send("navi", row(None, Some("claude-opus-5-6")));
    store.send("flat", row(None, None));
    assert_eq!(on(), ("flat".into(), None, opus.clone()));
    // the copy navi was left with ends there: the session does not
    store.send("navi", row(Some(7), None));
    assert_eq!(on(), ("flat".into(), None, opus.clone()));
    store.send("flat", row(Some(9), None));
    assert_eq!(on(), ("flat".into(), Some(9), opus));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_subagents_a_session_had_are_read_back() {
    let conn = memory();
    let start = |agent: &str, name: &str, by: Option<&str>| json!({"agent": agent, "agent_type": "Explore", "description": name, "by": by, "text": "t"});
    let call = |agent: &str| json!({"agent": agent, "tool": "Read", "summary": "x", "ok": true});
    let mut events = vec![
        (1, "agent_start", start("old", "Old", None)),
        (2, "end", json!({"reason": "exit"})),
        (3, "agent_start", start("a1", "One", None)),
        (4, "agent_tool", call("a1")),
        (
            5,
            "subagent",
            json!({"agent": "a1", "agent_type": "Explore"}),
        ),
        (6, "agent_start", start("a2", "Two", None)),
        (
            7,
            "agent_told",
            json!({"agent": "a2", "description": "Three", "by": "a1", "first": true}),
        ),
        (8, "agent_tool", call("a2")),
        // woken: its tool calls count anew, as they do live
        (9, "agent_start", start("a1", "One", None)),
    ];
    events.extend((10..13).map(|ts| (ts, "agent_tool", call("a1"))));
    for (ts, kind, data) in events {
        events::put_json(&conn, "h", "s", ts, kind, data);
    }
    let called = restored(&conn, "h", "s").unwrap().called;
    let read: Vec<_> = called
        .iter()
        .map(|c| {
            (
                c.id.as_str(),
                c.description.as_deref().unwrap(),
                c.by.as_deref(),
                (c.started_at, c.tools, c.ended),
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            ("old", "Old", None, (1, 0, true)),
            ("a2", "Three", Some("a1"), (6, 1, false)),
            ("a1", "One", None, (9, 3, false)),
        ]
    );
}

#[test]
fn the_texts_begin_where_the_first_event_without_them_ends() {
    let dir = Scratch::new("kept");
    let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
    let conn = open_writer(&dir.join("t.db")).unwrap();
    let to = json!({ "from": "idle", "state": "working" });
    events::put_json(&conn, "h", "s", 1, "activity", to);
    for ts in 2..5 {
        events::put_json(&conn, "h", "s", ts, "prompt", json!({ "text": "go" }));
    }
    let since = || {
        let kept = store.kept(false).unwrap();
        (kept.events, kept.since, kept.texts_since)
    };
    assert_eq!(since(), (4, Some(1), None), "all there: no text is missing");
    conn.execute("DELETE FROM event_texts WHERE at < 4", [])
        .unwrap();
    assert_eq!(since(), (4, Some(1), Some(4)));
}
