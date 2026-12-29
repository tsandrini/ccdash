use serde_json::json;

use super::*;
use crate::{
    actors::Actor,
    hub::projects as registry,
    knowledge::{self, Upsert},
    time_range::RangeParams,
    visibility::{Private, Viewer},
};

fn db() -> Connection {
    crate::store::memory()
}

/// A note of `kind` in the project `project`, written at `at`.
fn note(conn: &Connection, slug: &str, kind: NoteKind, project: &str, body: &str, at: i64) {
    let extra = match kind {
        NoteKind::Progress => json!({ "issue": body }),
        _ => json!({}),
    };
    let up = Upsert {
        slug: slug.into(),
        kind,
        project: Some(project.into()),
        title: format!("{slug} title"),
        summary: None,
        status: Status::Active,
        extra,
        body: body.into(),
        links: Vec::new(),
        created_at: Some(at),
        updated_at: Some(at),
        verified: false,
    };
    knowledge::upsert(conn, "ws", &up, &Actor::Hub, at).unwrap();
}

fn ws() -> Covers {
    Covers {
        among: vec!["ws".into()],
        ..Covers::default()
    }
}

fn anytime() -> Range {
    RangeParams::default().resolve(0).unwrap()
}

/// The slugs of the page and how many there are in all.
fn found(conn: &Connection, covers: &Covers, pairs: &[(&str, &str)]) -> (Vec<String>, usize) {
    let list = List::asked(&NOTES, pairs);
    let page = notes(conn, covers, &anytime(), &list, &Sight::everything()).unwrap();
    let slugs = page.items.into_iter().map(|h| h.card.slug).collect();
    (slugs, page.total)
}

#[test]
fn notes_come_by_their_last_change_and_a_search_by_its_match() {
    let conn = db();
    let filler = "word ".repeat(80);
    note(
        &conn,
        "old",
        NoteKind::Memory,
        "app",
        "the antenna antenna",
        1,
    );
    note(&conn, "antenna", NoteKind::Doc, "app", "nothing", 2);
    note(
        &conn,
        "new",
        NoteKind::Issue,
        "site",
        &format!("{filler} antenna"),
        3,
    );
    assert_eq!(
        found(&conn, &ws(), &[]),
        (vec!["new".into(), "antenna".into(), "old".into()], 3)
    );
    let (ranked, total) = found(&conn, &ws(), &[("q", "antenna")]);
    assert_eq!(
        (ranked[0].as_str(), total),
        ("antenna", 3),
        "the title counts most"
    );
    // a retired note stands behind every live one, however well it matches
    conn.execute(
        "UPDATE notes SET status = 'archived' WHERE slug = 'antenna'",
        [],
    )
    .unwrap();
    let (ranked, _) = found(&conn, &ws(), &[("q", "antenna")]);
    assert_eq!(ranked[2], "antenna");
    let (oldest, _) = found(
        &conn,
        &ws(),
        &[
            ("q", "antenna"),
            ("order_by", "updated"),
            ("order_dir", "asc"),
        ],
    );
    assert_eq!(oldest, ["old", "antenna", "new"]);
    // every word of the search, as a word or the start of one
    assert_eq!(found(&conn, &ws(), &[("q", "the ant")]).0, ["old"]);
    assert_eq!(found(&conn, &ws(), &[("q", "the missing")]).1, 0);
    assert_eq!(found(&conn, &ws(), &[("q", "--")]).1, 0);
}

#[test]
fn a_page_has_the_total_of_every_page() {
    let conn = db();
    for n in 0..7 {
        note(&conn, &format!("n{n}"), NoteKind::Memory, "app", "same", 5);
    }
    let mut seen = Vec::new();
    for offset in ["0", "3", "6"] {
        let (slugs, total) = found(&conn, &ws(), &[("limit", "3"), ("offset", offset)]);
        assert_eq!(total, 7);
        seen.extend(slugs);
    }
    seen.sort();
    assert_eq!(
        seen,
        ["n0", "n1", "n2", "n3", "n4", "n5", "n6"],
        "each once"
    );
    assert_eq!(found(&conn, &ws(), &[("offset", "99")]), (vec![], 7));
}

