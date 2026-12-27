use super::*;
use crate::{
    harness::{
        Body, Draft, Edit, FoundFile, NewEntry, Origin, Proposal, Publish, Refused, Restore, Scope,
        Written, create, draft, publish, published, reject, restore, view,
    },
    visibility::Sight,
};

const RULE: &str = "# Releases\n\nAsk before one.\n\nTag it.\n\nTell the team.\n";

fn owner() -> Origin {
    Origin::panel(Some(1), "owner")
}

/// The rule `releases` of `acme`, published as version 1.
fn rule(conn: &Connection) -> i64 {
    let new = NewEntry {
        kind: Kind::Instruction,
        scope: Scope::workspace("acme"),
        name: "releases".into(),
        files: vec![File::text("releases.md", RULE)],
        note: String::new(),
        origin: owner(),
    };
    let made = create(conn, &new, &Bounds::HUB, &Sight::everything(), 1);
    let id = made.unwrap().unwrap().entry.id;
    accept(conn, id, 1, 2);
    id
}

/// Publishes a draft as the panel does for one that is not behind.
fn accept(conn: &Connection, id: i64, version: u32, now: i64) -> Written {
    let how = Publish::default();
    let made = publish(conn, id, version, how, &owner(), &Sight::everything(), now);
    made.unwrap().unwrap()
}

/// What a session proposes in the place of `old`.
fn propose(
    conn: &Connection,
    session: &str,
    old: &str,
    new: &str,
    now: i64,
) -> Result<Written, Refused> {
    let proposal = Proposal {
        kind: Kind::Instruction,
        name: "releases".into(),
        everywhere: false,
        why: format!("{new}, by {session}"),
        edits: vec![Edit {
            path: None,
            old: old.into(),
            new: new.into(),
        }],
        files: Vec::new(),
        remove: Vec::new(),
    };
    machines::propose(conn, session, "acme", &proposal, now).unwrap()
}

/// What `desk` has in the place of the version `version`.
fn changed(conn: &Connection, id: i64, version: u32, text: &str, now: i64) -> Option<Written> {
    let body = Body {
        id,
        version,
        files: vec![FoundFile::of(&File::text("releases.md", text))],
    };
    let acme = ["acme".to_owned()];
    machines::changed(conn, "desk", &acme, body, now)
        .unwrap()
        .unwrap()
}

fn text(conn: &Connection, id: i64, version: u32) -> String {
    String::from_utf8(plain(conn, id, version).unwrap()[0].content.clone()).unwrap()
}

fn stuck(conn: &Connection, id: i64) -> Vec<Behind> {
    view(conn, id, None, &Sight::everything())
        .unwrap()
        .unwrap()
        .behind
}

fn refused(conn: &Connection) -> Vec<String> {
    let (wanted, _) = machines::wanted(conn, &["acme".into()]).unwrap();
    wanted[0].refused.clone()
}

fn tree(text: &str) -> String {
    tree_of(&[File::text("releases.md", text)])
}

#[test]
fn a_publish_merges_what_others_propose_with_it() {
    let conn = crate::store::memory();
    let id = rule(&conn);
    let one = propose(&conn, "one", "Ask before one.", "Ask first.", 3).unwrap();
    let two = propose(&conn, "two", "Tag it.", "Tag and sign it.", 4).unwrap();
    let (one, two) = (one.version.version, two.version);
    assert_eq!(
        (one, two.version, two.base, two.merged),
        (2, 3, Some(1), None)
    );

    let entry = accept(&conn, id, one, 5).entry;
    let [draft] = &entry.drafts[..] else {
        panic!("{entry:?}");
    };
    assert_eq!(
        (draft.version, draft.base, draft.merged),
        (4, Some(2), Some(2))
    );
    assert_eq!(draft.origin, two.origin);
    assert_eq!((&draft.note, draft.created_at), (&two.note, two.created_at));
    let both = RULE
        .replace("Ask before one.", "Ask first.")
        .replace("Tag it.", "Tag and sign it.");
    assert_eq!(text(&conn, id, 4), both);
    assert!(stuck(&conn, id).is_empty());

    // the session goes on from there, and it is published like any other
    let more = propose(&conn, "two", "Tell the team.", "Tell acme.", 6).unwrap();
    assert_eq!((more.version.base, more.entry.drafts.len()), (Some(2), 1));
    accept(&conn, id, more.version.version, 7);
    let last = published(&conn, id).unwrap().unwrap();
    assert_eq!(
        text(&conn, id, last),
        both.replace("Tell the team.", "Tell acme.")
    );
    let numbers = view(&conn, id, None, &Sight::everything())
        .unwrap()
        .unwrap();
    let log: Vec<Option<u32>> = numbers.log.iter().map(|event| event.version).collect();
    let versions: Vec<Option<u32>> = numbers.versions.iter().map(|v| Some(v.version)).collect();
    assert!(
        log.iter().all(|v| versions.contains(v)),
        "no line of a version that went"
    );
}

