use std::collections::BTreeSet;

use super::*;
use crate::visibility::{Private, Viewer};

/// An item of `kind` at `path` in `place`, with one file of text.
fn item(place: Place, kind: FoundKind, path: &str) -> Found {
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
            content: "text\n".into(),
            encoding: Encoding::Text,
            executable: false,
        }],
    }
}

fn acme() -> Place {
    Place::workspace("acme")
}

fn refused(found: &Found) -> String {
    found.check().expect_err("an item that is refused")
}

#[test]
fn a_rule_and_a_skill_have_the_name_their_entry_would_and_a_file_has_none() {
    let name = |place: &Place, kind, path| found_name(place, kind, path);
    let home = Place::everywhere();
    assert_eq!(
        name(&home, FoundKind::Rule, "rules/errors.md").as_deref(),
        Some("errors")
    );
    assert_eq!(
        name(&acme(), FoundKind::Rule, ".claude/rules/api/errors.md").as_deref(),
        Some("api-errors")
    );
    assert_eq!(
        name(&acme(), FoundKind::Skill, ".claude/skills/release").as_deref(),
        Some("release")
    );
    assert_eq!(
        name(&home, FoundKind::Skill, "skills/release").as_deref(),
        Some("release")
    );
    assert_eq!(name(&acme(), FoundKind::File, "CLAUDE.md"), None);
    // a name no entry can have is none: whoever imports it names it
    assert_eq!(
        name(&acme(), FoundKind::Rule, ".claude/rules/API Errors.md"),
        None
    );
    assert_eq!(name(&acme(), FoundKind::Skill, ".claude/skills/NUL"), None);
    // the Claude directory's paths are not a workspace's, and the reverse
    assert_eq!(name(&acme(), FoundKind::Rule, "rules/errors.md"), None);
    assert_eq!(
        name(&home, FoundKind::Skill, ".claude/skills/release"),
        None
    );
}

#[test]
fn an_item_lies_where_its_kind_does_in_its_place() {
    let home = Place::everywhere();
    let project = Place::project("acme", "storefront");
    for found in [
        item(home.clone(), FoundKind::File, "CLAUDE.md"),
        item(home.clone(), FoundKind::Rule, "rules/a/b/c/d/deep.md"),
        item(home.clone(), FoundKind::Skill, "skills/release"),
        item(acme(), FoundKind::File, "CLAUDE.local.md"),
        item(acme(), FoundKind::File, ".claude/CLAUDE.md"),
        item(project.clone(), FoundKind::File, "CLAUDE.md"),
        item(project.clone(), FoundKind::Rule, ".claude/rules/über.md"),
        item(project.clone(), FoundKind::Skill, ".claude/skills/synced"),
    ] {
        assert_eq!(found.check(), Ok(()), "{}", found.path);
    }
    for (found, why) in [
        (
            item(home.clone(), FoundKind::File, "CLAUDE.local.md"),
            "no file",
        ),
        (
            item(home.clone(), FoundKind::File, "settings.json"),
            "no file",
        ),
        (
            item(home.clone(), FoundKind::File, ".credentials.json"),
            "no file",
        ),
        (
            item(home.clone(), FoundKind::Rule, "rules/a/b/c/d/e/deep.md"),
            "no rule",
        ),
        (
            item(home.clone(), FoundKind::Rule, "rules/notes.txt"),
            "no rule",
        ),
        (
            item(home.clone(), FoundKind::Rule, "commands/x.md"),
            "no rule",
        ),
        (
            item(home.clone(), FoundKind::Skill, "skills/synced"),
            "no skill",
        ),
        (
            item(home.clone(), FoundKind::Skill, "skills/a/b"),
            "no skill",
        ),
        (
            item(home.clone(), FoundKind::Skill, "plugins/x"),
            "no skill",
        ),
        (
            item(acme(), FoundKind::Rule, ".claude/worktrees/t/x.md"),
            "no rule",
        ),
        (
            item(acme(), FoundKind::Skill, ".claude/skills/.git"),
            "no skill",
        ),
    ] {
        let said = refused(&found);
        assert!(said.contains(why), "{}: {said}", found.path);
    }
}

