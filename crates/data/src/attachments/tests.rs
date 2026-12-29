use super::*;

const A: &str = "0123456789abcdef01234567";
const B: &str = "89abcdef0123456789abcdef";

fn db() -> Connection {
    crate::store::memory()
}

fn row(id: &str, bytes: u64, created_at: i64, pinned: bool) -> Attachment {
    Attachment {
        id: id.into(),
        name: "a.jpg".into(),
        kind: Kind::Image,
        mime: "image/jpeg".into(),
        bytes,
        sha256: "x".into(),
        session: Some("s".into()),
        workspace: None,
        created_at,
        fetched_at: None,
        pinned,
        source: Source::Panel,
        caption: None,
        metadata: Default::default(),
        expires_at: None,
        url: None,
    }
}

#[test]
fn rows_and_eviction() {
    let conn = db();
    insert(&conn, &row(A, 600, 10, false)).unwrap();
    insert(&conn, &row(B, 600, 20, false)).unwrap();
    let pinned = "ffffffffffffffffffffffff";
    insert(&conn, &row(pinned, 600, 1, true)).unwrap();
    assert_eq!(total_bytes(&conn).unwrap(), 1800);
    assert_eq!(list(&conn, None).unwrap()[0].id, B);
    assert_eq!(list(&conn, Some("other")).unwrap().len(), 0);

    // nothing old, no quota
    assert!(to_evict(&conn, Some(5), 0, 0).unwrap().is_empty());
    // age: the pinned one stays whatever its age
    assert_eq!(to_evict(&conn, Some(15), 0, 0).unwrap(), [A]);
    // quota: oldest unpinned first, only as many as it takes
    assert_eq!(to_evict(&conn, None, 1800, 100).unwrap(), [A]);
    assert_eq!(to_evict(&conn, None, 1000, 0).unwrap(), [A, B]);
    assert!(to_evict(&conn, None, 1800, 0).unwrap().is_empty());

    assert!(set_pinned(&conn, A, true).unwrap());
    assert_eq!(
        to_evict(&conn, Some(15), 0, 0).unwrap(),
        Vec::<String>::new()
    );
    mark_fetched(&conn, A, 99).unwrap();
    let a = get(&conn, A).unwrap().unwrap();
    assert!(a.pinned && a.fetched_at == Some(99));
    assert!(remove(&conn, A).unwrap());
    assert!(!remove(&conn, A).unwrap());
    assert!(get(&conn, A).unwrap().is_none());
}

#[test]
fn what_claude_only_looked_at_makes_room_first() {
    let conn = db();
    let of = |id: &str, at: i64, source: Source| Attachment {
        source,
        ..row(id, 100, at, false)
    };
    insert(&conn, &of("mine", 1, Source::Panel)).unwrap();
    insert(&conn, &of("shown", 2, Source::Shown)).unwrap();
    insert(&conn, &of("seen-old", 3, Source::Seen)).unwrap();
    insert(&conn, &of("seen-new", 4, Source::Seen)).unwrap();
    let go = |before, quota, incoming| to_evict(&conn, before, quota, incoming).unwrap();
    assert_eq!(go(None, 400, 0), Vec::<String>::new());
    assert_eq!(go(None, 400, 1), ["seen-old"]);
    assert_eq!(go(None, 400, 150), ["seen-old", "seen-new"]);
    assert_eq!(go(None, 400, 250), ["seen-old", "seen-new", "mine"]);
    // age takes them alike, and the room it makes is counted before more goes
    assert_eq!(go(Some(3), 400, 200), ["mine", "shown"]);
    assert_eq!(go(Some(3), 0, 9_999), ["mine", "shown"]);
}

#[test]
fn a_row_keeps_where_it_came_from_and_what_is_known_of_it() {
    let conn = db();
    let mut a = row(A, 7, 1, false);
    a.source = Source::Seen;
    a.caption = Some("the login page".into());
    a.metadata.insert("width".into(), 800.into());
    insert(&conn, &a).unwrap();
    assert_eq!(get(&conn, A).unwrap(), Some(a));
    // a source a newer hub wrote is not taken for one that goes first
    conn.execute(
        "UPDATE attachments SET source = 'drawn', metadata = 'no json'",
        [],
    )
    .unwrap();
    let read = get(&conn, A).unwrap().unwrap();
    assert_eq!(read.source, Source::Panel);
    assert!(read.metadata.is_empty());
}