#[test]
fn a_draft_that_clashes_stays_behind_and_says_where() {
    let conn = crate::store::memory();
    let id = rule(&conn);
    propose(&conn, "one", "Tag it.", "Sign it.", 3).unwrap();
    propose(&conn, "two", "Tag it.", "Push it.", 4).unwrap();
    propose(&conn, "three", "Tag it.", "Sign it.", 5).unwrap();
    let entry = accept(&conn, id, 2, 6).entry;
    assert_eq!(
        entry
            .drafts
            .iter()
            .map(|d| (d.version, d.base))
            .collect::<Vec<_>>(),
        [(4, Some(1)), (3, Some(1))]
    );
    let behind = |version, clashes: &[&str], nothing_new| Behind {
        version,
        clashes: clashes.iter().map(|path| (*path).to_owned()).collect(),
        nothing_new,
        refused: None,
    };
    assert_eq!(
        stuck(&conn, id),
        [behind(4, &[], true), behind(3, &["releases.md"], false)]
    );
    // no way around the owner's word: it is published only over the version it names
    let how = Publish::default();
    let made = publish(&conn, id, 3, how, &owner(), &Sight::everything(), 7).unwrap();
    assert!(matches!(made, Err(Refused::Stale { .. })));

    // the session proposes something else, from what its machine has by now: the one that
    // clashed is not in it, stays in the history, and the answer says so
    assert!(matches!(
        propose(&conn, "two", "Tag it.", "Push it.", 8),
        Err(Refused::Invalid(_))
    ));
    let again = propose(&conn, "two", "Tell the team.", "Tell acme.", 9).unwrap();
    assert_eq!((again.version.base, again.entry.drafts.len()), (Some(2), 2));
    assert!(
        again
            .warnings
            .iter()
            .any(|w| w.contains("your version 3") && w.contains("NOT")),
        "{:?}",
        again.warnings
    );
    let page = view(&conn, id, Some(3), &Sight::everything())
        .unwrap()
        .unwrap();
    let old = page.versions.iter().find(|v| v.version == 3).unwrap();
    assert_eq!(old.state, State::Withdrawn);
    assert!(text(&conn, id, 3).contains("Push it."));
    // of one that said nothing new there is nothing to say
    let last = propose(&conn, "three", "Tell the team.", "Tell all.", 10).unwrap();
    assert!(last.warnings.is_empty(), "{:?}", last.warnings);
}

/// What an older hub left behind is merged when the store opens, and a
/// maker's next draft takes the place of its last also then.
#[test]
fn drafts_an_older_hub_left_are_merged_at_the_next_open() {
    let conn = crate::store::memory();
    let id = rule(&conn);
    propose(&conn, "one", "Tag it.", "Sign it.", 3).unwrap();
    let two = propose(&conn, "two", "Ask before one.", "Ask first.", 4).unwrap();
    accept(&conn, id, two.version.version, 5);
    // as the older hub had it: made from version 1, with nothing kept of a merge
    let set = "UPDATE harness_versions SET base = 1, merged = NULL WHERE state = 'draft'";
    conn.execute(set, []).unwrap();
    let old = RULE.replace("Tag it.", "Sign it.");
    let write = |text: &str| {
        let digest = crate::harness::digest(text.as_bytes());
        conn.execute(
            "INSERT OR IGNORE INTO harness_contents (digest, content) VALUES (?1, ?2)",
            params![digest, text.as_bytes()],
        )
        .unwrap();
        conn.execute(
            "UPDATE harness_files SET digest = ?1 WHERE entry = ?2 AND version =
                (SELECT version FROM harness_versions WHERE entry = ?2 AND state = 'draft')",
            params![digest, id],
        )
        .unwrap();
    };
    write(&old);
    assert_eq!(catch_up_all(&conn, 6).unwrap(), 1);
    assert_eq!(catch_up_all(&conn, 7).unwrap(), 0);
    let more = propose(&conn, "one", "Tell the team.", "Tell acme.", 8).unwrap();
    assert_eq!(more.entry.drafts.len(), 1);
    let whole = text(&conn, id, more.version.version);
    for part in ["Ask first.", "Sign it.", "Tell acme."] {
        assert!(whole.contains(part), "{part} in {whole}");
    }
}

