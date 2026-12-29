use std::path::Path;

use serde_json::json;

use super::*;
use crate::{
    fsx::Scratch,
    store::{open_writer, schema::MIGRATIONS},
};

/// A database with the tables from before the files, and nothing that a
/// later migration made; the test sets how far it had come.
fn from_before(path: &Path) -> Connection {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(BASELINE.sql).unwrap();
    conn
}

#[test]
fn notifications_and_subagent_messages_stored_as_prompts_get_their_kind_once() {
    let dir = std::env::temp_dir().join(format!("ccdash-rewrite-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("t.db");
    let conn = from_before(&path);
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
    assert_eq!(done, MIGRATIONS.last().unwrap().number());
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
fn a_session_is_put_on_the_machine_it_was_last_heard_on() {
    let dir = Scratch::new("legacy-moved");
    let path = dir.join("t.db");
    let conn = from_before(&path);
    conn.execute_batch(
        "INSERT INTO sessions (id, host, cwd, kind, started_at)
            VALUES ('s1', 'navi', '/w', 'background', 1);
        INSERT INTO events (ts, host, session, kind, data) VALUES
            (1, 'navi', 's1', 'prompt', '{}'), (5, 'flat', 's1', 'prompt', '{}'),
            (8, 'navi', 's1', 'end', '{}');
        PRAGMA user_version = 6;",
    )
    .unwrap();
    drop(conn);
    let host: String = open_writer(&path)
        .unwrap()
        .query_row("SELECT host FROM sessions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(host, "flat");
}
