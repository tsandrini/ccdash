use super::{
    records::{LinkRecord, VersionRecord},
    *,
};
use crate::db::record::select;

// NOTE: the tests below see everything unless they say otherwise
fn apply(
    conn: &Connection,
    workspace: &str,
    project: Option<&str>,
    by: Option<&str>,
    op: &NoteOp,
    now: i64,
) -> Result<Written> {
    let by = Actor::on("desk", by);
    super::apply(conn, workspace, project, &by, op, &Sight::everything(), now)
}

/// The session `id`.
fn by(id: &str) -> Actor {
    Actor::Session(id.to_owned())
}

fn view(conn: &Connection, workspace: &str, slug: &str) -> Result<Option<NoteView>> {
    super::view(conn, workspace, slug, &Sight::everything())
}

fn search(conn: &Connection, workspace: &str, query: &Query) -> Result<Vec<Hit>> {
    super::search(conn, workspace, query, &Sight::everything())
}

fn search_all(
    conn: &Connection,
    workspaces: &[String],
    statuses: &[Status],
    query: &Query,
) -> Result<Vec<Hit>> {
    super::search_all(conn, workspaces, statuses, query, &Sight::everything())
}

fn db() -> Connection {
    crate::store::memory()
}

fn remember(title: &str, body: &str) -> NoteOp {
    NoteOp::Remember {
        title: title.into(),
        body: body.into(),
        slug: None,
        project: None,
        summary: None,
        supersedes: None,
        status: None,
    }
}

/// A workspace `ws` whose project `secret` is private, a session's
/// sight from `project`.
fn sight_from(project: Option<&str>) -> Sight {
    crate::visibility::Viewer::session("ws", project)
        .sight(&crate::visibility::Private::listed(&[("ws", "secret")]))
}

#[test]
fn a_private_projects_notes_are_out_of_other_sessions_sight() {
    let conn = db();
    let now = 1_792_000_000_000;
    let mut hidden = remember("Salary talks", "Offer of [[shared-note]]");
    if let NoteOp::Remember { slug, .. } = &mut hidden {
        *slug = Some("salary".into());
    }
    apply(&conn, "ws", Some("secret"), Some("s1"), &hidden, now).unwrap();
    let mut shared = remember("Shared note", "Points at [[salary]]");
    if let NoteOp::Remember { slug, .. } = &mut shared {
        *slug = Some("shared-note".into());
    }
    apply(&conn, "ws", None, Some("s2"), &shared, now).unwrap();
    let (blog, inside) = (sight_from(Some("blog")), sight_from(Some("secret")));
    let words = Query {
        text: Some("salary offer points".into()),
        ..Query::default()
    };
    let slugs = |sight: &Sight| -> Vec<String> {
        super::search(&conn, "ws", &words, sight)
            .unwrap()
            .into_iter()
            .map(|h| h.card.slug)
            .collect()
    };
    assert_eq!(slugs(&blog), ["shared-note"]);
    assert_eq!(
        slugs(&inside).len(),
        2,
        "the workspace stays in sight from inside"
    );
    assert!(super::view(&conn, "ws", "salary", &blog).unwrap().is_none());
    let from_blog = super::view(&conn, "ws", "shared-note", &blog)
        .unwrap()
        .unwrap();
    assert!(
        from_blog.links.is_empty(),
        "no link into the private project"
    );
    let from_inside = super::view(&conn, "ws", "salary", &inside)
        .unwrap()
        .unwrap();
    assert_eq!(from_inside.backlinks.len(), 1);
    let listed = |sight: &Sight| {
        super::search(&conn, "ws", &Query::default(), sight)
            .unwrap()
            .len()
    };
    assert_eq!((listed(&blog), listed(&inside)), (1, 2));
}

#[test]
fn writes_never_cross_into_or_out_of_a_private_project() {
    let conn = db();
    let now = 1_792_000_000_000;
    let (blog, inside) = (sight_from(Some("blog")), sight_from(Some("secret")));
    let write = |project: Option<&str>, op: &NoteOp, sight: &Sight| {
        super::apply(&conn, "ws", project, &by("s"), op, sight, now)
    };
    let mut salary = remember("Salary", "x");
    if let NoteOp::Remember { slug, .. } = &mut salary {
        *slug = Some("salary".into());
    }
    write(Some("secret"), &salary, &inside).unwrap();
    // NOTE: from outside, the note is missing and its slug only taken
    let err = write(Some("blog"), &salary, &blog).unwrap_err();
    assert!(format!("{err:#}").contains("is taken"), "{err:#}");
    let verify = NoteOp::Verify {
        slug: "salary".into(),
    };
    assert!(write(Some("blog"), &verify, &blog).is_err());
    let update = NoteOp::IssueUpdate {
        slug: "salary".into(),
        status: None,
        title: None,
        body: None,
        priority: None,
        comment: Some("leak".into()),
        project: None,
    };
    assert!(format!("{:#}", write(Some("blog"), &update, &blog).unwrap_err()).contains("no issue"));
    let mut into = remember("Into it", "x");
    if let NoteOp::Remember { project, .. } = &mut into {
        *project = Some("secret".into());
    }
    assert!(write(Some("blog"), &into, &blog).is_err());
    // from inside, nothing goes out: no workspace-wide note, no other project's
    let mut out = remember("General", "x");
    if let NoteOp::Remember { project, .. } = &mut out {
        *project = Some(String::new());
    }
    let err = write(Some("secret"), &out, &inside).unwrap_err();
    assert!(
        format!("{err:#}").contains("private project secret"),
        "{err:#}"
    );
    let issue = NoteOp::IssueAdd {
        title: "Elsewhere".into(),
        body: None,
        project: Some("blog".into()),
        priority: None,
    };
    assert!(write(Some("secret"), &issue, &inside).is_err());
    let mut shared = remember("Shared", "x");
    if let NoteOp::Remember { slug, project, .. } = &mut shared {
        *slug = Some("shared".into());
        *project = Some(String::new());
    }
    write(None, &shared, &blog).unwrap();
    assert!(
        write(Some("secret"), &shared, &inside).is_err(),
        "no edit to a shared note"
    );
    let verify_shared = NoteOp::Verify {
        slug: "shared".into(),
    };
    assert!(
        write(Some("secret"), &verify_shared, &inside).is_ok(),
        "verify carries no text"
    );
    let own = NoteOp::IssueAdd {
        title: "Mine".into(),
        body: None,
        project: None,
        priority: None,
    };
    let w = write(Some("secret"), &own, &inside).unwrap();
    assert_eq!(
        get(&conn, "ws", &w.slug)
            .unwrap()
            .unwrap()
            .project
            .as_deref(),
        Some("secret")
    );
}

