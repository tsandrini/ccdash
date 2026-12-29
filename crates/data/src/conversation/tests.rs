use super::*;

fn db() -> Connection {
    store::memory()
}

/// `a` ← `b` ← `c`: `b` is a copy of `a` made at 20 (and `a` goes on by
/// itself), `c` a copy of `b` made at 40; `d` continues a session the
/// store never had.
fn chain() -> Connection {
    use serde_json::json;
    let conn = db();
    for (id, title, started_at, continues) in [
        ("a", Some("Refactor"), 1, None),
        ("b", None, 20, Some("a")),
        ("c", Some("Refactor"), 40, Some("b")),
        ("d", None, 50, Some("lost")),
    ] {
        conn.execute(
            "INSERT INTO sessions (id, host, cwd, title, kind, started_at, continues)
                    VALUES (?1, 'h', '/w', ?2, 'background', ?3, ?4)",
            params![id, title, started_at, continues],
        )
        .unwrap();
    }
    let put = |session: &str, ts: i64, kind: &str, data: Value| {
        conn.execute(
            "INSERT INTO events VALUES (?1, 'h', ?2, ?3, ?4)",
            params![ts, session, kind, data.to_string()],
        )
        .unwrap();
    };
    put("a", 1, "start", json!({"source": "startup"}));
    put("a", 2, "prompt", json!({"text": "a1"}));
    put("a", 3, "reply", json!({"text": "ra1"}));
    put("a", 5, "prompt", json!({"text": "a2"}));
    put("a", 6, "reply", json!({"text": "ra2"}));
    put("b", 20, "start", json!({"source": "resume"}));
    put(
        "b",
        20,
        "continues",
        json!({"session": "a", "from_model": "Opus 5.5", "from_effort": "high",
            "model": "claude-fable-5-2", "effort": "high"}),
    );
    put("b", 21, "prompt", json!({"text": "b1"}));
    put("b", 22, "reply", json!({"text": "rb1"}));
    put("a", 25, "prompt", json!({"text": "a3, after its copy"}));
    put("b", 30, "end", json!({"reason": "stopped"}));
    // the agents poll saw `c` before its SessionStart did
    put("c", 40, "continues", json!({"session": "b"}));
    put("c", 41, "start", json!({"source": "resume"}));
    put("c", 42, "prompt", json!({"text": "c1"}));
    put("c", 43, "reply", json!({"text": "rc1"}));
    put("d", 50, "continues", json!({"session": "lost"}));
    conn
}

/// Each exchange as (the earlier session it is from, its prompt).
fn outline(c: &Conversation) -> Vec<(Option<&str>, Option<&str>)> {
    c.exchanges
        .iter()
        .map(|e| (e.session.as_deref(), e.prompt.as_deref()))
        .collect()
}

#[test]
fn a_copy_shows_what_it_continues_first() {
    let conn = chain();
    let c = conversation(&conn, "c", None, 10).unwrap();
    assert_eq!(
        outline(&c),
        [
            (Some("a"), None),
            (Some("a"), Some("a1")),
            (Some("a"), Some("a2")),
            (Some("b"), None),
            (Some("b"), Some("b1")),
            (None, None),
            (None, Some("c1")),
        ],
        "the chain, each part up to when its copy started"
    );
    assert!(!c.more);
    let [
        Item::Continued {
            at: 20,
            session,
            title,
            known: true,
            from_model,
            from_effort,
            model,
            effort,
            ..
        },
    ] = &c.exchanges[3].items[..]
    else {
        panic!(
            "the seam stands for the copy's start: {:?}",
            c.exchanges[3].items
        );
    };
    assert_eq!(
        (session.as_str(), title.as_deref()),
        ("a", Some("Refactor"))
    );
    assert_eq!(
        [from_model, from_effort, model, effort].map(|v| v.as_deref()),
        [
            Some("Opus 5.5"),
            Some("high"),
            Some("claude-fable-5-2"),
            Some("high")
        ]
    );
    assert!(
        matches!(
            c.exchanges[5].items[..],
            [Item::Continued { ref session, title: None, known: true, .. }] if session == "b"
        ),
        "{:?}",
        c.exchanges[5].items
    );
    assert!(matches!(
        c.exchanges[4].items[..],
        [Item::Reply { .. }, Item::End { .. }]
    ));

    // the session that was copied keeps its own chat, whole
    let a = conversation(&conn, "a", None, 10).unwrap();
    assert_eq!(
        outline(&a),
        [
            (None, None),
            (None, Some("a1")),
            (None, Some("a2")),
            (None, Some("a3, after its copy"))
        ]
    );

    // an earlier session the store never had: the seam alone
    let d = conversation(&conn, "d", None, 10).unwrap();
    assert!(matches!(
        d.exchanges[0].items[..],
        [Item::Continued { ref session, title: None, known: false, .. }] if session == "lost"
    ));
}

