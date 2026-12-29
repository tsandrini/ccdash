use super::*;
use crate::harness::{Edit, NewFile, Publish, publish, reject, remove};

const RULE: &str = "---\npaths: [\"storefront/**\"]\n---\n\nAsk before a release.\n";

fn db() -> Connection {
    let conn = crate::store::memory();
    crate::tokens::stub(&conn, 1, "owner");
    conn
}

fn all() -> Sight {
    Sight::everything()
}

fn owner() -> Origin {
    Origin::panel(Some(1), "owner")
}

fn acme() -> Vec<String> {
    vec!["acme".into()]
}

/// A new entry, published.
fn publish_new(conn: &Connection, kind: Kind, scope: Scope, name: &str, files: Vec<File>) -> i64 {
    let new = NewEntry {
        kind,
        scope,
        name: name.into(),
        files,
        note: String::new(),
        origin: owner(),
    };
    let made = create(conn, &new, &Bounds::HUB, &all(), 1)
        .unwrap()
        .unwrap();
    accept(conn, made.entry.id, made.version.version, 2);
    made.entry.id
}

/// Publishes a draft over whatever is published.
fn accept(conn: &Connection, id: i64, version: u32, now: i64) -> Written {
    let how = Publish {
        over: published(conn, id).unwrap(),
        back: false,
    };
    publish(conn, id, version, how, &owner(), &all(), now)
        .unwrap()
        .unwrap()
}

fn rule(conn: &Connection) -> i64 {
    let files = vec![File::text("releases.md", RULE)];
    publish_new(
        conn,
        Kind::Instruction,
        Scope::workspace("acme"),
        "releases",
        files,
    )
}

/// What a machine has in the place of the rule.
fn body(id: i64, version: u32, text: &str) -> Body {
    Body {
        id,
        version,
        files: vec![FoundFile::of(&File::text("releases.md", text))],
    }
}

fn proposal(edits: &[(&str, &str)]) -> Proposal {
    Proposal {
        kind: Kind::Instruction,
        name: "releases".into(),
        everywhere: false,
        why: "why not".into(),
        edits: edits
            .iter()
            .map(|(old, new)| Edit {
                path: None,
                old: (*old).into(),
                new: (*new).into(),
            })
            .collect(),
        files: Vec::new(),
        remove: Vec::new(),
    }
}

fn text(conn: &Connection, id: i64, version: u32) -> String {
    let files = files_of(conn, id, version).unwrap();
    String::from_utf8(files[0].content.clone()).unwrap()
}

#[test]
fn a_machine_is_told_what_is_published_for_it_and_what_was_removed() {
    let conn = db();
    let id = rule(&conn);
    let skill = vec![File::text(
        "SKILL.md",
        "---\nname: tag\ndescription: Tags.\n---\n",
    )];
    publish_new(&conn, Kind::Skill, Scope::Everywhere, "tag", skill);
    let (here, gone) = wanted(&conn, &acme()).unwrap();
    let names: Vec<&str> = here.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["releases", "tag"]);
    assert!(gone.is_empty() && here.iter().all(|one| one.check().is_ok()));
    let (elsewhere, _) = wanted(&conn, &["other".into()]).unwrap();
    assert_eq!(elsewhere.len(), 1, "only the one for everywhere");

    // the files go to a machine that is to have them, in the version it was told
    assert!(super::body(&conn, &acme(), id, 1).unwrap().is_some());
    assert!(
        super::body(&conn, &["other".into()], id, 1)
            .unwrap()
            .is_none()
    );
    assert!(super::body(&conn, &acme(), id, 2).unwrap().is_none());

    remove(&conn, id, &owner(), &all(), 3).unwrap().unwrap();
    let (here, gone) = wanted(&conn, &acme()).unwrap();
    assert_eq!((here.len(), gone.len()), (1, 1));
    assert_eq!(gone[0].name, "releases");
    assert!(wanted(&conn, &["other".into()]).unwrap().1.is_empty());
}

