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

#[test]
fn names_and_lookup() {
    let ws = Workspaces::new(
        &["~/PB/meteopress".into(), "/srv/PB/tsandrini/".into()],
        "/home/u",
    );
    assert_eq!(ws.names(), ["meteopress", "tsandrini"]);
    assert!(!ws.outside("/x").contains("has none"));
    assert!(
        Workspaces::new(&[], "/home/u")
            .outside("/x")
            .contains("has none yet")
    );
    assert_eq!(
        ws.dir("meteopress").as_deref(),
        Some("/home/u/PB/meteopress")
    );
    assert_eq!(
        ws.of("/home/u/PB/meteopress/radar"),
        Some("meteopress".into())
    );
    assert_eq!(ws.of("/home/u/PB/meteopress-old"), None);
    assert_eq!(ws.of("/srv/PB/tsandrini"), Some("tsandrini".into()));
    assert_eq!(
        ws.locate("/home/u/PB/meteopress/radar/src"),
        Some(("meteopress".into(), Some("radar".into())))
    );
    assert_eq!(
        ws.locate("/srv/PB/tsandrini/"),
        Some(("tsandrini".into(), None))
    );
    // a worktree stands for its repository
    assert_eq!(
        ws.locate("/home/u/PB/meteopress/radar/.claude/worktrees/fix/src"),
        Some(("meteopress".into(), Some("radar".into())))
    );
    assert_eq!(
        ws.locate("/srv/PB/tsandrini/.claude/worktrees/harness"),
        Some(("tsandrini".into(), None))
    );
}

