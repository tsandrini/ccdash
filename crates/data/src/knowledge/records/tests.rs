use serde_json::json;

use super::*;
use crate::{
    actors::Actor,
    db::record::select,
    knowledge::{Upsert, get, upsert},
};

/// A note `slug` of `kind` with `extra`, as a write gives it.
fn up(slug: &str, kind: NoteKind, extra: Value) -> Upsert {
    serde_json::from_value(json!({
        "slug": slug, "kind": kind, "title": slug, "body": "text", "extra": extra,
    }))
    .unwrap()
}

#[test]
fn what_a_kind_alone_has_comes_back_as_it_was_written() {
    let conn = crate::store::memory();
    let file = json!({
        "published_at": 7, "date": "2026-12-01", "bytes": 9, "sha256": "ab", "host": "desk",
        "path": "/r.html", "rebuilt_at": 8,
    });
    for (slug, kind, extra) in [
        ("bare", NoteKind::Memory, json!({})),
        (
            "found",
            NoteKind::Memory,
            json!({ "source": "memory", "memory_type": "user" }),
        ),
        (
            "issue",
            NoteKind::Issue,
            json!({ "priority": "high", "source": "plan", "checked": true }),
        ),
        ("entry", NoteKind::Progress, json!({ "issue": "issue" })),
        ("report", NoteKind::Report, file.clone()),
        // the shape of nothing: it is kept, and is what it says of nobody
        (
            "odd-issue",
            NoteKind::Issue,
            json!({ "priority": "urgent" }),
        ),
        ("odd-entry", NoteKind::Progress, json!({ "issue": 5 })),
        (
            "odd-report",
            NoteKind::Report,
            json!({ "bytes": "big", "published_at": 7 }),
        ),
        // a word of another kind's is no more than a word
        (
            "other",
            NoteKind::Doc,
            json!({ "priority": "high", "issue": "none", "bytes": 1 }),
        ),
    ] {
        let first = upsert(&conn, "ws", &up(slug, kind, extra.clone()), &Actor::Hub, 5).unwrap();
        let note = get(&conn, "ws", slug).unwrap().unwrap();
        assert_eq!(note.extra, extra, "{slug}");
        // written back as it was read, it is no change
        let again = upsert(&conn, "ws", &up(slug, kind, note.extra), &Actor::Hub, 6).unwrap();
        assert_eq!((first.version, again.changed), (1, false), "{slug}");
    }
    let rows: Vec<ReportRecord> = select(&conn, "ORDER BY id", []).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].bytes, rows[0].created_at), (9, 5));
    let entry: Vec<NoteRecord> = select(&conn, "WHERE issue_id IS NOT NULL", []).unwrap();
    assert_eq!(entry[0].slug, "entry");
    assert!(entry[0].metadata.is_empty());
}

#[test]
fn what_is_null_says_nothing_and_when_an_issue_was_closed_is_not_the_writers_to_say() {
    let nothing = json!({ "priority": null, "closed_at": 3, "closed_by": "s1" });
    assert_eq!(Said::of(NoteKind::Issue, &nothing), Said::default());
    let nothing = json!({ "issue": null });
    assert_eq!(Said::of(NoteKind::Progress, &nothing), Said::default());
    let nothing = json!({ "issue": "" });
    assert_eq!(Said::of(NoteKind::Progress, &nothing).issue, None);
}

#[test]
fn an_entry_is_on_an_issue_there_is() {
    let conn = crate::store::memory();
    let entry = up("entry", NoteKind::Progress, json!({ "issue": "gone" }));
    let refused = upsert(&conn, "ws", &entry, &Actor::Hub, 1).unwrap_err();
    assert_eq!(refused.to_string(), "no note \"gone\" to be on");
    // one of another workspace is none
    upsert(
        &conn,
        "other",
        &up("gone", NoteKind::Issue, json!({})),
        &Actor::Hub,
        1,
    )
    .unwrap();
    assert!(upsert(&conn, "ws", &entry, &Actor::Hub, 1).is_err());
    assert_eq!(get(&conn, "ws", "entry").unwrap(), None);

    upsert(
        &conn,
        "ws",
        &up("gone", NoteKind::Issue, json!({})),
        &Actor::Hub,
        1,
    )
    .unwrap();
    upsert(&conn, "ws", &entry, &Actor::Hub, 1).unwrap();
    // the issue goes, the entry stays
    conn.execute(
        "DELETE FROM notes WHERE slug = 'gone' AND issue_id IS NULL",
        [],
    )
    .unwrap();
    let left = get(&conn, "ws", "entry").unwrap().unwrap();
    assert_eq!(left.extra, json!({}));
}

#[test]
fn a_write_that_says_nothing_of_a_report_s_file_leaves_what_is_known_of_it() {
    let conn = crate::store::memory();
    let file = |at: i64| json!({ "published_at": at, "bytes": at, "sha256": "ab" });
    let report = |extra: Value| up("report", NoteKind::Report, extra);
    upsert(&conn, "ws", &report(file(1)), &Actor::Hub, 1).unwrap();
    let mut edited = report(json!({}));
    edited.body = "a better abstract".into();
    upsert(&conn, "ws", &edited, &Actor::Hub, 2).unwrap();
    let note = get(&conn, "ws", "report").unwrap().unwrap();
    assert_eq!((note.version, note.extra), (2, file(1)));

    // published again it is a new version, also with the same abstract
    let mut again = report(file(3));
    again.body = edited.body;
    upsert(&conn, "ws", &again, &Actor::Hub, 3).unwrap();
    let note = get(&conn, "ws", "report").unwrap().unwrap();
    assert_eq!((note.version, ReportFile::of(&note).unwrap().bytes), (3, 3));
    let rows: Vec<ReportRecord> = select(&conn, "WHERE id > 0", []).unwrap();
    assert_eq!((rows[0].created_at, rows[0].updated_at), (1, 3));

    // of another kind, or written by hand, a note has no file
    for (kind, extra) in [
        (NoteKind::Doc, file(1)),
        (NoteKind::Report, json!({ "bytes": 1 })),
    ] {
        let slug = kind.name();
        upsert(&conn, "by-hand", &up(slug, kind, extra), &Actor::Hub, 1).unwrap();
        let note = get(&conn, "by-hand", slug).unwrap().unwrap();
        assert_eq!(ReportFile::of(&note), None);
    }
}
