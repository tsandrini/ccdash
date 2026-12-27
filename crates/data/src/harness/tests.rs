use std::collections::BTreeSet;

use serde_json::json;

use super::*;
use crate::visibility::{Private, Viewer};

const SKILL: &str =
    "---\nname: release\ndescription: Cut a release.\n---\n\n# Release\n\n1. Tag.\n";

/// A store with every table, as an open one has it.
fn db() -> Connection {
    crate::store::memory()
}

fn all() -> Sight {
    Sight::everything()
}

/// The sight of a token held to `workspaces`.
fn held(workspaces: &[&str]) -> Sight {
    Viewer::Screen {
        shows: false,
        only: Some(
            workspaces
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<BTreeSet<_>>(),
        ),
    }
    .sight(&Private::default())
}

/// The token of that label, as what it makes and decides is noted with.
fn who(label: &str) -> Origin {
    let token = match label {
        "owner" => 1,
        "held" => 2,
        "Phone" => 3,
        "Laptop" => 4,
        other => panic!("no token is called {other}"),
    };
    Origin::panel(Some(token), label)
}

fn panel() -> Origin {
    who("Phone")
}

/// A publish over `over`, of a draft whose entry is there.
fn over(over: Option<u32>) -> Publish {
    Publish { over, back: false }
}

/// The version `version` as a draft of `origin`'s, with the note the
/// store gives it.
fn restoring(version: u32, origin: &Origin) -> Restore {
    Restore {
        version,
        note: None,
        origin: origin.clone(),
    }
}

/// How many rows `table` has.
fn rows(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .unwrap()
}

fn instruction(scope: Scope, name: &str, text: &str) -> NewEntry {
    NewEntry {
        kind: Kind::Instruction,
        scope,
        name: name.to_owned(),
        files: vec![File::text(&format!("{name}.md"), text)],
        note: "first".into(),
        origin: panel(),
    }
}

fn skill(scope: Scope, name: &str) -> NewEntry {
    NewEntry {
        kind: Kind::Skill,
        scope,
        name: name.to_owned(),
        files: vec![
            File::text(SKILL_FILE, &SKILL.replace("release", name)),
            File {
                path: "scripts/tag.sh".into(),
                content: b"#!/bin/sh\ngit tag \"$1\"\n".to_vec(),
                executable: true,
            },
        ],
        note: String::new(),
        origin: panel(),
    }
}

/// A new entry with its first draft: its id.
fn made(conn: &Connection, new: &NewEntry, now: i64) -> i64 {
    let written = create(conn, new, &Bounds::HUB, &all(), now)
        .unwrap()
        .unwrap();
    assert_eq!(written.version.version, 1);
    written.entry.id
}

/// A draft of the instruction `id` (named `name`) with `text`, made from
/// `base`: its number.
fn drafted(conn: &Connection, id: i64, name: &str, base: Option<u32>, text: &str, now: i64) -> u32 {
    let draft = Draft {
        base,
        files: vec![File::text(&format!("{name}.md"), text)],
        note: format!("to {text:?}"),
        origin: Origin::new(OriginKind::Session, "5f1c2a90"),
    };
    super::draft(conn, id, &draft, &Bounds::HUB, &all(), now)
        .unwrap()
        .unwrap()
        .version
        .version
}

fn published_as(conn: &Connection, id: i64, number: u32, now: i64) -> Written {
    publish(conn, id, number, over(None), &who("owner"), &all(), now)
        .unwrap()
        .unwrap()
}

/// The entry `id` as the list has it, removed or not.
fn entry(conn: &Connection, id: i64) -> Entry {
    list(conn, true, &all())
        .unwrap()
        .into_iter()
        .find(|entry| entry.id == id)
        .expect("the entry")
}

/// The states of the versions of `id`, the first version first.
fn states(conn: &Connection, id: i64) -> Vec<State> {
    let view = view(conn, id, None, &all()).unwrap().unwrap();
    view.versions.iter().rev().map(|v| v.state).collect()
}

fn text_of(conn: &Connection, id: i64, number: Option<u32>) -> String {
    let view = view(conn, id, number, &all()).unwrap().unwrap();
    view.files[0].content.clone()
}

#[test]
fn the_store_makes_the_harness_s_tables() {
    let conn = db();
    for table in [
        "harness_entries",
        "harness_versions",
        "harness_contents",
        "harness_files",
        "harness_log",
    ] {
        let n: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "{table}");
    }
    assert!(list(&conn, true, &all()).unwrap().is_empty());
    assert!(for_machine(&conn, &[]).unwrap().is_empty());
}

#[test]
fn a_new_entry_is_a_draft_no_machine_is_to_have() {
    let conn = db();
    let new = instruction(Scope::Everywhere, "commits", "Write them short.\n");
    let written = create(&conn, &new, &Bounds::HUB, &all(), 100)
        .unwrap()
        .unwrap();
    assert!(written.warnings.is_empty());
    let entry = &written.entry;
    assert_eq!(
        (entry.kind, &entry.scope, entry.name.as_str()),
        (Kind::Instruction, &Scope::Everywhere, "commits")
    );
    assert_eq!((entry.created_at, entry.updated_at), (100, 100));
    // not published: one draft waits, made from nothing
    assert_eq!((entry.published.as_ref(), entry.drafts.len()), (None, 1));
    assert_eq!(entry.removed_at, None);
    let version = &written.version;
    assert_eq!(
        (version.version, version.state, version.base),
        (1, State::Draft, None)
    );
    assert_eq!(version.origin, panel());
    assert_eq!(version.note, "first");
    assert_eq!((version.created_at, version.decided_at), (100, None));
    assert_eq!((version.bytes, version.lines, version.files), (18, 1, 1));

    assert!(for_machine(&conn, &["acme".into()]).unwrap().is_empty());
    assert_eq!(
        list(&conn, false, &all()).unwrap(),
        std::slice::from_ref(entry)
    );

    // the same kind, scope and name a second time is no new entry
    let again = create(&conn, &new, &Bounds::HUB, &all(), 200)
        .unwrap()
        .unwrap_err();
    assert_eq!(
        again,
        Refused::Conflict("there is an instruction `commits` for everywhere already".into())
    );
    // another kind, another scope and another name each are
    made(&conn, &skill(Scope::Everywhere, "commits"), 200);
    made(
        &conn,
        &instruction(Scope::workspace("acme"), "commits", "Acme's.\n"),
        200,
    );
    made(
        &conn,
        &instruction(Scope::workspace("personal"), "commits", "Mine.\n"),
        200,
    );
    assert_eq!(list(&conn, false, &all()).unwrap().len(), 4);
    let taken = create(
        &conn,
        &skill(Scope::workspace("acme"), "commits"),
        &Bounds::HUB,
        &all(),
        300,
    );
    assert!(taken.unwrap().is_ok());
    let taken = create(
        &conn,
        &skill(Scope::Everywhere, "commits"),
        &Bounds::HUB,
        &all(),
        300,
    );
    assert_eq!(
        taken.unwrap().unwrap_err(),
        Refused::Conflict("there is a skill `commits` for everywhere already".into())
    );
}

#[test]
fn a_draft_names_the_published_version_it_was_made_from_and_drafts_wait_side_by_side() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    // before anything is published, a second draft is made from nothing too
    let second = drafted(&conn, id, "commits", None, "two\n", 110);
    assert_eq!(second, 2);
    assert_eq!(entry(&conn, id).drafts.len(), 2);
    published_as(&conn, id, 1, 120);

    let third = drafted(&conn, id, "commits", Some(1), "three\n", 130);
    let fourth = drafted(&conn, id, "commits", Some(1), "four\n", 140);
    assert_eq!((third, fourth), (3, 4));
    let view = view(&conn, id, None, &all()).unwrap().unwrap();
    let bases: Vec<(u32, State, Option<u32>)> = view
        .versions
        .iter()
        .map(|v| (v.version, v.state, v.base))
        .collect();
    assert_eq!(
        bases,
        [
            (4, State::Draft, Some(1)),
            (3, State::Draft, Some(1)),
            (2, State::Draft, None),
            (1, State::Published, None),
        ]
    );
    assert_eq!(view.entry.drafts.len(), 3);
    assert_eq!(view.entry.updated_at, 140);
    assert_eq!(
        view.versions[0].origin,
        Origin::new(OriginKind::Session, "5f1c2a90")
    );
    // none of them changed what the machines have
    let installed = for_machine(&conn, &[]).unwrap();
    assert_eq!(installed.len(), 1);
    assert_eq!(
        installed[0].files,
        [Kept::of(File::text("commits.md", "one\n"))]
    );

    // a draft is made from a version that was published, never from a draft or from none there is
    for base in [2, 3, 9] {
        let draft = Draft {
            base: Some(base),
            files: vec![File::text("commits.md", "x\n")],
            note: String::new(),
            origin: panel(),
        };
        let refused = super::draft(&conn, id, &draft, &Bounds::HUB, &all(), 150)
            .unwrap()
            .unwrap_err();
        assert_eq!(
            refused,
            Refused::Invalid(format!(
                "version {base} of `commits` was never published: \
                a draft is made from a published version"
            ))
        );
    }
    assert_eq!(entry(&conn, id).drafts.len(), 3);
}

#[test]
fn a_draft_made_from_the_published_version_is_published_and_replaces_it() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    // nothing published, made from nothing: it goes
    let first = published_as(&conn, id, 1, 110);
    assert_eq!(first.version.state, State::Published);
    assert_eq!(
        (first.version.decided_at, first.version.decided_by.as_ref()),
        (Some(110), Some(&who("owner")))
    );
    assert_eq!(first.entry.published.as_ref(), Some(&first.version));
    assert_eq!((first.entry.drafts.len(), first.entry.updated_at), (0, 110));

    let second = drafted(&conn, id, "commits", Some(1), "two\n", 120);
    let other = drafted(&conn, id, "commits", Some(1), "another two\n", 125);
    let written = publish(&conn, id, second, over(None), &who("Laptop"), &all(), 130)
        .unwrap()
        .unwrap();
    assert_eq!(written.entry.published.as_ref().map(|p| p.version), Some(2));
    assert_eq!(written.version.decided_by.as_ref(), Some(&who("Laptop")));
    // the one before is replaced and keeps when it was published; the other draft stays a draft
    assert_eq!(
        states(&conn, id),
        [State::Replaced, State::Published, State::Draft]
    );
    let view = view(&conn, id, Some(1), &all()).unwrap().unwrap();
    let replaced = view.versions.last().unwrap();
    assert_eq!(
        (replaced.decided_at, replaced.decided_by.as_ref()),
        (Some(110), Some(&who("owner")))
    );
    assert_eq!(view.entry.drafts.len(), 1);
    assert_eq!(for_machine(&conn, &[]).unwrap()[0].version, 2);
    assert_eq!(text_of(&conn, id, None), "two\n");
    assert_eq!(text_of(&conn, id, Some(other)), "another two\n");
}

