use serde::de::DeserializeOwned;
use serde_json::json;

use super::*;

fn db() -> Connection {
    crate::store::memory()
}

fn def(kind: Kind, default: Value, scopes: &'static [ScopeKind]) -> Definition {
    Definition {
        key: "test.key",
        section: "test",
        label: "A test",
        help: "",
        kind,
        default,
        scopes,
        check: None,
        workspaces: false,
        projects: false,
    }
}

const ALL_SCOPES: &[ScopeKind] = &[
    ScopeKind::Everywhere,
    ScopeKind::Workspace,
    ScopeKind::Project,
];

#[test]
fn every_definition_is_sound() {
    let mut keys = Vec::new();
    for def in definitions() {
        let key = def.key;
        let section = key.split_once('.').map(|(group, _)| group);
        assert_eq!(section, Some(def.section), "{key}: named for its section");
        assert!(!def.label.is_empty() && !def.scopes.is_empty(), "{key}");
        assert!(!def.label.ends_with('.'), "{key}: a label is no sentence");
        assert_eq!(
            def.take(def.default.clone()).as_ref(),
            Ok(&def.default),
            "{key}: its default is a value it takes, as it is"
        );
        if matches!(def.kind, Kind::Custom { .. }) {
            assert!(def.check.is_some(), "{key}: a custom value has a check");
        }
        keys.push(key);
    }
    assert!(definition("composer.vim").is_some() && definition("no.such").is_none());
    assert_eq!(keys[0], "composer.vim", "in the order they are written");
    let json = definitions_json();
    assert!(json.ends_with("}\n") && json.find("composer.vim") < json.find("attachments.edge"));
}

#[test]
fn a_value_is_checked_by_its_kind() {
    let switch = def(Kind::Switch, json!(true), ALL_SCOPES);
    assert_eq!(switch.take(json!(false)), Ok(json!(false)));
    assert!(switch.take(json!("on")).unwrap_err().contains("on or off"));

    let options = vec![
        Choice {
            value: json!("auto"),
            label: "Auto".into(),
        },
        Choice {
            value: json!(2576),
            label: "Large".into(),
        },
    ];
    let choice = def(Kind::Choice { options }, json!("auto"), ALL_SCOPES);
    assert_eq!(choice.take(json!(2576)), Ok(json!(2576)));
    let refused = choice.take(json!("on")).unwrap_err();
    assert_eq!(refused, "test.key is one of \"auto\", 2576.");

    let line = Kind::Text {
        max: 5,
        multiline: false,
        code: false,
    };
    let text = def(line, json!(""), ALL_SCOPES);
    assert_eq!(text.take(json!("žluť!")), Ok(json!("žluť!")));
    assert!(
        text.take(json!("too long"))
            .unwrap_err()
            .contains("at most 5")
    );
    assert!(text.take(json!("a\nb")).unwrap_err().contains("one line"));
    assert!(text.take(json!(1)).is_err());

    let short = Kind::List {
        max_items: 2,
        max: 4,
    };
    let list = def(short, json!([]), ALL_SCOPES);
    assert_eq!(
        list.take(json!([" yes ", "", "no"])),
        Ok(json!(["yes", "no"]))
    );
    let many = list.take(json!(["a", "b", "c"])).unwrap_err();
    assert!(many.contains("at most 2"), "{many}");
    assert!(list.take(json!(["longer"])).is_err());
    assert!(list.take(json!([1])).is_err() && list.take(json!("a")).is_err());

    let editor = Kind::Custom { editor: "x".into() };
    let mut custom = def(editor, json!(null), ALL_SCOPES);
    custom.check = Some(|value| {
        if value.is_null() {
            Ok(value)
        } else {
            Err("not that".into())
        }
    });
    assert_eq!(custom.take(json!(1)), Err("not that".into()));
}

