use rusqlite::Connection;
use serde_json::json;

use super::*;
use crate::{
    knowledge::{self, NoteOp, ProjectNotes, Status},
    settings::{self, Scope},
    visibility::Sight,
};

fn remember(conn: &Connection, project: &str, title: &str, at: i64) -> String {
    knowledge::apply(
        conn,
        "ws",
        Some(project),
        &Actor::Session("s".into()),
        &NoteOp::Remember {
            title: title.into(),
            body: "x".into(),
            slug: None,
            project: None,
            summary: None,
            supersedes: None,
            status: None,
        },
        &Sight::everything(),
        at,
    )
    .unwrap()
    .slug
}

fn status(conn: &Connection, slug: &str) -> Status {
    knowledge::get(conn, "ws", slug).unwrap().unwrap().status
}

#[test]
fn a_project_is_a_listed_row_and_a_removed_one_a_tombstone() {
    let conn = crate::store::memory();
    assert_eq!(standing(&conn, "ws", "cv").unwrap(), Standing::None);
    assert!(add(&conn, "ws", "cv", &Actor::Panel(None), Origin::Existing, 1).unwrap());
    assert!(
        !add(
            &conn,
            "ws",
            "cv",
            &Actor::Session("s".into()),
            Origin::Session,
            2
        )
        .unwrap()
    );
    add(
        &conn,
        "other",
        "cv",
        &Actor::Panel(None),
        Origin::Created,
        1,
    )
    .unwrap();
    add(&conn, "ws", "blog", &Actor::Panel(None), Origin::Created, 1).unwrap();
    assert_eq!(listed(&conn, "ws").unwrap(), ["blog", "cv"]);
    assert_eq!(standing(&conn, "ws", "cv").unwrap(), Standing::Listed);

    remove(&conn, "ws", "cv", &[], &Actor::Panel(None), 5).unwrap();
    assert_eq!(standing(&conn, "ws", "cv").unwrap(), Standing::Removed);
    assert_eq!(listed(&conn, "ws").unwrap(), ["blog"]);
    assert_eq!(listed(&conn, "other").unwrap(), ["cv"]);
    // a write never brings a removed project back
    assert!(
        !add(
            &conn,
            "ws",
            "cv",
            &Actor::Session("s".into()),
            Origin::Session,
            6
        )
        .unwrap()
    );
    assert_eq!(standing(&conn, "ws", "cv").unwrap(), Standing::Removed);
    assert_eq!(
        removed(&conn, "ws").unwrap(),
        [Tombstone {
            name: "cv".into(),
            removed_at: 5,
            notes: 0
        }]
    );
    assert!(restore(&conn, "ws", "blog", true, &Actor::Panel(None), 7).is_err());
    assert_eq!(
        restore(&conn, "ws", "cv", true, &Actor::Panel(None), 7).unwrap(),
        0
    );
    assert_eq!(standing(&conn, "ws", "cv").unwrap(), Standing::Listed);
    assert!(removed(&conn, "ws").unwrap().is_empty());
}

#[test]
fn a_restore_brings_back_the_notes_its_removal_archived_and_no_others() {
    let conn = crate::store::memory();
    add(&conn, "ws", "cv", &Actor::Panel(None), Origin::Created, 1).unwrap();
    let (one, two, three) = (
        remember(&conn, "cv", "One", 10),
        remember(&conn, "cv", "Two", 10),
        remember(&conn, "cv", "Three", 10),
    );
    // archived before the removal, for a reason of its own
    conn.execute(
        "UPDATE notes SET status = 'archived' WHERE slug = ?1",
        [&three],
    )
    .unwrap();
    let retired = knowledge::retire_project(
        &conn,
        "ws",
        "cv",
        &ProjectNotes::Archive,
        &Actor::Panel(None),
        20,
    )
    .unwrap();
    assert_eq!(retired.archived, [one.clone(), two.clone()]);
    remove(
        &conn,
        "ws",
        "cv",
        &retired.archived,
        &Actor::Panel(None),
        20,
    )
    .unwrap();
    assert_eq!(tombstone(&conn, "ws", "cv").unwrap().unwrap().notes, 2);
    // one of them moved away since: it stays where it went
    conn.execute(
        "UPDATE notes SET project_id = NULL, version = version + 1 WHERE slug = ?1",
        [&two],
    )
    .unwrap();
    assert_eq!(tombstone(&conn, "ws", "cv").unwrap().unwrap().notes, 1);

    assert_eq!(
        restore(&conn, "ws", "cv", true, &Actor::Panel(None), 30).unwrap(),
        1
    );
    assert_eq!(status(&conn, &one), Status::Active);
    assert_eq!(status(&conn, &two), Status::Archived);
    assert_eq!(status(&conn, &three), Status::Archived);

    // without its notes, they stay archived
    let retired = knowledge::retire_project(
        &conn,
        "ws",
        "cv",
        &ProjectNotes::Archive,
        &Actor::Panel(None),
        40,
    )
    .unwrap();
    remove(
        &conn,
        "ws",
        "cv",
        &retired.archived,
        &Actor::Panel(None),
        40,
    )
    .unwrap();
    assert_eq!(
        restore(&conn, "ws", "cv", false, &Actor::Panel(None), 50).unwrap(),
        0
    );
    assert_eq!(status(&conn, &one), Status::Archived);
    assert_eq!(standing(&conn, "ws", "cv").unwrap(), Standing::Listed);
}