#[test]
fn a_stale_draft_is_published_only_over_the_version_published_now() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    let ours = drafted(&conn, id, "commits", Some(1), "ours\n", 120);
    let theirs = drafted(&conn, id, "commits", Some(1), "theirs\n", 121);
    let unbased = drafted(&conn, id, "commits", None, "from a machine\n", 122);
    published_as(&conn, id, theirs, 130);

    // made from version 1, and version 3 is published now
    let stale = publish(&conn, id, ours, over(None), &who("owner"), &all(), 140)
        .unwrap()
        .unwrap_err();
    assert_eq!(
        stale,
        Refused::Stale {
            published: Some(3),
            message: "version 2 was made from version 1, and version 3 is published now: \
                publish it over version 3 to replace that"
                .into(),
        }
    );
    // a draft that names no version is stale as soon as one is published
    let stale = publish(&conn, id, unbased, over(None), &who("owner"), &all(), 140)
        .unwrap()
        .unwrap_err();
    assert!(
        matches!(&stale, Refused::Stale { published: Some(3), message }
            if message.starts_with("version 4 was made from nothing, and version 3")),
        "{stale:?}"
    );
    // over a version that is not the published one: refused the same way
    for named in [1, 2, 7] {
        let stale = publish(
            &conn,
            id,
            ours,
            over(Some(named)),
            &who("owner"),
            &all(),
            140,
        )
        .unwrap()
        .unwrap_err();
        assert!(
            matches!(&stale, Refused::Stale { published: Some(3), message }
                if message.contains(&format!("over version {named}, and version 3 is published now"))),
            "{stale:?}"
        );
    }
    assert_eq!(for_machine(&conn, &[]).unwrap()[0].version, 3);
    assert_eq!(
        states(&conn, id),
        [
            State::Replaced,
            State::Draft,
            State::Published,
            State::Draft
        ]
    );

    // over the one published at this moment: accepted
    let written = publish(&conn, id, ours, over(Some(3)), &who("owner"), &all(), 150)
        .unwrap()
        .unwrap();
    assert_eq!(
        written.entry.published.as_ref().map(|p| p.version),
        Some(ours)
    );
    assert_eq!(
        states(&conn, id),
        [
            State::Replaced,
            State::Published,
            State::Replaced,
            State::Draft
        ]
    );
    // and what was right a moment ago is stale now
    let stale = publish(
        &conn,
        id,
        unbased,
        over(Some(3)),
        &who("owner"),
        &all(),
        160,
    )
    .unwrap()
    .unwrap_err();
    assert!(matches!(
        stale,
        Refused::Stale {
            published: Some(2),
            ..
        }
    ));

    // a draft that is not stale is held to the version its caller names all the same
    let fresh = drafted(&conn, id, "commits", Some(2), "fresh\n", 170);
    let stale = publish(&conn, id, fresh, over(Some(3)), &who("owner"), &all(), 180)
        .unwrap()
        .unwrap_err();
    assert!(matches!(
        stale,
        Refused::Stale {
            published: Some(2),
            ..
        }
    ));
    assert!(
        publish(&conn, id, fresh, over(Some(2)), &who("owner"), &all(), 180)
            .unwrap()
            .is_ok()
    );

    // where nothing is published, there is nothing to publish over
    let new = made(
        &conn,
        &instruction(Scope::Everywhere, "reviews", "x\n"),
        200,
    );
    let stale = publish(&conn, new, 1, over(Some(1)), &who("owner"), &all(), 210)
        .unwrap()
        .unwrap_err();
    assert_eq!(
        stale,
        Refused::Stale {
            published: None,
            message: "version 1 was to be published over version 1, and nothing is published now"
                .into(),
        }
    );
    assert!(
        for_machine(&conn, &[])
            .unwrap()
            .iter()
            .all(|i| i.name != "reviews")
    );
}

#[test]
fn a_rejected_draft_stays_in_the_history() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    let draft = drafted(&conn, id, "commits", Some(1), "all caps\n", 120);
    let written = reject(&conn, id, draft, &who("owner"), &all(), 130)
        .unwrap()
        .unwrap();
    assert_eq!(written.version.state, State::Rejected);
    assert_eq!(
        (
            written.version.decided_at,
            written.version.decided_by.as_ref()
        ),
        (Some(130), Some(&who("owner")))
    );
    assert_eq!(
        (written.entry.drafts.len(), written.entry.updated_at),
        (0, 130)
    );
    assert_eq!(states(&conn, id), [State::Published, State::Rejected]);
    // its files are still read, and the machines have what they had
    assert_eq!(text_of(&conn, id, Some(draft)), "all caps\n");
    assert_eq!(for_machine(&conn, &[]).unwrap()[0].version, 1);
}

#[test]
fn only_a_draft_is_published_or_rejected() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    let second = drafted(&conn, id, "commits", Some(1), "two\n", 120);
    published_as(&conn, id, second, 130);
    let turned_down = drafted(&conn, id, "commits", Some(2), "three\n", 140);
    reject(&conn, id, turned_down, &who("owner"), &all(), 150)
        .unwrap()
        .unwrap();
    for (number, state) in [(1, "replaced"), (2, "published"), (3, "rejected")] {
        for named in [None, Some(2)] {
            let refused = publish(&conn, id, number, over(named), &who("owner"), &all(), 160)
                .unwrap()
                .unwrap_err();
            assert_eq!(
                refused,
                Refused::Conflict(format!(
                    "version {number} is {state}: only a draft is published"
                ))
            );
        }
        let refused = reject(&conn, id, number, &who("owner"), &all(), 160)
            .unwrap()
            .unwrap_err();
        assert_eq!(
            refused,
            Refused::Conflict(format!(
                "version {number} is {state}: only a draft is rejected"
            ))
        );
    }
    assert_eq!(
        states(&conn, id),
        [State::Replaced, State::Published, State::Rejected]
    );
    // nor a version or an entry there is none of
    let missing = |refused: Refused| assert!(matches!(refused, Refused::Missing(_)), "{refused:?}");
    missing(
        publish(&conn, id, 9, over(None), &who("owner"), &all(), 170)
            .unwrap()
            .unwrap_err(),
    );
    missing(
        reject(&conn, id, 9, &who("owner"), &all(), 170)
            .unwrap()
            .unwrap_err(),
    );
    missing(
        publish(&conn, 99, 1, over(None), &who("owner"), &all(), 170)
            .unwrap()
            .unwrap_err(),
    );
    missing(
        reject(&conn, 99, 1, &who("owner"), &all(), 170)
            .unwrap()
            .unwrap_err(),
    );
    assert_eq!(entry(&conn, id).updated_at, 150);
}

#[test]
fn an_earlier_version_is_restored_as_a_new_draft_on_the_published_one() {
    let conn = db();
    let id = made(&conn, &skill(Scope::Everywhere, "release"), 100);
    published_as(&conn, id, 1, 110);
    let draft = Draft {
        base: Some(1),
        files: vec![File::text(SKILL_FILE, SKILL)],
        note: "without the script".into(),
        origin: panel(),
    };
    super::draft(&conn, id, &draft, &Bounds::HUB, &all(), 120)
        .unwrap()
        .unwrap();
    published_as(&conn, id, 2, 130);
    let turned_down = Draft {
        base: Some(2),
        files: vec![File::text(SKILL_FILE, &SKILL.replace("Tag.", "Tag twice."))],
        note: String::new(),
        origin: panel(),
    };
    super::draft(&conn, id, &turned_down, &Bounds::HUB, &all(), 140)
        .unwrap()
        .unwrap();
    reject(&conn, id, 3, &who("owner"), &all(), 150)
        .unwrap()
        .unwrap();

    // the replaced one, with its two files, on what is published now
    let by = who("Laptop");
    let written = restore(&conn, id, &restoring(1, &by), &Bounds::HUB, &all(), 160)
        .unwrap()
        .unwrap();
    let version = &written.version;
    assert_eq!(
        (version.version, version.state, version.base),
        (4, State::Draft, Some(2))
    );
    assert_eq!(version.note, "restored from version 1");
    assert_eq!((&version.origin, version.files), (&by, 2));
    let old = view(&conn, id, Some(1), &all()).unwrap().unwrap();
    let new = view(&conn, id, Some(4), &all()).unwrap().unwrap();
    assert_eq!(old.files, new.files);
    assert!(new.files[1].executable);
    // the version it came from is as it was, and so is what the machines have
    assert_eq!(
        states(&conn, id),
        [
            State::Replaced,
            State::Published,
            State::Rejected,
            State::Draft
        ]
    );
    assert_eq!(for_machine(&conn, &[]).unwrap()[0].version, 2);
    // it is published as any draft
    published_as(&conn, id, 4, 170);
    assert_eq!(for_machine(&conn, &[]).unwrap()[0].files.len(), 2);

    // a rejected draft, a draft and the published version are restored too
    for (number, at) in [(3, 180), (4, 190), (5, 200)] {
        let written = restore(&conn, id, &restoring(number, &by), &Bounds::HUB, &all(), at)
            .unwrap()
            .unwrap();
        assert_eq!(written.version.base, Some(4), "{number}");
        assert_eq!(written.version.state, State::Draft);
    }
    let missing = restore(&conn, id, &restoring(42, &by), &Bounds::HUB, &all(), 210)
        .unwrap()
        .unwrap_err();
    assert_eq!(missing, Refused::Missing("no such version".into()));
    let missing = restore(&conn, 42, &restoring(1, &by), &Bounds::HUB, &all(), 210)
        .unwrap()
        .unwrap_err();
    assert_eq!(missing, Refused::Missing("no such entry".into()));
}

#[test]
fn a_removed_entry_keeps_its_history_and_no_machine_is_to_have_it() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    drafted(&conn, id, "commits", Some(1), "two\n", 120);
    assert_eq!(for_machine(&conn, &[]).unwrap().len(), 1);

    let removed = remove(&conn, id, &who("owner"), &all(), 130)
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            removed.removed_at,
            removed.removed_by.as_ref(),
            removed.updated_at
        ),
        (Some(130), Some(&who("owner")), 130)
    );
    assert!(for_machine(&conn, &[]).unwrap().is_empty());
    // with what was published when it went; the list has it while a draft waits on it
    let listed = list(&conn, true, &all()).unwrap();
    assert_eq!(listed, std::slice::from_ref(&removed));
    assert_eq!(list(&conn, false, &all()).unwrap(), listed);
    assert_eq!(removed.published.as_ref().map(|p| p.version), Some(1));
    assert_eq!(removed.drafts.len(), 1);
    // its history is all there
    assert_eq!(states(&conn, id), [State::Published, State::Draft]);
    assert_eq!(text_of(&conn, id, Some(1)), "one\n");
    // and, once nothing waits, only on request
    reject(&conn, id, 2, &who("owner"), &all(), 135)
        .unwrap()
        .unwrap();
    assert!(list(&conn, false, &all()).unwrap().is_empty());
    assert_eq!(list(&conn, true, &all()).unwrap().len(), 1);

    let twice = remove(&conn, id, &who("owner"), &all(), 140)
        .unwrap()
        .unwrap_err();
    assert_eq!(
        twice,
        Refused::Conflict("`commits` is removed already".into())
    );
    let missing = remove(&conn, 99, &who("owner"), &all(), 140)
        .unwrap()
        .unwrap_err();
    assert_eq!(missing, Refused::Missing("no such entry".into()));
}

#[test]
fn an_entry_made_again_goes_on_with_its_history_and_publishing_brings_it_back() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::workspace("acme"), "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    remove(&conn, id, &who("owner"), &all(), 120)
        .unwrap()
        .unwrap();

    let again = instruction(Scope::workspace("acme"), "commits", "one, again\n");
    let written = create(&conn, &again, &Bounds::HUB, &all(), 130)
        .unwrap()
        .unwrap();
    // the same entry: its second version, made from what was published when it went
    assert_eq!(written.entry.id, id);
    assert_eq!(
        (
            written.version.version,
            written.version.state,
            written.version.base
        ),
        (2, State::Draft, Some(1))
    );
    assert_eq!(written.entry.created_at, 100);
    // a draft alone brings nothing back: the list has the entry, as removed
    assert_eq!(written.entry.removed_at, Some(120));
    assert!(for_machine(&conn, &["acme".into()]).unwrap().is_empty());
    let listed = list(&conn, false, &all()).unwrap();
    assert_eq!(listed, std::slice::from_ref(&written.entry));

    let back = published_as(&conn, id, 2, 140);
    assert_eq!(
        (back.entry.removed_at, back.entry.removed_by.as_ref()),
        (None, None)
    );
    assert_eq!(states(&conn, id), [State::Replaced, State::Published]);
    let installed = for_machine(&conn, &["acme".into()]).unwrap();
    assert_eq!(installed.len(), 1);
    assert_eq!(
        installed[0].files,
        [Kept::of(File::text("commits.md", "one, again\n"))]
    );
    assert_eq!(list(&conn, false, &all()).unwrap().len(), 1);

    // a removed entry that was never published comes back the same way, made from nothing
    let never = made(
        &conn,
        &instruction(Scope::Everywhere, "reviews", "x\n"),
        200,
    );
    remove(&conn, never, &who("owner"), &all(), 210)
        .unwrap()
        .unwrap();
    let again = instruction(Scope::Everywhere, "reviews", "y\n");
    let written = create(&conn, &again, &Bounds::HUB, &all(), 220)
        .unwrap()
        .unwrap();
    assert_eq!((written.entry.id, written.version.version), (never, 2));
    assert_eq!(written.version.base, None);
    let back = published_as(&conn, never, 2, 230);
    assert_eq!(back.entry.removed_at, None);
    assert_eq!(for_machine(&conn, &[]).unwrap().len(), 1);
}