#[test]
fn windows_directories_match_windows_cwds() {
    let ws = Workspaces::new(
        &[r"C:\Users\u\PB\meteopress\".into(), "~/PB/tsandrini".into()],
        r"C:\Users\u",
    );
    assert_eq!(ws.names(), ["meteopress", "tsandrini"]);
    assert_eq!(
        ws.dir("meteopress").as_deref(),
        Some("C:/Users/u/PB/meteopress")
    );
    assert_eq!(
        ws.dir("tsandrini").as_deref(),
        Some("C:/Users/u/PB/tsandrini")
    );
    assert_eq!(
        ws.locate(r"C:\Users\u\PB\meteopress\radar\src"),
        Some(("meteopress".into(), Some("radar".into())))
    );
    assert_eq!(ws.of(r"C:\Users\u\PB\meteopress-old"), None);
    // NOTE: one workspace, a directory per machine
    let both = Workspaces::new(&["/home/u/w".into(), r"C:\Users\u\w".into()], "/home/u");
    assert_eq!(both.names(), ["w"]);
    assert_eq!(both.dirs("w"), ["/home/u/w", "C:/Users/u/w"]);
    assert_eq!(
        both.dir_of(r"C:\Users\u\w\p").as_deref(),
        Some("C:/Users/u/w")
    );
    assert_eq!(both.dir_of("/home/u/w/p").as_deref(), Some("/home/u/w"));
    assert_eq!(both.dir_of("/elsewhere"), None);
    assert_eq!(both.elsewhere("/home/u/w/p"), ["C:/Users/u/w/p"]);
    assert_eq!(both.elsewhere(r"C:\Users\u\w"), ["/home/u/w"]);
    assert!(both.elsewhere("/elsewhere").is_empty());
    // NOTE: Windows ignores case; the project keeps the cwd's
    assert_eq!(
        ws.locate(r"c:\users\U\pb\Meteopress\Radar"),
        Some(("meteopress".into(), Some("Radar".into())))
    );
    assert_eq!(slashed(r"\\nas\PB"), "//nas/PB");
    // NOTE: any letter's case, also one whose lower case is shorter (the Kelvin sign)
    let czech = Workspaces::new(
        &[r"C:\Users\u\Účty".into(), "C:\\Users\\u\\\u{212a}".into()],
        "/",
    );
    assert_eq!(
        czech.locate(r"c:\users\U\účty\Projekt\src"),
        Some(("Účty".into(), Some("Projekt".into())))
    );
    assert_eq!(czech.locate(r"C:\Users\u\k\p").unwrap().1, Some("p".into()));
    assert_eq!(after_key(r"C:\Ú\x", "c:/ú".len()), Some(r"\x"));
    assert_eq!(after_key("/a/b", 2), Some("/b"));
    // NOTE: a drive's root keeps its slash; a POSIX `//` is `/`
    let roots = Workspaces::new(&[r"C:\".into(), "//srv/Data/".into()], "/home/u");
    assert_eq!(roots.dir_of(r"c:\Users\x").as_deref(), Some("C:/"));
    assert_eq!(roots.locate(r"C:\Users\x").unwrap().1, Some("Users".into()));
    assert_eq!(roots.dir_of("/srv/Data/x").as_deref(), Some("/srv/Data"));
    assert_eq!(roots.dir_of("/srv/data/x"), None, "case counts on Linux");
    // NOTE: a project under a root: no doubled slash, which would read as a share
    assert_eq!(join("C:/", "proj"), "C:/proj");
    assert_eq!(join("/", "proj"), "/proj");
    assert_eq!(join("/home/u/w", "proj"), "/home/u/w/proj");
    let root = join(&roots.dir_of(r"C:\proj\src").unwrap(), "proj");
    assert!(crate::claims::within("C:/proj/src", &root), "{root}");
    assert_eq!(slashed(r"/home/u/a\b"), r"/home/u/a\b");
}

#[test]
fn entries_stand_for_each_machine_s_own_directory() {
    let place = |home: &str, root: Option<&str>| Place {
        home: Some(home.into()),
        root: root.map(str::to_owned),
    };
    let ws = Workspaces::configured(&[
        "/srv/shared/".into(),
        "~/code/work".into(),
        r"clients\acme".into(),
        "~".into(),
        "../up".into(),
        "  ".into(),
    ]);
    // NOTE: before any machine: the path of its own, and every name
    assert_eq!(ws.names(), ["shared", "work", "acme"]);
    assert_eq!(ws.of("/srv/shared/p"), Some("shared".into()));
    assert_eq!(ws.of("/home/alice/code/work/p"), None);
    assert_eq!(ws.dir("work"), None);

    let alice = place("/home/alice/", Some("/home/alice/src"));
    assert!(ws.place("alice", alice.clone()));
    assert!(!ws.place("alice", alice), "said again, nothing moved");
    assert!(ws.place("win", place(r"C:\Users\Bob", None)));
    assert_eq!(
        ws.dirs("work"),
        ["/home/alice/code/work", "C:/Users/Bob/code/work"]
    );
    assert_eq!(ws.dirs("acme"), ["/home/alice/src/clients/acme"]);
    assert_eq!(
        ws.locate(r"c:\users\bob\code\work\Proj\src"),
        Some(("work".into(), Some("Proj".into())))
    );
    assert_eq!(
        ws.locate("/home/alice/src/clients/acme/site"),
        Some(("acme".into(), Some("site".into())))
    );

    // a path below a machine's root, as the workspace sync names a unit
    assert_eq!(
        ws.below_root(
            "alice",
            "/home/alice/src/clients/acme/.claude/worktrees/fix/"
        ),
        Some("clients/acme/.claude/worktrees/fix".into())
    );
    assert_eq!(ws.below_root("alice", "/home/alice/src"), None);
    assert_eq!(ws.below_root("alice", "/home/alice/srcs/x"), None);
    assert_eq!(
        ws.below_root("win", r"C:\Users\Bob\code\work"),
        None,
        "no root"
    );
    assert_eq!(ws.below_root("nobody", "/home/alice/src/x"), None);

    // NOTE: a machine's directory of a workspace: its own, else a path of its own
    assert_eq!(
        ws.dir_on("win", "work").as_deref(),
        Some("C:/Users/Bob/code/work")
    );
    assert_eq!(ws.dir_on("win", "acme"), None, "no root on that machine");
    assert_eq!(ws.dir_on("win", "shared").as_deref(), Some("/srv/shared"));
    assert_eq!(ws.dir_on("stranger", "work"), None);
    assert_eq!(
        ws.known_dir("win", "work").as_deref(),
        Some("C:/Users/Bob/code/work")
    );
    assert_eq!(
        ws.known_dir("win", "shared").as_deref(),
        Some("/srv/shared")
    );
    assert_eq!(ws.known_dir("win", "acme"), None);
    let two = Workspaces::configured(&["/home/a/w".into(), r"C:\Users\b\w".into()]);
    assert_eq!(two.known_dir("any", "w"), None, "only the machine can tell");
    let names =
        |host: &str| -> Vec<String> { ws.of_host(host).into_iter().map(|w| w.name).collect() };
    assert_eq!(names("alice"), ["shared", "work", "acme"]);
    assert_eq!(names("win"), ["shared", "work"]);

    // NOTE: where a session ran, as another machine has it
    assert_eq!(
        ws.on("win", "/home/alice/code/work/proj/src").as_deref(),
        Some("C:/Users/Bob/code/work/proj/src")
    );
    assert_eq!(
        ws.on("alice", r"C:\Users\Bob\code\work").as_deref(),
        Some("/home/alice/code/work")
    );
    assert_eq!(
        ws.on("alice", "/home/alice/code/work/p").as_deref(),
        Some("/home/alice/code/work/p")
    );
    assert_eq!(
        ws.on("win", "/home/alice/src/clients/acme/x").as_deref(),
        Some("/home/alice/src/clients/acme/x"),
        "that machine has no directory to take it to"
    );
    assert_eq!(
        ws.on("win", "/srv/shared/p").as_deref(),
        Some("/srv/shared/p")
    );
    assert_eq!(ws.on("win", "/elsewhere"), None);

    // NOTE: the same place below a workspace, on machines that keep it elsewhere
    let below = |path: &str| ws.below(path).unwrap();
    assert_eq!(below("/home/alice/code/work").rest, "");
    assert_eq!(below("/home/alice/code/work/p/src/").rest, "p/src");
    assert!(
        below(r"C:\Users\Bob\code\work\p\src\hub.rs").within(&below("/home/alice/code/work/p/src"))
    );
    assert!(below("/home/alice/code/work/p/src").within(&below(r"c:\users\bob\code\work\P\SRC")));
    assert!(below("/home/alice/code/work/p").within(&below("/home/alice/code/work")));
    assert!(
        !below("/home/alice/code/work/p/srcs/x").within(&below(r"C:\Users\Bob\code\work\p\src"))
    );
    assert!(!below("/home/alice/code/work/p").within(&below("/home/alice/code/work/p/src")));
    assert!(!below("/srv/shared/p/src").within(&below("/home/alice/code/work/p/src")));
    assert!(
        !below("/home/alice/code/work/P").within(&below("/home/alice/code/work/p")),
        "case counts on Linux"
    );
    assert_eq!(ws.below("/elsewhere/p"), None);

    // NOTE: a second machine with the same layout: no new directory, but its own
    assert!(!ws.place("twin", place("/home/alice", None)));
    assert_eq!(
        ws.dir_on("twin", "work").as_deref(),
        Some("/home/alice/code/work")
    );
    // NOTE: a home that is no path names nothing
    assert!(!ws.place("odd", place("somewhere", Some("rel/root"))));
    assert_eq!(ws.dir_on("odd", "work"), None);

    // NOTE: every holder sees a machine arrive, and go
    let held = ws.clone();
    assert!(held.place("late", place("/home/late", None)));
    assert_eq!(ws.of("/home/late/code/work/p"), Some("work".into()));
    assert!(ws.displace("late"));
    assert_eq!(held.of("/home/late/code/work/p"), None);
    assert!(!ws.displace("late"));
    assert!(!ws.displace("twin"), "its directory is alice's too");
    assert_eq!(ws.of("/home/alice/code/work"), Some("work".into()));

    // NOTE: collectors get every directory, and map one to their own
    let there = Workspaces::from_entries(&ws.entries());
    assert_eq!(
        there.elsewhere("/home/alice/code/work/p"),
        ["C:/Users/Bob/code/work/p"]
    );
    // NOTE: one machine's table at once keeps `~/` as its home
    let one = Workspaces::new(&["~/w".into(), "rel".into()], "/home/u");
    assert_eq!(one.dirs("w"), ["/home/u/w"]);
    assert_eq!(one.dir_on("any", "w").as_deref(), Some("/home/u/w"));
    assert_eq!(one.dir("rel"), None);
}

#[test]
fn sql_scope_matches_rust() {
    let conn = Connection::open_in_memory().unwrap();
    let list = |dirs: &[&str]| -> Vec<String> { dirs.iter().map(|d| (*d).to_owned()).collect() };
    let within = |cwd: &str, dirs: Option<&[&str]>, except: &[&str]| -> bool {
        let scope = Scope {
            since: 0,
            until: 0,
            now: 0,
            dirs: dirs.map(list),
            except: list(except),
            host: None,
        };
        let sql: bool = conn
            .query_row(
                &format!(
                    "SELECT {IN_SCOPE} FROM (SELECT :cwd AS cwd, :key AS cwd_key, 'h' AS host) x"
                ),
                named_params! {
                    ":cwd": cwd,
                    ":key": path_key(cwd),
                    ":dirs": scope.dirs_param(),
                    ":host": scope.host
                },
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            sql,
            scope.matcher().covers("h", cwd),
            "{cwd} in {dirs:?} except {except:?}"
        );
        sql
    };
    let hit = |cwd: &str, dirs: Option<&[&str]>| within(cwd, dirs, &[]);
    assert!(hit("/a/b_c/d", Some(&["/a/b_c"])));
    assert!(!hit("/a/bxc/d", Some(&["/a/b_c"])));
    assert!(!hit("/a/b_cd", Some(&["/a/b_c"])));
    assert!(hit("/z/y", Some(&["/a/b_c", "/z"])));
    assert!(!hit("/q", Some(&["/a/b_c", "/z"])));
    assert!(!hit("/q", Some(&[])));
    assert!(hit("/anything", None));
    // NOTE: Windows cwds are stored as Windows has them; directories as configured
    assert!(hit(r"C:\Users\u\PB\x", Some(&["C:/Users/u/PB"])));
    assert!(hit(r"c:\users\U\pb", Some(&["C:/Users/u/PB"])));
    assert!(!hit(r"C:\Users\u\PBx", Some(&["C:/Users/u/PB"])));
    assert!(hit(r"\\NAS\PB\y", Some(&["//nas/PB"])));
    assert!(hit(r"C:\Users\u\účty\x", Some(&[r"C:\Users\u\Účty"])));
    assert!(!hit("/A/b_c/d", Some(&["/a/b_c"])));
    assert!(!hit(r"/a/b_c\d", Some(&["/a/b_c"])));
    assert!(hit(r"C:\Users\x", Some(&["C:/"])));
    assert!(hit(r"c:\", Some(&["C:/"])));
    assert!(!hit(r"D:\x", Some(&["C:/"])));
    assert!(hit("/a", Some(&["/"])));
    // NOTE: a directory left out below one that is in: the nearest above counts
    assert!(within("/a/x", Some(&["/a"]), &["/a/in", "/b"]));
    assert!(!within("/a/in", Some(&["/a"]), &["/a/in", "/b"]));
    assert!(!within("/a/in/x", Some(&["/a"]), &["/a/in"]));
    assert!(within("/a/inx", Some(&["/a"]), &["/a/in"]));
    assert!(within("/a/in/x", Some(&["/a/in"]), &["/a"]));
    assert!(!within("/a/x", Some(&["/a/in"]), &["/a"]));
    assert!(
        !within("/a/x", Some(&["/a"]), &["/a"]),
        "left out wins a tie"
    );
    assert!(!within("/b/x", Some(&["/a"]), &["/b"]));
    assert!(within(r"c:\pb\w\x", Some(&["C:/PB/w"]), &["C:/PB"]));
    assert!(!within(
        r"c:\pb\w\in\x",
        Some(&["C:/PB/w"]),
        &["C:/PB/W/In"]
    ));

    let one = Scope {
        since: 0,
        until: 0,
        now: 0,
        dirs: None,
        except: Vec::new(),
        host: Some("h".into()),
    };
    let on = |host: &str| -> bool {
        conn.query_row(
            &format!("SELECT {IN_SCOPE} FROM (SELECT '/w' AS cwd, NULL AS cwd_key, :h AS host) x"),
            named_params! {":h": host, ":dirs": one.dirs_param(), ":host": one.host},
            |r| r.get(0),
        )
        .unwrap()
    };
    assert!(on("h") && one.matcher().covers("h", "/w"));
    assert!(!on("other") && !one.matcher().covers("other", "/w"));
}