#[test]
fn a_rename_takes_the_row_and_its_open_request() {
    let conn = crate::store::memory();
    add(&conn, "ws", "old", &Actor::Panel(None), Origin::Created, 1).unwrap();
    request_open(&conn, &asked("r1", "old", "s1")).unwrap();
    rename(&conn, "ws", "old", "new", 2).unwrap();
    assert_eq!(listed(&conn, "ws").unwrap(), ["new"]);
    assert_eq!(requests_pending(&conn).unwrap()[0].name, "new");
    assert!(rename(&conn, "ws", "old", "newer", 3).is_err());
}

#[test]
fn a_name_that_is_no_project_is_held_for_what_is_kept_under_it() {
    let conn = crate::store::memory();
    let private = |on: bool| {
        let (key, at) = (crate::visibility::SETTING, Scope::project("ws", "cv"));
        match on {
            true => settings::set(&conn, key, &at, json!(true), &Actor::Panel(None), 1),
            false => settings::unset(&conn, key, &at),
        }
        .unwrap()
        .unwrap()
    };
    crate::sessions::put(&conn, "s", "navi", "/ws/cv", 1, "");
    crate::store::put_in(&conn, "s", "ws", Some("cv"));
    let session = || -> (bool, String) {
        conn.query_row(
            "SELECT project_id IS NOT NULL, project FROM sessions_named",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    assert_eq!(session(), (false, "cv".into()), "a directory of it");

    // marked private while it is only being made: no project yet
    private(true);
    assert_eq!(standing(&conn, "ws", "cv").unwrap(), Standing::None);
    assert!(listed(&conn, "ws").unwrap().is_empty());
    assert!(is_taken(&conn, "ws", "cv").unwrap());
    assert_eq!(session(), (true, "cv".into()));
    // the making failed: nothing is left of the name
    private(false);
    assert!(id_of(&conn, "ws", "cv").unwrap().is_none());
    assert_eq!(session(), (false, "cv".into()));

    // it is made: the row is the project's, with what ran there before
    private(true);
    assert!(add(&conn, "ws", "cv", &Actor::Panel(None), Origin::Created, 5).unwrap());
    private(false);
    assert_eq!(listed(&conn, "ws").unwrap(), ["cv"]);
    assert_eq!(session(), (true, "cv".into()));

    // a name that only its last note held can be given to another
    remember(&conn, "old", "One", 6);
    assert!(is_taken(&conn, "ws", "old").unwrap());
    knowledge::retire_project(
        &conn,
        "ws",
        "old",
        &ProjectNotes::Delete,
        &Actor::Panel(None),
        7,
    )
    .unwrap();
    assert!(!is_taken(&conn, "ws", "old").unwrap());
    rename(&conn, "ws", "cv", "old", 8).unwrap();
    assert_eq!(session(), (true, "old".into()));
}

fn asked(id: &str, name: &str, session: &str) -> Request {
    Request {
        id: id.into(),
        workspace: "ws".into(),
        name: name.into(),
        kind: ProjectAsk::Add,
        session: session.into(),
        host: "navi".into(),
        also: Vec::new(),
        why: Some("its notes".into()),
        at: 1,
    }
}

#[test]
fn one_request_waits_per_name_and_a_second_session_joins_it() {
    let conn = crate::store::memory();
    let first = request_open(&conn, &asked("r1", "cv", "s1")).unwrap();
    assert_eq!(first.id, "r1");
    let joined = request_open(&conn, &asked("r2", "cv", "s2")).unwrap();
    assert_eq!(joined.id, "r1");
    assert_eq!(joined.also, [("s2".to_owned(), "navi".to_owned())]);
    // asked twice by the same session, it is one request still
    let again = request_open(&conn, &asked("r3", "cv", "s2")).unwrap();
    assert_eq!(again.also.len(), 1);
    request_open(&conn, &asked("r4", "blog", "s1")).unwrap();
    let pending = requests_pending(&conn).unwrap();
    assert_eq!(
        pending.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["r1", "r4"]
    );
    let view = request_view(&conn, &pending[0]).unwrap();
    assert_eq!((view.ask.as_str(), view.notes), ("hub-r1", 0));
    assert_eq!(request_of_ask(&view.ask), Some("r1"));
    assert_eq!(request_of_ask("17"), None);

    assert!(
        request_close(
            &conn,
            "r1",
            RequestState::Refused,
            Some(&Actor::Panel(None)),
            9
        )
        .unwrap()
    );
    assert!(
        !request_close(
            &conn,
            "r1",
            RequestState::Approved,
            Some(&Actor::Panel(None)),
            9
        )
        .unwrap()
    );
    // a closed one frees the name
    assert_eq!(
        request_open(&conn, &asked("r5", "cv", "s3")).unwrap().id,
        "r5"
    );
}

#[test]
fn a_request_to_make_a_project_keeps_its_kind() {
    let conn = crate::store::memory();
    let make = Request {
        kind: ProjectAsk::Create,
        ..asked("r1", "fresh", "s1")
    };
    assert_eq!(request_open(&conn, &make).unwrap().kind, ProjectAsk::Create);
    let pending = requests_pending(&conn).unwrap();
    assert_eq!(pending[0].kind, ProjectAsk::Create);
    let view = request_view(&conn, &pending[0]).unwrap();
    assert_eq!(
        (view.kind, view.removed_at, view.notes),
        (ProjectAsk::Create, None, 0)
    );
    // a session that asks for the same joins it as what it was opened as
    let joined = request_open(&conn, &asked("r2", "fresh", "s2")).unwrap();
    assert_eq!(
        (joined.id.as_str(), joined.kind),
        ("r1", ProjectAsk::Create)
    );
}
