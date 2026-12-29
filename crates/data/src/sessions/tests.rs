use super::*;
use crate::{claims, db::record::first, model::Claim, store};

fn said(id: &str, ended_at: Option<i64>, continues: Option<&str>) -> StoreMsg {
    StoreMsg::Session {
        id: id.into(),
        cwd: "/w".into(),
        name: None,
        title: Some(format!("about {id}")),
        kind: Kind::Interactive,
        started_at: 10,
        ended_at,
        branch: None,
        launched: true,
        workspace: None,
        project: None,
        pinned: false,
        continues: continues.map(str::to_owned),
        parent: None,
        model: None,
        model_id: None,
        effort: None,
    }
}

fn row(conn: &Connection, uuid: &str) -> Option<SessionRecord> {
    first(conn, "WHERE uuid = ?1", [uuid]).unwrap()
}

fn claim() -> Claim {
    Claim {
        what: "tests".into(),
        paths: vec!["/w/a".into()],
        issue: None,
        since: 5,
        until: None,
    }
}

#[test]
fn an_id_is_held_until_the_hub_hears_of_the_session() {
    let conn = store::memory();
    // a claim made while the hub was away comes before its session
    claims::save(&conn, "early", Some(&claim())).unwrap();
    let held = row(&conn, "early").unwrap();
    assert_eq!((held.started_at, held.created_at), (None, 5));
    let named = |uuid: &str| -> i64 {
        conn.query_row(
            "SELECT count(*) FROM sessions_named WHERE uuid = ?1",
            [uuid],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(named("early"), 0, "no session yet");
    assert_eq!(reserve(&conn, "early", 6).unwrap(), held.id);

    // also when the first that is heard is its end, from any machine
    save(&conn, "desk", &said("early", Some(20), Some("lost")), 30).unwrap();
    let known = row(&conn, "early").unwrap();
    assert_eq!(known.id, held.id);
    assert_eq!((known.started_at, known.ended_at), (Some(10), Some(20)));
    assert_eq!((named("early"), named("lost")), (1, 0));
    assert_eq!(known.continues_id, id_of(&conn, "lost").unwrap());
    assert!(claims::load(&conn, "early", 6).unwrap().is_some());
}

#[test]
fn a_session_is_where_it_was_opened_last() {
    let conn = store::memory();
    save(&conn, "desk", &said("s", None, None), 30).unwrap();
    save(&conn, "lap", &said("s", None, None), 31).unwrap();
    save(&conn, "desk", &said("s", Some(40), None), 41).unwrap();
    let on = || row(&conn, "s").unwrap();
    assert_eq!(on().machine_id, machines::id_of(&conn, "lap").unwrap());
    assert_eq!(
        (on().ended_at, on().created_at, on().updated_at),
        (None, 30, 31)
    );
    // one replayed from a transcript of no known machine
    save(&conn, "", &said("nowhere", Some(20), None), 50).unwrap();
    assert_eq!(row(&conn, "nowhere").unwrap().machine_id, None);
    assert_eq!(machines::id_of(&conn, "").unwrap(), None);
    let host: String = conn
        .query_row(
            "SELECT host FROM sessions_named WHERE uuid = 'nowhere'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(host, "");
}

#[test]
fn past_its_age_a_session_is_only_an_id_until_nothing_refers_to_it() {
    let conn = store::memory();
    save(&conn, "desk", &said("old", Some(20), None), 20).unwrap();
    save(&conn, "desk", &said("alone", Some(20), None), 20).unwrap();
    save(&conn, "desk", &said("open", None, None), 20).unwrap();
    save(&conn, "desk", &said("copy", Some(200), Some("old")), 200).unwrap();
    conn.execute(
        "INSERT INTO event_facts (ts, host, session, kind, data, event)
            VALUES (15, 'desk', 'open', 'prompt', '{}', 1)",
        [],
    )
    .unwrap();
    assert_eq!(expire(&conn, 100, 500).unwrap(), 2);
    release(&conn).unwrap();
    let old = row(&conn, "old").expect("its copy goes on from it");
    assert_eq!((old.started_at, old.title, old.cwd), (None, None, None));
    assert!(row(&conn, "alone").is_none(), "nothing refers to it");
    assert!(
        row(&conn, "open").unwrap().title.is_some(),
        "still has numbers"
    );

    assert_eq!(expire(&conn, 300, 500).unwrap(), 1);
    release(&conn).unwrap();
    assert!(row(&conn, "copy").is_none());
    release(&conn).unwrap();
    assert!(row(&conn, "old").is_none(), "the last that named it went");
}