#[test]
fn a_machine_is_to_have_what_is_published_for_everywhere_and_for_its_workspaces() {
    let conn = db();
    let everywhere = made(&conn, &skill(Scope::Everywhere, "release"), 100);
    let acme = made(
        &conn,
        &instruction(Scope::workspace("acme"), "commits", "Acme's.\n"),
        100,
    );
    let personal = made(
        &conn,
        &instruction(Scope::workspace("personal"), "commits", "Mine.\n"),
        100,
    );
    let waiting = made(
        &conn,
        &instruction(Scope::Everywhere, "reviews", "Soon.\n"),
        100,
    );
    let gone = made(
        &conn,
        &instruction(Scope::Everywhere, "old", "Once.\n"),
        100,
    );
    for id in [everywhere, acme, personal, gone] {
        published_as(&conn, id, 1, 110);
    }
    remove(&conn, gone, &who("owner"), &all(), 120)
        .unwrap()
        .unwrap();
    // a draft on a published entry is not what a machine gets
    drafted(&conn, acme, "commits", Some(1), "Acme's, next.\n", 130);
    let _ = waiting;

    let has = |workspaces: &[&str]| -> Vec<(Kind, Scope, String, u32)> {
        let workspaces: Vec<String> = workspaces.iter().map(|ws| (*ws).to_owned()).collect();
        for_machine(&conn, &workspaces)
            .unwrap()
            .into_iter()
            .map(|i| (i.kind, i.scope, i.name, i.version))
            .collect()
    };
    let commits = |ws: &str| {
        (
            Kind::Instruction,
            Scope::workspace(ws),
            "commits".to_owned(),
            1,
        )
    };
    let release = (Kind::Skill, Scope::Everywhere, "release".to_owned(), 1);
    assert_eq!(has(&[]), std::slice::from_ref(&release));
    assert_eq!(has(&["acme"]), [commits("acme"), release.clone()]);
    assert_eq!(
        has(&["personal", "elsewhere"]),
        [commits("personal"), release.clone()]
    );
    assert_eq!(
        has(&["personal", "acme"]),
        [commits("acme"), commits("personal"), release]
    );

    // with its files as they were written: bytes, and what may run
    let installed = for_machine(&conn, &["acme".into()]).unwrap();
    assert_eq!(
        installed[0].files,
        [Kept::of(File::text("commits.md", "Acme's.\n"))]
    );
    let files = &installed[1].files;
    assert_eq!(
        files
            .iter()
            .map(|f| (f.path.as_str(), f.executable))
            .collect::<Vec<_>>(),
        [("SKILL.md", false), ("scripts/tag.sh", true)]
    );
    assert_eq!(files[1].content, b"#!/bin/sh\ngit tag \"$1\"\n");
}

#[test]
fn the_list_has_each_entry_s_published_version_its_drafts_and_its_size() {
    let conn = db();
    let release = made(&conn, &skill(Scope::Everywhere, "release"), 100);
    let commits = made(
        &conn,
        &instruction(
            Scope::workspace("acme"),
            "commits",
            "Subject line.\n\nBody.\n",
        ),
        101,
    );
    let reviews = made(
        &conn,
        &instruction(Scope::Everywhere, "reviews", "Soon.\n"),
        102,
    );
    let old = made(
        &conn,
        &instruction(Scope::workspace("personal"), "old", "Once.\n"),
        103,
    );
    publish(&conn, release, 1, over(None), &who("Phone"), &all(), 110)
        .unwrap()
        .unwrap();
    published_as(&conn, commits, 1, 111);
    published_as(&conn, old, 1, 112);
    drafted(&conn, commits, "commits", Some(1), "Longer.\n", 120);
    drafted(&conn, commits, "commits", Some(1), "Longer still.\n", 121);
    remove(&conn, old, &who("owner"), &all(), 130)
        .unwrap()
        .unwrap();

    let listed = list(&conn, false, &all()).unwrap();
    // instructions before skills, for everywhere before a workspace's, then by name
    assert_eq!(
        listed.iter().map(|e| e.id).collect::<Vec<_>>(),
        [reviews, commits, release]
    );
    let (reviews, commits, release) = (&listed[0], &listed[1], &listed[2]);
    assert_eq!(
        (reviews.published.as_ref(), reviews.drafts.len()),
        (None, 1)
    );

    let published = commits.published.as_ref().unwrap();
    assert_eq!(
        (
            published.version,
            published.decided_at,
            published.decided_by.as_ref()
        ),
        (1, Some(111), Some(&who("owner")))
    );
    // the size of what is published, not of the drafts that wait
    assert_eq!(
        (published.bytes, published.lines, published.files),
        (21, 3, 1)
    );
    assert_eq!((commits.drafts.len(), commits.updated_at), (2, 121));

    let published = release.published.as_ref().unwrap();
    assert_eq!(published.decided_by.as_ref(), Some(&who("Phone")));
    let skill = SKILL.len() as u64;
    // every file counts for the bytes; the lines are those of `SKILL.md`
    assert_eq!(
        (published.bytes, published.lines, published.files),
        (skill + 23, 8, 2)
    );
    assert_eq!((release.drafts.len(), release.updated_at), (0, 110));

    // the removed one only on request
    let with_removed = list(&conn, true, &all()).unwrap();
    assert_eq!(with_removed.len(), 4);
    let removed: Vec<&Entry> = with_removed
        .iter()
        .filter(|e| e.removed_at.is_some())
        .collect();
    assert_eq!(removed.len(), 1);
    assert_eq!((removed[0].id, removed[0].name.as_str()), (old, "old"));
}

#[test]
fn an_entry_in_full_has_its_versions_and_the_files_of_one() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    // never published: the newest draft's files
    drafted(&conn, id, "commits", None, "two\n", 110);
    let unpublished = view(&conn, id, None, &all()).unwrap().unwrap();
    assert_eq!(
        (unpublished.shown, unpublished.files[0].content.as_str()),
        (2, "two\n")
    );

    published_as(&conn, id, 1, 120);
    drafted(&conn, id, "commits", Some(1), "three\n", 130);
    // published: its files by default, whatever waits
    let shown = view(&conn, id, None, &all()).unwrap().unwrap();
    assert_eq!(shown.shown, 1);
    assert_eq!(
        shown.files,
        [FileBody {
            path: "commits.md".into(),
            content: "one\n".into(),
            encoding: Encoding::Text,
            executable: false,
            digest: Some(digest(b"one\n")),
        }]
    );
    assert_eq!(shown.entry, entry(&conn, id));
    // the versions newest first, with no content among them
    assert_eq!(
        shown.versions.iter().map(|v| v.version).collect::<Vec<_>>(),
        [3, 2, 1]
    );
    assert!(!json!(shown.versions).to_string().contains("content"));
    // one version asked for by its number
    let third = view(&conn, id, Some(3), &all()).unwrap().unwrap();
    assert_eq!(
        (third.shown, third.files[0].content.as_str()),
        (3, "three\n")
    );
    assert_eq!(third.versions, shown.versions);

    let missing = view(&conn, id, Some(4), &all()).unwrap().unwrap_err();
    assert_eq!(missing, Refused::Missing("no such version".into()));
    let missing = view(&conn, 99, None, &all()).unwrap().unwrap_err();
    assert_eq!(missing, Refused::Missing("no such entry".into()));

    // every draft rejected and nothing published: the newest version there is
    let turned_down = made(
        &conn,
        &instruction(Scope::Everywhere, "reviews", "x\n"),
        200,
    );
    reject(&conn, turned_down, 1, &who("owner"), &all(), 210)
        .unwrap()
        .unwrap();
    assert_eq!(
        view(&conn, turned_down, None, &all())
            .unwrap()
            .unwrap()
            .shown,
        1
    );
}

#[test]
fn an_entry_out_of_sight_is_not_there() {
    let conn = db();
    let everywhere = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "All.\n"),
        100,
    );
    let acme = made(
        &conn,
        &instruction(Scope::workspace("acme"), "commits", "Acme's.\n"),
        100,
    );
    let personal = made(
        &conn,
        &instruction(Scope::workspace("personal"), "commits", "Mine.\n"),
        100,
    );
    for id in [everywhere, acme, personal] {
        published_as(&conn, id, 1, 110);
    }
    let sight = held(&["acme"]);
    let ids = |sight: &Sight| -> Vec<i64> {
        list(&conn, true, sight)
            .unwrap()
            .iter()
            .map(|e| e.id)
            .collect()
    };
    assert_eq!(ids(&all()), [everywhere, acme, personal]);
    // its workspace's only: what is for everywhere is the whole hub's
    assert_eq!(ids(&sight), [acme]);
    assert!(ids(&held(&[])).is_empty());
    assert!(view(&conn, acme, None, &sight).unwrap().is_ok());

    let draft = Draft {
        base: Some(1),
        files: vec![File::text("commits.md", "Changed.\n")],
        note: String::new(),
        origin: panel(),
    };
    let none = Refused::Missing("no such entry".into());
    for id in [everywhere, personal, 99] {
        // exactly what an id the store has nothing of is answered
        assert_eq!(view(&conn, id, None, &sight).unwrap().unwrap_err(), none);
        assert_eq!(view(&conn, id, Some(1), &sight).unwrap().unwrap_err(), none);
        assert_eq!(
            super::draft(&conn, id, &draft, &Bounds::HUB, &sight, 120)
                .unwrap()
                .unwrap_err(),
            none
        );
        assert_eq!(
            restore(
                &conn,
                id,
                &restoring(1, &panel()),
                &Bounds::HUB,
                &sight,
                120
            )
            .unwrap()
            .unwrap_err(),
            none
        );
        assert_eq!(
            publish(&conn, id, 1, over(None), &who("held"), &sight, 120)
                .unwrap()
                .unwrap_err(),
            none
        );
        assert_eq!(
            reject(&conn, id, 1, &who("held"), &sight, 120)
                .unwrap()
                .unwrap_err(),
            none
        );
        assert_eq!(
            remove(&conn, id, &who("held"), &sight, 120)
                .unwrap()
                .unwrap_err(),
            none
        );
    }
    // nor does it make an entry where it does not see
    for scope in [
        Scope::Everywhere,
        Scope::workspace("personal"),
        Scope::workspace("ghost"),
    ] {
        let refused = create(
            &conn,
            &instruction(scope, "reviews", "x\n"),
            &Bounds::HUB,
            &sight,
            130,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(refused, Refused::Missing("no such workspace".into()));
    }
    // nothing of all that happened
    for id in [everywhere, personal] {
        let entry = entry(&conn, id);
        assert_eq!(
            (entry.drafts.len(), entry.removed_at, entry.updated_at),
            (0, None, 110)
        );
    }
    assert_eq!(list(&conn, true, &all()).unwrap().len(), 3);

    // in its own workspace it does all of it
    assert!(
        super::draft(&conn, acme, &draft, &Bounds::HUB, &sight, 140)
            .unwrap()
            .is_ok()
    );
    assert!(
        publish(&conn, acme, 2, over(None), &who("held"), &sight, 150)
            .unwrap()
            .is_ok()
    );
    assert!(
        restore(
            &conn,
            acme,
            &restoring(1, &panel()),
            &Bounds::HUB,
            &sight,
            160
        )
        .unwrap()
        .is_ok()
    );
    assert!(
        reject(&conn, acme, 3, &who("held"), &sight, 170)
            .unwrap()
            .is_ok()
    );
    assert!(
        remove(&conn, acme, &who("held"), &sight, 180)
            .unwrap()
            .is_ok()
    );
    let made = create(
        &conn,
        &instruction(Scope::workspace("acme"), "reviews", "x\n"),
        &Bounds::HUB,
        &sight,
        190,
    );
    assert!(made.unwrap().is_ok());
}

