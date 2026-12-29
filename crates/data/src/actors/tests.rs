use rusqlite::params;

use super::*;
use crate::{
    knowledge::{self, NoteKind, Status, Upsert},
    store, tokens,
};

fn named(conn: &Connection, id: Id<ActorRecord>) -> (String, Option<String>, Option<String>) {
    conn.query_row(
        "SELECT kind, name, signed FROM actors_named WHERE id = ?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap()
}

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn write(conn: &Connection, slug: &str, by: &Actor, now: i64) {
    let up = Upsert {
        slug: slug.into(),
        kind: NoteKind::Memory,
        project: None,
        title: slug.into(),
        summary: None,
        status: Status::Active,
        extra: serde_json::json!({}),
        body: format!("at {now}"),
        links: Vec::new(),
        created_at: None,
        updated_at: None,
        verified: false,
    };
    knowledge::upsert(conn, "ws", &up, by, now).unwrap();
}

#[test]
fn everyone_has_one_row_with_a_name() {
    let conn = store::memory();
    tokens::stub(&conn, 3, "Phone");
    let s = |text: &str| Some(text.to_owned());
    for (actor, kind, name) in [
        (Actor::Session("5f1c".into()), "session", s("5f1c")),
        (Actor::Machine("desk".into()), "machine", s("desk")),
        (Actor::Panel(Some(3)), "panel", s("Phone")),
        (Actor::Panel(None), "panel", None),
        (Actor::Import, "import", None),
        (Actor::Hub, "ccdash", None),
    ] {
        let id = actor.id(&conn, 10).unwrap();
        assert_eq!(actor.id(&conn, 20).unwrap(), id, "{actor:?}");
        let signed = actor.signed().map(str::to_owned);
        assert_eq!(
            named(&conn, id),
            (kind.to_owned(), name, signed),
            "{actor:?}"
        );
    }
    assert_eq!(count(&conn, "actors"), 6);
    // whom only a deed names is no session and no machine of the hub's
    assert_eq!(count(&conn, "sessions_named"), 0);
    assert!(machines::all(&conn).unwrap().is_empty());

    // a device whose row went between the request and the write
    let gone = Actor::Panel(Some(99)).id(&conn, 30).unwrap();
    assert_eq!(gone, Actor::Panel(None).id(&conn, 30).unwrap());
}

#[test]
fn a_write_on_a_machine_is_the_session_s_or_whoever_is_at_its_shell() {
    assert_eq!(
        Actor::on("desk", Some("5f1c")),
        Actor::Session("5f1c".into())
    );
    assert_eq!(Actor::on("desk", None), Actor::Machine("desk".into()));
}

#[test]
fn an_origin_on_the_wire_comes_back_as_it_was() {
    let conn = store::memory();
    tokens::stub(&conn, 3, "Phone");
    for origin in [
        Origin::panel(Some(3), "Phone"),
        Origin::panel(None, HUBS_TOKEN),
        Origin::new(OriginKind::Session, "5f1c"),
        Origin::new(OriginKind::Machine, "desk"),
        Origin::new(OriginKind::Import, ""),
        Origin::new(OriginKind::Builtin, ""),
    ] {
        let id = Actor::from(&origin).id(&conn, 1).unwrap();
        let read = conn
            .query_row(
                "SELECT kind, name, token_id FROM actors_named WHERE id = ?1",
                [id],
                |r| Ok(r.get::<_, ActorKind>(0)?.origin(r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(read, origin);
    }
}

#[test]
fn a_row_goes_once_nothing_names_it_and_the_device_with_it() {
    let conn = store::memory();
    let (phone, _) = tokens::mint(&conn, "Phone", &crate::permissions::Grant::OWNER, 10).unwrap();
    tokens::touch(&conn, phone.id, Some("Firefox"), 11).unwrap();
    write(&conn, "by-the-phone", &Actor::Panel(Some(phone.id)), 20);
    write(&conn, "by-a-session", &Actor::Session("5f1c".into()), 21);
    Actor::Machine("desk".into()).id(&conn, 22).unwrap();
    assert_eq!(count(&conn, "actors"), 4, "the hub made the workspace");

    tokens::revoke(&conn, phone.id, 30).unwrap();
    let later = 31 + tokens::KEEP_DEAD_MS;
    let sweep = || {
        release(&conn).unwrap();
        sessions::release(&conn).unwrap();
        tokens::prune(&conn, later).unwrap();
    };
    sweep();
    assert_eq!(count(&conn, "actors"), 3, "nothing named the machine");
    // the device is a name now: it opens nothing, and what it was is gone
    let left: (String, bool, bool) = conn
        .query_row(
            "SELECT label, token_hash IS NULL, user_agent IS NULL FROM tokens WHERE id = ?1",
            [phone.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(left, ("Phone".to_owned(), true, true));
    assert!(tokens::list(&conn, later).unwrap().is_empty());
    // the next one gets a number of its own
    let (next, _) =
        tokens::mint(&conn, "Tablet", &crate::permissions::Grant::OWNER, later).unwrap();
    assert_ne!(next.id, phone.id);

    // edited since by the session: the former version still names the phone
    write(
        &conn,
        "by-the-phone",
        &Actor::Session("5f1c".into()),
        later + 1,
    );
    sweep();
    assert_eq!(count(&conn, "actors"), 3);

    conn.execute("DELETE FROM notes WHERE slug = ?1", params!["by-the-phone"])
        .unwrap();
    sweep();
    assert_eq!((count(&conn, "actors"), count(&conn, "tokens")), (2, 1));
    conn.execute("DELETE FROM notes WHERE slug = ?1", params!["by-a-session"])
        .unwrap();
    sweep();
    assert_eq!((count(&conn, "actors"), count(&conn, "sessions")), (1, 0));
}
