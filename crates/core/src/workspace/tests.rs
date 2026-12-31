use super::*;
use rusqlite::{Connection, named_params};

#[test]
fn config_selects_and_folds_rules() {
    let mut cfg = WorkspaceConfig {
        include: vec!["tsandrini/*".into(), "meteopress/*".into()],
        exclude: vec!["tsandrini/nixpkgs".into(), "*_bkp".into()],
        ..WorkspaceConfig::default()
    };
    assert!(cfg.selects("tsandrini/ccdash"));
    assert!(cfg.selects("tsandrini"));
    assert!(!cfg.selects("tsandrini/nixpkgs"));
    assert!(!cfg.selects("meteopress/x_bkp"));
    assert!(!cfg.selects("other/repo"));
    cfg.units.insert(
        "other/repo".into(),
        UnitOverride {
            include: Some(true),
            sync_ignored: vec![Ignored {
                pattern: "node_modules".into(),
                quiescent: false,
            }],
            ..UnitOverride::default()
        },
    );
    cfg.units.insert(
        "tsandrini/ccdash".into(),
        UnitOverride {
            include: Some(false),
            ..UnitOverride::default()
        },
    );
    cfg.bundles.insert(
        "other".into(),
        BundleOverride {
            auto_include_mb: Some(10),
            sync_ignored: vec![Ignored {
                pattern: ".devenv/state/postgres".into(),
                quiescent: false,
            }],
            always_exclude: vec!["data".into()],
        },
    );
    assert!(cfg.selects("other/repo"));
    assert!(!cfg.selects("tsandrini/ccdash"));
    assert_eq!(cfg.explain("other/repo"), Decision::ForcedIn);
    assert_eq!(cfg.explain("tsandrini/ccdash"), Decision::ForcedOut);
    assert_eq!(
        cfg.explain("tsandrini/nixpkgs"),
        Decision::Excluded {
            rule: "tsandrini/nixpkgs".into()
        }
    );
    assert_eq!(
        cfg.explain("meteopress/radar"),
        Decision::Selected {
            rule: Some("meteopress/*".into())
        }
    );
    assert_eq!(
        cfg.explain("tsandrini"),
        Decision::Selected {
            rule: Some("tsandrini/*".into())
        }
    );
    assert_eq!(cfg.explain("stranger/repo"), Decision::Unmatched);
    assert_eq!(
        WorkspaceConfig::default().explain("any/thing"),
        Decision::Selected { rule: None }
    );
    let rules = cfg.rules("other/repo");
    assert!(rules.always_exclude.contains(&"node_modules".to_owned()));
    assert!(rules.always_exclude.contains(&"data".to_owned()));
    let carried: Vec<(&str, bool)> = rules
        .sync_ignored
        .iter()
        .map(|i| (i.pattern.as_str(), i.quiescent))
        .collect();
    assert!(carried.contains(&(".env", false)));
    assert!(carried.contains(&("node_modules", false)));
    // NOTE: state directories are quiescent whatever the entry says
    assert!(carried.contains(&(".devenv/state/postgres", true)));
    assert_eq!(cfg.auto_include_bytes("other"), 10 << 20);
    assert_eq!(cfg.auto_include_bytes("tsandrini"), 500 << 20);
    assert_eq!(WorkspaceConfig::bundle_of("a/b/c"), "a");
    assert!(valid_unit("tsandrini/ccdash") && valid_unit("a") && valid_unit("a/b/c.d"));
    for bad in ["", "a/.git/b", "a/../b", "/a", "a/", ".git"] {
        assert!(!valid_unit(bad), "{bad}");
    }
    assert!(valid_host("navibundle") && valid_host("navi-dev.2"));
    for bad in ["", "diverged", "held", ".x", "a/b", "a b"] {
        assert!(!valid_host(bad), "{bad}");
    }
}

/// A machine with the home `home` and the workspace root `root`.
fn place(home: &str, root: Option<&str>) -> Place {
    Place {
        home: Some(home.into()),
        root: root.map(str::to_owned),
    }
}

fn located(ws: &str, project: Option<&str>) -> Option<(String, Option<String>)> {
    Some((ws.to_owned(), project.map(str::to_owned)))
}