#[test]
fn a_path_that_leaves_its_root_or_hides_a_character_is_refused() {
    for path in [
        "/etc/passwd",
        "rules/../../etc/passwd.md",
        "rules/./x.md",
        "rules//x.md",
        "rules\\x.md",
        "rules/x\u{7}.md",
        "rules/x\u{202e}.md",
        "",
    ] {
        assert!(check_found_path(path).is_err(), "{path:?}");
        let found = item(Place::everywhere(), FoundKind::Rule, path);
        assert!(found.check().is_err(), "{path:?}");
    }
    let long = format!("rules/{}.md", "x".repeat(MAX_FOUND_PATH));
    assert!(check_found_path(&long).is_err());
    assert_eq!(check_found_path("rules/api/errors.md"), Ok(()));
}

#[test]
fn a_place_names_a_workspace_and_a_directory_directly_under_it() {
    assert_eq!(Place::everywhere().check(), Ok(()));
    assert_eq!(Place::project("acme", "storefront").check(), Ok(()));
    let project_alone = Place {
        workspace: None,
        project: Some("storefront".into()),
    };
    for place in [
        Place::workspace(""),
        Place::workspace("a/b"),
        Place::workspace("ac\u{200b}me"),
        project_alone,
        Place::project("acme", ""),
        Place::project("acme", ".git"),
        Place::project("acme", "a/b"),
        Place::project("acme", "a\\b"),
        Place::project("acme", ".."),
        Place::project("acme", "a\nb"),
    ] {
        assert!(place.check().is_err(), "{place:?}");
    }
    assert_eq!(Place::everywhere().scope(), Scope::Everywhere);
    assert_eq!(
        Place::project("acme", "storefront").scope(),
        Scope::workspace("acme")
    );
}

#[test]
fn an_item_says_its_files_or_why_not_and_its_texts_are_short_and_shown() {
    let mut found = item(acme(), FoundKind::File, "CLAUDE.md");
    found.link = Some("/nix/store/abc-home/CLAUDE.md".into());
    assert_eq!(found.check(), Ok(()));
    found.problem = Some("too large".into());
    assert!(refused(&found).contains("a problem and files"));
    found.files.clear();
    assert_eq!(found.check(), Ok(()));
    found.problem = None;
    assert!(refused(&found).contains("neither"));
    found.problem = Some("x".repeat(MAX_FOUND_PROBLEM + 1));
    assert!(refused(&found).contains("problem"));
    found.problem = Some("two\nlines".into());
    assert!(refused(&found).contains("problem"));
    found.problem = Some("fine".into());
    found.link = Some("/x\u{1b}[31m".into());
    assert!(refused(&found).contains("link"));
    found.link = Some("x".repeat(MAX_FOUND_LINK + 1));
    assert!(refused(&found).contains("link"));
}

#[test]
fn the_files_of_an_item_are_held_to_a_version_s_limits() {
    let text = |path: &str| File::text(path, "x\n");
    let skill = |more: Vec<File>| {
        let mut files = vec![text(SKILL_FILE)];
        files.extend(more);
        check_found_files(FoundKind::Skill, &files)
    };
    assert_eq!(skill(vec![text("scripts/tag.sh")]), Ok(()));
    let many = (0..MAX_FILES).map(|n| text(&format!("f{n}"))).collect();
    assert!(skill(many).unwrap_err().contains("65 files"));
    let large = File {
        path: "big.bin".into(),
        content: vec![0; 600 * 1024],
        executable: false,
    };
    assert!(skill(vec![large]).unwrap_err().contains("`big.bin` has"));
    let heavy = (0..5)
        .map(|n| File {
            path: format!("part{n}.bin"),
            content: vec![0; MAX_FILE_BYTES],
            executable: false,
        })
        .collect();
    assert!(skill(heavy).unwrap_err().contains("bytes in all"));
    assert!(
        skill(vec![text("Scripts/a"), text("scripts/b")])
            .unwrap_err()
            .contains("differ only in case")
    );
    assert!(
        skill(vec![text("über.sh")])
            .unwrap_err()
            .contains("segment")
    );
    assert!(
        check_found_files(FoundKind::Skill, &[text("README.md")])
            .unwrap_err()
            .contains("a skill has a `SKILL.md`")
    );
    let binary = File {
        path: SKILL_FILE.into(),
        content: vec![0xff, 0xfe],
        executable: false,
    };
    assert!(
        check_found_files(FoundKind::Skill, std::slice::from_ref(&binary))
            .unwrap_err()
            .contains("not UTF-8")
    );
    // a rule is one file, whatever it is called; its text is UTF-8
    assert_eq!(
        check_found_files(FoundKind::Rule, &[text("über notes.md")]),
        Ok(())
    );
    assert!(check_found_files(FoundKind::Rule, &[text("a.md"), text("b.md")]).is_err());
    assert!(check_found_files(FoundKind::File, &[]).is_err());
    assert!(check_found_files(FoundKind::File, &[binary]).is_err());
}