/// A line of the log that names a draft names it under its new number, and
/// a merge that a version cannot hold leaves the draft behind and says why.
#[test]
fn a_merge_keeps_the_log_whole_and_the_rules_of_a_version() {
    let conn = crate::store::memory();
    let sight = Sight::everything();
    let id = rule(&conn);
    let one = propose(&conn, "one", "Tag it.", "Sign it.", 3)
        .unwrap()
        .version
        .version;
    let from = Restore {
        version: one,
        note: None,
        origin: owner(),
    };
    restore(&conn, id, &from, &Bounds::HUB, &sight, 4)
        .unwrap()
        .unwrap();
    let two = propose(&conn, "two", "Ask before one.", "Ask first.", 5).unwrap();
    accept(&conn, id, two.version.version, 6);
    let page = view(&conn, id, None, &sight).unwrap().unwrap();
    let there: Vec<u32> = page.versions.iter().map(|v| v.version).collect();
    for event in &page.log {
        for named in [event.version, event.from].into_iter().flatten() {
            assert!(there.contains(&named), "{event:?} of {there:?}");
        }
    }

    let files = |names: &str, count: usize| -> Vec<File> {
        let main = File::text("SKILL.md", "---\nname: many\ndescription: Many.\n---\n");
        let more = (0..count).map(|n| File::text(&format!("{names}{n}.md"), "x\n"));
        std::iter::once(main).chain(more).collect()
    };
    let new = NewEntry {
        kind: Kind::Skill,
        scope: Scope::Everywhere,
        name: "many".into(),
        files: files("base", 1),
        note: String::new(),
        origin: owner(),
    };
    let made = create(&conn, &new, &Bounds::HUB, &sight, 7)
        .unwrap()
        .unwrap();
    let many = made.entry.id;
    accept(&conn, many, 1, 8);
    for names in ["ours", "theirs"] {
        let made = Draft {
            base: Some(1),
            files: files(names, 40),
            note: String::new(),
            origin: owner(),
        };
        draft(&conn, many, &made, &Bounds::HUB, &sight, 9)
            .unwrap()
            .unwrap();
    }
    accept(&conn, many, 2, 10);
    let [behind] = &stuck(&conn, many)[..] else {
        panic!("one is behind");
    };
    assert!(
        behind.clashes.is_empty() && behind.refused.is_some(),
        "{behind:?}"
    );
}

