use super::*;

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(SCHEMA).unwrap();
    conn
}

fn out<'a>(from: Option<&'a str>, to: &'a str, text: &'a str) -> Outgoing<'a> {
    Outgoing {
        workspace: "ws",
        from_session: from,
        from_host: from.map(|_| "navi"),
        from_label: from.map_or(OWNER, |_| "Sender"),
        to_session: to,
        to_host: Some("flat"),
        text,
    }
}

#[test]
fn sent_delivered_read() {
    let conn = db();
    let m = send(&conn, &out(Some("aaaa1111"), "bbbb2222", " hello \n"), 10).unwrap();
    assert_eq!((m.id, m.text.as_str(), m.sent_at), (1, "hello", 10));
    assert!(send(&conn, &out(None, "bbbb2222", "  "), 11).is_err());
    send(&conn, &out(None, "bbbb2222", "from the panel"), 12).unwrap();
    assert_eq!(pending(&conn, "bbbb2222").unwrap().len(), 2);
    assert!(pending(&conn, "aaaa1111").unwrap().is_empty());
    assert_eq!(acknowledge(&conn, "bbbb2222", 13).unwrap(), 0);

    let delivered = deliver(&conn, "bbbb2222", 20).unwrap();
    assert_eq!(delivered.len(), 2);
    assert_eq!(delivered[0].delivered_at, Some(20));
    assert!(pending(&conn, "bbbb2222").unwrap().is_empty());
    assert!(deliver(&conn, "bbbb2222", 21).unwrap().is_empty());
    assert_eq!(acknowledge(&conn, "bbbb2222", 22).unwrap(), 2);
    assert_eq!(acknowledge(&conn, "bbbb2222", 23).unwrap(), 0);

    let mine = of_session(&conn, "aaaa1111", 10).unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].read_at, Some(22));
    let theirs = of_session(&conn, "bbbb2222", 1).unwrap();
    assert_eq!(theirs[0].from_label, OWNER);

    let text = injection(&delivered, 20 + 3 * MINUTE_MS);
    assert!(
        text.contains(
            "from the Claude Code session \"Sender\" on navi (aaaa1111), 3 min ago: hello"
        ),
        "{text}"
    );
    assert!(
        text.contains("from the owner (ccdash panel), 3 min ago: from the panel"),
        "{text}"
    );

    prune(&conn, 11).unwrap();
    assert_eq!(of_session(&conn, "bbbb2222", 10).unwrap().len(), 1);
}

#[test]
fn pending_is_capped() {
    let conn = db();
    for i in 0..MAX_PENDING {
        send(&conn, &out(None, "x", &format!("m{i}")), i as i64).unwrap();
    }
    let e = send(&conn, &out(None, "x", "one more"), 99).unwrap_err();
    assert!(e.to_string().contains("undelivered"), "{e}");
    deliver(&conn, "x", 100).unwrap();
    send(&conn, &out(None, "x", "one more"), 101).unwrap();
    let p = previews(&pending(&conn, "x").unwrap(), 6);
    assert_eq!(p[0].text, "one…");
}