#[test]
fn the_digest_of_an_item_is_its_files_whatever_their_order() {
    let a = File::text("SKILL.md", "one\n");
    let b = File::text("scripts/tag.sh", "two\n");
    let ab = found_digest(&[a.clone(), b.clone()]);
    assert_eq!(ab, found_digest(&[b.clone(), a.clone()]));
    let runs = File {
        executable: true,
        ..b.clone()
    };
    assert_ne!(ab, found_digest(&[a.clone(), runs]));
    let moved = File {
        path: "scripts/other.sh".into(),
        ..b.clone()
    };
    assert_ne!(ab, found_digest(&[a.clone(), moved]));
    let changed = File::text("scripts/tag.sh", "three\n");
    assert_ne!(ab, found_digest(&[a.clone(), changed]));
    assert_ne!(ab, found_digest(&[a]));
    assert_ne!(
        unread_digest("too large", 3, 9),
        unread_digest("too large", 3, 10)
    );
}

#[test]
fn a_file_or_a_rule_is_held_by_an_entry_under_the_entry_s_name() {
    let found = vec![File::text("CLAUDE.md", "# Here\n")];
    assert_eq!(
        as_entry(FoundKind::File, "acme-root", found),
        vec![File::text("acme-root.md", "# Here\n")]
    );
    let skill = vec![File::text("SKILL.md", "x"), File::text("a/b", "y")];
    assert_eq!(as_entry(FoundKind::Skill, "release", skill.clone()), skill);
    assert_eq!(FoundKind::File.entry(), Kind::Instruction);
    assert_eq!(FoundKind::Rule.entry(), Kind::Instruction);
    assert_eq!(FoundKind::Skill.entry(), Kind::Skill);
    for &kind in FoundKind::ALL {
        assert_eq!(FoundKind::parse(kind.name()), Some(kind));
    }
    assert_eq!(FoundKind::parse("agent"), None);
}

#[test]
fn paths_are_put_before_a_text_without_a_frontmatter_and_read_back() {
    let globs = vec![
        "storefront/**".to_owned(),
        "billing/src/**/*.{rs,toml}".to_owned(),
    ];
    let files = vec![File::text("money.md", "# Money\n\nIn cents.\n")];
    let with = with_paths(Kind::Instruction, "money", files, &globs).unwrap();
    let text = std::str::from_utf8(&with[0].content).unwrap();
    assert_eq!(
        text,
        "---\npaths:\n  - \"storefront/**\"\n  - \"billing/src/**/*.{rs,toml}\"\n---\n\n\
        # Money\n\nIn cents.\n"
    );
    assert_eq!(
        Applies::of(Kind::Instruction, "money", &with),
        Applies::Paths {
            globs: globs.clone()
        }
    );
    // a skill's `SKILL.md` takes them too; its other files stay
    let skill = vec![
        File::text(SKILL_FILE, "# Release\r\n\r\nSteps.\r\n"),
        File::text("notes.md", "---\nx: 1\n---\n"),
    ];
    let with = with_paths(Kind::Skill, "release", skill.clone(), &globs).unwrap();
    assert!(
        with[0]
            .content
            .starts_with(b"---\r\npaths:\r\n  - \"storefront/**\"\r\n")
    );
    assert_eq!(with[1], skill[1]);
    assert_eq!(
        Applies::of(Kind::Skill, "release", &with),
        Applies::Paths {
            globs: globs.clone()
        }
    );
    // quotes and backslashes are written so that they come back
    let odd = vec!["docs/\"quoted\"/**".to_owned(), "a\\b/*".to_owned()];
    let files = vec![File::text("x.md", "text\n")];
    let with = with_paths(Kind::Instruction, "x", files, &odd).unwrap();
    assert_eq!(
        Applies::of(Kind::Instruction, "x", &with),
        Applies::Paths { globs: odd }
    );
}