#[test]
fn a_chain_pages_back_across_its_sessions() {
    let conn = chain();
    let newest = conversation(&conn, "c", None, 2).unwrap();
    assert_eq!(
        outline(&newest),
        [
            (Some("b"), None),
            (Some("b"), Some("b1")),
            (None, None),
            (None, Some("c1"))
        ]
    );
    assert!(newest.more, "the first session's exchanges are left");
    let older = conversation(&conn, "c", Some(newest.exchanges[0].at), 2).unwrap();
    assert_eq!(
        outline(&older),
        [
            (Some("a"), None),
            (Some("a"), Some("a1")),
            (Some("a"), Some("a2"))
        ]
    );
    assert!(!older.more);

    // a page that ends inside a session
    let one = conversation(&conn, "c", None, 1).unwrap();
    assert_eq!(outline(&one), [(None, None), (None, Some("c1"))]);
    assert!(one.more);
    let last = conversation(&conn, "b", Some(5), 5).unwrap();
    assert_eq!(outline(&last), [(Some("a"), None), (Some("a"), Some("a1"))]);
    assert!(!last.more);

    // the composer's history reaches back the same way
    let texts: Vec<String> = prompts(&conn, Some("c"), None, &asked(&[]), &Sight::everything())
        .unwrap()
        .items
        .into_iter()
        .map(|p| p.text)
        .collect();
    assert_eq!(texts, ["c1", "b1", "a2", "a1"]);
}

/// What `GET /prompts` is asked.
fn asked(pairs: &[(&str, &str)]) -> List {
    List::asked(&PROMPTS, pairs)
}

fn event(conn: &Connection, ts: i64, kind: &str, data: Value) {
    conn.execute(
        "INSERT INTO events VALUES (?1, 'h', 's', ?2, ?3)",
        params![ts, kind, data.to_string()],
    )
    .unwrap();
}

fn seed(conn: &Connection) {
    use serde_json::json;
    event(conn, 1, "start", json!({"source": "startup"}));
    event(
        conn,
        2,
        "activity",
        json!({"from": "idle", "to": "working"}),
    );
    event(conn, 2, "prompt", json!({"text": "first"}));
    event(
        conn,
        3,
        "tool",
        json!({"name": "Edit", "summary": "a.rs", "ms": 5, "ok": true}),
    );
    event(
        conn,
        4,
        "tool",
        json!({"name": "Bash", "summary": "make", "ms": 9, "ok": false}),
    );
    event(conn, 5, "reply", json!({"text": "**done**"}));
    event(
        conn,
        5,
        "activity",
        json!({"from": "working", "to": "your_turn"}),
    );
    event(conn, 10, "prompt", json!({"text": "second"}));
    event(
        conn,
        10,
        "activity",
        json!({"from": "your_turn", "to": "working"}),
    );
    event(
        conn,
        11,
        "tool",
        json!({"name": "Edit", "summary": "a.rs", "ms": 5, "ok": true}),
    );
    event(
        conn,
        12,
        "subagent",
        json!({"agent_type": "Explore", "description": "find it", "ms": 3, "tools": 4, "text": "found"}),
    );
}

