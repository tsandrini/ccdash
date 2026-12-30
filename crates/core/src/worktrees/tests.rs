use super::*;

/// Runs git in `dir` for a fixture, cut off from the machine's own git
/// configuration, and gives its output.
pub(super) fn fixture_git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@ccdash.test")
        .env("GIT_COMMITTER_NAME", "fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@ccdash.test")
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Records the files of `repo` as a commit on `main`, through
/// plumbing: no hooks, no signing.
pub(super) fn fixture_commit(repo: &Path, message: &str) {
    fixture_git(repo, &["add", "-A"]);
    let tree = fixture_git(repo, &["write-tree"]);
    let parent = std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "-q", "--verify", "refs/heads/main"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned());
    let mut args = vec!["commit-tree", tree.as_str(), "-m", message];
    if let Some(parent) = &parent {
        args.extend(["-p", parent.as_str()]);
    }
    let commit = fixture_git(repo, &args);
    fixture_git(repo, &["update-ref", "refs/heads/main", &commit]);
    fixture_git(repo, &["reset", "-q", "--hard", "main"]);
}

#[tokio::test]
async fn a_scan_finds_the_worktrees_of_a_workspace_with_their_state() {
    let root = std::env::temp_dir().join(format!("ccdash-worktrees-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let app = root.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::create_dir_all(root.join("plain")).unwrap();
    fixture_git(&app, &["init", "-q", "-b", "main"]);
    std::fs::write(app.join("src/a.rs"), "one\n").unwrap();
    fixture_commit(&app, "base");
    let workspaces = [WorkspaceDir {
        name: "w".into(),
        dir: root.to_string_lossy().into_owned(),
        real: None,
    }];
    let mut scanner = Scanner::default();
    assert!(
        scanner.scan(&workspaces).await.is_empty(),
        "a repository without worktrees is not asked"
    );

    fixture_git(
        &app,
        &[
            "worktree",
            "add",
            "-q",
            ".claude/worktrees/fix",
            "-b",
            "fix",
        ],
    );
    let fix = app.join(".claude/worktrees/fix");
    std::fs::write(fix.join("src/a.rs"), "two\n").unwrap();
    std::fs::write(fix.join("new.txt"), "new\n").unwrap();
    std::fs::create_dir_all(fix.join("docs")).unwrap();
    std::fs::write(fix.join("docs/a.md"), "a\n").unwrap();
    std::fs::write(fix.join("docs/b.md"), "b\n").unwrap();
    let found = scanner.scan(&workspaces).await;
    assert_eq!(found.len(), 1);
    let w = &found[0];
    assert_eq!(
        (w.workspace.as_str(), w.project.as_deref(), w.name.as_str()),
        ("w", Some("app"), "fix")
    );
    assert_eq!(
        (w.branch.as_deref(), w.base.as_deref()),
        (Some("fix"), Some("main"))
    );
    assert_eq!(
        (w.changed, w.untracked),
        (1, 3),
        "each file of a new directory"
    );
    assert_eq!((w.ahead, w.behind), (Some(0), Some(0)));
    assert!(!w.missing && !w.locked && w.head.len() == 8);
    assert!(w.size.is_some_and(|bytes| bytes > 0) && w.changed_at > 0);
    // NOTE: git spells the path its own way (on Windows `/` and the long name)
    let real = |path: &Path| std::fs::canonicalize(path).unwrap();
    assert!(real(Path::new(&w.path)).starts_with(real(&app)));

    // one repository read again stands where it stood, the others as they were
    let lib = root.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    fixture_git(&lib, &["init", "-q", "-b", "main"]);
    std::fs::write(lib.join("l.rs"), "l\n").unwrap();
    fixture_commit(&lib, "base");
    fixture_git(
        &lib,
        &["worktree", "add", "-q", ".claude/worktrees/z", "-b", "z"],
    );
    fixture_git(
        &app,
        &[
            "worktree",
            "add",
            "-q",
            ".claude/worktrees/also",
            "-b",
            "also",
        ],
    );
    let mut all = scanner.scan(&workspaces).await;
    let names = |all: &[Worktree]| all.iter().map(|w| w.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&all), ["also", "fix", "z"]);
    std::fs::write(fix.join("more.txt"), "more\n").unwrap();
    std::fs::write(lib.join(".claude/worktrees/z/unseen.txt"), "z\n").unwrap();
    let app_at = RepoAt {
        workspace: "w".into(),
        project: Some("app".into()),
        dir: app.clone(),
    };
    scanner.rescan(&mut all, &app_at).await;
    assert_eq!(names(&all), ["also", "fix", "z"]);
    assert_eq!((all[1].untracked, all[2].untracked), (4, 0));
    assert_eq!(all, {
        let mut whole = scanner.scan(&workspaces).await;
        whole[2].untracked = 0;
        whole[2].changed_at = all[2].changed_at;
        whole[2].size = all[2].size;
        whole
    });
    fixture_git(
        &app,
        &["worktree", "remove", "--force", ".claude/worktrees/also"],
    );
    scanner.rescan(&mut all, &app_at).await;
    assert_eq!(names(&all), ["fix", "z"]);
    std::fs::remove_file(fix.join("more.txt")).unwrap();

    // the base checkout moves on, the worktree's directory goes away
    std::fs::write(app.join("src/b.rs"), "b\n").unwrap();
    fixture_commit(&app, "more");
    assert_eq!(scanner.scan(&workspaces).await[0].behind, Some(1));
    std::fs::remove_dir_all(&fix).unwrap();
    let gone = scanner.scan(&workspaces).await;
    assert!(gone[0].missing && gone[0].changed == 0);
    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn list_is_parsed_with_branch_lock_and_missing() {
    let out = [
        "worktree /w/app",
        "HEAD 1111111111111111",
        "branch refs/heads/main",
        "",
        "worktree /w/app/.claude/worktrees/fix",
        "HEAD 2222222222222222",
        "branch refs/heads/fix",
        "locked claude session",
        "",
        "worktree /w/app/.claude/worktrees/gone",
        "HEAD 3333333333333333",
        "detached",
        "prunable gitdir file points to non-existent location",
        "",
    ]
    .join("\n");
    let listed = parse_list(&out);
    assert_eq!(listed.len(), 3);
    assert_eq!(listed[0].branch.as_deref(), Some("main"));
    assert_eq!(listed[1].path, "/w/app/.claude/worktrees/fix");
    assert!(listed[1].locked && !listed[1].prunable);
    assert_eq!(listed[2].branch, None);
    assert!(listed[2].prunable);
}

#[test]
fn the_guidance_follows_the_notes_only_where_it_is_on() {
    assert_eq!(guided(None, false), None);
    assert_eq!(
        guided(Some("notes".into()), false).as_deref(),
        Some("notes")
    );
    assert!(guided(None, true).unwrap().starts_with("### Worktrees"));
    let both = guided(Some("notes".into()), true).unwrap();
    assert!(both.starts_with("notes\n### Worktrees") && both.contains("worktree_new"));
}

#[test]
fn status_counts_changes_untracked_and_skips_the_source_of_a_rename() {
    let out = " M src/a.rs\0?? new/\0R  src/b.rs\0src/old.rs\0A  src/c.rs\0";
    let (changed, untracked, paths) = parse_status(out);
    assert_eq!((changed, untracked), (3, 1));
    assert_eq!(paths, ["src/a.rs", "new/", "src/b.rs", "src/c.rs"]);
}

#[test]
fn a_path_in_a_worktree_maps_to_the_base_checkout() {
    assert_eq!(
        base_path("/w/app/.claude/worktrees/fix/src/a.rs"),
        "/w/app/src/a.rs"
    );
    assert_eq!(base_path("/w/app/.claude/worktrees/fix"), "/w/app");
    assert_eq!(
        base_path("/w/.claude/worktrees/meta/CLAUDE.md"),
        "/w/CLAUDE.md"
    );
    assert_eq!(base_path("/w/app/src/a.rs"), "/w/app/src/a.rs");
    assert_eq!(
        base_path("/w/app/.claude/worktrees/"),
        "/w/app/.claude/worktrees/"
    );
    assert_eq!(name_of("/w/app/.claude/worktrees/fix/src"), Some("fix"));
    assert_eq!(name_of("/w/app/.claude/skills/x"), None);
    assert_eq!(
        base_path(r"C:\w\app\.claude\worktrees\fix\src\a.rs"),
        r"C:\w\app\src\a.rs"
    );
    assert!(within(
        "/w/app/.claude/worktrees/fix/src",
        "/w/app/.claude/worktrees/fix"
    ));
    assert!(within("/w/app", "/w/app"));
    assert!(!within("/w/app-two/src", "/w/app"));
}
