use super::*;

fn db() -> Connection {
    crate::store::memory()
}

fn out<'a>(from: &'a Actor, to: &'a str, text: &'a str) -> Outgoing<'a> {
    let session = matches!(from, Actor::Session(_));
    Outgoing {
        workspace: "ws",
        by: from,
        from_host: session.then_some("navi"),
        from_label: if session { "Sender" } else { OWNER },
        to_session: to,
        to_host: Some("flat"),
        text,
    }
}

#[test]
fn sent_delivered_read() {
    let conn = db();
    let m = send(
        &conn,
        &out(&Actor::Session("aaaa1111".into()), "bbbb2222", " hello \n"),
        10,
    )
    .unwrap();
    assert_eq!((m.id, m.text.as_str(), m.sent_at), (1, "hello", 10));
    assert!(send(&conn, &out(&Actor::Panel(None), "bbbb2222", "  "), 11).is_err());
    send(
        &conn,
        &out(&Actor::Panel(None), "bbbb2222", "from the panel"),
        12,
    )
    .unwrap();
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
        send(
            &conn,
            &out(&Actor::Panel(None), "x", &format!("m{i}")),
            i as i64,
        )
        .unwrap();
    }
    let e = send(&conn, &out(&Actor::Panel(None), "x", "one more"), 99).unwrap_err();
    assert!(e.to_string().contains("undelivered"), "{e}");
    deliver(&conn, "x", 100).unwrap();
    send(&conn, &out(&Actor::Panel(None), "x", "one more"), 101).unwrap();
    let p = previews(&pending(&conn, "x").unwrap(), 6);
    assert_eq!(p[0].text, "one…");
}

/// The hub's own word finds a session that ended, and the copy that goes on
/// with its conversation; one it does not know, or outside every workspace,
/// has none.
#[test]
fn the_hub_s_own_message_reaches_the_newest_copy() {
    let conn = crate::store::memory();
    let row = |id: &str, workspace: Option<&str>, continues: Option<&str>, at: i64| {
        sessions::put(&conn, id, "navi", "/x", at, "");
        if let Some(from) = continues {
            sessions::link(&conn, id, from, at).unwrap();
        }
        if let Some(workspace) = workspace {
            crate::store::put_in(&conn, id, workspace, None);
        }
    };
    row("ended", Some("acme"), None, 1);
    row("outside", None, None, 1);
    row("first", Some("acme"), None, 1);
    row("copy", Some("acme"), Some("first"), 2);
    row("newer", Some("acme"), Some("copy"), 3);
    let to = |session: &str| {
        let sent = send_from_hub(&conn, session, "rejected: no", 10).unwrap();
        sent.map(|m| (m.to_session, m.workspace))
    };
    let acme = |id: &str| Some((id.to_owned(), "acme".to_owned()));
    assert_eq!(to("ended"), acme("ended"));
    assert_eq!(to("first"), acme("newer"));
    assert_eq!((to("outside"), to("nobody")), (None, None));
    assert_eq!(pending(&conn, "newer").unwrap().len(), 1);
}