#[test]
fn what_breaks_a_rule_is_refused_and_nothing_is_written() {
    let conn = db();
    let invalid = |refused: Refused, why: &str| {
        assert!(
            matches!(&refused, Refused::Invalid(message) if message.contains(why)),
            "{refused:?}"
        );
    };
    let mut new = instruction(Scope::Everywhere, "Commits", "x\n");
    invalid(
        create(&conn, &new, &Bounds::HUB, &all(), 100)
            .unwrap()
            .unwrap_err(),
        "is no name",
    );
    new.name = "synced".into();
    invalid(
        create(&conn, &new, &Bounds::HUB, &all(), 100)
            .unwrap()
            .unwrap_err(),
        "is taken",
    );
    new.name = "commits".into();
    // the file is still the one of the first name
    invalid(
        create(&conn, &new, &Bounds::HUB, &all(), 100)
            .unwrap()
            .unwrap_err(),
        "`commits.md`, not",
    );
    new.files = vec![File::text("commits.md", "x\n")];
    new.scope = Scope::workspace("");
    invalid(
        create(&conn, &new, &Bounds::HUB, &all(), 100)
            .unwrap()
            .unwrap_err(),
        "a workspace is named",
    );
    new.scope = Scope::Everywhere;
    new.note = "two\nlines".into();
    invalid(
        create(&conn, &new, &Bounds::HUB, &all(), 100)
            .unwrap()
            .unwrap_err(),
        "one line",
    );
    // a refused first draft leaves no entry behind
    assert!(list(&conn, true, &all()).unwrap().is_empty());
    for table in [
        "harness_entries",
        "harness_versions",
        "harness_contents",
        "harness_files",
        "harness_log",
    ] {
        let n: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "{table}");
    }

    new.note = "  fits  ".into();
    let written = create(&conn, &new, &Bounds::HUB, &all(), 100)
        .unwrap()
        .unwrap();
    assert_eq!(written.version.note, "fits");
    let id = written.entry.id;
    for (files, why) in [
        (
            vec![File::text("other.md", "x\n")],
            "`commits.md`, not `other.md`",
        ),
        (
            vec![File::text(
                "commits.md",
                "---\npaths:\n  glob: src\n---\nx\n",
            )],
            "a list or one string, not a table",
        ),
        (Vec::new(), "at least one file"),
    ] {
        let draft = Draft {
            base: None,
            files,
            note: String::new(),
            origin: panel(),
        };
        invalid(
            super::draft(&conn, id, &draft, &Bounds::HUB, &all(), 110)
                .unwrap()
                .unwrap_err(),
            why,
        );
    }
    let entry = entry(&conn, id);
    assert_eq!((entry.drafts.len(), entry.updated_at), (1, 100));
}

#[test]
fn a_write_says_what_is_accepted_and_still_worth_a_word() {
    let conn = db();
    let mut new = skill(Scope::Everywhere, "release");
    new.files[0] = File::text(SKILL_FILE, "# Release\n\nNo frontmatter.\n");
    let written = create(&conn, &new, &Bounds::HUB, &all(), 100)
        .unwrap()
        .unwrap();
    assert_eq!(written.warnings.len(), 1, "{:?}", written.warnings);
    assert!(written.warnings[0].contains("no `description:`"));
    // said again when it is published, and when it is restored
    let id = written.entry.id;
    assert_eq!(published_as(&conn, id, 1, 110).warnings, written.warnings);
    let restored = restore(
        &conn,
        id,
        &restoring(1, &panel()),
        &Bounds::HUB,
        &all(),
        120,
    )
    .unwrap()
    .unwrap();
    assert_eq!(restored.warnings, written.warnings);
    // a rejection has nothing to say of the files
    assert!(
        reject(&conn, id, 2, &who("owner"), &all(), 130)
            .unwrap()
            .unwrap()
            .warnings
            .is_empty()
    );
    let draft = Draft {
        base: Some(1),
        files: vec![File::text(SKILL_FILE, SKILL)],
        note: String::new(),
        origin: panel(),
    };
    assert!(
        super::draft(&conn, id, &draft, &Bounds::HUB, &all(), 140)
            .unwrap()
            .unwrap()
            .warnings
            .is_empty()
    );
}

#[test]
fn a_file_is_carried_as_text_where_it_is_utf8_and_as_base64_where_not() {
    let text = FileBody::of(Kept::of(File {
        path: "scripts/tag.sh".into(),
        content: "#!/bin/sh\necho ✓\n".as_bytes().to_vec(),
        executable: true,
    }));
    assert_eq!(
        json!(text),
        json!({
            "path": "scripts/tag.sh",
            "content": "#!/bin/sh\necho ✓\n",
            "encoding": "text",
            "executable": true,
            "digest": digest("#!/bin/sh\necho ✓\n".as_bytes()),
        })
    );
    let bytes = vec![0x89, b'P', b'N', b'G', 0xff, 0x00];
    let binary = FileBody::of(Kept::of(File {
        path: "logo.png".into(),
        content: bytes.clone(),
        executable: false,
    }));
    assert_eq!(
        json!(binary),
        json!({
            "path": "logo.png",
            "content": "iVBOR/8A",
            "encoding": "base64",
            "executable": false,
            "digest": digest(&bytes),
        })
    );
    // both read back to the bytes they were
    assert_eq!(binary.file().unwrap().content, bytes);
    assert_eq!(
        text.clone().file().unwrap().content,
        "#!/bin/sh\necho ✓\n".as_bytes()
    );
    assert!(text.file().unwrap().executable);

    // a request may leave out what it does not need, and carry back a digest that is not read
    let back: FileBody = serde_json::from_value(
        json!({ "path": "commits.md", "content": "x\n", "digest": "of something else" }),
    )
    .unwrap();
    assert_eq!(back.file().unwrap(), File::text("commits.md", "x\n"));
    let short: FileBody =
        serde_json::from_value(json!({ "path": "commits.md", "content": "x\n" })).unwrap();
    assert_eq!(short.file().unwrap(), File::text("commits.md", "x\n"));
    let said: FileBody = serde_json::from_value(
        json!({ "path": "logo.png", "content": "not base64!", "encoding": "base64" }),
    )
    .unwrap();
    assert_eq!(
        said.file().unwrap_err(),
        "\"logo.png\": its content is not base64"
    );
    let unknown = serde_json::from_value::<FileBody>(
        json!({ "path": "a.md", "content": "x", "mode": "755" }),
    );
    assert!(unknown.is_err());

    // through the store and back: the bytes, and the bit that lets it run
    let conn = db();
    let mut new = skill(Scope::Everywhere, "release");
    new.files.push(File {
        path: "logo.png".into(),
        content: bytes.clone(),
        executable: false,
    });
    let id = made(&conn, &new, 100);
    let view = view(&conn, id, None, &all()).unwrap().unwrap();
    let kept: Vec<(&str, Encoding, bool)> = view
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.encoding, f.executable))
        .collect();
    assert_eq!(
        kept,
        [
            ("SKILL.md", Encoding::Text, false),
            ("logo.png", Encoding::Base64, false),
            ("scripts/tag.sh", Encoding::Text, true),
        ]
    );
    assert_eq!(view.files[1].clone().file().unwrap().content, bytes);
}

/// A draft of the instruction `name` with `text`, made from nothing by
/// the token `Phone`.
fn change(name: &str, text: &str) -> Draft {
    Draft {
        base: None,
        files: vec![File::text(&format!("{name}.md"), text)],
        note: String::new(),
        origin: panel(),
    }
}