#[test]
fn one_machine_s_table_names_workspaces_after_their_directories() {
    let ws = Workspaces::new(
        &["~/PB/meteopress".into(), "/srv/PB/tsandrini/".into()],
        "/home/u",
    );
    assert_eq!(ws.names(), ["meteopress", "tsandrini"]);
    assert!(!ws.outside("any", "/x").contains("has none"));
    let empty = Workspaces::new(&[], "/home/u");
    assert!(empty.outside("any", "/x").contains("has none yet"));
    assert_eq!(
        ws.dir("meteopress").as_deref(),
        Some("/home/u/PB/meteopress")
    );
    let at = |cwd: &str| ws.locate("any", cwd);
    assert_eq!(at("/home/u/PB/meteopress-old"), None);
    assert_eq!(
        at("/home/u/PB/meteopress/radar/src"),
        located("meteopress", Some("radar"))
    );
    assert_eq!(at("/srv/PB/tsandrini/"), located("tsandrini", None));
    // a worktree stands for its repository
    assert_eq!(
        at("/home/u/PB/meteopress/radar/.claude/worktrees/fix/src"),
        located("meteopress", Some("radar"))
    );
    assert_eq!(
        at("/srv/PB/tsandrini/.claude/worktrees/harness"),
        located("tsandrini", None)
    );
    // an entry that names no directory is left out
    let odd = ["~", "../up", "  ", "rel"].map(str::to_owned);
    assert!(Workspaces::new(&odd, "/home/u").names().is_empty());
}