#[test]
fn the_most_specific_value_set_is_in_effect() {
    let conn = db();
    let setting = def(Kind::Switch, json!(true), ALL_SCOPES);
    let (everywhere, ws, project) = (
        Scope::everywhere(),
        Scope::workspace("w"),
        Scope::project("w", "app"),
    );
    projects::reserve(&conn, "w", "app", 1).unwrap();
    let put = |scope: &Scope, value: bool| {
        let place = scope.place(&conn).unwrap().unwrap();
        write(&conn, "test.key", place, &json!(value), &Actor::Hub, 7).unwrap();
    };
    let at = |scope: &Scope| {
        let held = held(&conn, &setting, scope).unwrap();
        (held.value, held.from)
    };
    assert_eq!(at(&project), (json!(true), None), "the default");
    put(&everywhere, false);
    assert_eq!(at(&project), (json!(false), Some(ScopeKind::Everywhere)));
    put(&ws, true);
    assert_eq!(at(&project), (json!(true), Some(ScopeKind::Workspace)));
    let other = Scope::project("other", "app");
    assert_eq!(at(&other).1, Some(ScopeKind::Everywhere));
    put(&project, false);
    assert_eq!(at(&project), (json!(false), Some(ScopeKind::Project)));
    assert_eq!(at(&ws), (json!(true), Some(ScopeKind::Workspace)));
    assert_eq!(at(&everywhere), (json!(false), Some(ScopeKind::Everywhere)));

    // a setting that is not set at a project does not look there
    let wide = def(Kind::Switch, json!(true), &[ScopeKind::Everywhere]);
    let from = held(&conn, &wide, &project).unwrap().from;
    assert_eq!(from, Some(ScopeKind::Everywhere));
    // what the definition no longer takes is not set
    conn.execute(
        "UPDATE settings SET value = '\"soon\"' WHERE project_id IS NOT NULL",
        [],
    )
    .unwrap();
    assert_eq!(at(&project).1, Some(ScopeKind::Workspace));

    assert_eq!(Scope::of(None, None), Ok(everywhere));
    assert_eq!(Scope::of(Some("w"), Some("app")), Ok(project));
    assert!(Scope::of(None, Some("app")).is_err() && Scope::of(Some(""), None).is_err());
    assert!(Scope::of(Some("w/x"), None).is_err() && Scope::of(Some("w"), Some("a/b")).is_err());
}