#[test]
fn a_content_is_kept_once_however_many_versions_name_it() {
    let conn = db();
    let template = "x".repeat(90_000);
    let mut new = skill(Scope::Everywhere, "release");
    new.files.push(File::text("template.md", &template));
    let id = made(&conn, &new, 100);
    assert_eq!(
        (
            rows(&conn, "harness_files"),
            rows(&conn, "harness_contents")
        ),
        (3, 3)
    );
    // a version holds every file: a line changed in one is one content more
    for (n, at) in [(2, 110), (3, 120), (4, 130)] {
        let mut files = new.files.clone();
        files[0] = File::text(SKILL_FILE, &format!("{SKILL}{n}. More.\n"));
        let draft = Draft {
            files,
            ..change("release", "")
        };
        super::draft(&conn, id, &draft, &Bounds::HUB, &all(), at)
            .unwrap()
            .unwrap();
    }
    assert_eq!(
        (
            rows(&conn, "harness_files"),
            rows(&conn, "harness_contents")
        ),
        (12, 6)
    );
    let kept: i64 = conn
        .query_row(
            "SELECT sum(length(content)) FROM harness_contents",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(kept < 100_000, "{kept}");
    // a version's size is that of all its files all the same
    let fourth = view(&conn, id, Some(4), &all()).unwrap().unwrap();
    assert!(fourth.versions[0].bytes > 90_000);

    // the same contents in another entry, and in a restored version: nothing more is kept
    let mut other = skill(Scope::workspace("acme"), "release");
    other.files.push(File::text("copy.md", &template));
    made(&conn, &other, 140);
    restore(
        &conn,
        id,
        &restoring(1, &panel()),
        &Bounds::HUB,
        &all(),
        150,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        (
            rows(&conn, "harness_files"),
            rows(&conn, "harness_contents")
        ),
        (18, 6)
    );
    let named: i64 = conn
        .query_row(
            "SELECT count(DISTINCT digest) FROM harness_files",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(named, 6);

    // a file is answered with the digest it is kept under, and a machine is given it too
    assert_eq!(fourth.files.len(), 3);
    for file in &fourth.files {
        let content = file.clone().file().unwrap().content;
        assert_eq!(file.digest, Some(digest(&content)), "{}", file.path);
    }
    published_as(&conn, id, 4, 160);
    let installed = for_machine(&conn, &[]).unwrap();
    let files = &installed[0].files;
    assert_eq!(
        files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        ["SKILL.md", "scripts/tag.sh", "template.md"]
    );
    for file in files {
        assert_eq!(file.digest, digest(&file.content), "{}", file.path);
    }
    assert_eq!(files[2].digest, digest(template.as_bytes()));
    assert_eq!(files[2].content.len(), 90_000);
}

#[test]
fn an_entry_keeps_so_many_drafts_waiting_and_no_more() {
    let conn = db();
    let bounds = Bounds {
        drafts: 3,
        ..Bounds::HUB
    };
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    let add = |at: i64| super::draft(&conn, id, &change("commits", "x\n"), &bounds, &all(), at);
    let again = |at: i64| restore(&conn, id, &restoring(1, &panel()), &bounds, &all(), at);
    assert!(add(110).unwrap().is_ok());
    assert!(add(120).unwrap().is_ok());
    let full = Refused::Conflict(
        "`commits` has 3 drafts waiting, and an entry keeps no more: \
        some have to be published, rejected or withdrawn first"
            .into(),
    );
    assert_eq!(add(130).unwrap().unwrap_err(), full);
    // an earlier version restored counts like any draft
    assert_eq!(again(130).unwrap().unwrap_err(), full);
    assert_eq!(entry(&conn, id).drafts.len(), 3);
    assert_eq!(rows(&conn, "harness_versions"), 3);
    assert_eq!(entry(&conn, id).updated_at, 120);

    // another entry has a count of its own
    let other = made(
        &conn,
        &instruction(Scope::Everywhere, "reviews", "x\n"),
        140,
    );
    let draft = change("reviews", "y\n");
    assert!(
        super::draft(&conn, other, &draft, &bounds, &all(), 141)
            .unwrap()
            .is_ok()
    );

    // a draft decided makes room, whichever way: rejected, withdrawn, published
    reject(&conn, id, 3, &who("owner"), &all(), 150)
        .unwrap()
        .unwrap();
    assert!(again(160).unwrap().is_ok());
    assert_eq!(add(161).unwrap().unwrap_err(), full);
    withdraw(&conn, id, 4, &panel(), &all(), 170)
        .unwrap()
        .unwrap();
    assert!(add(180).unwrap().is_ok());
    assert_eq!(add(181).unwrap().unwrap_err(), full);
    published_as(&conn, id, 1, 190);
    assert!(add(200).unwrap().is_ok());
    assert_eq!(add(201).unwrap().unwrap_err(), full);

    assert_eq!(
        (
            Bounds::HUB.drafts,
            Bounds::HUB.unpublished,
            Bounds::HUB.waiting_bytes
        ),
        (20, 100, 64 * 1024 * 1024)
    );
}

#[test]
fn the_hub_keeps_so_many_entries_never_published_and_no_more() {
    let conn = db();
    let bounds = Bounds {
        unpublished: 2,
        ..Bounds::HUB
    };
    let new = |name: &str, at: i64| {
        let new = instruction(Scope::Everywhere, name, "x\n");
        create(&conn, &new, &bounds, &all(), at).unwrap()
    };
    let first = new("first", 100).unwrap().entry.id;
    let second = new("second", 101).unwrap().entry.id;
    let full = Refused::Conflict(
        "2 instructions and skills wait that were never published, and the hub keeps \
        no more of them: some have to be published or removed first"
            .into(),
    );
    assert_eq!(new("third", 110).unwrap_err(), full);
    assert_eq!(rows(&conn, "harness_entries"), 2);
    // a held token's count with everyone's: the bound is the hub's
    let acme = instruction(Scope::workspace("acme"), "third", "x\n");
    let held = create(&conn, &acme, &bounds, &held(&["acme"]), 111);
    assert_eq!(held.unwrap().unwrap_err(), full);

    // one published makes room, and stays out of the count when a later version replaces it
    published_as(&conn, first, 1, 120);
    let draft = drafted(&conn, first, "first", Some(1), "y\n", 121);
    published_as(&conn, first, draft, 122);
    assert!(new("third", 130).is_ok());
    assert_eq!(new("fourth", 131).unwrap_err(), full);
    // one removed makes room
    remove(&conn, second, &who("owner"), &all(), 140)
        .unwrap()
        .unwrap();
    assert!(new("fourth", 150).is_ok());
    assert_eq!(new("fifth", 151).unwrap_err(), full);
    // a removed entry made again is no new one
    let again = new("second", 160).unwrap();
    assert_eq!((again.entry.id, again.version.version), (second, 2));
    assert_eq!(rows(&conn, "harness_entries"), 4);
}

#[test]
fn the_drafts_that_wait_hold_so_many_bytes_in_the_whole_hub_and_no_more() {
    let conn = db();
    let bounds = Bounds {
        waiting_bytes: 100,
        ..Bounds::HUB
    };
    // NOTE: another text each time: one that several drafts hold counts once
    let text = |bytes: usize, at: i64| {
        let letter = char::from(b'a' + u8::try_from(at % 26).unwrap());
        letter.to_string().repeat(bytes - 1) + "\n"
    };
    let new = |scope: Scope, name: &str, bytes: usize, at: i64| {
        let new = instruction(scope, name, &text(bytes, at));
        create(&conn, &new, &bounds, &all(), at).unwrap()
    };
    let add = |id: i64, name: &str, bytes: usize, at: i64| {
        super::draft(
            &conn,
            id,
            &change(name, &text(bytes, at)),
            &bounds,
            &all(),
            at,
        )
        .unwrap()
    };
    let commits = new(Scope::Everywhere, "commits", 40, 100).unwrap().entry.id;
    let reviews = new(Scope::workspace("acme"), "reviews", 40, 101)
        .unwrap()
        .entry
        .id;

    // 80 bytes wait: 21 more are too many, on whichever entry and by whichever write
    let full = Refused::Conflict(
        "with this one, the drafts that wait in the hub would hold more than the \
        100 bytes it keeps: some have to be published, rejected or withdrawn first"
            .into(),
    );
    assert_eq!(add(commits, "commits", 21, 110).unwrap_err(), full);
    assert_eq!(add(reviews, "reviews", 21, 110).unwrap_err(), full);
    assert_eq!(new(Scope::Everywhere, "more", 21, 110).unwrap_err(), full);
    let again = restore(
        &conn,
        commits,
        &restoring(1, &panel()),
        &bounds,
        &all(),
        110,
    );
    assert_eq!(again.unwrap().unwrap_err(), full);
    // the refused new entry left nothing behind
    assert_eq!(
        (
            rows(&conn, "harness_entries"),
            rows(&conn, "harness_versions")
        ),
        (2, 2)
    );

    // up to the bound it goes
    assert!(add(commits, "commits", 20, 120).is_ok());
    assert!(add(commits, "commits", 1, 121).is_err());
    // what is published waits no more, nor what is rejected or withdrawn
    published_as(&conn, reviews, 1, 130);
    assert!(add(reviews, "reviews", 40, 131).is_ok());
    assert!(add(reviews, "reviews", 1, 132).is_err());
    reject(&conn, commits, 1, &who("owner"), &all(), 140)
        .unwrap()
        .unwrap();
    withdraw(&conn, commits, 2, &panel(), &all(), 141)
        .unwrap()
        .unwrap();
    assert!(add(commits, "commits", 60, 150).is_ok());
    assert!(add(commits, "commits", 1, 151).is_err());
}

#[test]
fn a_draft_made_before_its_entry_was_removed_is_published_only_to_bring_it_back() {
    const DAY: i64 = 86_400_000;
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    let before = drafted(&conn, id, "commits", Some(1), "two\n", 120);
    let also = drafted(&conn, id, "commits", Some(1), "two, otherwise\n", 121);
    let removed_at = 3 * DAY + 5;
    remove(&conn, id, &who("owner"), &all(), removed_at)
        .unwrap()
        .unwrap();

    // the removal was decided after the draft was made: a publish does not undo it by the way
    let refused = publish(
        &conn,
        id,
        before,
        over(None),
        &who("Laptop"),
        &all(),
        removed_at + 10,
    );
    assert_eq!(
        refused.unwrap().unwrap_err(),
        Refused::Removed {
            removed_at,
            message: "`commits` was removed on 1970-01-04, after version 2 was made: \
                publish it with `back` to bring the entry back"
                .into(),
        }
    );
    // `over` names a version, and says nothing of the removal
    let refused = publish(
        &conn,
        id,
        before,
        over(Some(1)),
        &who("Laptop"),
        &all(),
        removed_at + 10,
    );
    assert!(matches!(
        refused.unwrap().unwrap_err(),
        Refused::Removed { .. }
    ));
    assert_eq!(entry(&conn, id).removed_at, Some(removed_at));
    assert_eq!(entry(&conn, id).updated_at, removed_at);
    assert!(for_machine(&conn, &[]).unwrap().is_empty());
    // the list has a removed entry while a draft waits on it, without being asked
    let listed = list(&conn, false, &all()).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].removed_at, listed[0].drafts.len()),
        (Some(removed_at), 2)
    );

    // said so, it is published, and the entry is there again
    let back = Publish {
        over: None,
        back: true,
    };
    let written = publish(
        &conn,
        id,
        before,
        back,
        &who("Laptop"),
        &all(),
        removed_at + 20,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        (written.entry.removed_at, written.entry.removed_by.as_ref()),
        (None, None)
    );
    assert_eq!(for_machine(&conn, &[]).unwrap()[0].version, before);

    // removed once more: a draft made after the removal says by itself that the entry is to be back
    let removed_at = removed_at + 30;
    remove(&conn, id, &who("owner"), &all(), removed_at)
        .unwrap()
        .unwrap();
    let same_moment = drafted(&conn, id, "commits", Some(before), "at once\n", removed_at);
    let after = drafted(
        &conn,
        id,
        "commits",
        Some(before),
        "three\n",
        removed_at + 1,
    );
    for waited in [also, same_moment] {
        let refused = publish(
            &conn,
            id,
            waited,
            over(Some(before)),
            &who("owner"),
            &all(),
            removed_at + 10,
        );
        assert!(
            matches!(refused.unwrap().unwrap_err(), Refused::Removed { removed_at: at, .. } if at == removed_at),
            "{waited}"
        );
    }
    let written = published_as(&conn, id, after, removed_at + 20);
    assert_eq!(written.entry.removed_at, None);
    assert_eq!(for_machine(&conn, &[]).unwrap()[0].version, after);
    // on an entry that is there, `back` changes nothing
    let both = Publish {
        over: Some(after),
        back: true,
    };
    let written = publish(
        &conn,
        id,
        also,
        both,
        &who("owner"),
        &all(),
        removed_at + 30,
    );
    assert!(written.unwrap().is_ok());
}

#[test]
fn an_entry_s_log_says_what_happened_to_it_when_and_by_whom() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    let second = drafted(&conn, id, "commits", Some(1), "two\n", 120);
    let third = drafted(&conn, id, "commits", Some(1), "three\n", 121);
    published_as(&conn, id, second, 130);
    // the third was made from the first, and is published over the second
    publish(&conn, id, third, over(Some(2)), &who("Laptop"), &all(), 140)
        .unwrap()
        .unwrap();
    restore(
        &conn,
        id,
        &restoring(1, &who("Laptop")),
        &Bounds::HUB,
        &all(),
        150,
    )
    .unwrap()
    .unwrap();
    reject(&conn, id, 4, &who("owner"), &all(), 160)
        .unwrap()
        .unwrap();
    let draft = Draft {
        base: Some(3),
        ..change("commits", "five\n")
    };
    super::draft(&conn, id, &draft, &Bounds::HUB, &all(), 170)
        .unwrap()
        .unwrap();
    withdraw(&conn, id, 5, &panel(), &all(), 180)
        .unwrap()
        .unwrap();
    let sixth = drafted(&conn, id, "commits", Some(3), "six\n", 190);
    remove(&conn, id, &who("owner"), &all(), 200)
        .unwrap()
        .unwrap();
    // refused: no line
    assert!(
        publish(&conn, id, sixth, over(None), &who("owner"), &all(), 205)
            .unwrap()
            .is_err()
    );
    // made from the third and published over it, as its publisher says: not over another
    let back = Publish {
        over: Some(3),
        back: true,
    };
    publish(&conn, id, sixth, back, &who("owner"), &all(), 210)
        .unwrap()
        .unwrap();

    let session = Origin::new(OriginKind::Session, "5f1c2a90");
    let view = view(&conn, id, None, &all()).unwrap().unwrap();
    assert_eq!(
        view.log,
        [
            Event {
                replaced: Some(3),
                back: true,
                ..Event::new(What::Published, Some(6), &who("owner"), 210)
            },
            Event::new(What::Removed, None, &who("owner"), 200),
            Event::new(What::Draft, Some(6), &session, 190),
            Event::new(What::Withdrawn, Some(5), &panel(), 180),
            Event::new(What::Draft, Some(5), &panel(), 170),
            Event::new(What::Rejected, Some(4), &who("owner"), 160),
            Event {
                from: Some(1),
                ..Event::new(What::Restored, Some(4), &who("Laptop"), 150)
            },
            Event {
                replaced: Some(2),
                over: true,
                ..Event::new(What::Published, Some(3), &who("Laptop"), 140)
            },
            Event {
                replaced: Some(1),
                ..Event::new(What::Published, Some(2), &who("owner"), 130)
            },
            Event::new(What::Draft, Some(3), &session, 121),
            Event::new(What::Draft, Some(2), &session, 120),
            Event::new(What::Published, Some(1), &who("owner"), 110),
            Event::new(What::Made, Some(1), &panel(), 100),
        ]
    );
    // the entry's state tells of no removal any more: its log does
    assert_eq!(view.entry.removed_at, None);
    assert_eq!(
        json!(view.log[0]),
        json!({
            "at": 210, "what": "published", "version": 6, "from": null, "replaced": 3,
            "over": false, "back": true, "found": null,
            "by": { "kind": "panel", "detail": "owner", "token": 1 },
        })
    );
    for what in What::ALL {
        assert_eq!(What::parse(what.name()), Some(what));
        assert_eq!(json!(what), json!(what.name()));
    }

    // an entry made again after its removal has a draft more, and was made once
    remove(&conn, id, &who("owner"), &all(), 220)
        .unwrap()
        .unwrap();
    let again = instruction(Scope::Everywhere, "commits", "seven\n");
    create(&conn, &again, &Bounds::HUB, &all(), 230)
        .unwrap()
        .unwrap();
    let log = super::view(&conn, id, None, &all()).unwrap().unwrap().log;
    assert_eq!(log[0], Event::new(What::Draft, Some(7), &panel(), 230));
    assert_eq!(log.len(), 15);

    // of a long history, the newest lines
    let long = made(
        &conn,
        &instruction(Scope::Everywhere, "reviews", "x\n"),
        300,
    );
    for n in 0..600 {
        conn.execute(
            "INSERT INTO harness_log (entry, at, what, version, by_kind)
                VALUES (?1, ?2, 'draft', 1, 'panel')",
            params![long, 1000 + n],
        )
        .unwrap();
    }
    let log = super::view(&conn, long, None, &all()).unwrap().unwrap().log;
    assert_eq!(log.len(), MAX_LOG);
    assert_eq!((log[0].at, log[MAX_LOG - 1].at), (1599, 1100));
    assert_eq!(rows(&conn, "harness_log"), 15 + 601);
}