#[test]
fn a_conversation_says_when_its_texts_are_past_their_age() {
    use serde_json::json;
    let conn = db();
    let put = |ts: i64, kind: &str, data: Value| {
        conn.execute(
            "INSERT INTO events VALUES (?1, 'h', 's', ?2, ?3)",
            params![ts, kind, data.to_string()],
        )
        .unwrap();
    };
    put(10, "prompt", json!({ "text": "first" }));
    put(11, "reply", json!({ "text": "one" }));
    put(20, "prompt", json!({ "text": "second" }));
    put(21, "reply", json!({ "text": "two" }));
    let whole = conversation(&conn, "s", None, 10).unwrap();
    assert_eq!((whole.exchanges.len(), whole.texts_gone), (2, false));
    // more to page back to is said as that, not as gone
    let page = conversation(&conn, "s", None, 1).unwrap();
    assert_eq!((page.more, page.texts_gone), (true, false));

    // the first exchange's texts are dropped; its numbers stay
    conn.execute("DELETE FROM events WHERE ts < 20", [])
        .unwrap();
    let rest = conversation(&conn, "s", None, 10).unwrap();
    assert_eq!(
        (rest.exchanges.len(), rest.more, rest.texts_gone),
        (1, false, true)
    );
    // and all of them
    conn.execute("DELETE FROM events", []).unwrap();
    let none = conversation(&conn, "s", None, 10).unwrap();
    assert_eq!((none.exchanges.len(), none.texts_gone), (0, true));
    // a session that never said anything has nothing gone
    let never = conversation(&conn, "other", None, 10).unwrap();
    assert!(!never.texts_gone);
}

#[test]
fn groups_events_under_prompts_and_pages_backwards() {
    let conn = db();
    seed(&conn);

    let all = conversation(&conn, "s", None, 10).unwrap();
    assert!(!all.more);
    assert_eq!(all.exchanges.len(), 3);
    assert_eq!(all.exchanges[0].prompt, None);
    assert_eq!(
        all.exchanges[0].items,
        [Item::Start {
            id: 1,
            at: 1,
            source: "startup".into()
        }]
    );
    assert_eq!(all.exchanges[1].prompt.as_deref(), Some("first"));
    assert_eq!(all.exchanges[1].items.len(), 3);
    assert_eq!(
        all.exchanges[1].items[2],
        Item::Reply {
            id: 6,
            at: 5,
            html: "<p><strong>done</strong></p>\n".into()
        }
    );

    let newest = conversation(&conn, "s", None, 1).unwrap();
    assert!(newest.more);
    assert_eq!(newest.exchanges.len(), 1);
    assert_eq!(newest.exchanges[0].prompt.as_deref(), Some("second"));
    assert!(matches!(
        newest.exchanges[0].items[1],
        Item::Subagent { tools: Some(4), .. }
    ));

    let older = conversation(&conn, "s", Some(newest.exchanges[0].at), 1).unwrap();
    assert!(!older.more);
    assert_eq!(older.exchanges.len(), 2);
    assert_eq!(older.exchanges[1].prompt.as_deref(), Some("first"));
}

