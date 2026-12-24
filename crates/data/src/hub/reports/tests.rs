use serde_json::json;

use super::*;
use crate::{
    knowledge::{self, NoteKind, Status, Upsert},
    time_range::RangeParams,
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

/// The page `pairs` asks for of the reports `covers` names.
fn asked(conn: &Connection, covers: Covers, pairs: &[(&str, &str)], range: &Range) -> ReportList {
    let list = List::asked(&REPORTS, pairs);
    super::list(conn, &covers, range, &list, &Sight::everything()).unwrap()
}

/// The live reports of `ws`.
fn live() -> Covers {
    Covers {
        among: vec!["ws".into()],
        statuses: vec![Status::Active, Status::Stale],
        ..Covers::default()
    }
}

/// Any time, seen from `tz`.
fn anytime(tz: &str) -> Range {
    span("", "", tz)
}

fn span(from: &str, to: &str, tz: &str) -> Range {
    RangeParams {
        datetime_from: Some(from.into()),
        datetime_to: Some(to.into()),
        tz: Some(tz.into()),
    }
    .resolve(utc("2026-12-24T12:00:01Z"))
    .unwrap()
}

fn utc(text: &str) -> i64 {
    text.parse::<jiff::Timestamp>().unwrap().as_millisecond()
}

fn slugs(list: &ReportList) -> Vec<&str> {
    list.page
        .items
        .iter()
        .map(|r| r.card.slug.as_str())
        .collect()
}

fn counts(choices: &[Choice]) -> Vec<(&str, usize)> {
    choices
        .iter()
        .map(|c| (c.value.as_str(), c.count))
        .collect()
}

#[test]
fn every_report_is_on_some_page() {
    let conn = db();
    for n in 0..230 {
        let slug = format!("r{n:03}");
        note(&conn, "ws", &slug, NoteKind::Report, None, 1_000 + n);
    }
    let first = asked(&conn, live(), &[], &anytime("UTC"));
    assert_eq!((first.page.items.len(), first.page.total), (100, 230));
    // the last made first
    assert_eq!(first.page.items[0].card.slug, "r229");
    let last = asked(&conn, live(), &[("offset", "200")], &anytime("UTC"));
    assert_eq!((last.page.items.len(), last.page.total), (30, 230));
    assert_eq!(last.page.items[29].card.slug, "r000");
}

#[test]
fn a_report_carries_what_the_hub_keeps_of_its_file() {
    let conn = db();
    note(&conn, "ws", "made", NoteKind::Report, Some("app"), 5_000);
    let list = asked(&conn, live(), &[], &anytime("UTC"));
    let [card] = &list.page.items[..] else {
        panic!("{list:?}")
    };
    assert_eq!(card.card.title, "made title");
    assert_eq!(card.card.project.as_deref(), Some("app"));
    assert_eq!(card.bytes, Some(2048));
    assert_eq!(card.host.as_deref(), Some("desk"));
    assert_eq!((card.published_at, card.made_at), (Some(5_000), 5_000));
    assert_eq!((&card.date, &card.passage), (&None, &None));
    // the page's own fields, the card's and the file's sit side by side
    let wire = serde_json::to_value(&list).unwrap();
    assert_eq!((&wire["total"], &wire["limit"]), (&json!(1), &json!(100)));
    assert_eq!(wire["items"][0]["slug"], "made");
    assert_eq!(wire["items"][0]["bytes"], 2048);
}

/// A report with the facts `extra`, its note changed at `at`.
fn with(conn: &Connection, slug: &str, extra: serde_json::Value, body: &str, at: i64) {
    let up = Upsert {
        slug: slug.into(),
        kind: NoteKind::Report,
        project: None,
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
    knowledge::upsert(conn, "ws", &up, None, at).unwrap();
}

#[test]
fn a_report_written_by_hand_has_no_file_facts() {
    let conn = db();
    let odd = json!({ "bytes": "big", "date": 20261224, "host": 3, "published_at": "soon" });
    with(&conn, "hand", odd, "text", 7);
    for (by, _) in REPORTS.orders.iter().map(|o| (o.name, ())) {
        let list = asked(&conn, live(), &[("order_by", by)], &anytime("UTC"));
        let card = &list.page.items[0];
        assert_eq!((&card.date, card.published_at), (&None, None), "{by}");
        assert_eq!((card.bytes, &card.host), (None, &None));
        assert_eq!(card.made_at, 7, "when its note changed");
    }
}

#[test]
fn a_report_was_made_on_the_day_its_publisher_named() {
    let prague = TimeZone::get("Europe/Prague").unwrap();
    // 00:30 on 5 November in Prague
    let published = utc("2026-11-04T23:30:00Z");
    for (date, made) in [
        (None, published),
        (Some("2026-06-23"), utc("2026-06-22T22:00:00Z")),
        // the day it was published on, there or in UTC
        (Some("2026-11-05"), published),
        (Some("2026-11-04"), published),
        // never later than it was published, and no day the calendar lacks
        (Some("2026-12-01"), published),
        (Some("2026-13-45"), published),
        (Some("last week"), published),
    ] {
        assert_eq!(made_at(date, published, &prague), made, "{date:?}");
    }
}

#[test]
fn reports_are_sorted_and_picked_by_the_day_they_were_made() {
    let conn = db();
    let noon = |day: &str| utc(&format!("{day}T12:00:00Z"));
    let published = |at: i64, date: Option<&str>| json!({ "published_at": at, "date": date });
    let (nov, dec) = (noon("2026-11-05"), noon("2026-12-24"));
    with(&conn, "today", published(dec, None), "", dec);
    with(
        &conn,
        "imported",
        published(dec, Some("2026-06-23")),
        "",
        dec,
    );
    with(&conn, "autumn", published(nov, None), "", nov);
    let prague = "Europe/Prague";
    let all = asked(&conn, live(), &[], &anytime(prague));
    assert_eq!(slugs(&all), ["today", "autumn", "imported"]);
    let by_publish = asked(
        &conn,
        live(),
        &[("order_by", "published")],
        &anytime(prague),
    );
    assert_eq!(slugs(&by_publish), ["imported", "today", "autumn"]);
    for (from, to, found) in [
        ("now/d", "", vec!["today"]),
        ("now-3M", "now", vec!["today", "autumn"]),
        ("", "now-3M", vec!["imported"]),
        // made at that midnight: the day it begins has it, the one it ends does not
        ("2026-06-23", "2026-06-24", vec!["imported"]),
        ("2026-06-22", "2026-06-23", vec![]),
        ("2026-06-23T00:00:01", "2026-06-30T00:00:00", vec![]),
    ] {
        let list = asked(&conn, live(), &[], &span(from, to, prague));
        assert_eq!(slugs(&list), found, "{from} to {to}");
        assert_eq!(list.page.total, found.len());
    }
}

#[test]
fn a_publish_time_no_clock_has_is_none() {
    let conn = db();
    with(&conn, "odd", json!({ "published_at": u64::MAX }), "", 5);
    with(&conn, "fine", json!({ "published_at": 7 }), "", 6);
    let all = asked(&conn, live(), &[], &anytime("UTC"));
    let made: Vec<_> = all.page.items.iter().map(|r| r.made_at).collect();
    assert_eq!((slugs(&all), made), (vec!["fine", "odd"], vec![7, 5]));
}

#[test]
fn a_search_reads_the_abstract_and_shows_where_it_matched() {
    let conn = db();
    let long = format!(
        "{} the **antenna** gain is measured {}",
        "a ".repeat(200),
        "z ".repeat(200)
    );
    with(&conn, "radar", json!({}), &long, 1);
    with(&conn, "antenna", json!({}), "of something else", 2);
    let found = |q: &str| asked(&conn, live(), &[("q", q)], &anytime("UTC"));
    let list = found("anten");
    assert_eq!(
        slugs(&list),
        ["antenna", "radar"],
        "as the table sorts them"
    );
    assert_eq!(list.page.items[0].passage, None, "the title says it");
    let passage = list.page.items[1].passage.as_deref().unwrap();
    assert!(
        passage.contains("**antenna** gain is measured"),
        "{passage}"
    );
    assert!(
        passage.len() < 200 && !passage.contains('\u{2}'),
        "{passage}"
    );
    assert_eq!(slugs(&found("gain anten")), ["radar"], "every word");
    assert_eq!(slugs(&found("gain nothing")), [""; 0]);
    assert_eq!(slugs(&found("-- \"")), [""; 0], "no word is nothing found");
}

#[test]
fn the_filters_choices_are_counted_under_the_other_filters() {
    let conn = db();
    for (ws, slug, kind, project) in [
        ("ws", "one", NoteKind::Report, Some("app")),
        ("ws", "two", NoteKind::Report, Some("app")),
        ("ws", "site", NoteKind::Report, Some("site")),
        ("ws", "whole", NoteKind::Report, None),
        ("ws", "doc", NoteKind::Doc, Some("app")),
        ("elsewhere", "theirs", NoteKind::Report, Some("app")),
    ] {
        note(&conn, ws, slug, kind, project, 1);
    }
    conn.execute(
        "UPDATE notes SET status = 'archived' WHERE slug = 'two'",
        [],
    )
    .unwrap();
    let both = |projects: &[&str]| Covers {
        among: vec!["ws".into(), "elsewhere".into()],
        projects: projects.iter().map(|p| (*p).to_owned()).collect(),
        ..live()
    };
    let title = [("order_by", "title")];
    let all = asked(&conn, both(&[]), &title, &anytime("UTC"));
    assert_eq!(slugs(&all), ["one", "site", "theirs", "whole"]);
    assert_eq!(counts(&all.workspaces), [("elsewhere", 1), ("ws", 3)]);
    assert_eq!(
        counts(&all.projects),
        [
            ("elsewhere/app", 1),
            ("ws/", 1),
            ("ws/app", 1),
            ("ws/site", 1)
        ]
    );
    assert_eq!(counts(&all.statuses), [("active", 4), ("archived", 1)]);
    let picked = asked(&conn, both(&["ws/app", "ws/"]), &title, &anytime("UTC"));
    assert_eq!(slugs(&picked), ["one", "whole"]);
    assert_eq!(counts(&picked.projects), counts(&all.projects));
    assert_eq!(counts(&picked.statuses), [("active", 2), ("archived", 1)]);
    let one = Covers {
        workspaces: vec!["ws".into()],
        ..both(&[])
    };
    let one = asked(&conn, one, &title, &anytime("UTC"));
    assert_eq!(slugs(&one), ["one", "site", "whole"]);
    assert_eq!(counts(&one.workspaces), counts(&all.workspaces));
    assert_eq!(one.projects.len(), 3, "of the workspace picked");
    // a project's name alone is that project of any workspace
    let named = asked(&conn, both(&["app"]), &title, &anytime("UTC"));
    assert_eq!(slugs(&named), ["one", "theirs"]);
}

#[test]
fn a_private_project_s_reports_are_in_no_page_and_no_count() {
    let conn = db();
    note(&conn, "ws", "open", NoteKind::Report, Some("app"), 1);
    note(&conn, "ws", "hidden", NoteKind::Report, Some("secret"), 2);
    let private = Private::listed(&[("ws", "secret")]);
    let seen = |revealed: bool| {
        let sight = Viewer::screen(revealed).sight(&private);
        let list = List::asked(&REPORTS, &[]);
        super::list(&conn, &live(), &anytime("UTC"), &list, &sight).unwrap()
    };
    let screen = seen(false);
    assert_eq!((slugs(&screen), screen.page.total), (vec!["open"], 1));
    assert_eq!(counts(&screen.projects), [("ws/app", 1)]);
    assert_eq!(counts(&screen.statuses), [("active", 1)]);
    assert_eq!(seen(true).page.total, 2);
}