#[test]
fn who_made_and_decided_is_kept_as_the_token_s_id_beside_its_label() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    let second = drafted(&conn, id, "commits", Some(1), "two\n", 120);
    reject(&conn, id, second, &who("Laptop"), &all(), 130)
        .unwrap()
        .unwrap();
    let hub = Origin::panel(None, "the hub's token");
    remove(&conn, id, &hub, &all(), 140).unwrap().unwrap();

    let ids: (Option<i64>, Option<i64>, Option<i64>, Option<i64>) = conn
        .query_row(
            "SELECT
                (SELECT origin_token FROM harness_versions WHERE entry = ?1 AND version = 1),
                (SELECT decided_by_id FROM harness_versions WHERE entry = ?1 AND version = 1),
                (SELECT decided_by_id FROM harness_versions WHERE entry = ?1 AND version = 2),
                (SELECT removed_by_id FROM harness_entries WHERE id = ?1)",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    assert_eq!(ids, (Some(3), Some(1), Some(4), None));
    let logged: Vec<(String, Option<i64>)> = conn
        .prepare("SELECT by_detail, by_token FROM harness_log WHERE entry = ?1 ORDER BY id")
        .unwrap()
        .query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        logged,
        [
            ("Phone".to_owned(), Some(3)),
            ("owner".to_owned(), Some(1)),
            ("5f1c2a90".to_owned(), None),
            ("Laptop".to_owned(), Some(4)),
            ("the hub's token".to_owned(), None),
        ]
    );

    // with their labels, as a caller that may read the devices is answered
    let session = Origin::new(OriginKind::Session, "5f1c2a90");
    let mut view = view(&conn, id, None, &all()).unwrap().unwrap();
    assert_eq!(view.entry.removed_by, Some(hub));
    let (rejected, first) = (&view.versions[0], &view.versions[1]);
    assert_eq!(
        (&first.origin, first.decided_by.as_ref()),
        (&panel(), Some(&who("owner")))
    );
    assert_eq!(
        (&rejected.origin, rejected.decided_by.as_ref()),
        (&session, Some(&who("Laptop")))
    );

    // and without: every id, no label; a session's id stays
    view.hide_labels();
    let token = |token: Option<i64>| Origin {
        kind: OriginKind::Panel,
        detail: None,
        token,
    };
    assert_eq!(view.entry.removed_by, Some(token(None)));
    let published = view.entry.published.as_ref().unwrap();
    assert_eq!(
        (&published.origin, published.decided_by.as_ref()),
        (&token(Some(3)), Some(&token(Some(1))))
    );
    let (rejected, first) = (&view.versions[0], &view.versions[1]);
    assert_eq!(first, published);
    assert_eq!(
        (&rejected.origin, rejected.decided_by.as_ref()),
        (&session, Some(&token(Some(4))))
    );
    assert_eq!(
        view.log.iter().map(|e| e.by.clone()).collect::<Vec<_>>(),
        [
            token(None),
            token(Some(4)),
            session.clone(),
            token(Some(1)),
            token(Some(3))
        ]
    );
    let answered = json!(view).to_string();
    for label in ["Phone", "Laptop", "owner", "the hub's token"] {
        assert!(!answered.contains(label), "{label}");
    }
    assert!(answered.contains("5f1c2a90"));

    // a write's answer and the list's entries the same, the drafts that wait among them
    let draft = change("commits", "three\n");
    let mut written = super::draft(&conn, id, &draft, &Bounds::HUB, &all(), 150)
        .unwrap()
        .unwrap();
    assert_eq!(written.entry.drafts[0].origin, panel());
    written.hide_labels();
    assert_eq!(written.version.origin, token(Some(3)));
    assert_eq!(written.entry.drafts[0].origin, token(Some(3)));
    assert_eq!(written.entry.removed_by, Some(token(None)));
    let mut listed = list(&conn, false, &all()).unwrap();
    listed.iter_mut().for_each(Entry::hide_labels);
    assert_eq!(listed, [written.entry]);
}

#[test]
fn an_entry_carries_the_drafts_that_wait_on_it() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::workspace("acme"), "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    let second = drafted(&conn, id, "commits", Some(1), "two\n", 120);
    let third = drafted(&conn, id, "commits", Some(1), "three, longer\n", 130);
    let turned_down = drafted(&conn, id, "commits", Some(1), "no\n", 140);
    reject(&conn, id, turned_down, &who("owner"), &all(), 150)
        .unwrap()
        .unwrap();
    made(
        &conn,
        &instruction(Scope::Everywhere, "reviews", "x\n"),
        160,
    );

    let listed = list(&conn, false, &all()).unwrap();
    let (reviews, commits) = (&listed[0], &listed[1]);
    assert_eq!(
        (reviews.name.as_str(), commits.name.as_str()),
        ("reviews", "commits")
    );
    // the newest first, each as the entry's history has it, with no file
    let view = view(&conn, id, None, &all()).unwrap().unwrap();
    assert_eq!(
        commits.drafts,
        [view.versions[1].clone(), view.versions[2].clone()]
    );
    assert_eq!(
        commits
            .drafts
            .iter()
            .map(|d| (d.version, d.state, d.base, d.bytes, d.files, d.created_at))
            .collect::<Vec<_>>(),
        [
            (third, State::Draft, Some(1), 14, 1, 130),
            (second, State::Draft, Some(1), 4, 1, 120)
        ]
    );
    assert_eq!(
        commits.drafts[0].origin,
        Origin::new(OriginKind::Session, "5f1c2a90")
    );
    assert_eq!(commits.drafts[0].note, "to \"three, longer\\n\"");
    assert!(!json!(listed).to_string().contains("content"));
    assert_eq!(
        reviews
            .drafts
            .iter()
            .map(|d| (d.version, d.base))
            .collect::<Vec<_>>(),
        [(1, None)]
    );
    assert_eq!(view.entry.drafts, commits.drafts);

    // a token held to a workspace is answered the drafts of its entries
    let acme = list(&conn, false, &held(&["acme"])).unwrap();
    assert_eq!(acme, std::slice::from_ref(commits));
    assert!(list(&conn, false, &held(&["personal"])).unwrap().is_empty());

    // a draft decided waits no more
    let written = published_as(&conn, id, second, 170);
    assert_eq!(
        written
            .entry
            .drafts
            .iter()
            .map(|d| d.version)
            .collect::<Vec<_>>(),
        [third]
    );
}

#[test]
fn a_draft_is_withdrawn_only_by_whoever_made_it() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    let add = |origin: &Origin, at: i64| {
        let draft = Draft {
            base: Some(1),
            origin: origin.clone(),
            ..change("commits", "tow\n")
        };
        let written = super::draft(&conn, id, &draft, &Bounds::HUB, &all(), at);
        written.unwrap().unwrap().version.version
    };
    let hub = Origin::panel(None, "the hub's token");
    let session = Origin::new(OriginKind::Session, "5f1c2a90");
    let another = |number: u32| {
        Refused::Conflict(format!(
            "version {number} of `commits` is another's draft: only whoever made a draft \
            withdraws it, and who may publish rejects it"
        ))
    };

    // another token, the hub's own, a session called as the token is: not theirs to take back
    let typo = add(&panel(), 120);
    for other in [
        who("Laptop"),
        who("owner"),
        hub.clone(),
        Origin::new(OriginKind::Session, "Phone"),
    ] {
        let refused = withdraw(&conn, id, typo, &other, &all(), 130);
        assert_eq!(refused.unwrap().unwrap_err(), another(typo), "{other:?}");
    }
    assert_eq!(states(&conn, id), [State::Published, State::Draft]);
    assert_eq!(entry(&conn, id).updated_at, 120);

    // the token that made it, whatever it is called by now
    let renamed = Origin::panel(Some(3), "Phone, renamed");
    let written = withdraw(&conn, id, typo, &renamed, &all(), 140)
        .unwrap()
        .unwrap();
    let version = &written.version;
    assert_eq!(
        (
            version.state,
            version.decided_at,
            version.decided_by.as_ref()
        ),
        (State::Withdrawn, Some(140), Some(&renamed))
    );
    assert!(written.entry.drafts.is_empty() && written.warnings.is_empty());
    assert_eq!(written.entry.updated_at, 140);
    // it stays in the history with its files, and is no draft any more
    assert_eq!(text_of(&conn, id, Some(typo)), "tow\n");
    assert_eq!(states(&conn, id), [State::Published, State::Withdrawn]);
    assert_eq!(for_machine(&conn, &[]).unwrap()[0].version, 1);
    let no_draft = |deed: &str| {
        Refused::Conflict(format!(
            "version {typo} is withdrawn: only a draft is {deed}"
        ))
    };
    assert_eq!(
        withdraw(&conn, id, typo, &panel(), &all(), 150)
            .unwrap()
            .unwrap_err(),
        no_draft("withdrawn")
    );
    assert_eq!(
        publish(&conn, id, typo, over(None), &who("owner"), &all(), 150)
            .unwrap()
            .unwrap_err(),
        no_draft("published")
    );
    assert_eq!(
        reject(&conn, id, typo, &who("owner"), &all(), 150)
            .unwrap()
            .unwrap_err(),
        no_draft("rejected")
    );
    assert_eq!(
        withdraw(&conn, id, 1, &panel(), &all(), 150)
            .unwrap()
            .unwrap_err(),
        Refused::Conflict("version 1 is published: only a draft is withdrawn".into())
    );

    // a session's draft is that session's, the hub's own token's its own
    let theirs = add(&session, 160);
    let refused = withdraw(&conn, id, theirs, &panel(), &all(), 170);
    assert_eq!(refused.unwrap().unwrap_err(), another(theirs));
    let elsewhere = Origin::new(OriginKind::Session, "77aa0b1c");
    let refused = withdraw(&conn, id, theirs, &elsewhere, &all(), 170);
    assert_eq!(refused.unwrap().unwrap_err(), another(theirs));
    assert!(
        withdraw(&conn, id, theirs, &session, &all(), 170)
            .unwrap()
            .is_ok()
    );
    let own = add(&hub, 180);
    let refused = withdraw(&conn, id, own, &who("owner"), &all(), 190);
    assert_eq!(refused.unwrap().unwrap_err(), another(own));
    assert!(withdraw(&conn, id, own, &hub, &all(), 190).unwrap().is_ok());

    // neither a version nor an entry there is none of, nor an entry out of sight
    let waiting = add(&panel(), 200);
    let missing = |number: u32, id: i64, sight: &Sight| {
        withdraw(&conn, id, number, &panel(), sight, 210)
            .unwrap()
            .unwrap_err()
    };
    assert_eq!(
        missing(42, id, &all()),
        Refused::Missing("no such version".into())
    );
    let none = Refused::Missing("no such entry".into());
    assert_eq!(missing(waiting, 99, &all()), none);
    assert_eq!(missing(waiting, id, &held(&["acme"])), none);
    assert_eq!(entry(&conn, id).drafts.len(), 1);
}