#[test]
fn a_file_changed_on_a_machine_is_one_draft_and_a_rejected_one_is_written_over() {
    let conn = db();
    let id = rule(&conn);
    let change = |text: &str, now| {
        changed(&conn, "desk", &acme(), body(id, 1, text), now)
            .unwrap()
            .unwrap()
    };
    assert!(change(RULE, 3).is_none(), "it reads as published");
    let first = change("one\n", 4).unwrap();
    assert_eq!(
        first.version.origin,
        Origin::new(OriginKind::Machine, "desk")
    );
    assert!(change("one\n", 5).is_none(), "a draft with it waits");
    let second = change("two\n", 6).unwrap();
    assert_eq!(second.entry.drafts.len(), 1, "in the place of the first");
    assert!(second.version.version > first.version.version);
    let gone = files_of(&conn, id, first.version.version).unwrap();
    assert!(gone.is_empty());
    // the machine that has the same change makes no second draft of it
    let same = changed(&conn, "laptop", &acme(), body(id, 1, "two\n"), 7);
    assert!(same.unwrap().unwrap().is_none());

    assert!(wanted(&conn, &acme()).unwrap().0[0].refused.is_empty());
    let number = second.version.version;
    reject(&conn, id, number, &owner(), &all(), 8)
        .unwrap()
        .unwrap();
    let refused = &wanted(&conn, &acme()).unwrap().0[0].refused;
    assert_eq!(refused, &[tree_of(&[File::text("releases.md", "two\n")])]);
    assert!(change("two\n", 9).is_none(), "turned down");

    // published and replaced while another machine that had it slept: old news
    let third = change("three\n", 10).unwrap();
    accept(&conn, id, third.version.version, 11);
    let last = Draft {
        base: Some(third.version.version),
        files: vec![File::text("releases.md", "four\n")],
        note: String::new(),
        origin: owner(),
    };
    let last = draft(&conn, id, &last, &Bounds::HUB, &all(), 12).unwrap();
    accept(&conn, id, last.unwrap().version.version, 13);
    assert!(change("three\n", 14).is_none(), "it was published once");

    // a machine that is ahead of the hub proposes on what the hub has
    let ahead = changed(&conn, "desk", &acme(), body(id, 40, "five\n"), 15);
    let ahead = ahead.unwrap().unwrap().unwrap().version;
    assert_eq!(ahead.base, published(&conn, id).unwrap());
    reject(&conn, id, ahead.version, &owner(), &all(), 16)
        .unwrap()
        .unwrap();

    // a machine that is not to have it changes nothing of it
    let other = changed(&conn, "x", &["other".into()], body(id, 1, "x\n"), 9).unwrap();
    assert!(matches!(other, Err(Refused::Missing(_))));
}

#[test]
fn a_session_s_next_proposal_goes_on_from_its_last_and_takes_its_place() {
    let conn = db();
    let id = rule(&conn);
    let ask = |session: &str, edits: &[(&str, &str)], now| {
        propose(&conn, session, "acme", &proposal(edits), now).unwrap()
    };
    let one = ask("s-1", &[("Ask", "Always ask")], 3).unwrap();
    let two = ask("s-1", &[("a release", "every release")], 4).unwrap();
    assert_eq!(two.entry.drafts.len(), 1);
    assert_eq!(two.version.base, Some(1));
    let number = two.version.version;
    assert!(text(&conn, id, number).ends_with("Always ask before every release.\n"));
    // the number of the one it replaced is given to no other text
    assert!(number > one.version.version);
    let gone = publish(
        &conn,
        id,
        one.version.version,
        Publish::default(),
        &owner(),
        &all(),
        5,
    );
    assert!(matches!(gone.unwrap(), Err(Refused::Missing(_))));
    // another session starts from what is published
    let other = ask("s-2", &[("Ask", "Do ask")], 5).unwrap();
    assert_eq!(other.entry.drafts.len(), 2);
    assert!(ask("s-2", &[("nowhere", "x")], 6).is_err());

    let decided = Decided::of(&accept(&conn, id, number, 7)).unwrap();
    assert_eq!((decided.session.as_str(), decided.published), ("s-1", true));
    assert_eq!(proposed(&conn).unwrap().len(), 1);
}

