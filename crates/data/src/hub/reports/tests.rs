use serde_json::json;

use super::*;
use crate::{
    knowledge::Upsert,
    visibility::{Private, Viewer},
};

fn db() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(crate::store::SCHEMA).unwrap();
    conn.execute_batch(knowledge::SCHEMA).unwrap();
    conn
}

/// A note of `kind` in `ws`, written at `at`.
fn note(conn: &Connection, ws: &str, slug: &str, kind: NoteKind, project: Option<&str>, at: i64) {
    let extra = match kind {
        NoteKind::Report => json!({
            "bytes": 2048,
            "sha256": "ab",
            "host": "desk",
            "path": null,
            "published_at": at,
            "date": null,
        }),
        _ => json!({}),
    };
    let up = Upsert {
        slug: slug.to_owned(),
        kind,
        project: project.map(str::to_owned),
        title: format!("{slug} title"),
        summary: Some(format!("{slug} summary")),
        status: Status::Active,
        extra,
        body: format!("{slug} abstract"),
        links: Vec::new(),
        created_at: Some(at),
        updated_at: Some(at),
        verified: true,
    };
    knowledge::upsert(conn, ws, &up, None, at).unwrap();
}

const LIVE: &[Status] = &[Status::Active, Status::Stale];

#[test]
fn every_report_is_listed_past_the_note_search_s_200() {
    let conn = db();
    for n in 0..230 {
        note(
            &conn,
            "ws",
            &format!("r{n:03}"),
            NoteKind::Report,
            None,
            1_000 + n,
        );
    }
    let all = list(&conn, "ws", LIVE, None, &Sight::everything()).unwrap();
    assert_eq!(all.len(), 230);
    // newest first
    assert_eq!(all[0].card.slug, "r229");
    assert_eq!(all[229].card.slug, "r000");
}

#[test]
fn a_report_carries_what_the_hub_keeps_of_its_file() {
    let conn = db();
    note(&conn, "ws", "made", NoteKind::Report, Some("app"), 5_000);
    let [card] = list(&conn, "ws", LIVE, None, &Sight::everything())
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(card.card.title, "made title");
    assert_eq!(card.card.project.as_deref(), Some("app"));
    assert_eq!(card.bytes, Some(2048));
    assert_eq!(card.host.as_deref(), Some("desk"));
    assert_eq!(card.published_at, Some(5_000));
    assert_eq!(card.date, None);
    assert_eq!(card.body, "made abstract");
    // the card's own fields and the file's sit side by side
    let wire = serde_json::to_value(&card).unwrap();
    assert_eq!(wire["slug"], "made");
    assert_eq!(wire["bytes"], 2048);
}

#[test]
fn a_report_written_by_hand_has_no_file_facts() {
    let conn = db();
    let up = Upsert {
        slug: "hand".into(),
        kind: NoteKind::Report,
        project: None,
        title: "By hand".into(),
        summary: None,
        status: Status::Active,
        extra: json!({ "bytes": "big", "date": "", "host": 3 }),
        body: "text".into(),
        links: Vec::new(),
        created_at: None,
        updated_at: None,
        verified: false,
    };
    knowledge::upsert(&conn, "ws", &up, None, 7).unwrap();
    let [card] = list(&conn, "ws", LIVE, None, &Sight::everything())
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!(
        (card.date, card.published_at, card.bytes, card.host),
        (None, None, None, None)
    );
}

#[test]
fn only_reports_of_the_statuses_and_the_project_asked_for() {
    let conn = db();
    note(&conn, "ws", "report", NoteKind::Report, Some("app"), 1);
    note(&conn, "ws", "other", NoteKind::Report, Some("site"), 2);
    note(&conn, "ws", "doc", NoteKind::Doc, Some("app"), 3);
    note(
        &conn,
        "elsewhere",
        "theirs",
        NoteKind::Report,
        Some("app"),
        4,
    );
    conn.execute(
        "UPDATE notes SET status = 'archived' WHERE workspace = 'ws' AND slug = 'other'",
        [],
    )
    .unwrap();
    let slugs = |statuses: &[Status], project: Option<&str>| {
        list(&conn, "ws", statuses, project, &Sight::everything())
            .unwrap()
            .into_iter()
            .map(|r| r.card.slug)
            .collect::<Vec<_>>()
    };
    assert_eq!(slugs(LIVE, None), ["report"]);
    assert_eq!(
        slugs(&[Status::Active, Status::Archived], None),
        ["other", "report"]
    );
    assert_eq!(
        slugs(&[Status::Active, Status::Archived], Some("app")),
        ["report"]
    );
}

#[test]
fn a_private_project_s_reports_are_out_of_sight() {
    let conn = db();
    note(&conn, "ws", "open", NoteKind::Report, Some("app"), 1);
    note(&conn, "ws", "hidden", NoteKind::Report, Some("secret"), 2);
    let private = Private::listed(&[("ws", "secret")]);
    let screen = Viewer::screen(false).sight(&private);
    let shown: Vec<_> = list(&conn, "ws", LIVE, None, &screen)
        .unwrap()
        .into_iter()
        .map(|r| r.card.slug)
        .collect();
    assert_eq!(shown, ["open"]);
    assert_eq!(
        list(
            &conn,
            "ws",
            LIVE,
            None,
            &Viewer::screen(true).sight(&private)
        )
        .unwrap()
        .len(),
        2
    );
}