#[test]
fn a_removed_projects_notes_are_archived_moved_or_deleted() {
    let conn = db();
    let now = 1_792_000_000_000;
    for (title, project) in [("One", "gone"), ("Two", "gone"), ("Kept", "other")] {
        apply(
            &conn,
            "ws",
            Some(project),
            Some("s"),
            &remember(title, "x [[two]]"),
            now,
        )
        .unwrap();
    }
    assert_eq!(project_counts(&conn, "ws", "gone").unwrap()["memory"], 2);
    let retired = retire_project(
        &conn,
        "ws",
        "gone",
        &ProjectNotes::Archive,
        &Actor::Panel(None),
        now,
    )
    .unwrap();
    assert_eq!(retired.notes, 2);
    assert_eq!(retired.archived, ["one", "two"]);
    assert_eq!(
        get(&conn, "ws", "one").unwrap().unwrap().status,
        Status::Archived
    );
    let to_root = ProjectNotes::Move { to: None };
    assert_eq!(
        retire_project(&conn, "ws", "gone", &to_root, &Actor::Panel(None), now)
            .unwrap()
            .notes,
        2
    );
    assert_eq!(get(&conn, "ws", "one").unwrap().unwrap().project, None);
    let onto_itself = ProjectNotes::Move {
        to: Some("other".into()),
    };
    assert!(retire_project(&conn, "ws", "other", &onto_itself, &Actor::Panel(None), now).is_err());
    assert_eq!(
        retire_project(
            &conn,
            "ws",
            "other",
            &ProjectNotes::Delete,
            &Actor::Panel(None),
            now
        )
        .unwrap()
        .notes,
        1
    );
    assert!(get(&conn, "ws", "kept").unwrap().is_none());
    let words = Query {
        text: Some("kept".into()),
        ..Query::default()
    };
    assert!(
        search(&conn, "ws", &words).unwrap().is_empty(),
        "out of the index too"
    );
}

#[test]
fn slugs_links_and_dates() {
    assert_eq!(slugify("Hello, Wörld! 42"), "hello-w-rld-42");
    assert_eq!(slugify("  --x--  "), "x");
    assert!(valid_slug("ccdash--project") && !valid_slug("Bad Slug"));
    assert_eq!(
        wiki_links("see [[a-b]] and [[c|label]] not [[Bad One]] or [[x\ny]]"),
        vec![("a-b".to_owned(), 4), ("c".to_owned(), 16)]
    );
    assert_eq!(ymd(0), "1970-01-01");
    assert_eq!(ymd(1_792_025_999_823), "2026-10-15");
    assert_eq!(stamp(1_792_025_999_823), "20261015-005959");
}