#[test]
fn filters_take_several_values_and_no_workspace_is_none() {
    let conn = db();
    note(&conn, "m", NoteKind::Memory, "app", "", 1);
    note(&conn, "d", NoteKind::Doc, "app", "", 2);
    note(&conn, "i", NoteKind::Issue, "site", "", 3);
    let kinds = Covers {
        kinds: vec![NoteKind::Memory, NoteKind::Issue],
        ..ws()
    };
    assert_eq!(found(&conn, &kinds, &[]).0, ["i", "m"]);
    let projects = Covers {
        projects: vec!["ws/app".into()],
        ..ws()
    };
    assert_eq!(found(&conn, &projects, &[]).0, ["d", "m"]);
    assert_eq!(found(&conn, &Covers::default(), &[]).1, 0);
}

#[test]
fn progress_is_whole_across_its_pages_and_by_its_issue() {
    let conn = db();
    for issue in ["ship-it", "other"] {
        note(&conn, issue, NoteKind::Issue, "app", "", 500);
    }
    for n in 0..130 {
        let issue = if n % 10 == 0 { "ship-it" } else { "other" };
        note(
            &conn,
            &format!("p{n:03}"),
            NoteKind::Progress,
            "app",
            issue,
            1_000 + n,
        );
    }
    note(&conn, "memory", NoteKind::Memory, "app", "", 9_000);
    // an edit moves no entry
    conn.execute(
        "UPDATE notes SET updated_at = 99999 WHERE slug = 'p000'",
        [],
    )
    .unwrap();
    let asked = |issue: Option<&str>, pairs: &[(&str, &str)], range: &Range| {
        let list = List::asked(&PROGRESS, pairs);
        progress(&conn, &ws(), issue, range, &list, &[], &Sight::everything()).unwrap()
    };
    let first = asked(None, &[], &anytime());
    assert_eq!((first.items.len(), first.total), (100, 130));
    assert_eq!(first.items[0].card.slug, "p129");
    let rest = asked(None, &[("offset", "100")], &anytime());
    assert_eq!(rest.items.len(), 30);
    assert_eq!(rest.items[29].card.slug, "p000");
    assert_eq!(asked(Some("ship-it"), &[], &anytime()).total, 13);
    let range = Range {
        from: Some(1_010),
        to: Some(1_020),
        ..anytime()
    };
    assert_eq!(
        asked(None, &[], &range).total,
        10,
        "the first moment is in it, the last is not"
    );
}

#[test]
fn who_logged_an_entry_is_told_as_far_as_the_session_is_in_sight() {
    let conn = db();
    crate::sessions::put(&conn, "session-of-ws", "desk", "/", 0, "title = 'Seen'");
    crate::sessions::put(
        &conn,
        "session-hidden",
        "desk",
        "/",
        0,
        "title = 'Secret work'",
    );
    for (session, project) in [("session-of-ws", "app"), ("session-hidden", "secret")] {
        registry::reserve(&conn, "ws", project, 0).unwrap();
        crate::store::put_in(&conn, session, "ws", Some(project));
    }
    for (slug, by) in [("a", "session-of-ws"), ("b", "session-hidden")] {
        note(&conn, slug, NoteKind::Progress, "app", "", 1);
        let by = Actor::Session(by.into()).id(&conn, 1).unwrap();
        conn.execute(
            "UPDATE notes SET created_by_id = ?2 WHERE slug = ?1",
            rusqlite::params![slug, by],
        )
        .unwrap();
    }
    let private = Private::listed(&[("ws", "secret")]);
    let sight = Viewer::screen(false).sight(&private);
    let list = List::asked(&PROGRESS, &[("order_dir", "asc")]);
    let page = progress(&conn, &ws(), None, &anytime(), &list, &[], &sight).unwrap();
    let by: Vec<_> = page
        .items
        .iter()
        .map(|e| e.by.as_ref().unwrap())
        .map(|by| (by.label.as_str(), by.host.as_deref()))
        .collect();
    assert_eq!(by, [("Seen", Some("desk")), ("session-", None)]);
}