#[test]
fn a_row_this_version_does_not_know_is_left_out_and_fails_nothing() {
    let conn = db();
    let known = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    published_as(&conn, known, 1, 110);
    let second = drafted(&conn, known, "commits", Some(1), "two\n", 120);
    let third = drafted(&conn, known, "commits", Some(1), "three\n", 121);
    // as a later version of the hub may have written them, before it was rolled back
    conn.execute_batch(
        "INSERT INTO harness_entries (id, kind, scope, workspace, name, created_at, updated_at)
            VALUES (901, 'agent', 'everywhere', '', 'reviewer', 1, 1),
                (902, 'skill', 'project', 'acme/shop', 'deploy', 1, 1),
                (903, 'instruction', 'everywhere', '', 'by-a-plugin', 1, 1),
                (904, 'instruction', 'everywhere', '', 'removed-by-a-plugin', 1, 1);
        UPDATE harness_entries SET removed_at = 2, removed_by_kind = 'plugin' WHERE id = 904;
        INSERT INTO harness_versions (entry, version, state, origin, bytes, lines, created_at)
            VALUES (901, 1, 'published', 'panel', 2, 1, 1),
                (902, 1, 'published', 'panel', 2, 1, 1),
                (903, 1, 'published', 'plugin', 2, 1, 1),
                (904, 1, 'published', 'panel', 2, 1, 1);
        INSERT INTO harness_contents (digest, content) VALUES ('d1', x'780a');
        INSERT INTO harness_files (entry, version, path, digest)
            VALUES (901, 1, 'reviewer.md', 'd1'), (902, 1, 'SKILL.md', 'd1'),
                (903, 1, 'by-a-plugin.md', 'd1'), (904, 1, 'removed-by-a-plugin.md', 'd1');",
    )
    .unwrap();
    conn.execute(
        "UPDATE harness_versions SET state = 'archived' WHERE entry = ?1 AND version = ?2",
        params![known, second],
    )
    .unwrap();
    conn.execute(
        "UPDATE harness_versions SET origin = 'plugin' WHERE entry = ?1 AND version = ?2",
        params![known, third],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO harness_log (entry, at, what, by_kind)
            VALUES (?1, 130, 'archived', 'panel'), (?1, 131, 'draft', 'plugin')",
        [known],
    )
    .unwrap();

    // the list has what this version reads, and fails for none of the rest
    let listed = list(&conn, true, &all()).unwrap();
    assert_eq!(listed.iter().map(|e| e.id).collect::<Vec<_>>(), [known]);
    assert!(listed[0].drafts.is_empty());
    assert_eq!(listed[0].published.as_ref().map(|p| p.version), Some(1));
    assert_eq!(list(&conn, false, &all()).unwrap(), listed);
    let seen = view(&conn, known, None, &all()).unwrap().unwrap();
    assert_eq!(
        seen.versions.iter().map(|v| v.version).collect::<Vec<_>>(),
        [1]
    );
    assert_eq!(
        seen.log.iter().map(|e| (e.at, e.what)).collect::<Vec<_>>(),
        [
            (121, What::Draft),
            (120, What::Draft),
            (110, What::Published),
            (100, What::Made)
        ]
    );
    // what is left out is not there when asked for by its number or id
    for number in [second, third] {
        assert_eq!(
            view(&conn, known, Some(number), &all())
                .unwrap()
                .unwrap_err(),
            Refused::Missing("no such version".into())
        );
        let refused = publish(&conn, known, number, over(None), &who("owner"), &all(), 140);
        assert_eq!(
            refused.unwrap().unwrap_err(),
            Refused::Missing("no such version".into())
        );
    }
    for id in [901, 902, 903, 904] {
        assert_eq!(
            view(&conn, id, None, &all()).unwrap().unwrap_err(),
            Refused::Missing("no such entry".into()),
            "{id}"
        );
    }

    // a machine is to have what is published and can be placed, whoever made it
    let installed = for_machine(&conn, &["acme".into()]).unwrap();
    assert_eq!(
        installed
            .iter()
            .map(|i| (i.name.as_str(), i.version))
            .collect::<Vec<_>>(),
        [("by-a-plugin", 1), ("commits", 1)]
    );
    assert_eq!(installed[0].files[0].content, b"x\n");

    // and the writes go on: the next version is numbered after all there are
    let fourth = drafted(&conn, known, "commits", Some(1), "four\n", 150);
    assert_eq!(fourth, 4);
    published_as(&conn, known, fourth, 160);
    assert_eq!(for_machine(&conn, &[]).unwrap()[1].version, 4);
}

#[test]
fn the_database_itself_refuses_a_second_published_version_of_an_entry() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    let second = drafted(&conn, id, "commits", Some(1), "two\n", 120);
    let twice = conn
        .execute(
            "UPDATE harness_versions SET state = 'published' WHERE entry = ?1 AND version = ?2",
            params![id, second],
        )
        .unwrap_err();
    assert!(
        twice.to_string().contains("UNIQUE constraint failed"),
        "{twice}"
    );
    let inserted = conn
        .execute(
            "INSERT INTO harness_versions (entry, version, state, origin, bytes, lines, created_at)
                VALUES (?1, 9, 'published', 'panel', 0, 0, 1)",
            [id],
        )
        .unwrap_err();
    assert!(
        inserted.to_string().contains("UNIQUE constraint failed"),
        "{inserted}"
    );
    assert_eq!(states(&conn, id), [State::Published, State::Draft]);

    // of any other state an entry has as many as it likes, and another entry its own published one
    let replaced = conn.execute(
        "INSERT INTO harness_versions (entry, version, state, origin, bytes, lines, created_at)
            VALUES (?1, 8, 'replaced', 'panel', 0, 0, 1), (?1, 9, 'replaced', 'panel', 0, 0, 1)",
        [id],
    );
    assert_eq!(replaced.unwrap(), 2);
    let other = made(
        &conn,
        &instruction(Scope::Everywhere, "reviews", "x\n"),
        130,
    );
    published_as(&conn, other, 1, 140);
    assert_eq!(for_machine(&conn, &[]).unwrap().len(), 2);
}

#[test]
fn files_that_the_rules_of_today_refuse_are_neither_published_nor_restored() {
    let conn = db();
    let id = made(
        &conn,
        &instruction(Scope::Everywhere, "commits", "one\n"),
        100,
    );
    published_as(&conn, id, 1, 110);
    let second = drafted(&conn, id, "commits", Some(1), "two\n", 120);
    // as the rules of an earlier day may have let them in
    conn.execute(
        "UPDATE harness_files SET path = 'COMMITS.MD' WHERE entry = ?1",
        [id],
    )
    .unwrap();
    let invalid = Refused::Invalid(
        "an instruction's file is named after it: `commits.md`, not `COMMITS.MD`".into(),
    );
    let refused = publish(&conn, id, second, over(None), &who("owner"), &all(), 130);
    assert_eq!(refused.unwrap().unwrap_err(), invalid);
    for number in [1, second] {
        let refused = restore(
            &conn,
            id,
            &restoring(number, &panel()),
            &Bounds::HUB,
            &all(),
            130,
        );
        assert_eq!(refused.unwrap().unwrap_err(), invalid, "{number}");
    }
    // nothing of it happened
    assert_eq!(states(&conn, id), [State::Published, State::Draft]);
    assert_eq!(entry(&conn, id).updated_at, 120);
    assert_eq!(rows(&conn, "harness_log"), 3);
    assert_eq!(for_machine(&conn, &[]).unwrap()[0].version, 1);

    // a skill whose `name:` is no longer its entry's
    let renamed = made(&conn, &skill(Scope::Everywhere, "release"), 200);
    conn.execute(
        "UPDATE harness_entries SET name = 'deploy' WHERE id = ?1",
        [renamed],
    )
    .unwrap();
    let why = "`name:` in `SKILL.md` is \"release\", and the entry is `deploy`";
    let refused = publish(&conn, renamed, 1, over(None), &who("owner"), &all(), 210);
    assert_eq!(refused.unwrap().unwrap_err(), Refused::Invalid(why.into()));
    let refused = restore(
        &conn,
        renamed,
        &restoring(1, &panel()),
        &Bounds::HUB,
        &all(),
        210,
    );
    assert_eq!(refused.unwrap().unwrap_err(), Refused::Invalid(why.into()));
}

#[test]
fn an_entry_s_page_says_of_the_shown_version_what_a_write_of_it_would() {
    let conn = db();
    let new = instruction(Scope::Everywhere, "commits", "Keep it short.\n");
    let id = create(&conn, &new, &Bounds::HUB, &all(), 100)
        .unwrap()
        .unwrap()
        .entry
        .id;
    published_as(&conn, id, 1, 110);
    let hidden = change("commits", "Keep it short\u{200b}.\n");
    let drafted = super::draft(&conn, id, &hidden, &Bounds::HUB, &all(), 120)
        .unwrap()
        .unwrap();
    assert_eq!(drafted.warnings.len(), 1, "{:?}", drafted.warnings);

    // whoever decides on the draft reads the warning before they do
    let page = |number| view(&conn, id, number, &all()).unwrap().unwrap();
    assert_eq!(page(Some(2)).warnings, drafted.warnings);
    // and nothing of a version that has none: the published one is shown
    assert_eq!(page(None).shown, 1);
    assert_eq!(page(None).warnings, Vec::<String>::new());

    // a version the rules of today would refuse says so, and is still read
    conn.execute(
        "UPDATE harness_files SET path = 'other.md' WHERE entry = ?1 AND version = 1",
        [id],
    )
    .unwrap();
    let old = page(Some(1));
    assert_eq!(old.files.len(), 1);
    assert_eq!(
        old.warnings,
        [
            "the rules of today refuse this version: an instruction's file is named after it: \
        `commits.md`, not `other.md`"
        ]
    );
}

#[test]
fn a_text_with_characters_a_reader_does_not_see_is_said_at_every_write_and_such_a_note_refused() {
    let conn = db();
    let new = instruction(Scope::Everywhere, "commits", "Keep it short\u{200b}.\n");
    let written = create(&conn, &new, &Bounds::HUB, &all(), 100)
        .unwrap()
        .unwrap();
    assert_eq!(written.warnings.len(), 1, "{:?}", written.warnings);
    assert!(
        written.warnings[0].starts_with(
            "`commits.md` holds 1 character a reader does not see, the first on line 1 (U+200B)"
        ),
        "{:?}",
        written.warnings
    );
    // said again when it is published, and when it is restored
    let id = written.entry.id;
    assert_eq!(published_as(&conn, id, 1, 110).warnings, written.warnings);
    let from = Restore {
        note: Some("  as it was at first ".into()),
        ..restoring(1, &panel())
    };
    let restored = restore(&conn, id, &from, &Bounds::HUB, &all(), 120)
        .unwrap()
        .unwrap();
    assert_eq!(restored.warnings, written.warnings);
    // a restore's note is its caller's, when it has one
    assert_eq!(restored.version.note, "as it was at first");

    // a note is read by whoever decides: nothing in it they do not see
    let hidden = |refused: Refused, code: &str| {
        assert!(
            matches!(&refused, Refused::Invalid(why)
                if why.contains("a character a reader does not see") && why.contains(code)),
            "{refused:?}"
        );
    };
    let draft = Draft {
        note: "a right\u{202e}tfel note".into(),
        ..change("commits", "Keep it short.\n")
    };
    hidden(
        super::draft(&conn, id, &draft, &Bounds::HUB, &all(), 130)
            .unwrap()
            .unwrap_err(),
        "U+202E",
    );
    let from = Restore {
        note: Some("back\u{200d}".into()),
        ..restoring(1, &panel())
    };
    hidden(
        restore(&conn, id, &from, &Bounds::HUB, &all(), 130)
            .unwrap()
            .unwrap_err(),
        "U+200D",
    );
    let mut new = instruction(Scope::Everywhere, "reviews", "x\n");
    new.note = "\u{e0041}tagged".into();
    hidden(
        create(&conn, &new, &Bounds::HUB, &all(), 130)
            .unwrap()
            .unwrap_err(),
        "U+E0041",
    );
    assert_eq!(entry(&conn, id).drafts.len(), 1);
    assert_eq!(rows(&conn, "harness_entries"), 1);
}

