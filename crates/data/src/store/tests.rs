use super::*;
use crate::model::TaskStatus;
use serde_json::json;

#[test]
fn a_resolved_mark_survives_a_restart_until_its_wrap_up_ends() {
    let dir = std::env::temp_dir().join(format!("ccdash-resolved-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let conn = open_writer(&dir.join("t.db")).unwrap();
    let add = |ts: i64, session: &str, kind: &str, data: Value| {
        conn.execute(
            "INSERT INTO events VALUES (?1, 'h', ?2, ?3, ?4)",
            params![ts, session, kind, data.to_string()],
        )
        .unwrap();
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
    let at = |s: &str| last_resolved(&conn, s).unwrap();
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
fn notifications_and_subagent_messages_stored_as_prompts_get_their_kind_once() {
    let dir = std::env::temp_dir().join(format!("ccdash-rewrite-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("t.db");
    let conn = open_writer(&path).unwrap();
    for text in [
        "\n<task-notification>\n<summary>x</summary>",
        "fix <task-notification> parsing",
        "<agent-message from=\"a1\">\nW1 request\n</agent-message>",
        "<agent-message from=\"a2\">\n[Subagent hand-back] The report follows:\n  done\n</agent-message>",
    ] {
        conn.execute(
            "INSERT INTO events VALUES (1, 'h', 's', 'prompt', ?1)",
            [json!({ "text": text }).to_string()],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO events VALUES (1, 'h', 's', 'subagent', ?1)",
        [json!({ "description": "Map it", "agent_type": "Explore" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO events VALUES (1, 'h', 's', 'task_notification', ?1)",
        [json!({ "text": "<task-notification>\n<task-id>a1</task-id>\n<summary>Agent \"Port W1\" finished</summary>\n</task-notification>" }).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO events VALUES (2, 'h', 's', 'reply', ?1)",
        [json!({ "text": "Running.\n\n<task-notification>\n</task-notification>" }).to_string()],
    )
    .unwrap();
    conn.execute(
        r"INSERT INTO sessions (id, host, cwd, kind, started_at) VALUES ('w', 'h', 'C:\Users\U\w', 'interactive', 0)",
        [],
    )
    .unwrap();
    conn.pragma_update(None, "user_version", 0).unwrap();
    drop(conn);

    let conn = open_writer(&path).unwrap();
    let key: String = conn
        .query_row("SELECT cwd_key FROM sessions WHERE id = 'w'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(key, "c:/users/u/w");
    let kinds: Vec<String> = conn
        .prepare("SELECT kind FROM events ORDER BY rowid")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        kinds,
        [
            task_notification::KIND,
            "prompt",
            agent_message::KIND,
            agent_message::KIND,
            "subagent",
            task_notification::KIND,
            "reply"
        ]
    );
    let names: Vec<(Option<String>, Option<String>)> = conn
        .prepare(
            "SELECT json_extract(data, '$.name'), json_extract(data, '$.agent_type') FROM events
                    WHERE kind = 'agent_message' ORDER BY rowid",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        names,
        [
            (Some("Port W1".into()), None),
            (Some("Map it".into()), Some("Explore".into()))
        ]
    );
    let reply: String = conn
        .query_row(
            "SELECT json_extract(data, '$.text') FROM events WHERE kind = 'reply'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(reply, "Running.");
    let done: i64 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(done, 8);
    // it is from before workspaces were rows: the configuration's are taken over, once
    let named = ["/srv/w".to_owned()];
    let made = crate::hub::workspaces::migrate(&conn, &named, &[], 1).unwrap();
    assert_eq!(made.unwrap(), ["w"]);
    // the numbers followed every rewrite, and hold no text
    let facts: Vec<(String, String)> = conn
        .prepare("SELECT kind, data FROM event_facts ORDER BY event")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let fact_kinds: Vec<&str> = facts.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(fact_kinds, kinds);
    assert!(
        facts.iter().all(|(_, data)| !data.contains("text")),
        "{facts:?}"
    );
    assert!(facts[4].1.contains("Explore"), "{facts:?}");
    drop(conn);

    // opened again: nothing is copied twice
    let conn = open_writer(&path).unwrap();
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM event_facts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 7);
    drop(conn);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_event_is_kept_whole_and_without_its_texts() {
    let conn = memory();
    let output = "x".repeat(5000);
    conn.execute(
        "INSERT INTO events VALUES (10, 'h', 's', 'tool', ?1)",
        [
            json!({ "name": "Bash", "summary": "cargo test", "ms": 1200, "ok": false,
            "command": "cargo test --all", "output": output })
            .to_string(),
        ],
    )
    .unwrap();
    // NOTE: what is no JSON must not stop the event from being stored
    conn.execute(
        "INSERT INTO events VALUES (11, 'h', 's', 'prompt', 'not json')",
        [],
    )
    .unwrap();
    let facts: Vec<(i64, String, String)> = conn
        .prepare("SELECT ts, kind, data FROM event_facts ORDER BY ts")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(facts.len(), 2);
    let tool: Value = serde_json::from_str(&facts[0].2).unwrap();
    assert_eq!(
        tool,
        json!({ "name": "Bash", "summary": "cargo test", "ms": 1200, "ok": false })
    );
    assert_eq!((facts[1].1.as_str(), facts[1].2.as_str()), ("prompt", "{}"));
    let whole: String = conn
        .query_row("SELECT data FROM events WHERE ts = 10", [], |r| r.get(0))
        .unwrap();
    assert!(whole.len() > 5000);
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
    tx.execute(
        "INSERT INTO sessions (id, host, cwd, kind, started_at, ended_at)
                VALUES ('s', 'h', '/w', 'interactive', 0, 1)",
        [],
    )
    .unwrap();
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
    let text = json!({ "text": "x".repeat(4000) }).to_string();
    let tx = conn.unchecked_transaction().unwrap();
    for i in 0..2000 {
        tx.execute(
            "INSERT INTO events VALUES (?1, 'h', 's', 'reply', ?2)",
            params![i, text],
        )
        .unwrap();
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
            conn.execute(
                "INSERT INTO events VALUES (?1, 'h', ?2, 'reply', '{\"text\":\"words\"}')",
                params![ts, session],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO samples (ts, host, session, cost_usd) VALUES (?1, 'h', ?2, 1.0)",
                params![ts, session],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO sessions (id, host, cwd, kind, started_at, ended_at)
                        VALUES (?1, 'h', '/w', 'interactive', ?2, ?2)",
                params![session, ts],
            )
            .unwrap();
        }
        conn
    };
    let counts = |conn: &Connection| {
        ["events", "event_facts", "samples", "sessions"].map(|table| {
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
            project: Some("q".into()),
            workspace: Some("w".into()),
            place: Some("q".into()),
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
            project: Some("q".into()),
            workspace: Some("w".into()),
            place: Some("q".into()),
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
            json!({ "name": "Edit", "summary": "a.rs", "ok": true }),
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
                kind,
                data,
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
            if let Ok(h) = reader.query_row("SELECT host FROM sessions WHERE id = 's1'", [], |r| {
                r.get(0)
            }) {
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
    assert_eq!(saved.project.as_deref(), Some("q"));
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
        conn.execute(
            "INSERT INTO events VALUES (?1, 'h', ?2, ?3, ?4)",
            params![ts, session, kind, data.to_string()],
        )
        .unwrap();
    };
    let to = |from: &str, to: &str| json!({ "from": from, "to": to });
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
    conn.execute("DELETE FROM events WHERE session = 'stamped'", [])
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
    conn.execute(
        "INSERT INTO events VALUES
            (?1, 'other', 'moved', 'prompt', '{}'),
            (?1, 'other', 'moved', 'activity', ?2)",
        params![20 * HOUR, to("idle", "working").to_string()],
    )
    .unwrap();
    assert_eq!(
        read("moved"),
        (Some(handed_over), Some((Activity::YourTurn, handed_over)))
    );

    // a session only the store has left: its last own event, not the hub's last row
    conn.execute(
        "INSERT INTO sessions (id, host, cwd, kind, started_at) VALUES
            ('stamped', 'h', '/w', 'background', ?1)",
        [prompted],
    )
    .unwrap();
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
        project: None,
        workspace: Some("w".into()),
        place: None,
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
            .query_row("SELECT host, ended_at, model_id FROM sessions", [], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<i64>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })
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

    // rows from before followed no session: each is put where it was last heard
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "UPDATE sessions SET host = 'navi';
        INSERT INTO events (ts, host, session, kind, data) VALUES
            (1, 'navi', 's1', 'prompt', '{}'), (5, 'flat', 's1', 'prompt', '{}'),
            (8, 'navi', 's1', 'end', '{}');
        PRAGMA user_version = 6;",
    )
    .unwrap();
    drop((conn, store));
    let _again = Store::open(&path, Default::default()).unwrap();
    assert_eq!(on().0, "flat");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_subagents_a_session_had_are_read_back() {
    let conn = memory();
    let start = |agent: &str, name: &str, by: Option<&str>| json!({"agent": agent, "agent_type": "Explore", "description": name, "by": by, "text": "t"});
    let mut events = vec![
        (1, "agent_start", start("old", "Old", None)),
        (2, "end", json!({"reason": "exit"})),
        (3, "agent_start", start("a1", "One", None)),
        (4, "agent_tool", json!({"agent": "a1"})),
        (5, "subagent", json!({"agent": "a1"})),
        (6, "agent_start", start("a2", "Two", None)),
        (
            7,
            "agent_told",
            json!({"agent": "a2", "description": "Three", "by": "a1", "first": true}),
        ),
        (8, "agent_tool", json!({"agent": "a2"})),
        // woken: its tool calls count anew, as they do live
        (9, "agent_start", start("a1", "One", None)),
    ];
    events.extend((10..13).map(|ts| (ts, "agent_tool", json!({"agent": "a1"}))));
    for (ts, kind, data) in events {
        conn.execute(
            "INSERT INTO events VALUES (?1, 'h', 's', ?2, ?3)",
            params![ts, kind, data.to_string()],
        )
        .unwrap();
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