#[test]
fn messages_between_tools_and_no_duplicate_reply() {
    use serde_json::json;
    let conn = db();
    event(&conn, 1, "prompt", json!({"text": "go"}));
    event(&conn, 2, "message", json!({"text": "Let me look."}));
    event(
        &conn,
        3,
        "tool",
        json!({"name": "Read", "summary": "a", "ok": true}),
    );
    event(&conn, 4, "message", json!({"text": "All  done.\n"}));
    event(&conn, 5, "reply", json!({"text": "All done."}));
    let c = conversation(&conn, "s", None, 10).unwrap();
    let kinds: Vec<&str> = c.exchanges[0]
        .items
        .iter()
        .map(|i| match i {
            Item::Message { .. } => "message",
            Item::Tool { .. } => "tool",
            Item::Reply { .. } => "reply",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["message", "tool", "reply"]);
}

#[test]
fn parallel_calls_in_one_millisecond_keep_their_own_ids() {
    use serde_json::json;
    let conn = db();
    event(&conn, 1, "prompt", json!({"text": "go"}));
    for summary in ["cat a", "cat b"] {
        event(
            &conn,
            2,
            "tool",
            json!({"name": "Bash", "summary": summary, "ok": true}),
        );
    }
    let c = conversation(&conn, "s", None, 10).unwrap();
    let ids: Vec<i64> = c.exchanges[0]
        .items
        .iter()
        .map(|i| match i {
            Item::Tool { id, at: 2, .. } => *id,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!((c.exchanges[0].id, ids.as_slice()), (1, [2, 3].as_slice()));
}

#[test]
fn a_report_is_an_item_of_the_exchange_that_made_it() {
    use serde_json::json;
    let conn = db();
    event(&conn, 1, "prompt", json!({ "text": "make a report" }));
    event(
        &conn,
        2,
        crate::hub::reports::EVENT,
        json!({ "workspace": "ws", "slug": "x--2026-11-04", "title": "X", "bytes": 10, "replaced": true }),
    );
    event(&conn, 3, "reply", json!({ "text": "done" }));
    let c = conversation(&conn, "s", None, 10).unwrap();
    assert_eq!(c.exchanges.len(), 1);
    assert!(matches!(
        &c.exchanges[0].items[0],
        Item::Report { workspace, slug, title, replaced: true, .. }
            if workspace == "ws" && slug == "x--2026-11-04" && title == "X"
    ));
    assert!(matches!(&c.exchanges[0].items[1], Item::Reply { .. }));
}

#[test]
fn a_task_notification_starts_an_exchange_and_a_page() {
    use serde_json::json;
    let conn = db();
    event(&conn, 1, "prompt", json!({"text": "go"}));
    event(&conn, 2, "reply", json!({"text": "started it"}));
    let note = "<task-notification>\n<status>completed</status>\n<summary>Agent \"Map it\" finished</summary>\n</task-notification>";
    event(&conn, 3, task_notification::KIND, json!({ "text": note }));
    event(&conn, 4, "reply", json!({"text": "it is mapped"}));

    let newest = conversation(&conn, "s", None, 1).unwrap();
    assert!(newest.more);
    let ex = &newest.exchanges[0];
    assert_eq!((ex.id, ex.at, ex.prompt.as_deref()), (3, 3, None));
    let task = ex.task.as_ref().unwrap();
    assert_eq!(
        (task.name.as_deref(), task.summary.as_str()),
        (Some("Map it"), "finished")
    );
    assert_eq!(ex.items.len(), 1);
    let json =
        serde_json::to_value(&conversation(&conn, "s", None, 10).unwrap().exchanges[0]).unwrap();
    assert!(json.get("task").is_none(), "absent on a prompt's exchange");
}

#[test]
fn a_subagent_message_starts_an_exchange_with_its_name() {
    use serde_json::json;
    let conn = db();
    event(&conn, 1, "prompt", json!({"text": "go"}));
    let report = "<agent-message from=\"a1\">\nmapped\n</agent-message>";
    event(
        &conn,
        2,
        agent_message::KIND,
        json!({ "text": report, "name": "Map it", "agent_type": "Explore" }),
    );
    let c = conversation(&conn, "s", None, 1).unwrap();
    assert!(c.more);
    let agent = c.exchanges[0].agent.as_ref().unwrap();
    assert_eq!(
        (
            agent.from.as_str(),
            agent.name.as_deref(),
            agent.html.as_str()
        ),
        ("a1", Some("Map it"), "<p>mapped</p>\n")
    );
}

#[test]
fn caps_tools_in_long_exchanges() {
    use serde_json::json;
    let conn = db();
    event(&conn, 1, "prompt", json!({"text": "go"}));
    for ts in 2..(2 + MAX_TOOLS_PER_EXCHANGE as i64 + 5) {
        event(
            &conn,
            ts,
            "tool",
            json!({"name": "Read", "summary": ts.to_string(), "ok": true}),
        );
    }
    let c = conversation(&conn, "s", None, 10).unwrap();
    assert_eq!(c.exchanges[0].omitted, 5);
    assert_eq!(c.exchanges[0].items.len(), MAX_TOOLS_PER_EXCHANGE);
    assert!(matches!(&c.exchanges[0].items[0], Item::Tool { summary, .. } if summary == "7"));
}

#[test]
fn tool_output_and_command_ride_along() {
    use serde_json::json;
    let conn = db();
    event(&conn, 1, "prompt", json!({"text": "go"}));
    event(
        &conn,
        2,
        "tool",
        json!({"name": "Bash", "summary": "make", "ok": false, "command": "make\nmake test", "output": "Exit code 2"}),
    );
    let c = conversation(&conn, "s", None, 10).unwrap();
    assert_eq!(
        c.exchanges[0].items[0],
        Item::Tool {
            id: 2,
            at: 2,
            name: "Bash".into(),
            summary: "make".into(),
            ms: None,
            ok: false,
            description: None,
            command: Some("make\nmake test".into()),
            output: Some("Exit code 2".into()),
            pictures: Vec::new(),
        }
    );
    let json = serde_json::to_value(&c.exchanges[0].items[0]).unwrap();
    assert_eq!(json["output"], "Exit code 2");
    let json = serde_json::to_value(&Item::Tool {
        id: 1,
        at: 1,
        name: "Read".into(),
        summary: "a".into(),
        ms: None,
        ok: true,
        description: None,
        command: None,
        output: None,
        pictures: Vec::new(),
    })
    .unwrap();
    assert!(json.get("output").is_none() && json.get("command").is_none());
}

#[test]
fn a_described_call_and_an_interrupt_show_in_the_exchange() {
    use serde_json::json;
    let conn = db();
    event(&conn, 1, "prompt", json!({"text": "go"}));
    event(
        &conn,
        2,
        "tool",
        json!({"name": "Bash", "summary": "cargo test", "description": "Run the tests", "ok": true, "ms": 1200}),
    );
    event(&conn, 3, "interrupted", json!({"via": "ccdash"}));
    let c = conversation(&conn, "s", None, 10).unwrap();
    let items = &c.exchanges[0].items;
    assert!(matches!(&items[0], Item::Tool { description: Some(d), .. } if d == "Run the tests"));
    assert_eq!(
        items[1],
        Item::Interrupted {
            id: 3,
            at: 3,
            panel: true
        }
    );
    let json = serde_json::to_value(&items[1]).unwrap();
    assert_eq!(json["kind"], "interrupted");
}

#[test]
fn prompts_are_distinct_and_scoped() {
    use serde_json::json;
    let conn = db();
    conn.execute(
        "INSERT INTO sessions (id, host, cwd, kind, started_at) VALUES
                ('s', 'h', '/work/a', 'interactive', 0), ('t', 'h', '/other', 'interactive', 0)",
        [],
    )
    .unwrap();
    crate::store::put_in(&conn, "s", "work", Some("a"));
    event(&conn, 1, "prompt", json!({"text": "first"}));
    event(&conn, 2, "prompt", json!({"text": "second"}));
    event(&conn, 3, "prompt", json!({"text": "first "}));
    conn.execute(
        "INSERT INTO events VALUES (4, 'h', 't', 'prompt', ?1)",
        [json!({"text": "elsewhere"}).to_string()],
    )
    .unwrap();
    conn.execute(
        "UPDATE sessions SET title = 'Elsewhere, named' WHERE id = 't'",
        [],
    )
    .unwrap();
    let all = prompts(&conn, None, None, &asked(&[]), &Sight::everything()).unwrap();
    assert_eq!(all.total, 3);
    let all = all.items;
    assert_eq!(all[0].title.as_deref(), Some("Elsewhere, named"));
    assert_eq!(all[1].title, None);
    assert_eq!(
        all.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(),
        ["elsewhere", "first ", "second"]
    );
    let mine = prompts(&conn, Some("s"), None, &asked(&[]), &Sight::everything()).unwrap();
    assert_eq!((mine.items.len(), mine.total), (2, 2));
    let work = crate::workspace::workspaces_param(&["work".to_owned()]);
    let scoped = prompts(&conn, None, Some(&work), &asked(&[]), &Sight::everything()).unwrap();
    assert_eq!(scoped.total, 2);
    // a page, counted by the texts and not by how often each was sent
    let second = asked(&[("limit", "1"), ("offset", "1")]);
    let page = prompts(&conn, None, None, &second, &Sight::everything()).unwrap();
    assert_eq!((page.items[0].text.as_str(), page.total), ("first ", 3));
    let past = asked(&[("offset", "9")]);
    let page = prompts(&conn, None, None, &past, &Sight::everything()).unwrap();
    assert_eq!((page.items.len(), page.total), (0, 3));

    // every word, in either case; `%` and `_` are plain characters
    event(
        &conn,
        5,
        "prompt",
        json!({"text": "Run the 100% check_all step"}),
    );
    let found = |q: &str| -> Vec<String> {
        prompts(&conn, None, None, &asked(&[("q", q)]), &Sight::everything())
            .unwrap()
            .items
            .into_iter()
            .map(|p| p.text)
            .collect()
    };
    assert_eq!(found("CHECK run"), ["Run the 100% check_all step"]);
    assert_eq!(found("100% check_"), ["Run the 100% check_all step"]);
    assert_eq!(found("check missing"), Vec::<String>::new());
    assert_eq!(found("sec%nd"), Vec::<String>::new());
    assert_eq!(found("  ").len(), 4);
}

#[test]
fn stats_count_and_time() {
    let conn = db();
    seed(&conn);
    let s = stats(&conn, "s", 0, 20, false).unwrap();
    assert_eq!(
        s,
        Stats {
            prompts: 2,
            tools: 3,
            failures: 1,
            files: 1,
            subagents: 1,
            compactions: 0,
            working_ms: 3 + 10,
            permission_ms: 0,
            your_turn_ms: 5,
            parked_ms: 0,
        }
    );
}

#[test]
fn a_calls_pictures_and_a_shown_file_are_in_the_exchange() {
    use serde_json::json;
    let conn = db();
    event(&conn, 1, "prompt", json!({"text": "look"}));
    event(
        &conn,
        2,
        "tool",
        json!({"name": "Read", "summary": "a.png", "ok": true, "pictures": [
            {"id": "0123456789abcdef01234567", "name": "a.png", "width": 800, "height": 450}]}),
    );
    event(
        &conn,
        3,
        "shown",
        json!({"file": "89abcdef0123456789abcdef", "name": "clip.mp4", "caption": "the bug"}),
    );
    let c = conversation(&conn, "s", None, 10).unwrap();
    let Item::Tool { pictures, .. } = &c.exchanges[0].items[0] else {
        panic!("{:?}", c.exchanges[0].items);
    };
    assert_eq!((pictures.len(), pictures[0].width), (1, Some(800)));
    assert_eq!(
        c.exchanges[0].items[1],
        Item::Shown {
            id: 3,
            at: 3,
            file: "89abcdef0123456789abcdef".into(),
            name: "clip.mp4".into(),
            caption: Some("the bug".into()),
        }
    );
}

#[test]
fn a_move_is_a_seam_in_the_chat_and_no_new_start() {
    use serde_json::json;
    let conn = db();
    event(&conn, 1, "prompt", json!({"text": "fix it"}));
    event(&conn, 2, "reply", json!({"text": "fixed"}));
    event(
        &conn,
        9,
        "moved",
        json!({"from": "navi", "to": "flat", "from_model": "Opus 5.6", "from_effort": "high",
            "model": null, "effort": "low", "behind": ["w/p"]}),
    );
    event(&conn, 10, "start", json!({"source": "resume"}));
    let c = conversation(&conn, "s", None, 10).unwrap();
    assert_eq!(
        c.exchanges[0].items.last().unwrap(),
        &Item::Moved {
            id: 3,
            at: 9,
            from: "navi".into(),
            to: "flat".into(),
            from_model: Some("Opus 5.6".into()),
            from_effort: Some("high".into()),
            model: None,
            effort: Some("low".into()),
            behind: vec!["w/p".into()],
        }
    );
}

/// Puts events of session `s` (time, kind, data).
fn put(conn: &Connection, events: &[(i64, &str, Value)]) {
    for (ts, kind, data) in events {
        event(conn, *ts, kind, data.clone());
    }
}

/// Each round as (told, its items' names, what it came back with).
fn rounds(run: &AgentRun) -> Vec<(&str, Vec<&str>, Option<&str>)> {
    let name = |i: &Item| match i {
        Item::Tool { summary, .. } => summary.clone(),
        Item::Subagent { description, .. } => description.clone().unwrap(),
        other => panic!("{other:?}"),
    };
    run.rounds
        .iter()
        .map(|r| {
            let items = r.items.iter().map(|i| name(i).leak() as &str).collect();
            (r.told_html.as_str(), items, r.result_html.as_deref())
        })
        .collect()
}

#[test]
fn a_subagents_run_is_what_it_was_told_did_and_said() {
    use serde_json::json;
    let conn = db();
    let tool = |agent: &str, summary: &str| json!({"agent": agent, "name": "Read", "summary": summary, "ms": 1, "ok": true});
    put(
        &conn,
        &[
            (1, "prompt", json!({"text": "go"})),
            (
                2,
                "agent_start",
                json!({"agent": "a1", "agent_type": "Explore", "by": null, "description": "Look", "text": "Look *well*"}),
            ),
            (3, "agent_tool", tool("a1", "x.rs")),
            (
                4,
                "agent_start",
                json!({"agent": "b1", "agent_type": "Explore", "by": "a1", "description": "Deeper", "text": "Look deeper"}),
            ),
            (5, "agent_tool", tool("b1", "y.rs")),
            (
                6,
                "agent_told",
                json!({"agent": "a1", "by": null, "text": "And z"}),
            ),
            (7, "agent_tool", tool("a1", "z.rs")),
            (
                8,
                "subagent",
                json!({"agent": "b1", "agent_type": "Explore", "by": "a1", "description": "Deeper", "ms": 4, "tools": 1, "text": "deep"}),
            ),
            (
                9,
                "subagent",
                json!({"agent": "a1", "agent_type": "Explore", "by": null, "description": "Look", "ms": 7, "tools": 2, "text": "found"}),
            ),
            // woken: its start knows no message, the call tells it right after
            (
                20,
                "agent_start",
                json!({"agent": "a1", "agent_type": "Explore", "by": null, "description": "Look", "text": ""}),
            ),
            (
                21,
                "agent_told",
                json!({"agent": "a1", "by": null, "text": "Once more"}),
            ),
            (22, "agent_tool", tool("a1", "w.rs")),
        ],
    );
    let run = agent_run(&conn, "s", "a1").unwrap().unwrap();
    assert_eq!(run.agent_type, "Explore");
    assert_eq!(run.description.as_deref(), Some("Look"));
    assert_eq!(run.above, []);
    assert_eq!(
        rounds(&run),
        [
            ("<p>Look <em>well</em></p>\n", vec!["x.rs"], None),
            (
                "<p>And z</p>\n",
                vec!["z.rs", "Deeper"],
                Some("<p>found</p>\n")
            ),
            ("<p>Once more</p>\n", vec!["w.rs"], None),
        ]
    );
    assert_eq!(run.rounds[1].ended_at, Some(9));
    assert_eq!(run.rounds[2].at, 20);

    let nested = agent_run(&conn, "s", "b1").unwrap().unwrap();
    assert_eq!(
        rounds(&nested),
        [("<p>Look deeper</p>\n", vec!["y.rs"], Some("<p>deep</p>\n"))]
    );
    let above = AgentName {
        id: "a1".into(),
        name: "Look".into(),
    };
    assert_eq!(nested.above, [above]);

    assert_eq!(agent_run(&conn, "s", "nope").unwrap(), None);

    let chat = conversation(&conn, "s", None, 10).unwrap();
    assert_eq!(chat.exchanges.len(), 1);
    let cards: Vec<_> = chat.exchanges[0]
        .items
        .iter()
        .map(|i| match i {
            Item::Subagent { agent, .. } => agent.as_deref().unwrap(),
            other => panic!("its steps are not the session's: {other:?}"),
        })
        .collect();
    assert_eq!(cards, ["b1", "a1"]);
}

#[test]
fn a_run_goes_by_what_its_own_call_said() {
    use serde_json::json;
    let conn = db();
    put(
        &conn,
        &[
            // the exact word of a call can come before the start it is about
            (
                1,
                "agent_told",
                json!({"agent": "a1", "by": null, "description": "One", "text": "Do one", "first": true}),
            ),
            (
                2,
                "agent_start",
                json!({"agent": "a1", "agent_type": "Explore", "by": "zz", "description": "Two", "text": "Do two"}),
            ),
            (
                3,
                "subagent",
                json!({"agent": "a1", "agent_type": "Explore", "by": "zz", "description": "Two", "ms": 1, "text": ""}),
            ),
        ],
    );
    let run = agent_run(&conn, "s", "a1").unwrap().unwrap();
    assert_eq!(run.description.as_deref(), Some("One"));
    assert_eq!(run.above, []);
    assert_eq!(rounds(&run), [("<p>Do one</p>\n", vec![], Some(""))]);
    let chat = conversation(&conn, "s", None, 10).unwrap();
    let items: Vec<_> = chat.exchanges.iter().flat_map(|e| &e.items).collect();
    let [Item::Subagent { description, .. }] = items[..] else {
        panic!("{items:?}")
    };
    assert_eq!(description.as_deref(), Some("One"), "its card too");
}

#[test]
fn a_run_whose_start_was_not_seen_has_what_there_is() {
    use serde_json::json;
    let conn = db();
    put(
        &conn,
        &[
            (
                50,
                "agent_tool",
                json!({"agent": "a1", "name": "Read", "summary": "x.rs", "ms": 10, "ok": true}),
            ),
            (
                60,
                "subagent",
                json!({"agent": "b1", "agent_type": "Explore", "by": "gone", "ms": 20, "text": "ok"}),
            ),
        ],
    );
    let run = agent_run(&conn, "s", "a1").unwrap().unwrap();
    assert_eq!(rounds(&run), [("", vec!["x.rs"], None)]);
    assert_eq!(run.rounds[0].at, 40);
    let run = agent_run(&conn, "s", "b1").unwrap().unwrap();
    assert_eq!(run.rounds[0].at, 40);
    assert_eq!(run.above[0].name, "Subagent");
    // known only as the one that started another
    assert_eq!(agent_run(&conn, "s", "gone").unwrap(), None);
    // from before subagents had their id kept
    put(
        &conn,
        &[(
            70,
            "subagent",
            json!({"agent_type": "Explore", "text": "old"}),
        )],
    );
    let chat = conversation(&conn, "s", None, 10).unwrap();
    let last = chat.exchanges.last().unwrap().items.last().unwrap();
    assert!(matches!(last, Item::Subagent { agent: None, .. }));
}

#[test]
fn a_copy_finds_the_subagents_of_what_it_continues() {
    use serde_json::json;
    let conn = chain();
    conn.execute(
        "INSERT INTO events VALUES (4, 'h', 'a', 'agent_start', ?1)",
        [json!({"agent": "a1", "agent_type": "Explore", "text": "Look"}).to_string()],
    )
    .unwrap();
    assert!(agent_run(&conn, "c", "a1").unwrap().is_some());
    assert!(agent_run(&conn, "d", "a1").unwrap().is_none());

    // both go on with it: each has its own, after what they share
    for (ts, session, text) in [(1000, "a", "There"), (1001, "c", "Here")] {
        conn.execute(
            "INSERT INTO events VALUES (?1, 'h', ?2, 'agent_told', ?3)",
            params![
                ts,
                session,
                json!({"agent": "a1", "text": text}).to_string()
            ],
        )
        .unwrap();
    }
    put_tool(&conn, "a", 5);
    let told = |session: &str| {
        let run = agent_run(&conn, session, "a1").unwrap().unwrap();
        run.rounds
            .into_iter()
            .map(|r| r.told_html.replace('\n', ""))
            .collect::<Vec<_>>()
    };
    assert_eq!(told("a"), ["<p>Look</p>", "<p>There</p>"]);
    assert_eq!(told("c"), ["<p>Look</p>", "<p>Here</p>"]);
}

fn put_tool(conn: &Connection, session: &str, ts: i64) {
    let data = serde_json::json!({"agent": "a1", "name": "Read", "summary": "x", "ok": true});
    conn.execute(
        "INSERT INTO events VALUES (?1, 'h', ?2, 'agent_tool', ?3)",
        params![ts, session, data.to_string()],
    )
    .unwrap();
}

#[test]
fn a_subagents_steps_are_found_by_an_index() {
    let conn = db();
    let plan: Vec<String> = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {AGENT_EVENTS}"))
        .unwrap()
        .query_map(params!["s", "a1", i64::MAX], |r| r.get(3))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert!(plan[0].contains("events_agents"), "{plan:?}");
}