/// The `applies` the store keeps of a version, as it stands there.
fn kept(conn: &Connection, id: i64, version: u32) -> Option<String> {
    conn.query_row(
        "SELECT applies FROM harness_versions WHERE entry = ?1 AND version = ?2",
        params![id, version],
        |row| row.get(0),
    )
    .unwrap()
}

fn to_paths(globs: &[&str]) -> Applies {
    Applies::Paths {
        globs: globs.iter().map(|glob| (*glob).to_owned()).collect(),
    }
}

#[test]
fn a_version_keeps_when_claude_code_has_it_as_its_main_file_says_when_it_is_written() {
    let conn = db();
    let scoped = "---\npaths:\n  - \"storefront/**\"\n---\n\nA test sits beside its code.\n";
    let storefront = to_paths(&["storefront/**"]);
    // a first version
    let new = instruction(Scope::workspace("acme"), "tests", scoped);
    let written = create(&conn, &new, &Bounds::HUB, &all(), 100)
        .unwrap()
        .unwrap();
    let id = written.entry.id;
    assert_eq!(written.version.applies, storefront);
    assert_eq!(written.entry.drafts[0].applies, storefront);
    assert_eq!(
        kept(&conn, id, 1).as_deref(),
        Some(r#"{"when":"paths","globs":["storefront/**"]}"#)
    );
    let written = published_as(&conn, id, 1, 110);
    assert_eq!(written.version.applies, storefront);

    // a draft: what its own text says, whatever is published
    let everywhere = drafted(&conn, id, "tests", Some(1), "A test sits beside.\n", 120);
    let both = "---\npaths: \"storefront/**/*.{ts,svelte}, billing/**\"\n---\n\nBeside.\n";
    let both = drafted(&conn, id, "tests", Some(1), both, 130);
    let empty = Draft {
        base: Some(1),
        files: vec![File::text("tests.md", "---\npaths: []\n---\n\nBeside.\n")],
        note: String::new(),
        origin: panel(),
    };
    let written = draft(&conn, id, &empty, &Bounds::HUB, &all(), 140)
        .unwrap()
        .unwrap();
    assert_eq!(written.warnings.len(), 1, "{:?}", written.warnings);
    assert_eq!(written.version.applies, Applies::Unread);
    assert_eq!(
        kept(&conn, id, everywhere).as_deref(),
        Some(r#"{"when":"always"}"#)
    );
    assert_eq!(
        kept(&conn, id, written.version.version).as_deref(),
        Some(r#"{"when":"unread"}"#)
    );
    // a restore takes a version's files, and with them when they apply
    let written = restore(
        &conn,
        id,
        &restoring(1, &who("Laptop")),
        &Bounds::HUB,
        &all(),
        150,
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        (written.version.version, &written.version.applies),
        (5, &storefront)
    );

    // the list: the published version and each draft that waits
    let two = to_paths(&["storefront/**/*.{ts,svelte}", "billing/**"]);
    let listed = entry(&conn, id);
    assert_eq!(listed.published.as_ref().unwrap().applies, storefront);
    let waiting: Vec<_> = listed
        .drafts
        .iter()
        .map(|d| (d.version, &d.applies))
        .collect();
    assert_eq!(
        waiting,
        [
            (5, &storefront),
            (4, &Applies::Unread),
            (both, &two),
            (everywhere, &Applies::Always)
        ]
    );
    // the entry's page: every version, as JSON too
    let page = view(&conn, id, Some(both), &all()).unwrap().unwrap();
    assert_eq!(page.entry, listed);
    let versions: Vec<_> = page.versions.iter().map(|v| &v.applies).collect();
    assert_eq!(
        versions,
        [
            &storefront,
            &Applies::Unread,
            &two,
            &Applies::Always,
            &storefront
        ]
    );
    let page = json!(page);
    assert_eq!(
        page["versions"][2]["applies"],
        json!({ "when": "paths", "globs": ["storefront/**/*.{ts,svelte}", "billing/**"] })
    );
    assert_eq!(page["versions"][3]["applies"], json!({ "when": "always" }));
    assert_eq!(
        page["entry"]["published"]["applies"],
        json!({ "when": "paths", "globs": ["storefront/**"] })
    );
    assert_eq!(
        page["entry"]["drafts"][1]["applies"],
        json!({ "when": "unread" })
    );

    // what is decided of a version changes nothing of it
    let written = publish(&conn, id, both, over(None), &who("owner"), &all(), 160)
        .unwrap()
        .unwrap();
    assert_eq!(written.version.applies, two);
    assert_eq!(written.entry.published.as_ref().unwrap().applies, two);
    let written = reject(&conn, id, 4, &who("owner"), &all(), 170)
        .unwrap()
        .unwrap();
    assert_eq!(written.version.applies, Applies::Unread);

    // a skill: as its `SKILL.md` says, whatever stands beside it
    let mut release = skill(Scope::workspace("acme"), "release");
    assert_eq!(
        create(&conn, &release, &Bounds::HUB, &all(), 200)
            .unwrap()
            .unwrap()
            .version
            .applies,
        Applies::Always
    );
    release.name = "storefront-release".into();
    release.files[0] = File::text(
        SKILL_FILE,
        "---\nname: storefront-release\ndescription: Cut a release.\npaths: \"storefront/**\"\n---\n",
    );
    release
        .files
        .push(File::text("notes.md", "---\npaths: \"docs/**\"\n---\n"));
    assert_eq!(
        create(&conn, &release, &Bounds::HUB, &all(), 210)
            .unwrap()
            .unwrap()
            .version
            .applies,
        storefront
    );
}

/// The columns of `harness_versions` that a database of its first release
/// has not ([`ADDED_COLUMNS`]), as far as `conn` has them.
fn added(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT name FROM pragma_table_info('harness_versions') ORDER BY cid")
        .unwrap();
    let names = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
    let names: Vec<String> = names.collect::<rusqlite::Result<_>>().unwrap();
    let late = |name: &String| ADDED_COLUMNS.iter().any(|(_, column, _)| column == name);
    assert_eq!(
        ADDED_COLUMNS.len(),
        3,
        "a column more: this test is to know it"
    );
    names.into_iter().filter(late).collect()
}

#[test]
fn an_older_database_gets_the_columns_and_its_versions_are_read_when_the_store_opens() {
    use crate::fsx::Scratch;

    let dir = Scratch::new("ccdash-harness-applies");
    let path = dir.join("t.db");
    let scoped = "---\npaths: \"storefront/**, billing/**\"\n---\n\nBeside.\n";
    let skill = "---\nname: release\ndescription: Cut a release.\npaths:\n  - \"infra/**\"\n---\n";
    {
        // the tables as their first release made them, and rows as it wrote them
        let first = SCHEMA
            .replace("    applies TEXT,\n", "")
            .replace("    found TEXT,\n", "")
            .replace("    merged TEXT,\n", "");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(&first).unwrap();
        assert_eq!(added(&old), [] as [&str; 0], "the schema it starts from");
        old.execute_batch(
            "INSERT INTO harness_entries (id, kind, scope, workspace, name, created_at, updated_at)
                VALUES (1, 'instruction', 'workspace', 'acme', 'tests', 1, 1),
                    (2, 'skill', 'everywhere', '', 'release', 1, 1),
                    (3, 'agent', 'everywhere', '', 'reviewer', 1, 1);
            INSERT INTO harness_versions (entry, version, state, origin, bytes, lines, created_at)
                VALUES (1, 1, 'replaced', 'panel', 2, 1, 1), (1, 2, 'published', 'panel', 2, 1, 1),
                    (1, 3, 'draft', 'session', 2, 1, 1), (2, 1, 'published', 'panel', 2, 1, 1),
                    (3, 1, 'published', 'panel', 2, 1, 1);",
        )
        .unwrap();
        for (digest, content) in [
            ("d1", "Beside.\n"),
            ("d2", scoped),
            ("d3", "---\npaths:\n---\n\nBeside.\n"),
            ("d4", skill),
        ] {
            old.execute(
                "INSERT INTO harness_contents (digest, content) VALUES (?1, ?2)",
                params![digest, content.as_bytes()],
            )
            .unwrap();
        }
        old.execute_batch(
            "INSERT INTO harness_files (entry, version, path, digest)
                VALUES (1, 1, 'tests.md', 'd1'), (1, 2, 'tests.md', 'd2'), (1, 3, 'tests.md', 'd3'),
                    (2, 1, 'SKILL.md', 'd4'), (2, 1, 'notes.md', 'd2'), (3, 1, 'reviewer.md', 'd2');",
        )
        .unwrap();
    }
    let both = to_paths(&["storefront/**", "billing/**"]);
    {
        let conn = crate::store::open_writer(&path).unwrap();
        assert_eq!(added(&conn), ["applies", "found", "merged"]);
        // where a version came from is kept and read in the column it got
        let from = found::FoundFrom {
            machines: vec!["desk".into()],
            scope: found::FoundScope::Workspace,
            workspace: Some("acme".into()),
            project: None,
            kind: FoundKind::Rule,
            path: ".claude/rules/tests.md".into(),
            digest: "d1".into(),
        };
        let page = |conn: &Connection| view(conn, 1, None, &all()).unwrap().unwrap();
        let came = |page: View| -> Vec<Option<found::FoundFrom>> {
            page.versions.into_iter().rev().map(|v| v.found).collect()
        };
        assert_eq!(came(page(&conn)), [None, None, None]);
        conn.execute(
            "UPDATE harness_versions SET found = ?1 WHERE entry = 1 AND version = 3",
            [serde_json::to_string(&from).unwrap()],
        )
        .unwrap();
        assert_eq!(came(page(&conn)), [None, None, Some(from)]);
    }
    let applies = |conn: &Connection, id: i64| -> Vec<Applies> {
        let page = view(conn, id, None, &all()).unwrap().unwrap();
        page.versions.into_iter().rev().map(|v| v.applies).collect()
    };
    {
        let conn = crate::store::open_writer(&path).unwrap();
        assert_eq!(
            applies(&conn, 1),
            [Applies::Always, both.clone(), Applies::Unread]
        );
        assert_eq!(applies(&conn, 2), [to_paths(&["infra/**"])]);
        let listed = list(&conn, true, &all()).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].published.as_ref().unwrap().applies, both);
        assert_eq!(listed[0].drafts[0].applies, Applies::Unread);
        // one of a kind this version does not know is left as it is, and fails nothing
        assert_eq!(kept(&conn, 3, 1), None);

        // as an older hub writes a version since, and a later one a form of its own
        conn.execute_batch(
            "UPDATE harness_versions SET applies = NULL WHERE entry = 1 AND version = 2;
            UPDATE harness_versions SET applies = '{\"when\":\"never\"}' WHERE entry = 2;",
        )
        .unwrap();
        assert_eq!(
            applies(&conn, 1),
            [Applies::Always, Applies::Unread, Applies::Unread]
        );
        assert_eq!(applies(&conn, 2), [Applies::Unread]);
    }
    // the next open reads what has none, and leaves what it does not know
    let conn = crate::store::open_writer(&path).unwrap();
    assert_eq!(applies(&conn, 1), [Applies::Always, both, Applies::Unread]);
    assert_eq!(applies(&conn, 2), [Applies::Unread]);
    assert_eq!(kept(&conn, 2, 1).as_deref(), Some(r#"{"when":"never"}"#));
    assert_eq!(fill_applies(&conn).unwrap(), 0);
}