#[test]
fn windows_directories_match_windows_cwds() {
    let ws = Workspaces::new(
        &[r"C:\Users\u\PB\meteopress\".into(), "~/PB/tsandrini".into()],
        r"C:\Users\u",
    );
    assert_eq!(
        ws.dir("meteopress").as_deref(),
        Some("C:/Users/u/PB/meteopress")
    );
    assert_eq!(
        ws.dir("tsandrini").as_deref(),
        Some("C:/Users/u/PB/tsandrini")
    );
    let at = |cwd: &str| ws.locate("any", cwd);
    assert_eq!(
        at(r"C:\Users\u\PB\meteopress\radar\src"),
        located("meteopress", Some("radar"))
    );
    assert_eq!(at(r"C:\Users\u\PB\meteopress-old"), None);
    // NOTE: Windows ignores case; the project keeps the cwd's
    assert_eq!(
        at(r"c:\users\U\pb\Meteopress\Radar"),
        located("meteopress", Some("Radar"))
    );
    assert_eq!(slashed(r"\\nas\PB"), "//nas/PB");
    // NOTE: any letter's case, also one whose lower case is shorter (the Kelvin sign)
    let czech = Workspaces::new(
        &[r"C:\Users\u\Účty".into(), "C:\\Users\\u\\\u{212a}".into()],
        "/",
    );
    assert_eq!(
        czech.locate("any", r"c:\users\U\účty\Projekt\src"),
        located("Účty", Some("Projekt"))
    );
    assert_eq!(
        czech.locate("any", r"C:\Users\u\k\p").unwrap().1,
        Some("p".into())
    );
    assert_eq!(after_key(r"C:\Ú\x", "c:/ú".len()), Some(r"\x"));
    assert_eq!(after_key("/a/b", 2), Some("/b"));
    // NOTE: a drive's root keeps its slash; a POSIX `//` is `/`
    let roots = Workspaces::new(&[r"C:\".into(), "//srv/Data/".into()], "/home/u");
    let dir_of = |cwd: &str| roots.dir_of("any", cwd);
    assert_eq!(dir_of(r"c:\Users\x").as_deref(), Some("C:/"));
    assert_eq!(
        roots.locate("any", r"C:\Users\x").unwrap().1,
        Some("Users".into())
    );
    assert_eq!(dir_of("/srv/Data/x").as_deref(), Some("/srv/Data"));
    assert_eq!(dir_of("/srv/data/x"), None, "case counts on Linux");
    // NOTE: a project under a root: no doubled slash, which would read as a share
    assert_eq!(join("C:/", "proj"), "C:/proj");
    assert_eq!(join("/", "proj"), "/proj");
    assert_eq!(join("/home/u/w", "proj"), "/home/u/w/proj");
    let root = join(&dir_of(r"C:\proj\src").unwrap(), "proj");
    assert!(crate::claims::within("C:/proj/src", &root), "{root}");
    assert_eq!(slashed(r"/home/u/a\b"), r"/home/u/a\b");
}

#[test]
fn a_workspace_is_where_a_record_says_on_each_machine() {
    let ws = Workspaces::default();
    ws.place("alice", place("/home/alice/", Some("/home/alice/src")));
    ws.place("win", place(r"C:\Users\Bob", None));
    ws.place("twin", place("/home/alice", None));
    let kept = [
        Kept::active(
            "work",
            "~/code/work",
            vec![
                Held::on("alice", "/home/alice/code/work"),
                Held::on("win", r"C:\Users\Bob\code\work"),
            ],
        ),
        Kept::active(
            "acme",
            "clients/acme",
            vec![Held::on("alice", "/home/alice/src/clients/acme")],
        ),
        Kept::active("later", "~/later", Vec::new()),
    ];
    assert!(ws.set(&kept));
    assert!(!ws.set(&kept), "said again, nothing changed");
    assert_eq!(ws.names(), ["work", "acme", "later"]);

    assert_eq!(
        ws.locate("win", r"c:\users\bob\code\work\Proj\src"),
        located("work", Some("Proj"))
    );
    assert_eq!(
        ws.locate("alice", "/home/alice/src/clients/acme/site"),
        located("acme", Some("site"))
    );
    // the very same path on a machine without a record is nothing of it
    assert_eq!(ws.locate("twin", "/home/alice/code/work/p"), None);
    assert_eq!(ws.dir_on("twin", "work"), None);
    assert!(ws.of_host("twin").is_empty());
    let said = ws.outside("twin", "/home/alice/code/work/p");
    assert!(
        said.contains("not known to be the workspace work"),
        "{said}"
    );
    let said = ws.outside("twin", "/elsewhere");
    assert!(said.ends_with("outside every ccdash workspace"), "{said}");
    // … nor on one the owner left out, which is not asked about either
    let mut left = kept.clone();
    left[0].left_out = vec!["twin".into()];
    ws.set(&left);
    let said = ws.outside("twin", "/home/alice/code/work/p");
    assert!(said.ends_with("outside every ccdash workspace"), "{said}");

    // a path below a machine's root, as the workspace sync names a unit
    let unit = |host: &str, path: &str| ws.below_root(host, path);
    assert_eq!(
        unit(
            "alice",
            "/home/alice/src/clients/acme/.claude/worktrees/fix/"
        ),
        Some("clients/acme/.claude/worktrees/fix".into())
    );
    assert_eq!(unit("alice", "/home/alice/src"), None);
    assert_eq!(unit("alice", "/home/alice/srcs/x"), None);
    assert_eq!(unit("win", r"C:\Users\Bob\code\work"), None, "no root");
    assert_eq!(unit("nobody", "/home/alice/src/x"), None);
    assert_eq!(
        ws.locate_unit("clients/acme/site"),
        located("acme", Some("site"))
    );

    assert_eq!(
        ws.dir_on("win", "work").as_deref(),
        Some("C:/Users/Bob/code/work")
    );
    let names =
        |host: &str| -> Vec<String> { ws.of_host(host).into_iter().map(|w| w.name).collect() };
    assert_eq!(names("alice"), ["work", "acme"]);
    assert_eq!(names("win"), ["work"]);
    assert_eq!(ws.entries().len(), 3);

    // where a session ran, as another machine has it
    let on = |from: &str, cwd: &str, to: &str| ws.on((from, cwd), 5, to);
    assert_eq!(
        on("alice", "/home/alice/code/work/proj/src", "win").as_deref(),
        Some("C:/Users/Bob/code/work/proj/src")
    );
    assert_eq!(
        on("win", r"C:\Users\Bob\code\work", "alice").as_deref(),
        Some("/home/alice/code/work")
    );
    let own = "/home/alice/code/work/p";
    assert_eq!(on("alice", own, "alice").as_deref(), Some(own));
    let acme = "/home/alice/src/clients/acme/x";
    assert_eq!(
        on("alice", acme, "win").as_deref(),
        Some(acme),
        "that machine has no directory to take it to"
    );
    assert_eq!(on("alice", "/elsewhere", "win"), None);

    // every holder sees a change
    let held = ws.clone();
    held.set(&kept[1..]);
    assert_eq!(ws.names(), ["acme", "later"]);
}

#[test]
fn the_same_place_on_two_machines() {
    let ws = Workspaces::default();
    ws.set(&[
        Kept::active(
            "work",
            "~/code/work",
            vec![
                Held::on("alice", "/home/alice/code/work"),
                Held::on("win", r"C:\Users\Bob\code\work"),
            ],
        ),
        Kept::active(
            "shared",
            "/srv/shared",
            vec![Held::on("alice", "/srv/shared")],
        ),
    ]);
    let a = |path: &str| ws.below("alice", path).unwrap();
    let w = |path: &str| ws.below("win", path).unwrap();
    assert_eq!(a("/home/alice/code/work").rest, "");
    assert_eq!(a("/home/alice/code/work/p/src/").rest, "p/src");
    assert!(w(r"C:\Users\Bob\code\work\p\src\hub.rs").within(&a("/home/alice/code/work/p/src")));
    assert!(a("/home/alice/code/work/p/src").within(&w(r"c:\users\bob\code\work\P\SRC")));
    assert!(a("/home/alice/code/work/p").within(&a("/home/alice/code/work")));
    assert!(!a("/home/alice/code/work/p/srcs/x").within(&w(r"C:\Users\Bob\code\work\p\src")));
    assert!(!a("/home/alice/code/work/p").within(&a("/home/alice/code/work/p/src")));
    assert!(!a("/srv/shared/p/src").within(&a("/home/alice/code/work/p/src")));
    assert!(
        !a("/home/alice/code/work/P").within(&a("/home/alice/code/work/p")),
        "case counts on Linux"
    );
    assert_eq!(ws.below("alice", "/elsewhere/p"), None);
    assert_eq!(ws.below("win", "/srv/shared/p"), None, "alice's alone");
}

#[test]
fn a_linked_directory_is_known_by_where_it_leads() {
    let linked = Held {
        real: Some("/disk/acme".into()),
        ..Held::on("desk", "/home/me/code/acme")
    };
    let ws = Workspaces::default();
    ws.set(&[Kept::active("acme", "~/code/acme", vec![linked])]);
    for cwd in ["/home/me/code/acme/shop", "/disk/acme/shop"] {
        assert_eq!(
            ws.locate("desk", cwd),
            located("acme", Some("shop")),
            "{cwd}"
        );
    }
    // one directory all the same, by the path it was given
    assert_eq!(
        ws.dir_on("desk", "acme").as_deref(),
        Some("/home/me/code/acme")
    );
    let told = ws.of_host("desk");
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].real.as_deref(), Some("/disk/acme"));
    let there = Workspaces::from_entries(&told);
    assert_eq!(
        there.locate("any", "/disk/acme/shop"),
        located("acme", Some("shop"))
    );
    assert_eq!(
        ws.clash("desk", "/disk/acme", None, None),
        Some(Clash::Same("acme".into())),
        "the same directory cannot be a second workspace"
    );
    assert_eq!(
        ws.clash("desk", "/home/me/link", Some("/disk/acme/shop"), None),
        Some(Clash::Inside("acme".into()))
    );
}

#[test]
fn what_ran_in_a_directory_is_placed_by_whose_it_was_then() {
    let ws = Workspaces::default();
    ws.place("desk", place("/home/me", None));
    ws.place("twin", place("/home/me", None));
    ws.place("mac", place("/Users/me", None));
    let old = Held {
        since: 10,
        until: Some(100),
        ..Held::on("desk", "/home/me/code/acme")
    };
    let moved = Held {
        since: 100,
        ..Held::on("desk", "/home/me/work/acme")
    };
    let other = Held {
        since: 200,
        ..Held::on("desk", "/home/me/code/acme")
    };
    ws.set(&[
        Kept::active("acme", "~/work/acme", vec![old, moved]),
        Kept::active("fresh", "~/code/acme", vec![other]),
    ]);
    let cwd = "/home/me/code/acme/shop";
    let at = |host: &str, cwd: &str, at: i64| ws.locate_at(host, cwd, at).map(|(ws, _)| ws);
    assert_eq!(at("desk", cwd, 50).as_deref(), Some("acme"));
    assert_eq!(
        at("desk", cwd, 5).as_deref(),
        Some("acme"),
        "from before it was a workspace: the first one there has it"
    );
    assert_eq!(at("desk", cwd, 250).as_deref(), Some("fresh"));
    assert_eq!(
        ws.locate("desk", cwd).unwrap().0,
        "fresh",
        "now it is the other's"
    );
    // it goes on where the directory is now, on the same machine too
    assert_eq!(
        ws.on(("desk", cwd), 50, "desk").as_deref(),
        Some("/home/me/work/acme/shop")
    );
    // a transcript a machine merely brought along: by the machine it ran on
    assert_eq!(at("mac", cwd, 50).as_deref(), Some("acme"));
    assert_eq!(at("gone", cwd, 50).as_deref(), Some("acme"));
    // but a machine whose own directory of that path is known to be none
    let twins = "/home/me/work/acme/shop";
    assert_eq!(at("twin", twins, 150), None);
    assert_eq!(at("mac", twins, 150).as_deref(), Some("acme"));
}

#[test]
fn sql_scope_matches_rust() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE workspaces (id INTEGER PRIMARY KEY, identifier TEXT NOT NULL);
            INSERT INTO workspaces (identifier) VALUES ('a'), ('b'), ('c');
        CREATE TABLE machines (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
            INSERT INTO machines VALUES (5, 'h'), (6, 'other');",
    )
    .unwrap();
    let hit = |workspace: Option<&str>, scope: Option<&[&str]>, hosts: Option<&[&str]>| -> bool {
        let scope = Scope {
            since: 0,
            until: 0,
            now: 0,
            workspaces: scope.map(|all| all.iter().map(|w| (*w).to_owned()).collect()),
            hosts: hosts.map(|all| all.iter().map(|h| (*h).to_owned()).collect()),
        };
        let sql: bool = conn
            .query_row(
                &format!(
                    "SELECT COALESCE({IN_SCOPE}, 0) FROM (SELECT 5 AS machine_id,
                        (SELECT id FROM workspaces WHERE identifier = :ws) AS workspace_id) x"
                ),
                named_params! {
                    ":ws": workspace,
                    ":workspaces": scope.workspaces_param(),
                    ":hosts": scope.hosts_param()
                },
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sql, scope.covers("h", workspace), "{workspace:?}");
        sql
    };
    assert!(hit(Some("a"), Some(&["a", "b"]), None));
    assert!(!hit(Some("c"), Some(&["a", "b"]), None));
    assert!(!hit(Some("a"), Some(&[]), None));
    assert!(hit(Some("a"), None, None));
    // outside every workspace
    assert!(!hit(None, Some(&["a"]), None));
    assert!(hit(None, None, None));
    assert!(hit(Some("a"), Some(&["a"]), Some(&["h"])));
    assert!(hit(Some("a"), Some(&["a"]), Some(&["other", "h"])));
    assert!(!hit(Some("a"), Some(&["a"]), Some(&["other"])));
}