#[test]
fn paths_are_refused_for_a_text_with_a_frontmatter_and_for_what_is_no_glob() {
    let globs = vec!["storefront/**".to_owned()];
    let put = |text: &str, globs: &[String]| {
        let files = vec![File::text("x.md", text)];
        with_paths(Kind::Instruction, "x", files, globs).unwrap_err()
    };
    for text in [
        "---\npaths: \"a/**\"\n---\ntext\n",
        "---\ndescription: x\n---\ntext\n",
        "---\nnever closed\n",
        "\u{feff}# Title\n",
    ] {
        let said = put(text, &globs);
        assert!(said.contains("edit its paths after the import"), "{said}");
    }
    assert!(put("text\n", &[]).contains("at least one glob"));
    for glob in ["", " a/**", "a/** ", "a\n/**", "a\u{200b}/**"] {
        assert!(
            put("text\n", &[glob.to_owned()]).contains("is no glob"),
            "{glob:?}"
        );
    }
    let many: Vec<String> = (0..=MAX_GLOBS).map(|n| format!("d{n}/**")).collect();
    assert!(put("text\n", &many).contains("at most"));
    let long = vec!["x".repeat(MAX_GLOBS_BYTES + 1)];
    assert!(put("text\n", &long).contains("at most"));
    // NOTE: the block ends at the first `---`, wherever it stands
    let said = put("text\n", &["a---b/**".to_owned()]);
    assert!(said.contains("read back for sure"), "{said}");
    let none = with_paths(Kind::Skill, "x", vec![File::text("a.md", "x")], &globs);
    assert!(none.unwrap_err().contains("no `SKILL.md`"));
    let binary = vec![File {
        path: "x.md".into(),
        content: vec![0xff],
        executable: false,
    }];
    assert!(
        with_paths(Kind::Instruction, "x", binary, &globs)
            .unwrap_err()
            .contains("not UTF-8")
    );
}

#[test]
fn an_item_lies_where_an_entry_is_written_only_at_a_root_as_a_flat_rule_or_a_skill() {
    let everywhere = Place::everywhere;
    let project = || Place::project("acme", "storefront");
    for (place, kind, path, there) in [
        (everywhere(), FoundKind::Rule, "rules/git.md", true),
        (everywhere(), FoundKind::Skill, "skills/release", true),
        (acme(), FoundKind::Rule, ".claude/rules/money.md", true),
        (acme(), FoundKind::Skill, ".claude/skills/pages", true),
        // a rule in a directory would get the name a flat one has
        (everywhere(), FoundKind::Rule, "rules/api/errors.md", false),
        (acme(), FoundKind::Rule, ".claude/rules/a/b.md", false),
        // a file is under no name, and a project's are none of the hub's places
        (everywhere(), FoundKind::File, "CLAUDE.md", false),
        (acme(), FoundKind::File, ".claude/CLAUDE.md", false),
        (project(), FoundKind::Rule, ".claude/rules/money.md", false),
        (project(), FoundKind::Skill, ".claude/skills/pages", false),
        // and what is no item of its place is nowhere
        (acme(), FoundKind::Rule, "rules/money.md", false),
        (everywhere(), FoundKind::Skill, "skills/synced", false),
    ] {
        assert_eq!(found_at_entry(&place, kind, path), there, "{path}");
    }
}

#[test]
fn a_text_opens_with_a_frontmatter_exactly_where_no_paths_are_put_before_it() {
    let globs = ["src/**".to_owned()];
    for (text, opens) in [
        ("---\ndescription: How.\n---\n\nText.\n", true),
        ("---\npaths: \"a/**\"\n---\n", true),
        ("---   \n\nnever closed\n", true),
        ("\u{feff}# Marked\n", true),
        ("# Plain\n", false),
        ("--- no fence\n", false),
        ("\n---\nnot at the start\n---\n", false),
        ("", false),
    ] {
        assert_eq!(opens_with_frontmatter(text), opens, "{text:?}");
        let files = vec![File::text("x.md", text)];
        let put = with_paths(Kind::Instruction, "x", files, &globs);
        assert_eq!(put.is_err(), opens, "{text:?}: {put:?}");
    }
}