/// What waits is counted by what it takes: a text many drafts hold once.
#[test]
fn merged_drafts_do_not_fill_the_hub_with_what_was_published() {
    let conn = crate::store::memory();
    let sight = Sight::everything();
    let big = "a line of the picture's description\n".repeat(2_000);
    let files = |last: &str| {
        vec![
            File::text("SKILL.md", "---\nname: big\ndescription: Big.\n---\n"),
            File::text("last.md", last),
        ]
    };
    let new = NewEntry {
        kind: Kind::Skill,
        scope: Scope::Everywhere,
        name: "big".into(),
        files: files("one\n"),
        note: String::new(),
        origin: owner(),
    };
    let id = create(&conn, &new, &Bounds::HUB, &sight, 1)
        .unwrap()
        .unwrap()
        .entry
        .id;
    accept(&conn, id, 1, 2);
    let with = |files: Vec<File>, now| {
        let made = Draft {
            base: Some(1),
            files,
            note: String::new(),
            origin: owner(),
        };
        let made = draft(&conn, id, &made, &Bounds::HUB, &sight, now).unwrap();
        made.unwrap().version.version
    };
    for n in 0..19 {
        with(files(&format!("{n}\n")), 3);
    }
    let mut more = files("one\n");
    more.extend((0..3).map(|n| File::text(&format!("big{n}.md"), &format!("{n}\n{big}"))));
    let last = with(more, 4);
    accept(&conn, id, last, 5);
    let page = view(&conn, id, None, &sight).unwrap().unwrap();
    assert!(
        page.entry
            .drafts
            .iter()
            .all(|d| d.merged.is_some() && d.bytes > 200_000)
    );
    // 19 of 200 KB each, kept once: there is room for more
    let new = NewEntry {
        name: "next".into(),
        files: vec![File::text(
            "SKILL.md",
            "---\nname: next\ndescription: Next.\n---\n",
        )],
        ..new
    };
    let room = Bounds {
        waiting_bytes: 1 << 20,
        ..Bounds::HUB
    };
    assert!(create(&conn, &new, &room, &sight, 6).unwrap().is_ok());
}

/// A machine still has the text it proposed when that was merged: it is
/// neither proposed again nor kept once the merged one is decided.
#[test]
fn a_machine_s_change_is_settled_with_what_it_was_merged_into() {
    let conn = crate::store::memory();
    let own = RULE.replace("Tag it.", "Tag it at once.");
    let decided = |publish_it: bool| {
        let id = rule(&conn);
        changed(&conn, id, 1, &own, 3).unwrap();
        let one = propose(&conn, "one", "Ask before one.", "Ask first.", 4).unwrap();
        let entry = accept(&conn, id, one.version.version, 5).entry;
        let draft = &entry.drafts[0];
        assert_eq!(
            (draft.origin.kind, draft.merged),
            (OriginKind::Machine, Some(3))
        );
        assert!(changed(&conn, id, 1, &own, 6).is_none(), "it waits already");
        assert!(
            refused(&conn).is_empty(),
            "and is not written over before it is decided"
        );
        if publish_it {
            // merged once more on the way
            let two = propose(&conn, "two", "Tell the team.", "Tell acme.", 7).unwrap();
            let entry = accept(&conn, id, two.version.version, 8).entry;
            accept(&conn, id, entry.drafts[0].version, 9);
        } else {
            let of = Sight::everything();
            reject(&conn, id, draft.version, &owner(), &of, 9)
                .unwrap()
                .unwrap();
        }
        assert!(refused(&conn).contains(&tree(&own)));
        assert!(changed(&conn, id, 1, &own, 10).is_none(), "decided");
        conn.execute("DELETE FROM harness_entries", []).unwrap();
    };
    decided(true);
    decided(false);
}

/// A change that comes in late, made from a version that was replaced
/// since, is merged as it comes in; the panel's own drafts are too.
#[test]
fn a_draft_made_from_an_older_version_is_merged_as_it_is_made() {
    let conn = crate::store::memory();
    let id = rule(&conn);
    let one = propose(&conn, "one", "Ask before one.", "Ask first.", 3).unwrap();
    accept(&conn, id, one.version.version, 4);
    let late = changed(&conn, id, 1, &RULE.replace("Tag it.", "Tag it at once."), 5).unwrap();
    assert_eq!((late.version.base, late.version.merged), (Some(2), Some(2)));
    let both = RULE
        .replace("Ask before one.", "Ask first.")
        .replace("Tag it.", "Tag it at once.");
    assert_eq!(text(&conn, id, late.version.version), both);
    let made = Draft {
        base: Some(1),
        files: vec![File::text("releases.md", &RULE.replace("the team", "acme"))],
        note: String::new(),
        origin: owner(),
    };
    let sight = Sight::everything();
    let made = draft(&conn, id, &made, &Bounds::HUB, &sight, 6)
        .unwrap()
        .unwrap();
    assert_eq!((made.version.base, made.version.merged), (Some(2), Some(2)));
    assert_eq!(made.entry.drafts.len(), 2);
    assert!(text(&conn, id, made.version.version).contains("Ask first."));
}