#[test]
fn a_workspace_has_a_name_beside_its_identifier() {
    let ws = Workspaces::default();
    let mut shop = Kept::active(
        "shop",
        "~/code/acme",
        vec![Held::on("desk", "/home/me/code/acme")],
    );
    shop.name = "Acme's shop (EU)".into();
    ws.set(std::slice::from_ref(&shop));
    assert_eq!(ws.names(), ["shop"]);
    assert_eq!(ws.labels()[0].name, "Acme's shop (EU)");
    assert_eq!(ws.name_of("shop"), "Acme's shop (EU)");
    assert_eq!(ws.name_of("none"), "none");
    assert_eq!(
        ws.locate("desk", "/home/me/code/acme/billing/src"),
        located("shop", Some("billing"))
    );
    shop.name = "Shop".into();
    assert!(ws.set(&[shop]), "another name is a change");
}

#[test]
fn an_archived_workspace_is_found_by_its_paths_alone() {
    let ws = Workspaces::default();
    let held = |id: &str| Kept::active(id, "", vec![Held::on("desk", &format!("/w/{id}"))]);
    ws.set(&[
        held("a"),
        Kept {
            name: "Bee".into(),
            reach: Reach::Archived,
            ..held("b")
        },
    ]);
    assert_eq!(ws.names(), ["a"]);
    assert_eq!(ws.kept_names(), ["a", "b"]);
    assert!(ws.is_archived("b") && !ws.is_archived("a"));
    assert!(ws.is_active("a") && !ws.is_active("b"));
    assert_eq!((ws.dir("b"), ws.dir_on("desk", "b")), (None, None));
    assert_eq!(ws.of_host("desk").len(), 1, "a machine is not sent it");
    assert_eq!(ws.entries().len(), 1);
    // NOTE: a private project in it is told by this
    assert_eq!(
        ws.locate("desk", "/w/b/secret/src"),
        located("b", Some("secret"))
    );
    let said = ws.outside("desk", "/w/b/secret");
    assert!(said.contains("Bee is archived"), "{said}");
    assert!(ws.outside("desk", "/w/c").contains("outside every"));
}