#[test]
fn a_reported_text_is_cut_and_shows_what_it_holds() {
    assert_eq!(tidy("plain", 10), "plain");
    assert_eq!(
        tidy("a\u{1b}b\u{202e}c\nd", 10),
        "a\u{fffd}b\u{fffd}c\u{fffd}d"
    );
    let cut = tidy(&"x".repeat(50), 10);
    assert_eq!(cut.chars().count(), 10);
    assert!(cut.ends_with('…'));
}

#[test]
fn what_lies_in_a_place_is_seen_as_an_entry_of_its_scope_and_with_its_project() {
    let held = |workspaces: &[&str], private: &Private| {
        Viewer::Screen {
            shows: false,
            only: Some(
                workspaces
                    .iter()
                    .map(|name| (*name).to_owned())
                    .collect::<BTreeSet<_>>(),
            ),
        }
        .sight(private)
    };
    let none = Private::default();
    let private = Private::listed(&[("acme", "billing")]);
    let all = Viewer::screen(false).sight(&none);
    let home = Place::everywhere();
    let storefront = Place::project("acme", "storefront");
    let billing = Place::project("acme", "billing");
    for place in [&home, &acme(), &storefront, &billing] {
        assert!(place.seen_by(&all), "{place:?}");
    }
    // a token held to a workspace: that workspace's, and nothing of the whole hub's
    let acme_only = held(&["acme"], &none);
    assert!(!home.seen_by(&acme_only));
    assert!(acme().seen_by(&acme_only) && storefront.seen_by(&acme_only));
    assert!(!Place::workspace("personal").seen_by(&acme_only));
    // a private project: only on a screen that shows it
    let hides = Viewer::screen(false).sight(&private);
    let shows = Viewer::screen(true).sight(&private);
    assert!(!billing.seen_by(&hides) && billing.seen_by(&shows));
    assert!(storefront.seen_by(&hides) && acme().seen_by(&hides));
}

#[test]
fn a_list_from_the_link_is_read_up_to_its_bound_and_ends_the_reading_past_it() {
    let one = r#"{"place":{},"kind":"rule","path":""}"#;
    let head = r#"{"walk":1,"part":0,"last":true,"items":["#;
    let part = |count: usize| format!("{head}{}]}}", vec![one; count].join(","));
    let read: FoundPart = serde_json::from_str(&part(MAX_FOUND_ITEMS)).unwrap();
    assert_eq!(read.items.len(), MAX_FOUND_ITEMS);
    let e = serde_json::from_str::<FoundPart>(&part(MAX_FOUND_ITEMS + 1000)).unwrap_err();
    let said = e.to_string();
    let expected = "invalid length 401, expected at most 400 items";
    assert!(said.starts_with(expected), "{said}");
    // the reading ended at the item past the bound: nothing after it was looked at
    let each = one.len() + 1;
    let ended = head.len() + MAX_FOUND_ITEMS * each..=head.len() + (MAX_FOUND_ITEMS + 1) * each;
    assert!(ended.contains(&e.column()), "{said}");

    let file = r#"{"path":"a","content":""}"#;
    let head = r#"{"place":{},"kind":"skill","path":"skills/s","files":["#;
    let item = |count: usize| format!("{head}{}]}}", vec![file; count].join(","));
    let read: Found = serde_json::from_str(&item(MAX_FOUND_FILES)).unwrap();
    assert_eq!(read.files.len(), MAX_FOUND_FILES);
    let e = serde_json::from_str::<Found>(&item(MAX_FOUND_FILES + 1000)).unwrap_err();
    let said = e.to_string();
    let expected = "invalid length 129, expected at most 128 files";
    assert!(said.starts_with(expected), "{said}");
    let each = file.len() + 1;
    let ended = head.len() + MAX_FOUND_FILES * each..=head.len() + (MAX_FOUND_FILES + 1) * each;
    assert!(ended.contains(&e.column()), "{said}");
    // an item without the field has none, as before
    let bare: Found = serde_json::from_str(r#"{"place":{},"kind":"rule","path":"x"}"#).unwrap();
    assert_eq!(bare.files, []);
}