#[test]
fn remember_recall_verify_and_supersede() {
    let conn = db();
    let now = 1_792_000_000_000;
    let w = apply(
        &conn,
        "ws",
        Some("repo"),
        Some("s1"),
        &remember("Font pick", "Young Serif, see [[other-note]]"),
        now,
    )
    .unwrap();
    assert!(w.created && w.changed && w.version == 1);
    assert_eq!(w.slug, "font-pick");
    let again = apply(
        &conn,
        "ws",
        Some("repo"),
        Some("s1"),
        &remember("Font pick", "Young Serif, see [[other-note]]"),
        now + 1,
    )
    .unwrap();
    assert!(!again.created && !again.changed && again.version == 1);
    let edited = apply(
        &conn,
        "ws",
        None,
        Some("s2"),
        &remember("Font pick", "Newsreader"),
        now + 2,
    )
    .unwrap();
    assert_eq!(edited.version, 2);
    let note = get(&conn, "ws", "font-pick").unwrap().unwrap();
    assert_eq!(
        note.project.as_deref(),
        Some("repo"),
        "a rewrite keeps the project"
    );
    assert_eq!(note.updated_by.as_deref(), Some("s2"));

    let v = view(&conn, "ws", "font-pick").unwrap().unwrap();
    assert!(v.links.is_empty(), "the link went with the old body");
    apply(&conn, "ws", None, None, &remember("Other note", "x"), now).unwrap();
    apply(
        &conn,
        "ws",
        None,
        None,
        &remember("Third", "mentions [[font-pick]]"),
        now + 3,
    )
    .unwrap();
    let v = view(&conn, "ws", "font-pick").unwrap().unwrap();
    assert_eq!(v.backlinks.len(), 1);
    assert_eq!(v.backlinks[0].slug, "third");
    assert_eq!(v.backlinks[0].title.as_deref(), Some("Third"));
    let t = view(&conn, "ws", "third").unwrap().unwrap();
    assert_eq!(t.links[0].title.as_deref(), Some("Font pick"));

    assert!(
        get(&conn, "other-ws", "font-pick").unwrap().is_none(),
        "scoped"
    );

    let hits = search(
        &conn,
        "ws",
        &Query {
            text: Some("newsreader".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].card.slug, "font-pick");
    assert!(
        hits[0].snippet.contains("[Newsreader]"),
        "{}",
        hits[0].snippet
    );
    assert!(
        search(
            &conn,
            "other-ws",
            &Query {
                text: Some("newsreader".into()),
                ..Default::default()
            }
        )
        .unwrap()
        .is_empty()
    );
    assert!(
        search(
            &conn,
            "ws",
            &Query {
                text: Some("(((".into()),
                ..Default::default()
            }
        )
        .unwrap()
        .len()
            == 3,
        "junk falls back to a list"
    );
    recalled(&conn, "ws", &["font-pick".into()], now + 4).unwrap();
    assert_eq!(get(&conn, "ws", "font-pick").unwrap().unwrap().recalls, 1);

    conn.execute(
        "UPDATE notes SET status = 'stale', stale_reason = 'old' WHERE slug = 'font-pick'",
        [],
    )
    .unwrap();
    let v = apply(
        &conn,
        "ws",
        None,
        Some("s3"),
        &NoteOp::Verify {
            slug: "font-pick".into(),
        },
        now + 5,
    )
    .unwrap();
    assert_eq!(v.status, Status::Active);
    let note = get(&conn, "ws", "font-pick").unwrap().unwrap();
    assert_eq!((note.verified_at, note.stale_reason), (Some(now + 5), None));
    assert!(
        apply(
            &conn,
            "ws",
            None,
            None,
            &NoteOp::Verify {
                slug: "nope".into()
            },
            now
        )
        .is_err()
    );

    let op = NoteOp::Remember {
        title: "Font pick 2".into(),
        body: "Replaces".into(),
        slug: None,
        project: None,
        summary: Some("the new pick".into()),
        supersedes: Some("font-pick".into()),
        status: None,
    };
    apply(&conn, "ws", None, None, &op, now + 6).unwrap();
    assert_eq!(
        get(&conn, "ws", "font-pick").unwrap().unwrap().status,
        Status::Superseded
    );
    let v = view(&conn, "ws", "font-pick-2").unwrap().unwrap();
    assert_eq!(v.links[0].kind, LinkKind::Supersedes);
    assert_eq!(active(&conn, "ws").unwrap().len(), 3);
}

#[test]
fn long_issue_titles_still_make_valid_slugs() {
    let conn = db();
    let long = NoteOp::IssueAdd {
        title: "Consume the neoadmin monorepo, drop the neoadmin-client input and \
                    rebuild the PVE 135 client package from the merged tree"
            .into(),
        body: None,
        project: Some("nixos-infra".into()),
        priority: None,
    };
    let mut slugs = Vec::new();
    for _ in 0..2 {
        let w = apply(&conn, "ws", None, Some("s1"), &long, 1).unwrap();
        assert!(valid_slug(&w.slug) && !w.slug.ends_with('-'), "{}", w.slug);
        assert!(w.slug.starts_with("nixos-infra--consume-the-neoadmin"));
        slugs.push(w.slug);
    }
    assert_ne!(slugs[0], slugs[1]);
}

#[test]
fn issues_progress_and_docs() {
    let conn = db();
    let now = 1_792_000_000_000;
    let add = NoteOp::IssueAdd {
        title: "Fix the thing".into(),
        body: Some("details".into()),
        project: None,
        priority: Some(Priority::High),
    };
    let w = apply(&conn, "ws", Some("ccdash"), Some("s1"), &add, now).unwrap();
    assert_eq!(w.slug, "ccdash--fix-the-thing");
    let w2 = apply(&conn, "ws", Some("ccdash"), Some("s1"), &add, now).unwrap();
    assert_eq!(w2.slug, "ccdash--fix-the-thing-2", "same title, new issue");
    let note = get(&conn, "ws", &w.slug).unwrap().unwrap();
    assert_eq!(note.priority(), Priority::High);
    assert_eq!(note.project.as_deref(), Some("ccdash"));

    let p = NoteOp::Progress {
        text: "- did half of it\nmore".into(),
        issue: Some(w.slug.clone()),
        project: None,
    };
    let pw = apply(&conn, "ws", None, Some("s1"), &p, now + 1000).unwrap();
    assert!(pw.slug.starts_with("progress--"));
    assert_eq!(pw.title, "did half of it");
    let v = view(&conn, "ws", &w.slug).unwrap().unwrap();
    assert_eq!(v.backlinks[0].kind, LinkKind::Relates);
    assert_eq!(
        get(&conn, "ws", &pw.slug)
            .unwrap()
            .unwrap()
            .project
            .as_deref(),
        Some("ccdash")
    );

    let close = NoteOp::IssueUpdate {
        slug: w.slug.clone(),
        status: Some("closed".into()),
        title: None,
        body: None,
        priority: None,
        comment: Some("done in abc123".into()),
        project: None,
    };
    let c = apply(&conn, "ws", None, Some("s2"), &close, now + 2000).unwrap();
    assert_eq!(c.status, Status::Archived);
    let note = get(&conn, "ws", &w.slug).unwrap().unwrap();
    assert!(note.body.ends_with("(s2): done in abc123"));
    assert_eq!(note.extra["closed_by"], "s2");
    let reopen = NoteOp::IssueUpdate {
        slug: w.slug.clone(),
        status: Some("open".into()),
        title: None,
        body: None,
        priority: Some(Priority::Low),
        comment: None,
        project: None,
    };
    apply(&conn, "ws", None, None, &reopen, now + 3000).unwrap();
    let note = get(&conn, "ws", &w.slug).unwrap().unwrap();
    assert_eq!(
        (note.status, note.priority()),
        (Status::Active, Priority::Low)
    );
    assert!(note.extra.get("closed_by").is_none());
    assert!(
        apply(
            &conn,
            "ws",
            None,
            None,
            &NoteOp::IssueUpdate {
                slug: pw.slug.clone(),
                status: None,
                title: None,
                body: None,
                priority: None,
                comment: None,
                project: None,
            },
            now
        )
        .is_err(),
        "not an issue"
    );

    let doc = |body: &str, base: Option<u32>| NoteOp::DocWrite {
        slug: "plan".into(),
        title: None,
        body: body.into(),
        base_version: base,
    };
    let d = apply(
        &conn,
        "ws",
        Some("ccdash"),
        None,
        &doc("# The plan\n\nstep 1", None),
        now,
    )
    .unwrap();
    assert_eq!((d.version, d.title.as_str()), (1, "The plan"));
    assert!(
        apply(
            &conn,
            "ws",
            None,
            None,
            &doc("# The plan\n\nstep 2", None),
            now
        )
        .is_err(),
        "needs base_version"
    );
    let e = apply(
        &conn,
        "ws",
        None,
        None,
        &doc("# The plan\n\nstep 2", Some(0)),
        now,
    )
    .unwrap_err();
    assert!(e.to_string().contains("conflict"), "{e}");
    let d2 = apply(
        &conn,
        "ws",
        None,
        None,
        &doc("# The plan\n\nstep 2", Some(1)),
        now,
    )
    .unwrap();
    assert_eq!(d2.version, 2);
    let same = apply(
        &conn,
        "ws",
        None,
        None,
        &doc("# The plan\n\nstep 2", Some(2)),
        now,
    )
    .unwrap();
    assert!(!same.changed && same.version == 2);

    let cards = list(
        &conn,
        "ws",
        &Filter {
            kinds: &[NoteKind::Issue],
            statuses: &[Status::Active],
            project: None,
            limit: 10,
            sight: &Sight::everything(),
        },
    )
    .unwrap();
    assert_eq!(cards.len(), 2);
    let ctx = session_start(&cards_of(&conn, "ws"), "ws", Some("ccdash"), now + 4000).unwrap();
    assert!(
        ctx.contains("### Open issues (2)") && ctx.contains("[low]"),
        "{ctx}"
    );
    assert!(ctx.contains("### Documents (1)") && ctx.contains("### Recent progress (1)"));
    assert!(
        session_start(&cards_of(&conn, "ws"), "ws", Some("elsewhere"), now)
            .is_none_or(|c| !c.contains("Open issues"))
    );
    assert!(session_start(&[], "ws", None, now).is_none());
}

fn cards_of(conn: &Connection, ws: &str) -> Vec<Card> {
    active(conn, ws).unwrap().iter().map(Note::card).collect()
}

#[test]
fn reflect_flags_old_memories_and_retires_superseded() {
    let conn = db();
    let day = DAY_MS;
    let now = 200 * day;
    apply(&conn, "ws", None, None, &remember("Fresh", "x"), now - day).unwrap();
    apply(
        &conn,
        "ws",
        None,
        None,
        &remember("Old", "x"),
        now - 100 * day,
    )
    .unwrap();
    apply(
        &conn,
        "ws",
        None,
        None,
        &remember("Forgotten", "x"),
        now - 70 * day,
    )
    .unwrap();
    conn.execute(
        "UPDATE notes SET verified_at = ?1 WHERE slug = 'forgotten'",
        [now - day],
    )
    .unwrap();
    conn.execute(
        "UPDATE notes SET recalled_at = ?1 WHERE slug = 'forgotten'",
        [now - 61 * day],
    )
    .unwrap();
    let flagged = reflect(&conn, now, 90, 60).unwrap();
    let mut slugs: Vec<&str> = flagged.iter().map(|(_, s, _)| s.as_str()).collect();
    slugs.sort_unstable();
    assert_eq!(slugs, ["forgotten", "old"]);
    assert_eq!(
        get(&conn, "ws", "fresh").unwrap().unwrap().status,
        Status::Active
    );
    let old = get(&conn, "ws", "old").unwrap().unwrap();
    assert_eq!(old.stale_reason.as_deref(), Some("not verified in 90 days"));
    assert!(
        reflect(&conn, now, 90, 60).unwrap().is_empty(),
        "idempotent"
    );
    let hits = search(
        &conn,
        "ws",
        &Query {
            text: Some("x".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(hits.len(), 3, "stale notes stay searchable");
    let ctx = session_start(&cards_of(&conn, "ws"), "ws", None, now).unwrap();
    assert!(ctx.contains("`fresh`") && !ctx.contains("`old`"), "{ctx}");
}

#[test]
fn reflect_retires_what_an_active_note_supersedes_and_mends_the_search() {
    let conn = db();
    apply(&conn, "ws", None, None, &remember("First", "x"), 1).unwrap();
    let mut second = remember("Second", "x");
    if let NoteOp::Remember { supersedes, .. } = &mut second {
        *supersedes = Some("first".into());
    }
    apply(&conn, "ws", None, None, &second, 2).unwrap();
    conn.execute("UPDATE notes SET status = 'active'", [])
        .unwrap();
    // a search index that lost its pages
    conn.execute("DELETE FROM notes_fts_data WHERE id > 10", [])
        .unwrap();
    assert_eq!(
        reflect(&conn, 3, 0, 0).unwrap(),
        [("ws".into(), "first".into(), "superseded".into())]
    );
    assert_eq!(
        get(&conn, "ws", "first").unwrap().unwrap().status,
        Status::Superseded
    );
    let asked = Query {
        text: Some("second".into()),
        ..Default::default()
    };
    assert_eq!(search(&conn, "ws", &asked).unwrap().len(), 1);
    // an index in order that lacks a note
    conn.execute(
        "INSERT INTO notes_fts (notes_fts, rowid, title, summary, body, slug)
            SELECT 'delete', id, title, summary, body, slug FROM notes WHERE slug = 'second'",
        [],
    )
    .unwrap();
    assert!(search(&conn, "ws", &asked).unwrap().is_empty());
    assert!(reflect(&conn, 4, 0, 0).unwrap().is_empty());
    assert_eq!(search(&conn, "ws", &asked).unwrap().len(), 1);
}

/// The former versions of the note `slug`, the first one first: number,
/// when and by whom it was written, its status, its text.
fn former(conn: &Connection, slug: &str) -> Vec<(u32, i64, Option<String>, Status, String)> {
    select::<VersionRecord>(
        conn,
        "WHERE note_id = (SELECT id FROM notes WHERE slug = ?1) ORDER BY version",
        [slug],
    )
    .unwrap()
    .into_iter()
    .map(|v| {
        let by = conn
            .query_row(
                "SELECT signed FROM actors_named WHERE id = ?1",
                [v.written_by_id],
                |r| r.get(0),
            )
            .unwrap();
        (v.version, v.at, by, v.status, v.body)
    })
    .collect()
}

#[test]
fn each_way_a_note_changes_keeps_what_it_said() {
    let conn = db();
    registry::add(
        &conn,
        "ws",
        "app",
        &Actor::Panel(None),
        registry::Origin::Created,
        1,
    )
    .unwrap();
    let edit = |op: NoteOp, by: &str, now: i64| {
        apply(&conn, "ws", Some("app"), Some(by), &op, now).unwrap();
    };
    edit(remember("Quirk", "one"), "s1", 10);
    edit(remember("Quirk", "two"), "s2", 20);
    // none of these is a change to what it says
    edit(remember("Quirk", "two"), "s3", 21);
    edit(
        NoteOp::Verify {
            slug: "quirk".into(),
        },
        "s3",
        22,
    );
    recalled(&conn, "ws", &["quirk".into()], 23).unwrap();
    assert!(reflect(&conn, 23 + 9 * DAY_MS, 5, 0).unwrap().len() == 1);

    let mut better = remember("Better", "all of it");
    if let NoteOp::Remember { supersedes, .. } = &mut better {
        *supersedes = Some("quirk".into());
    }
    edit(better, "s4", 40);
    let s = |by: &str| Some(by.to_owned());
    assert_eq!(
        former(&conn, "quirk"),
        [
            (1, 10, s("s1"), Status::Active, "one".into()),
            (2, 20, s("s2"), Status::Stale, "two".into()),
        ]
    );
    let now = get(&conn, "ws", "quirk").unwrap().unwrap();
    assert_eq!(
        (now.version, now.updated_at, now.updated_by, now.status),
        (3, 40, s("s4"), Status::Superseded)
    );

    // the whole project is put away, brought back and moved
    let archive = ProjectNotes::Archive;
    retire_project(&conn, "ws", "app", &archive, &Actor::Panel(None), 50).unwrap();
    registry::remove(
        &conn,
        "ws",
        "app",
        &["better".into()],
        &Actor::Panel(None),
        50,
    )
    .unwrap();
    assert_eq!(
        registry::restore(&conn, "ws", "app", true, &Actor::Panel(None), 60).unwrap(),
        1
    );
    let away = ProjectNotes::Move { to: None };
    retire_project(&conn, "ws", "app", &away, &Actor::Panel(None), 70).unwrap();
    let text = || "all of it".to_owned();
    assert_eq!(
        former(&conn, "better"),
        [
            (1, 40, s("s4"), Status::Active, text()),
            (2, 50, s("panel"), Status::Archived, text()),
            (3, 60, s("panel"), Status::Active, text()),
        ]
    );
    let of: Vec<bool> = select::<VersionRecord>(&conn, "WHERE version = 3 ORDER BY id", [])
        .unwrap()
        .into_iter()
        .map(|v| v.project_id.is_some())
        .collect();
    assert_eq!(of, [true, true], "where it was, not where it went");

    // and it all goes with its note
    conn.execute("DELETE FROM notes WHERE slug = 'better'", [])
        .unwrap();
    let left: i64 = conn
        .query_row("SELECT count(*) FROM note_versions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 3, "of the note that is still there");
}

#[test]
fn a_former_version_has_all_there_was() {
    let conn = db();
    let mut up = Upsert {
        slug: "cart".into(),
        kind: NoteKind::Issue,
        project: Some("app".into()),
        title: "The cart".into(),
        summary: Some("it leaks".into()),
        status: Status::Active,
        extra: json!({ "priority": "high", "source": "plan" }),
        body: "how".into(),
        links: Vec::new(),
        created_at: None,
        updated_at: None,
        verified: false,
    };
    upsert(&conn, "ws", &up, &by("s1"), 1).unwrap();
    let was: Vec<NoteRecord> = select(&conn, "WHERE slug = 'cart'", []).unwrap();
    up = Upsert {
        project: None,
        title: "Fixed".into(),
        summary: None,
        status: Status::Archived,
        extra: json!({}),
        body: "so".into(),
        ..up
    };
    upsert(&conn, "ws", &up, &Actor::Hub, 2).unwrap();
    let was = &was[0];
    let kept: Vec<VersionRecord> = select(&conn, "WHERE id > 0", []).unwrap();
    assert_eq!(
        kept,
        [VersionRecord {
            id: kept[0].id,
            note_id: was.id,
            version: 1,
            at: 1,
            written_by_id: was.updated_by_id,
            project_id: was.project_id,
            title: "The cart".into(),
            summary: Some("it leaks".into()),
            status: Status::Active,
            priority: Some(Priority::High),
            metadata: was.metadata.clone(),
            body: "how".into(),
        }]
    );
    assert_eq!(was.metadata.0["source"], "plan");
}

#[test]
fn the_database_refuses_a_change_that_would_lose_what_a_note_said() {
    let conn = db();
    apply(&conn, "ws", None, None, &remember("Quirk", "one"), 1).unwrap();
    for lost in [
        "body = 'two'",
        "title = 'Two'",
        "summary = 'two'",
        "priority = 'low'",
        "metadata = '{\"a\":1}'",
        "project_id = 1",
    ] {
        let e = conn
            .execute(&format!("UPDATE notes SET {lost}"), [])
            .unwrap_err();
        assert_eq!(e.to_string(), "a note changes with a new version", "{lost}");
    }
    // the same text, or a mark of the hub's own, is no change
    conn.execute("UPDATE notes SET body = body, status = 'stale'", [])
        .unwrap();
    assert!(former(&conn, "quirk").is_empty());
}

#[test]
fn a_write_that_fails_half_way_leaves_nothing() {
    let conn = db();
    apply(&conn, "ws", None, None, &remember("First", "x"), 1).unwrap();
    let mut second = remember("Second", "x");
    if let NoteOp::Remember { supersedes, .. } = &mut second {
        *supersedes = Some("first".into());
    }
    // the note itself is written before what it replaces is retired
    conn.execute_batch(
        "CREATE TRIGGER full BEFORE UPDATE OF status ON notes WHEN new.status = 'superseded'
            BEGIN SELECT RAISE(ABORT, 'the disk is full'); END",
    )
    .unwrap();
    let e = apply(&conn, "ws", None, None, &second, 2).unwrap_err();
    assert_eq!(e.to_string(), "the disk is full");
    assert_eq!(get(&conn, "ws", "second").unwrap(), None);
    // a write in a transaction of its caller's takes back its own part alone
    let tx = conn.unchecked_transaction().unwrap();
    apply(&tx, "ws", None, None, &remember("Third", "x"), 3).unwrap();
    assert!(apply(&tx, "ws", None, None, &second, 3).is_err());
    tx.commit().unwrap();
    assert_eq!(get(&conn, "ws", "second").unwrap(), None);
    assert!(get(&conn, "ws", "third").unwrap().is_some());
}

#[test]
fn an_edit_leaves_the_links_it_does_not_speak_of() {
    let conn = db();
    apply(&conn, "ws", None, None, &remember("First", "x"), 1).unwrap();
    let mut second = remember("Second", "see [[one]] and [[two]]");
    if let NoteOp::Remember { supersedes, .. } = &mut second {
        *supersedes = Some("first".into());
    }
    apply(&conn, "ws", None, None, &second, 2).unwrap();
    let edited = remember("Second", "now [[two]], then [[three]] and [[two]]");
    apply(&conn, "ws", None, None, &edited, 3).unwrap();
    let links = || -> Vec<(String, LinkKind, i64, i64)> {
        select::<LinkRecord>(&conn, "ORDER BY pos, slug", [])
            .unwrap()
            .into_iter()
            .map(|l| (l.slug, l.kind, l.pos, l.created_at))
            .collect()
    };
    let expected = [
        ("first".to_owned(), LinkKind::Supersedes, 0, 2),
        ("two".to_owned(), LinkKind::Mentions, 4, 2),
        ("three".to_owned(), LinkKind::Mentions, 18, 3),
    ];
    assert_eq!(links(), expected);
}

#[test]
fn an_issue_is_closed_when_it_was_archived_however_that_was_done() {
    let conn = db();
    let issue = |slug: &str, status: Status, updated_at: Option<i64>| Upsert {
        slug: slug.into(),
        kind: NoteKind::Issue,
        project: None,
        title: slug.into(),
        summary: None,
        status,
        extra: json!({}),
        body: String::new(),
        links: Vec::new(),
        created_at: None,
        updated_at,
        verified: false,
    };
    let closed = |slug: &str| {
        let extra = get(&conn, "ws", slug).unwrap().unwrap().extra;
        (
            extra["closed_at"].as_i64(),
            extra["closed_by"].as_str().map(str::to_owned),
        )
    };
    let put = |up: Upsert, by: &Actor, now: i64| {
        upsert(&conn, "ws", &up, by, now).unwrap();
    };
    // in the editor of the panel
    put(issue("a", Status::Active, None), &Actor::Panel(None), 1);
    assert_eq!(closed("a"), (None, None));
    put(issue("a", Status::Archived, None), &Actor::Panel(None), 5);
    assert_eq!(closed("a"), (Some(5), Some("panel".into())));
    // an edit after that moves nothing
    let mut later = issue("a", Status::Archived, None);
    later.body = "how it was done".into();
    put(later, &by("s1"), 9);
    assert_eq!(closed("a"), (Some(5), Some("panel".into())));
    put(issue("a", Status::Active, None), &Actor::Panel(None), 10);
    assert_eq!(closed("a"), (None, None));

    // a box of a plan: ticked since the last import, or before the first
    put(issue("b", Status::Active, Some(20)), &Actor::Import, 21);
    put(issue("b", Status::Archived, Some(30)), &Actor::Import, 31);
    assert_eq!(closed("b"), (Some(30), Some("import".into())));
    put(issue("c", Status::Archived, Some(30)), &Actor::Import, 31);
    assert_eq!(closed("c"), (None, None));
}

#[test]
fn an_empty_project_makes_a_note_workspace_wide() {
    let conn = db();
    let remember_in = |project: Option<&str>| NoteOp::Remember {
        title: "Quirk".into(),
        body: "text".into(),
        slug: Some("quirk".into()),
        project: project.map(str::to_owned),
        summary: None,
        supersedes: None,
        status: None,
    };
    let project_of = |slug: &str| get(&conn, "ws", slug).unwrap().unwrap().project;
    apply(&conn, "ws", None, None, &remember_in(Some("repo")), 1).unwrap();
    assert_eq!(project_of("quirk").as_deref(), Some("repo"));
    apply(&conn, "ws", Some("other"), None, &remember_in(None), 2).unwrap();
    assert_eq!(
        project_of("quirk").as_deref(),
        Some("repo"),
        "a rewrite keeps it"
    );
    apply(&conn, "ws", Some("other"), None, &remember_in(Some("")), 3).unwrap();
    assert_eq!(project_of("quirk"), None, "not even the session's");

    let add = NoteOp::IssueAdd {
        title: "Bug".into(),
        body: None,
        project: Some("repo".into()),
        priority: None,
    };
    let issue = apply(&conn, "ws", None, None, &add, 4).unwrap().slug;
    let moved = |project: Option<&str>| NoteOp::IssueUpdate {
        slug: issue.clone(),
        status: None,
        title: None,
        body: None,
        priority: None,
        comment: None,
        project: project.map(str::to_owned),
    };
    apply(&conn, "ws", None, None, &moved(None), 5).unwrap();
    assert_eq!(project_of(&issue).as_deref(), Some("repo"));
    apply(&conn, "ws", None, None, &moved(Some("other")), 6).unwrap();
    assert_eq!(project_of(&issue).as_deref(), Some("other"));
    apply(&conn, "ws", None, None, &moved(Some("")), 7).unwrap();
    assert_eq!(project_of(&issue), None);
}

#[test]
fn a_note_is_found_by_its_slug() {
    let conn = db();
    let write = |slug: &str, title: &str, body: &str| {
        let write = NoteOp::Remember {
            title: title.into(),
            body: body.into(),
            slug: Some(slug.into()),
            summary: None,
            project: None,
            status: None,
            supersedes: None,
        };
        apply(&conn, "ws", None, None, &write, 1).unwrap();
    };
    write("shop--panel-dev", "How the front end is run", "npm");
    // it names the other one, as notes do
    write("links", "The panel", "see shop--panel-dev, shop--panel-dev");
    let slugs = |text: &str| -> Vec<String> {
        let query = Query {
            text: Some(text.into()),
            ..Default::default()
        };
        let hits = search(&conn, "ws", &query).unwrap();
        hits.into_iter().map(|h| h.card.slug).collect()
    };
    assert_eq!(slugs("shop--panel-dev"), ["shop--panel-dev", "links"]);
    // one that begins the same and says it more often is not taken for it
    write("shop", "Prices", "x");
    write("shop--shop", "Shop shop shop", "shop shop shop");
    assert_eq!(slugs(" shop ")[0], "shop");
    conn.execute(
        "UPDATE notes SET slug = 'shop--front-end' WHERE slug = 'shop--panel-dev'",
        [],
    )
    .unwrap();
    assert_eq!(slugs("shop--panel-dev"), ["links"]);
    assert_eq!(slugs("shop--front-end"), ["shop--front-end"]);
}

#[test]
fn a_hit_says_which_words_it_lacks() {
    let conn = db();
    for (title, body) in [
        ("Remote writes", "The switch refuses a write from afar."),
        ("Auto mode", "Its classifier blocked a rémote WRITE."),
    ] {
        apply(&conn, "ws", None, None, &remember(title, body), 1).unwrap();
    }
    let lacks = |text: &str| -> Vec<(String, String)> {
        let query = Query {
            text: Some(text.into()),
            ..Default::default()
        };
        let hits = search(&conn, "ws", &query).unwrap();
        let mut out: Vec<_> = hits
            .into_iter()
            .map(|h| (h.card.slug, h.missing.join(" ")))
            .collect();
        out.sort();
        out
    };
    let is = |auto: &str, remote: &str| {
        [
            ("auto-mode".to_owned(), auto.to_owned()),
            ("remote-writes".to_owned(), remote.to_owned()),
        ]
    };
    assert_eq!(
        lacks("Auto classifier remote writ, remote?"),
        is("", "Auto classifier"),
        "as they were written, each once; a word's start and an accent count"
    );
    assert_eq!(lacks("write lighthouse -"), is("lighthouse", "lighthouse"));
    assert_eq!(lacks("remote"), is("", ""));
}

#[test]
fn a_search_ranks_across_workspaces_and_keeps_retired_notes_last() {
    let conn = db();
    let note = |ws: &str, slug: &str, title: &str, body: &str, status: Status| {
        let up = Upsert {
            slug: slug.into(),
            kind: NoteKind::Memory,
            project: None,
            title: title.into(),
            summary: None,
            status,
            extra: json!({}),
            body: body.into(),
            links: Vec::new(),
            created_at: None,
            updated_at: None,
            verified: false,
        };
        upsert(&conn, ws, &up, &Actor::Hub, 1).unwrap();
    };
    // the title weighs most, so the second workspace holds the best match
    note("one", "weak", "Other", "smiage once", Status::Active);
    note("two", "strong", "Smiage", "smiage smiage", Status::Active);
    note("one", "old", "Smiage notes", "smiage", Status::Archived);
    let all = ["one".to_owned(), "two".to_owned()];
    let query = |limit| Query {
        text: Some("smiage".into()),
        limit: Some(limit),
        ..Default::default()
    };
    let slugs = |hits: Vec<Hit>| hits.into_iter().map(|h| h.card.slug).collect::<Vec<_>>();

    let live = [Status::Active, Status::Stale];
    assert_eq!(
        slugs(search_all(&conn, &all, &live, &query(10)).unwrap()),
        ["strong", "weak"],
        "one ranking; archived notes stay out unless asked for"
    );
    let every = [Status::Active, Status::Stale, Status::Archived];
    assert_eq!(
        slugs(search_all(&conn, &all, &every, &query(10)).unwrap()),
        ["strong", "weak", "old"],
        "retired notes come last, however well they match"
    );
    assert_eq!(
        slugs(search_all(&conn, &all, &every, &query(1)).unwrap()),
        ["strong"],
        "the limit is on the whole ranking"
    );
    assert_eq!(
        slugs(search_all(&conn, &all[..1], &live, &query(10)).unwrap()),
        ["weak"]
    );
    let punctuation = Query {
        text: Some("!!".into()),
        ..query(10)
    };
    assert!(
        search_all(&conn, &all, &every, &punctuation)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn upsert_is_idempotent_and_exports() {
    let conn = db();
    let up = Upsert {
        slug: "a--b".into(),
        kind: NoteKind::Memory,
        project: Some("a".into()),
        title: "A: b".into(),
        summary: Some("one line".into()),
        status: Status::Active,
        extra: json!({"source": "import"}),
        body: "body [[c]]".into(),
        links: vec![("d".into(), LinkKind::Relates)],
        created_at: Some(5),
        updated_at: Some(6),
        verified: true,
    };
    let w = upsert(&conn, "ws", &up, &Actor::Hub, 100).unwrap();
    assert!(w.created);
    let w = upsert(&conn, "ws", &up, &Actor::Hub, 101).unwrap();
    assert!(!w.created && !w.changed);
    let note = get(&conn, "ws", "a--b").unwrap().unwrap();
    assert_eq!(
        (note.created_at, note.updated_at, note.verified_at),
        (5, 6, Some(100))
    );
    let v = view(&conn, "ws", "a--b").unwrap().unwrap();
    assert_eq!(v.links.len(), 2);
    assert!(
        v.links
            .iter()
            .any(|l| l.slug == "d" && l.kind == LinkKind::Relates && l.title.is_none())
    );
    let bad = Upsert {
        slug: "Not Ok".into(),
        ..up.clone()
    };
    assert!(upsert(&conn, "ws", &bad, &Actor::Hub, 1).is_err());
    let other = Upsert {
        kind: NoteKind::Doc,
        ..up.clone()
    };
    assert!(
        upsert(&conn, "ws", &other, &Actor::Hub, 1).is_err(),
        "kind clash"
    );

    let dir = std::env::temp_dir().join(format!("ccdash-export-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(export(&conn, &dir, None).unwrap(), 1);
    let text = std::fs::read_to_string(dir.join("ws/memory/a--b.md")).unwrap();
    assert!(text.starts_with("---\ncreated: 1970-01-01\n"), "{text}");
    assert!(text.contains("description: one line\n") && text.contains("title: \"A: b\"\n"));
    assert!(text.ends_with("---\n\nbody [[c]]\n"));
    std::fs::remove_dir_all(dir).unwrap();

    let html = render_body("see [[a--b|the note]] and [[nope!]] x");
    assert!(
        html.contains(r#"<a href="note:a--b">the note</a>"#),
        "{html}"
    );
    assert!(html.contains("[[nope!]]"));
}

#[test]
fn upsert_keeps_what_the_hub_changed_later() {
    let conn = db();
    let file = Upsert {
        slug: "a--b".into(),
        kind: NoteKind::Memory,
        project: None,
        title: "A: b".into(),
        summary: None,
        status: Status::Active,
        extra: json!({"source": "memory"}),
        body: "from the file".into(),
        links: Vec::new(),
        created_at: Some(5),
        updated_at: Some(6),
        verified: true,
    };
    assert!(
        upsert(&conn, "ws", &file, &Actor::Import, 100)
            .unwrap()
            .created
    );
    // a session rewrites the note later (no timestamp of its own: now)
    let session = Upsert {
        body: "rewritten in the hub".into(),
        updated_at: None,
        ..file.clone()
    };
    let w = upsert(&conn, "ws", &session, &by("s1"), 200).unwrap();
    assert!(w.changed && !w.kept);
    // the old file comes back through a rerun: kept
    let w = upsert(&conn, "ws", &file, &Actor::Import, 300).unwrap();
    assert!(w.kept && !w.changed && !w.created);
    let note = get(&conn, "ws", "a--b").unwrap().unwrap();
    assert_eq!(
        (note.body.as_str(), note.version, note.updated_at),
        ("rewritten in the hub", 2, 200)
    );
    // a file edited after the hub's change wins
    let newer = Upsert {
        body: "edited in the file".into(),
        updated_at: Some(250),
        ..file.clone()
    };
    let w = upsert(&conn, "ws", &newer, &Actor::Import, 400).unwrap();
    assert!(w.changed && !w.kept);
    assert_eq!(
        get(&conn, "ws", "a--b").unwrap().unwrap().body,
        "edited in the file"
    );
}

#[test]
fn cached_search_scores_titles_first() {
    let n = |slug: &str, title: &str, body: &str| Note {
        workspace: "ws".into(),
        slug: slug.into(),
        kind: NoteKind::Memory,
        project: None,
        title: title.into(),
        summary: None,
        status: Status::Active,
        stale_reason: None,
        version: 1,
        created_at: 0,
        updated_at: 0,
        created_by: None,
        updated_by: None,
        verified_at: None,
        expires_at: None,
        recalls: 0,
        recalled_at: None,
        extra: json!({}),
        body: body.into(),
    };
    let notes = [
        n("a", "Nginx vhost", "proxy"),
        n("b", "Backups", "nginx logs"),
        n("c", "Other", "x"),
    ];
    let hits = search_cached(
        &notes,
        &Query {
            text: Some("nginx".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        hits.iter()
            .map(|h| h.card.slug.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    let query = Query {
        text: Some("Proxy nginx for a".into()),
        ..Default::default()
    };
    let hits = search_cached(&notes, &query);
    let lacks: Vec<_> = hits
        .iter()
        .map(|h| (h.card.slug.as_str(), h.missing.join(" ")))
        .collect();
    assert_eq!(
        lacks,
        [("a", "for".to_owned()), ("b", "Proxy for".to_owned())]
    );
    assert_eq!(search_cached(&notes, &Query::default()).len(), 3);
    let cards: Vec<Card> = notes.iter().map(Note::card).collect();
    assert!(changed_since(&cards, None, 0).is_empty());
}

#[test]
fn recent_edits_match_absolute_paths() {
    let conn = db();
    crate::sessions::put(&conn, "s1", "navi", "/w/repo", 0, "title = 'Other work'");
    crate::sessions::put(&conn, "s2", "flat", "/elsewhere", 0, "");
    for session in ["s1", "s2"] {
        crate::store::put_in(&conn, session, "w", None);
    }
    let now = 10 * DAY_MS;
    for (ts, session, summary) in [
        (now - 1000, "s1", "src/a.rs"),
        (now - 2000, "s2", "/w/repo/src/a.rs"),
        (now - 3000, "s1", "src/b.rs"),
        (now - 2 * DAY_MS, "s2", "/w/repo/src/a.rs"),
    ] {
        let call = json!({"tool": "Edit", "summary": summary, "ok": true});
        crate::events::put_json(&conn, "h", session, ts, "tool", call);
    }
    let edits = recent_edits(
        &conn,
        "me",
        "/w/repo/src/a.rs",
        "w",
        &Sight::everything(),
        now,
    )
    .unwrap();
    assert_eq!(edits.len(), 2);
    assert_eq!(
        (edits[0].session.as_str(), edits[0].title.as_deref()),
        ("s1", Some("Other work"))
    );
    assert_eq!(edits[1].host, "flat");
    assert!(
        recent_edits(
            &conn,
            "s1",
            "/w/repo/src/b.rs",
            "w",
            &Sight::everything(),
            now
        )
        .unwrap()
        .is_empty(),
        "own edits don't count"
    );
    assert!(edits.iter().all(|e| e.elsewhere.is_none()));
    // the same file in a worktree of the repository, asked from either side
    let file = "/w/repo/.claude/worktrees/fix/src/b.rs";
    let call = json!({"tool": "Edit", "summary": file, "ok": true});
    crate::events::put_json(&conn, "h", "s2", now - 500, "tool", call);
    let from_base = recent_edits(
        &conn,
        "me",
        "/w/repo/src/b.rs",
        "w",
        &Sight::everything(),
        now,
    )
    .unwrap();
    assert_eq!(
        from_base
            .iter()
            .map(|e| (e.session.as_str(), e.elsewhere.as_deref()))
            .collect::<Vec<_>>(),
        [("s2", Some("the worktree fix")), ("s1", None)]
    );
    let from_other = recent_edits(
        &conn,
        "me",
        "/w/repo/.claude/worktrees/new/src/b.rs",
        "w",
        &Sight::everything(),
        now,
    )
    .unwrap();
    assert_eq!(
        from_other
            .iter()
            .map(|e| (e.session.as_str(), e.elsewhere.as_deref()))
            .collect::<Vec<_>>(),
        [
            ("s2", Some("the worktree fix")),
            ("s1", Some("the base checkout"))
        ]
    );
}