#[test]
fn a_deleted_workspace_leaves_its_private_projects_paths() {
    let ws = Workspaces::default();
    let trace = |path: &str| Kept {
        reach: Reach::Trace(["Secret".to_owned()].into()),
        ..Kept::active(
            "b",
            "",
            vec![Held {
                since: 10,
                until: Some(100),
                ..Held::on("desk", path)
            }],
        )
    };
    ws.set(&[trace("/w/b")]);
    assert!(ws.names().is_empty() && ws.kept_names().is_empty());
    let secret = located("b", Some("Secret"));
    assert_eq!(ws.locate("desk", "/w/b/Secret/src"), secret);
    for at in [5, 50, 500] {
        assert_eq!(ws.locate_at("desk", "/w/b/Secret/src", at), secret, "{at}");
    }
    for open in ["/w/b/open", "/w/b/Secret2", "/w/b"] {
        assert_eq!(ws.locate("desk", open), None, "{open}");
    }
    assert_eq!(
        ws.clash("desk", "/w/b", None, None),
        None,
        "its place is free"
    );
    ws.set(&[trace(r"C:\w\b")]);
    assert!(ws.locate("desk", r"c:\W\B\secret\src").is_some());
    // a new workspace there has what runs in it from then on, not what ran before
    let new = Held {
        since: 200,
        ..Held::on("desk", "/w/b")
    };
    ws.set(&[trace("/w/b"), Kept::active("new", "/w/b", vec![new])]);
    assert_eq!(ws.locate("desk", "/w/b/Secret").unwrap().0, "new");
    assert_eq!(ws.locate_at("desk", "/w/b/Secret", 50).unwrap().0, "b");
    assert_eq!(ws.locate_at("desk", "/w/b/Secret", 300).unwrap().0, "new");
}

