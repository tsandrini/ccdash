use super::*;

#[test]
fn finds_units_at_depth_and_bundle_roots() {
    let root = std::env::temp_dir().join(format!("ccdash-units-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for d in [
        "tsandrini/.git",
        "tsandrini/ccdash/.git",
        "tsandrini/notes",
        "tsandrini/.claude",
        "meteopress/radar/.git/objects",
        "meteopress/tmp/x",
        ".hidden/repo/.git",
    ] {
        fs::create_dir_all(root.join(d)).unwrap();
    }
    fs::write(root.join("tsandrini/README"), "x").unwrap();
    fs::write(root.join("meteopress/tmp/x/f"), "0123").unwrap();
    let found = discover(&root, 2);
    assert!(found.iter().all(|f| f.unsyncable.is_none()));
    let ids: Vec<(&str, UnitKind)> = found.iter().map(|f| (f.id.as_str(), f.kind)).collect();
    // NOTE: `.claude` and `notes` are part of the tsandrini root repository
    assert_eq!(
        ids,
        vec![
            (".hidden/repo", UnitKind::Git),
            ("meteopress/radar", UnitKind::Git),
            ("meteopress/tmp", UnitKind::Plain),
            ("tsandrini", UnitKind::Git),
            ("tsandrini/ccdash", UnitKind::Git),
        ]
    );
    let layout = Layout::rooted(root.clone(), root.join("state"));
    assert_eq!(
        layout
            .site("tsandrini/ccdash", UnitKind::Git)
            .git_dir()
            .unwrap(),
        root.join("tsandrini/ccdash/.git")
    );
    assert_eq!(
        layout
            .site("tsandrini/notes", UnitKind::Plain)
            .git_dir()
            .unwrap(),
        root.join("state/tsandrini/notes.git")
    );
    fs::create_dir_all(root.join("main/.git/worktrees/wt")).unwrap();
    fs::create_dir_all(root.join("wt")).unwrap();
    fs::write(root.join("wt/.git"), "gitdir: ../main/.git/worktrees/wt\n").unwrap();
    assert!(layout.site("wt", UnitKind::Git).git_dir().is_err());
    let wt = discover(&root, 1)
        .into_iter()
        .find(|f| f.id == "wt")
        .unwrap();
    assert_eq!(
        wt.unsyncable.as_deref(),
        Some(
            format!(
                "a linked worktree of {}",
                root.join("wt").join("../main").display()
            )
            .as_str()
        )
    );
    fs::create_dir_all(root.join("main/.git/modules/sub")).unwrap();
    fs::create_dir_all(root.join("main/sub")).unwrap();
    fs::write(root.join("main/sub/.git"), "gitdir: ../.git/modules/sub\n").unwrap();
    assert_eq!(
        layout.site("main/sub", UnitKind::Git).git_dir().unwrap(),
        root.join("main/sub/../.git/modules/sub")
    );
    let (files, bytes) = size_of(&root.join("meteopress/tmp"), &["x".into()]);
    assert_eq!((files, bytes), (0, 0));
    let (files, bytes) = size_of(&root.join("meteopress/tmp"), &["node_modules".into()]);
    assert_eq!((files, bytes), (1, 4));
    fs::create_dir_all(root.join("meteopress/tmp/node_modules/pkg/node_modules")).unwrap();
    fs::write(root.join("meteopress/tmp/node_modules/pkg/i.js"), "12345").unwrap();
    fs::write(
        root.join("meteopress/tmp/node_modules/pkg/node_modules/j.js"),
        "12",
    )
    .unwrap();
    let m = measure(&root.join("meteopress/tmp"), &["node_modules".into()], true);
    assert_eq!((m.files, m.bytes), (1, 4));
    // NOTE: a nested excluded directory counts under the outer name
    assert_eq!(m.excluded, BTreeMap::from([("node_modules".to_owned(), 7)]));
    assert!(excluded_name("result-3", &["result-*".into()]));
    assert!(!excluded_name(
        "src",
        &["node_modules".into(), "a/b".into()]
    ));
    fs::write(root.join("tsandrini/.git/index.lock"), "").unwrap();
    assert_eq!(
        blocker(&root.join("tsandrini/.git")),
        Some("git is running (index.lock)")
    );
    assert_eq!(blocker(&root.join("tsandrini/ccdash/.git")), None);
    fs::remove_dir_all(&root).unwrap();
}

/// Without a root a unit's id starts with a workspace's name and goes
/// on below this machine's directory of it; the repositories that can
/// have worktrees are a workspace's own directory and those directly
/// under it.
#[test]
fn without_a_root_units_are_found_through_the_workspaces() {
    let root = std::env::temp_dir().join(format!("ccdash-rootless-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for d in [
        "code/work/.git",
        "code/work/app/.git",
        "code/work/notes",
        "code/work/.hidden/.git",
        "code/work/deep/inner/.git",
        "other/solo/.git",
    ] {
        fs::create_dir_all(root.join(d)).unwrap();
    }
    // a linked worktree directly under a workspace is no repository
    fs::create_dir_all(root.join("code/work/wt")).unwrap();
    fs::write(
        root.join("code/work/wt/.git"),
        "gitdir: ../app/.git/worktrees/wt\n",
    )
    .unwrap();
    let layout = Layout::by_workspace(root.join("state"));
    assert!(layout.repositories().is_empty(), "no workspace named yet");
    assert!(!layout.unit_dir("work/app").exists());
    let dirs = || {
        [
            ("work".to_owned(), root.join("code/work")),
            ("solo".to_owned(), root.join("other/solo")),
        ]
    };
    assert!(layout.set_workspaces(dirs()));
    assert!(!layout.set_workspaces(dirs()), "the same again");
    assert_eq!(layout.unit_dir("work"), root.join("code/work"));
    assert_eq!(
        layout.unit_dir("work/app/.claude/worktrees/fix"),
        root.join("code/work/app/.claude/worktrees/fix")
    );
    assert_eq!(
        layout.repositories(),
        [
            ("solo".to_owned(), root.join("other/solo")),
            ("work".to_owned(), root.join("code/work")),
            ("work/app".to_owned(), root.join("code/work/app")),
        ]
    );
    // a workspace this machine has no directory of
    let nowhere = layout.unit_dir("elsewhere/app/.claude/worktrees/fix");
    assert!(nowhere.starts_with(root.join("state")) && !nowhere.exists());
    fs::remove_dir_all(&root).unwrap();
}

/// The default names are the ones the sync has always used, and the
/// hub's side of every refspec stays the same under other names.
#[test]
fn ref_names_default_to_the_hubs_and_map_others_onto_them() {
    let refs = RefNames::default();
    assert_eq!(refs.chain("navi"), "refs/sync/navi");
    assert_eq!(refs.held("navi"), "refs/sync/held/navi");
    assert_eq!(
        refs.diverged("flat", "refs/heads/fix/a"),
        "refs/sync/diverged/flat/fix/a"
    );
    assert_eq!(refs.chains(), "refs/sync/");
    assert_eq!(refs.chain_host("refs/sync/flat"), Some("flat"));
    for other in [
        "refs/sync/diverged/flat/main",
        "refs/sync/held/navi",
        "refs/sync-tips/flat/heads/main",
        "refs/sync/",
        "refs/heads/main",
    ] {
        assert_eq!(refs.chain_host(other), None, "{other}");
    }
    assert_eq!(
        refs.fetch("navi"),
        [
            "+refs/sync/*:refs/sync/*",
            "^refs/sync/navi",
            "^refs/sync/diverged/*",
            "^refs/sync/held/*",
            "+refs/sync-tips/*:refs/sync-tips/*",
            "^refs/sync-tips/navi/*",
        ]
    );
    assert_eq!(
        refs.push("navi", &[(0, "abc".into())]),
        [
            "+refs/sync/navi:refs/sync/navi",
            "+refs/heads/*:refs/sync-tips/navi/heads/*",
            "+refs/tags/*:refs/sync-tips/navi/tags/*",
            "+refs/remotes/*:refs/sync-tips/navi/remotes/*",
            "+abc:refs/sync-tips/navi/stash/0",
        ]
    );

    let own = RefNames::worktree();
    assert_eq!(own.chain("navi"), "refs/worktree/sync/navi");
    assert_eq!(own.held("navi"), "refs/worktree/sync/held/navi");
    assert_eq!(own.chain_host("refs/worktree/sync/flat"), Some("flat"));
    assert_eq!(own.chain_host("refs/sync/flat"), None);
    assert_eq!(
        own.fetch("navi")[0],
        "+refs/sync/*:refs/worktree/sync/*",
        "the hub's names on the left"
    );
    assert_eq!(own.fetch("navi")[1], "^refs/sync/navi");
    assert_eq!(
        own.fetch("navi")[4],
        "+refs/sync-tips/*:refs/worktree/sync-tips/*"
    );
    assert_eq!(
        own.push("navi", &[])[0],
        "+refs/worktree/sync/navi:refs/sync/navi"
    );
}

#[test]
fn worktrees_hold_the_branch_they_are_on_or_started_from() {
    let root = std::env::temp_dir().join(format!("ccdash-held-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let git_dir = root.join("app/.git");
    assert!(worktree_branches(&git_dir).is_empty(), "no worktrees");
    let sha = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
    // an entry: its HEAD, whether its directory is there, further files
    let entry = |name: &str, head: &str, there: bool, files: &[(&str, &str)]| {
        let admin = git_dir.join("worktrees").join(name);
        let dir = root.join("wt").join(name);
        fs::create_dir_all(&admin).unwrap();
        fs::write(admin.join("HEAD"), head).unwrap();
        fs::write(
            admin.join("gitdir"),
            format!("{}\n", dir.join(".git").display()),
        )
        .unwrap();
        if there {
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(".git"), format!("gitdir: {}\n", admin.display())).unwrap();
        }
        for (file, text) in files {
            fs::create_dir_all(admin.join(file).parent().unwrap()).unwrap();
            fs::write(admin.join(file), text).unwrap();
        }
    };
    entry("fix", "ref: refs/heads/fix\n", true, &[]);
    entry("detached", sha, true, &[]);
    let head_name = [("rebase-merge/head-name", "refs/heads/topic\n")];
    entry("rebasing", sha, true, &head_name);
    let head_name = [("rebase-apply/head-name", "detached HEAD\n")];
    entry("applying", sha, true, &head_name);
    entry("bisecting", sha, true, &[("BISECT_START", "main\n")]);
    entry("gone", "ref: refs/heads/gone\n", false, &[]);
    entry(
        "away",
        "ref: refs/heads/away\n",
        false,
        &[("locked", "usb")],
    );
    let held = worktree_branches(&git_dir);
    assert_eq!(
        held.keys().map(String::as_str).collect::<Vec<_>>(),
        vec![
            "refs/heads/away",
            "refs/heads/fix",
            "refs/heads/main",
            "refs/heads/topic",
        ]
    );
    assert_eq!(held["refs/heads/fix"], root.join("wt/fix"));
    // seen from one of the worktrees: the repository's own checkout
    // and the other worktrees, not itself
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/trunk\n").unwrap();
    fs::write(git_dir.join("worktrees/fix/commondir"), "../..\n").unwrap();
    let elsewhere = checked_out_elsewhere(&git_dir.join("worktrees/fix"));
    assert_eq!(
        elsewhere.keys().map(String::as_str).collect::<Vec<_>>(),
        vec![
            "refs/heads/away",
            "refs/heads/main",
            "refs/heads/topic",
            "refs/heads/trunk",
        ]
    );
    assert_eq!(
        elsewhere["refs/heads/trunk"],
        fs::canonicalize(root.join("app")).unwrap()
    );
    assert_eq!(checked_out_elsewhere(&git_dir), held, "the checkout's view");
    assert_eq!(
        linked_worktrees(&git_dir)
            .iter()
            .filter_map(|(_, dir)| dir.file_name()?.to_str())
            .collect::<Vec<_>>(),
        [
            "applying",
            "away",
            "bisecting",
            "detached",
            "fix",
            "rebasing"
        ]
    );

    // a worktree unit's git directory is its entry; a repository is none
    let layout = Layout::rooted(root.join("wt"), root.join("state"));
    assert_eq!(
        layout.site("fix", UnitKind::Worktree).git_dir().unwrap(),
        git_dir.join("worktrees/fix")
    );
    assert_eq!(
        layout.site("fix", UnitKind::Worktree).refs,
        RefNames::worktree()
    );
    let repository = Layout::rooted(root.clone(), root.join("state"));
    fs::create_dir_all(root.join("app")).unwrap();
    let refused = repository.site("app", UnitKind::Worktree).git_dir();
    assert!(format!("{:#}", refused.unwrap_err()).ends_with("is not a linked worktree"),);
    assert_eq!(
        worktree_of("ts/app/.claude/worktrees/fix"),
        Some(("ts/app", "fix"))
    );
    for no in [
        "ts/app",
        "ts/app/.claude/worktrees",
        "ts/app/.claude/worktrees/fix/deeper",
        "/.claude/worktrees/fix",
    ] {
        assert_eq!(worktree_of(no), None, "{no}");
    }
    // a path relative to the entry (`worktree.useRelativePaths`)
    fs::write(
        git_dir.join("worktrees/fix/gitdir"),
        "../../../../wt/fix/.git\n",
    )
    .unwrap();
    assert!(worktree_branches(&git_dir).contains_key("refs/heads/fix"));
    fs::remove_dir_all(&root).unwrap();
}

/// What tells a removed worktree from one whose directory vanished:
/// the repository's entry for it, found by where it points whether or
/// not the directory is there, and cleared for that worktree alone.
#[test]
fn a_worktrees_entry_is_found_without_its_directory_and_cleared_alone() {
    let root = std::env::temp_dir().join(format!("ccdash-wtentry-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let app = root.join("app");
    let git_dir = app.join(".git");
    let place = app.join(WORKTREES);
    for name in ["fix", "other", "held"] {
        let admin = git_dir.join("worktrees").join(name);
        fs::create_dir_all(&admin).unwrap();
        fs::create_dir_all(place.join(name)).unwrap();
        fs::write(place.join(name).join(".git"), "gitdir: unused\n").unwrap();
        fs::write(
            admin.join("gitdir"),
            format!("{}\n", place.join(name).join(".git").display()),
        )
        .unwrap();
    }
    // NOTE: `worktree.useRelativePaths` names the directory from the entry
    fs::write(
        git_dir.join("worktrees/other/gitdir"),
        "../../../.claude/worktrees/other/.git\n",
    )
    .unwrap();
    fs::write(git_dir.join("worktrees/held/locked"), "").unwrap();
    assert!(registered(&git_dir, &place.join("fix")));
    assert!(registered(&git_dir, &place.join("other")));
    assert!(!registered(&git_dir, &place.join("none")));

    // the directories go: git still lists them
    fs::remove_dir_all(place.join("fix")).unwrap();
    fs::remove_dir_all(place.join("other")).unwrap();
    fs::remove_dir_all(place.join("held")).unwrap();
    assert!(registered(&git_dir, &place.join("fix")));
    assert!(registered(&git_dir, &place.join("other")));

    // one entry is cleared, the others stay; a locked one is refused
    assert!(clear_registration(&git_dir, &place.join("fix")).unwrap());
    assert!(!registered(&git_dir, &place.join("fix")));
    assert!(registered(&git_dir, &place.join("other")));
    assert!(!clear_registration(&git_dir, &place.join("fix")).unwrap());
    let refused = clear_registration(&git_dir, &place.join("held")).unwrap_err();
    assert!(format!("{refused:#}").ends_with("is locked"), "{refused:#}");
    assert!(registered(&git_dir, &place.join("held")));

    // a worktree unit knows its repository, and the checkout keeps note
    // of the worktrees it had in step
    let layout = Layout::rooted(root.clone(), root.join("state"));
    let site = layout.site("app/.claude/worktrees/fix", UnitKind::Worktree);
    assert_eq!(
        (site.base(), site.name()),
        (Some(app.as_path()), Some("fix"))
    );
    assert_eq!(site.repository().unwrap().git_dir, git_dir);
    let elsewhere = layout.site("app/src/fix", UnitKind::Worktree);
    assert!(elsewhere.base().is_none() && elsewhere.repository().is_none());
    assert!(
        layout
            .site("absent/.claude/worktrees/fix", UnitKind::Worktree)
            .repository()
            .is_none()
    );
    assert!(!was_synced(&git_dir, "fix"));
    note_synced(&git_dir, "fix");
    note_synced(&git_dir, "other");
    note_synced(&git_dir, "fix");
    assert!(was_synced(&git_dir, "fix") && !was_synced(&git_dir, "none"));
    assert_eq!(synced(&git_dir), ["fix", "other"]);
    forget_synced(&git_dir, "fix");
    assert_eq!(synced(&git_dir), ["other"]);
    forget_synced(&git_dir, "other");
    assert!(synced(&git_dir).is_empty() && !git_dir.join(SYNCED).exists());
    fs::remove_dir_all(&root).unwrap();
}