#[test]
fn what_a_workspace_and_a_project_set_is_listed_and_read_by_the_hub() {
    let conn = db();
    let key = "knowledge.worktrees";
    let (everywhere, w, app, other) = (
        Scope::everywhere(),
        Scope::workspace("w"),
        Scope::project("w", "app"),
        Scope::project("v", "app"),
    );
    // a setting about the panel itself is set everywhere only
    let refused = set(
        &conn,
        "composer.wrap",
        &w,
        json!(false),
        &Actor::Panel(None),
        1,
    )
    .unwrap();
    assert!(matches!(refused, Err(Refused::Invalid(_))));

    set(&conn, key, &app, json!(true), &Actor::Panel(None), 1)
        .unwrap()
        .unwrap();
    set(&conn, key, &other, json!(true), &Actor::Panel(None), 2)
        .unwrap()
        .unwrap();
    set(&conn, key, &w, json!(false), &Actor::Panel(None), 3)
        .unwrap()
        .unwrap();
    let lower = |scope: &Scope| -> Vec<(String, Option<String>, Value)> {
        let all = all(&conn, scope).unwrap();
        assert!(all.lower.keys().all(|k| k == key));
        all.lower
            .get(key)
            .map(|list| {
                list.iter()
                    .map(|l| (l.workspace.clone(), l.project.clone(), l.value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    };
    // everywhere sees all of them, a workspace before its projects
    assert_eq!(
        lower(&everywhere),
        [
            ("v".to_owned(), Some("app".to_owned()), json!(true)),
            ("w".to_owned(), None, json!(false)),
            ("w".to_owned(), Some("app".to_owned()), json!(true)),
        ]
    );
    assert_eq!(
        lower(&w),
        [("w".to_owned(), Some("app".to_owned()), json!(true))]
    );
    assert!(lower(&app).is_empty());

    // the hub reads the same: a project's own, else its workspace's, else everywhere
    let read = Effective::load(&conn).unwrap();
    let at = |workspace: Option<&str>, project: Option<&str>| -> bool {
        read.get(key, &Scope::of_session(workspace, project))
    };
    assert!(at(Some("w"), Some("app")));
    assert!(!at(Some("w"), Some("lib")), "the workspace's own");
    assert!(!at(Some("w"), None));
    assert!(at(Some("v"), Some("app")));
    assert!(!at(Some("v"), None) && !at(None, None), "the default");
    // a project named without a workspace is no scope of its own
    assert!(!at(None, Some("app")));
    // what the definition no longer takes is not read
    conn.execute(
        "UPDATE settings SET value = '7' WHERE project_id = ?1",
        [projects::held_by(&conn, "w", "app").unwrap()],
    )
    .unwrap();
    assert!(!Effective::load(&conn).unwrap().get::<bool>(key, &app));
}

#[test]
fn a_number_stays_within_its_bounds() {
    let kind = Kind::Number {
        min: 0,
        max: 3600,
        unit: "seconds".into(),
    };
    let number = def(kind, json!(15), ALL_SCOPES);
    assert_eq!(number.take(json!(3600)), Ok(json!(3600)));
    for bad in [json!(-1), json!(3601), json!(2.5), json!("3")] {
        assert!(number.take(bad).is_err());
    }
}

#[test]
fn a_file_s_value_is_taken_over_once_and_the_hub_reads_what_is_in_effect() {
    /// What the hub reads for `key`, everywhere.
    fn get<T: DeserializeOwned>(conn: &Connection, key: &str) -> T {
        Effective::load(conn)
            .unwrap()
            .get(key, &Scope::everywhere())
    }
    let conn = db();
    let key = "notify.delay_secs";
    assert_eq!(get::<u64>(&conn, key), 15, "the default");
    // the file had the default: nothing to take, and the key counts as looked at
    assert!(!seed(&conn, key, json!(15), 1).unwrap());
    assert!(
        !seed(&conn, key, json!(40), 2).unwrap(),
        "only the first look counts"
    );
    assert_eq!(get::<u64>(&conn, key), 15);

    // the file had a value of its own: taken, once
    let turns = "notify.turns";
    assert!(seed(&conn, turns, json!(false), 3).unwrap());
    assert!(!get::<bool>(&conn, turns));
    // changed in the panel, then put back to the default there: the file never returns
    let everywhere = Scope::everywhere();
    set(
        &conn,
        turns,
        &everywhere,
        json!(true),
        &Actor::Panel(None),
        4,
    )
    .unwrap()
    .unwrap();
    unset(&conn, turns, &everywhere).unwrap().unwrap();
    assert!(!seed(&conn, turns, json!(false), 5).unwrap());
    assert!(get::<bool>(&conn, turns));
    // what was set in the panel before the first look stays
    let plans = "notify.plans";
    set(
        &conn,
        plans,
        &everywhere,
        json!(true),
        &Actor::Panel(None),
        6,
    )
    .unwrap()
    .unwrap();
    assert!(!seed(&conn, plans, json!(false), 7).unwrap());
    assert!(get::<bool>(&conn, plans));
    // a value the setting does not take is left
    assert!(!seed(&conn, "notify.focused_delay_secs", json!(99_999), 8).unwrap());

    // the whole of the file at once
    let conn = db();
    let notify = crate::config::Notify {
        turns: false,
        workspaces: vec!["work".into()],
        ..Default::default()
    };
    let knowledge = crate::config::Knowledge {
        worktrees: true,
        ..Default::default()
    };
    let attachments = crate::config::HubAttachments {
        retention_days: 90,
        ..Default::default()
    };
    let taken = seed_from_file(&conn, &notify, &knowledge, &attachments, 9).unwrap();
    assert_eq!(
        taken,
        [
            "notify.turns",
            "notify.workspaces",
            "knowledge.worktrees",
            "attachments.keep_days"
        ]
    );
    assert!(
        seed_from_file(&conn, &notify, &knowledge, &attachments, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(get::<Vec<String>>(&conn, "notify.workspaces"), ["work"]);
    assert_eq!(get::<u32>(&conn, "attachments.keep_days"), 90);
    // the markers are no settings: they show nowhere
    assert_eq!(
        all(&conn, &everywhere).unwrap().values.len(),
        definitions().count()
    );
}

#[test]
fn a_setting_is_set_read_and_taken_away() {
    let conn = db();
    crate::tokens::stub(&conn, 3, "Phone");
    let everywhere = Scope::everywhere();
    let key = "composer.quick_replies";
    let now = || held(&conn, definition(key).unwrap(), &everywhere).unwrap();
    let before = now().value;
    assert_eq!(before[0], json!("Continue"));

    let put = set(
        &conn,
        key,
        &everywhere,
        json!(["Go on", " "]),
        &Actor::Panel(Some(3)),
        50,
    );
    let put = put.unwrap().unwrap();
    assert_eq!(put.value, json!(["Go on"]), "tidied");
    assert_eq!(
        (put.from, put.updated_at, put.updated_by.as_deref()),
        (Some(ScopeKind::Everywhere), Some(50), Some("Phone"))
    );
    assert_eq!(now(), put);
    let listed = all(&conn, &everywhere).unwrap();
    assert_eq!(listed.values[key].value, json!(["Go on"]));
    assert_eq!(listed.values.len(), definitions().count());

    let refuse = |key: &str, scope: &Scope, value: Value| {
        set(&conn, key, scope, value, &Actor::Panel(None), 60)
            .unwrap()
            .unwrap_err()
    };
    let unknown = refuse("no.such", &everywhere, json!(1));
    assert!(matches!(unknown, Refused::Unknown(_)));
    let invalid = refuse(key, &everywhere, json!("text"));
    assert!(matches!(invalid, Refused::Invalid(_)));
    assert_eq!(
        refuse(key, &Scope::workspace("w"), json!([])),
        Refused::Invalid(format!("{key} is not set at a workspace"))
    );
    assert_eq!(
        now().value,
        json!(["Go on"]),
        "a refused write changes nothing"
    );

    let back = unset(&conn, key, &everywhere).unwrap().unwrap();
    assert_eq!((back.from, back.value), (None, before));
    let none = unset(&conn, "no.such", &everywhere).unwrap();
    assert!(matches!(none, Err(Refused::Unknown(_))));
}

#[test]
fn the_places_a_switch_is_set_at_are_listed() {
    let conn = db();
    let key = "attachments.claude_pictures";
    for (scope, on) in [
        (Scope::everywhere(), false),
        (Scope::workspace("acme"), true),
        (Scope::project("acme", "shop"), false),
    ] {
        set(&conn, key, &scope, json!(on), &Actor::Panel(None), 1)
            .unwrap()
            .unwrap();
    }
    let effective = Effective::load(&conn).unwrap();
    assert_eq!(
        effective.places_of(key),
        [
            ("acme".to_owned(), None, true),
            ("acme".to_owned(), Some("shop".to_owned()), false),
        ]
    );
}

#[test]
fn a_list_of_projects_keeps_what_the_writer_did_not_see() {
    use crate::visibility::Viewer;

    let conn = db();
    let (key, everywhere) = ("projects.pinned", Scope::everywhere());
    let put = |value: Value| {
        set(&conn, key, &everywhere, value, &Actor::Panel(None), 1)
            .unwrap()
            .map(|held| held.value)
    };
    assert_eq!(
        put(json!(["a/one", "b/two", "a/one", "a/secret"])),
        Ok(json!(["a/one", "b/two", "a/secret"]))
    );
    for bad in ["one", "a/", "/one", "a/b/c"] {
        assert!(put(json!([bad])).is_err(), "{bad}");
    }
    let secret = Scope::project("a", "secret");
    let private = set(
        &conn,
        visibility::SETTING,
        &secret,
        json!(true),
        &Actor::Panel(None),
        1,
    );
    private.unwrap().unwrap();
    let private = Effective::load(&conn).unwrap().private();
    let plain = Viewer::Screen {
        shows: false,
        only: None,
    }
    .sight(&private);
    let mut shown = held(&conn, definition(key).unwrap(), &everywhere)
        .unwrap()
        .value;
    definition(key).unwrap().in_sight(&mut shown, &plain);
    assert_eq!(shown, json!(["a/one", "b/two"]));
    // what it writes back leaves the one it did not see where it is kept
    let kept =
        |value: Value, sight: &Sight| with_unseen(&conn, key, &everywhere, value, sight).unwrap();
    assert_eq!(kept(json!(["b/two"]), &plain), json!(["b/two", "a/secret"]));
    assert_eq!(
        kept(json!(["b/two"]), &Sight::everything()),
        json!(["b/two"])
    );
    // any other setting is written as it is given
    let other = with_unseen(&conn, "graph.view", &everywhere, json!("3d"), &plain);
    assert_eq!(other.unwrap(), json!("3d"));
}

#[test]
fn a_renamed_project_keeps_its_place_in_the_lists() {
    let conn = db();
    let by = Actor::Panel(None);
    let everywhere = Scope::everywhere();
    let pinned = json!(["a/one", "b/one", "a/gone", "a/two"]);
    let _ = set(&conn, "projects.pinned", &everywhere, pinned, &by, 1).unwrap();
    let list = || {
        held(&conn, definition("projects.pinned").unwrap(), &everywhere)
            .unwrap()
            .value
    };
    rename_project(&conn, "a", "one", "gone").unwrap();
    assert_eq!(list(), json!(["a/gone", "b/one", "a/two"]));
    forget_workspace(&conn, "a").unwrap();
    assert_eq!(list(), json!(["b/one"]));
}