#[test]
fn a_directory_is_kept_as_every_machine_understands_it() {
    let ws = Workspaces::default();
    ws.place("desk", place("/home/me", None));
    ws.place("win", place(r"C:\Users\me", None));
    let on = |host: &str, typed: &str| ws.entry_on(host, typed);
    assert_eq!(on("desk", "/home/me/code/acme/").unwrap(), "~/code/acme");
    assert_eq!(on("desk", " ~/code/acme ").unwrap(), "~/code/acme");
    assert_eq!(on("desk", "/srv/acme").unwrap(), "/srv/acme");
    assert_eq!(on("desk", "clients/acme").unwrap(), "clients/acme");
    assert_eq!(on("win", r"c:\users\ME\code\Acme").unwrap(), "~/code/Acme");
    assert_eq!(on("win", r"D:\work").unwrap(), "D:/work");
    assert_eq!(on("unknown", "/home/me/x").unwrap(), "/home/me/x");
    for whole in ["~", "~/", "/", "/home", "/home/me", "", "~/..", "a/../b"] {
        assert!(on("desk", whole).is_err(), "{whole:?}");
    }
    assert!(on("win", r"C:\").is_err());
    let at = |host: &str, dir: &str| ws.resolve_on(host, dir);
    assert_eq!(
        at("desk", "~/code/acme").as_deref(),
        Some("/home/me/code/acme")
    );
    assert_eq!(at("unknown", "~/code/acme"), None);
    assert_eq!(at("unknown", "/srv/a").as_deref(), Some("/srv/a"));
}

#[test]
fn workspaces_lie_side_by_side_on_each_machine() {
    let ws = Workspaces::default();
    ws.set(&[
        Kept::active("a", "~/pb/a", vec![Held::on("desk", "/home/me/pb/a")]),
        Kept {
            reach: Reach::Archived,
            ..Kept::active("old", "~/old", vec![Held::on("desk", "/home/me/old")])
        },
        Kept::active(
            "gone",
            "~/gone",
            vec![Held {
                until: Some(9),
                ..Held::on("desk", "/home/me/gone")
            }],
        ),
    ]);
    let clash = |path: &str| ws.clash("desk", path, None, None);
    assert_eq!(clash("/home/me/pb/a/"), Some(Clash::Same("a".into())));
    assert_eq!(clash("/home/me/pb/a/x"), Some(Clash::Inside("a".into())));
    assert_eq!(clash("/home/me/pb"), Some(Clash::Around("a".into())));
    assert_eq!(clash("/home/me/old/x"), Some(Clash::Inside("old".into())));
    assert_eq!(clash("/home/me/pb/ab"), None);
    assert_eq!(clash("/home/me/gone"), None, "it moved away from there");
    assert_eq!(ws.clash("lap", "/home/me/pb/a", None, None), None);
    let own = ws.clash("desk", "/home/me/pb/a", None, Some("a"));
    assert_eq!(own, None, "its own place");
}
