use rusqlite::params;

use super::*;
use crate::{db::record::select, event::examples, hub::machines, sessions, store};

/// Every example, in one session, at 0, 1, 2, …
fn all() -> (Connection, Vec<Event>) {
    let conn = store::memory();
    let session = sessions::reserve(&conn, "s", 0).unwrap();
    let machine = machines::reserve_any(&conn, "h", 0).unwrap();
    let events = examples::all();
    for (at, event) in (0..).zip(&events) {
        put(&conn, session, machine, at, event).unwrap();
    }
    (conn, events)
}

#[test]
fn an_event_is_read_as_it_was_stored() {
    let (conn, events) = all();
    let read = with_texts(&conn, "ORDER BY e.at", []).unwrap();
    let read: Vec<Event> = read.into_iter().map(|h| h.event).collect();
    assert_eq!(read, events[1..], "all but the change of state");
    let state = without_texts(&conn, "WHERE e.state = 'your_turn'", []).unwrap();
    assert_eq!((state[0].at, &state[0].event), (0, &events[0]));
}

#[test]
fn what_was_said_is_in_the_texts_alone() {
    let (conn, _) = all();
    let named = |table: &str| -> Vec<String> {
        conn.prepare("SELECT name FROM pragma_table_info(?1)")
            .unwrap()
            .query_map([table], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    let mut columns = [named("events"), named("event_texts")].concat();
    // NOTE: a task has an id of its own, and a proposal a kind
    columns.retain(|name| name != "id" && name != "kind");
    for row in select::<EventRecord>(&conn, "", []).unwrap() {
        for field in row.data.keys() {
            assert!(!columns.contains(field), "{}: {field}", row.kind);
        }
    }
    // the words can go, the rest can still be read
    conn.execute("DELETE FROM event_texts", []).unwrap();
    assert!(with_texts(&conn, "", []).unwrap().is_empty());
    let bare = without_texts(&conn, "ORDER BY e.at", []).unwrap();
    assert_eq!(bare.len(), EventKind::ALL.len());
    let Event::Tool(call) = &bare.last().unwrap().event else {
        panic!("{bare:?}");
    };
    assert_eq!((call.summary.as_str(), &call.output), ("cargo test", &None));
}

#[test]
fn a_kind_only_a_newer_ccdash_knows_is_passed_over() {
    let (conn, events) = all();
    let changed = conn
        .execute(
            "UPDATE events SET kind = 'reminder' WHERE kind = ?1",
            [EventKind::Reply],
        )
        .unwrap();
    assert_eq!(changed, 1);
    // and one whose fields are not its kind's
    conn.execute(
        "UPDATE events SET data = '{}' WHERE kind = ?1",
        params![EventKind::Start],
    )
    .unwrap();
    let read = without_texts(&conn, "", []).unwrap();
    assert_eq!(read.len(), events.len() - 2);
}

#[test]
fn an_event_goes_with_its_session_and_takes_its_texts_along() {
    let (conn, _) = all();
    conn.execute("DELETE FROM sessions", []).unwrap();
    let left = "SELECT (SELECT count(*) FROM events) + (SELECT count(*) FROM event_texts)";
    let left: i64 = conn.query_row(left, [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0);
}