#[test]
fn a_session_proposes_a_new_one_whole_and_none_that_was_removed() {
    let conn = db();
    assert!(matches!(
        propose(&conn, "s", "acme", &proposal(&[("a", "b")]), 1).unwrap(),
        Err(Refused::Missing(_))
    ));
    let mut new = proposal(&[]);
    new.files = vec![NewFile {
        path: None,
        content: RULE.into(),
        executable: false,
    }];
    let made = propose(&conn, "s", "acme", &new, 2).unwrap().unwrap();
    assert_eq!(made.entry.scope, Scope::workspace("acme"));
    assert!(made.entry.published.is_none());
    assert!(
        wanted(&conn, &acme()).unwrap().0.is_empty(),
        "a draft reaches no machine"
    );
    let id = made.entry.id;
    accept(&conn, id, made.version.version, 3);
    remove(&conn, id, &owner(), &all(), 4).unwrap().unwrap();
    assert!(matches!(
        propose(&conn, "s", "acme", &new, 5).unwrap(),
        Err(Refused::Conflict(_))
    ));
}

#[test]
fn proposals_leave_room_for_the_panel_s_drafts() {
    let conn = db();
    let id = rule(&conn);
    for n in 0..MAX_PROPOSED_ON_ONE {
        let edit = format!("{n} ask");
        let made = propose(
            &conn,
            &format!("s-{n}"),
            "acme",
            &proposal(&[("Ask", &edit)]),
            3,
        );
        made.unwrap().unwrap();
    }
    let more = propose(&conn, "s-x", "acme", &proposal(&[("Ask", "x")]), 4).unwrap();
    assert!(matches!(more, Err(Refused::Conflict(_))));
    // one that has a draft there still takes its place
    let again = propose(&conn, "s-1", "acme", &proposal(&[("ask", "beg")]), 5).unwrap();
    assert!(again.is_ok());
    let own = Draft {
        base: Some(1),
        files: vec![File::text("releases.md", "mine\n")],
        note: String::new(),
        origin: owner(),
    };
    assert!(
        draft(&conn, id, &own, &Bounds::HUB, &all(), 6)
            .unwrap()
            .is_ok()
    );
}

#[test]
fn how_it_stands_on_the_machines_is_kept_as_they_last_said() {
    let conn = db();
    let id = rule(&conn);
    let on = |state, why: Option<&str>| On {
        id,
        version: Some(1),
        state,
        why: why.map(str::to_owned),
    };
    let unknown = On {
        id: 99,
        ..on(OnState::Written, None)
    };
    assert!(stands(&conn, "desk", &[on(OnState::Written, None), unknown], 3).unwrap());
    assert!(!stands(&conn, "desk", &[on(OnState::Written, None)], 4).unwrap());
    let seen = machines(&conn, &all()).unwrap();
    assert_eq!(
        (seen.len(), seen[0].at),
        (1, 3),
        "since when, not when it was last said"
    );
    assert_eq!(written_on(&conn, "desk").unwrap().len(), 1);
    assert!(stands(&conn, "desk", &[on(OnState::Changed, Some("edited"))], 5).unwrap());
    assert_eq!(
        machines(&conn, &all()).unwrap()[0].why.as_deref(),
        Some("edited")
    );
    // a change the hub did not take is said, until it takes one
    let why = || machines(&conn, &all()).unwrap()[0].why.clone().unwrap();
    assert!(refuse(&conn, "desk", id, Some("60 wait already")).unwrap());
    assert!(!refuse(&conn, "desk", id, Some("60 wait already")).unwrap());
    stands(&conn, "desk", &[on(OnState::Changed, Some("edited"))], 6).unwrap();
    assert!(why().contains("60 wait already"), "{}", why());
    assert!(refuse(&conn, "desk", id, None).unwrap());
    assert_eq!(why(), "edited");
    refuse(&conn, "desk", id, Some("60 wait already")).unwrap();
    stands(&conn, "desk", &[on(OnState::Written, Some("ok"))], 7).unwrap();
    assert_eq!(why(), "ok");
    crate::hub::machines::forget(&conn, "desk", 8).unwrap();
    assert!(machines(&conn, &all()).unwrap().is_empty());
}
