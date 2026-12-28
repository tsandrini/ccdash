use super::*;
use crate::worktrees::tests::{fixture_commit, fixture_git};

const DISCARD: How = How {
    discard: true,
    stop: false,
};

#[test]
fn task_names_are_plain() {
    for good in ["fix", "rate-limits", "h16.2_door", "A1"] {
        assert_eq!(task_problem(good), None, "{good}");
    }
    for bad in ["", "a/b", "a b", "..", ".hidden", "-x", "x.", "a..b", "ž"] {
        assert!(task_problem(bad).is_some(), "{bad}");
    }
    assert!(task_problem(&"x".repeat(TASK_MAX + 1)).is_some());
}

#[tokio::test]
async fn a_worktree_is_made_set_up_found_again_and_removed_only_when_nothing_is_lost() {
    let root = std::env::temp_dir().join(format!("ccdash-door-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let app = root.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    fixture_git(&app, &["init", "-q", "-b", "main"]);
    // NOTE: the door runs git as the machine has it set up: on Windows that converts line ends
    fixture_git(&app, &["config", "core.autocrlf", "false"]);
    std::fs::write(app.join("src/a.rs"), "one\n").unwrap();
    std::fs::write(app.join(".gitignore"), ".env\nbuild/\n").unwrap();
    fixture_commit(&app, "base");
    std::fs::write(app.join(".env"), "KEY=1\n").unwrap();
    std::fs::create_dir_all(app.join("build")).unwrap();
    std::fs::write(app.join("build/out"), "big\n").unwrap();
    std::fs::write(app.join("notes.txt"), "untracked, not ignored\n").unwrap();

    assert!(create(&app, "a/b", None, None).await.is_err());
    assert!(
        create(&root, "fix", None, None).await.is_err(),
        "not a repository"
    );
    assert!(create(&app, "fix", Some("nope"), None).await.is_err());

    let made_one = create(&app, "fix", None, Some("s1")).await.unwrap();
    let fix = app.join(".claude/worktrees/fix");
    assert_eq!(
        (made_one.path.as_path(), made_one.branch.as_str()),
        (fix.as_path(), "fix")
    );
    assert!(!made_one.existed);
    assert_eq!(
        std::fs::read_to_string(fix.join("src/a.rs")).unwrap(),
        "one\n"
    );
    assert_eq!(
        std::fs::read_to_string(fix.join(".env")).unwrap(),
        "KEY=1\n"
    );
    assert!(!fix.join("build").exists() && !fix.join("notes.txt").exists());
    assert!(
        made_one.setup.iter().any(|line| line.contains(".env")),
        "{:?}",
        made_one.setup
    );
    let git_dir = PathBuf::from(fixture_git(&fix, &["rev-parse", "--absolute-git-dir"]));
    assert_eq!(made(&git_dir).unwrap().session.as_deref(), Some("s1"));
    assert!(
        create(&fix, "nested", None, None).await.is_err(),
        "a worktree is no base"
    );

    let again = create(&app, "fix", None, None).await.unwrap();
    assert!(again.existed && again.setup.is_empty());

    // work in it keeps it; the ignored copy alone does not
    assert!(remove(&app, "nope", How::default()).await.is_err());
    std::fs::write(fix.join("src/a.rs"), "two\n").unwrap();
    let kept = remove(&app, "fix", How::default())
        .await
        .unwrap_err()
        .to_string();
    assert!(kept.contains("1 changed file"), "{kept}");
    assert!(fix.is_dir());
    std::fs::write(fix.join("src/a.rs"), "one\n").unwrap();
    let done = remove(&app, "fix", How::default()).await.unwrap();
    assert!(done.contains("and its branch"), "{done}");
    assert!(!fix.exists());
    assert!(fixture_git(&app, &["branch", "--list", "fix"]).is_empty());

    // an existing branch is checked out as it is; discarding takes work along
    fixture_git(&app, &["branch", "old"]);
    assert!(create(&app, "old", Some("main"), None).await.is_err());
    let old = create(&app, "old", None, None).await.unwrap();
    std::fs::write(old.path.join("new.txt"), "x\n").unwrap();
    assert!(remove(&app, "old", How::default()).await.is_err());
    assert!(
        remove(&app, "old", DISCARD)
            .await
            .unwrap()
            .contains("and its branch")
    );
    assert!(!old.path.exists());
    std::fs::remove_dir_all(&root).unwrap();
}

/// Clearing a worktree whose directory is gone takes that worktree's
/// entry and no other: another one whose directory is gone too was
/// not removed, and git goes on listing it.
#[tokio::test]
async fn a_worktree_whose_directory_is_gone_is_cleared_alone() {
    let root = std::env::temp_dir().join(format!("ccdash-door-gone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let app = root.join("app");
    std::fs::create_dir_all(&app).unwrap();
    fixture_git(&app, &["init", "-q", "-b", "main"]);
    std::fs::write(app.join("a.txt"), "one\n").unwrap();
    fixture_commit(&app, "base");
    let one = create(&app, "one", None, None).await.unwrap();
    let two = create(&app, "two", None, None).await.unwrap();
    std::fs::remove_dir_all(&one.path).unwrap();
    std::fs::remove_dir_all(&two.path).unwrap();

    let done = remove(&app, "one", How::default()).await.unwrap();
    assert!(done.contains("whose directory was gone"), "{done}");
    let listed = fixture_git(&app, &["worktree", "list", "--porcelain"]);
    assert!(!listed.contains("worktrees/one"), "{listed}");
    assert!(listed.contains("worktrees/two"), "{listed}");
    assert!(
        remove(&app, "one", How::default()).await.is_err(),
        "nothing left of it"
    );
    std::fs::remove_dir_all(&root).unwrap();
}

/// A repository with one commit and the worktree `fix`, under a directory
/// of the test's own.
#[cfg(target_os = "linux")]
async fn with_worktree(test: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("ccdash-door-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let app = root.join("app");
    std::fs::create_dir_all(&app).unwrap();
    fixture_git(&app, &["init", "-q", "-b", "main"]);
    std::fs::write(app.join(".gitignore"), "data/\n").unwrap();
    fixture_commit(&app, "base");
    let fix = create(&app, "fix", None, None).await.unwrap().path;
    std::fs::create_dir_all(fix.join("data")).unwrap();
    std::fs::write(fix.join("data/rows"), "1\n").unwrap();
    (root, app, fix)
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_worktree_a_process_runs_in_stays_until_that_is_asked_to_end() {
    let (root, app, fix) = with_worktree("running").await;
    let mut server = std::process::Command::new("sleep")
        .arg("60")
        .current_dir(fix.join("data"))
        .spawn()
        .unwrap();
    let pid = format!("sleep (pid {})", server.id());

    let kept = remove(&app, "fix", How::default()).await.unwrap_err();
    assert!(kept.to_string().contains(&pid), "{kept}");
    let discarded = remove(&app, "fix", DISCARD).await;
    assert!(discarded.is_err(), "discarding files ends nothing");
    assert!(fix.join("data/rows").exists() && server.try_wait().unwrap().is_none());

    let reaped = std::thread::spawn(move || server.wait().unwrap());
    let stop = How {
        stop: true,
        ..How::default()
    };
    let done = remove(&app, "fix", stop).await.unwrap();
    assert!(done.starts_with(&format!("ended {pid}, removed")), "{done}");
    assert!(!fix.exists() && !reaped.join().unwrap().success());
    std::fs::remove_dir_all(&root).unwrap();
}

/// Git alone deletes what it can of such a worktree and forgets it.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_directory_closed_to_writing_goes_with_its_worktree() {
    use std::os::unix::fs::PermissionsExt;
    let (root, app, fix) = with_worktree("closed").await;
    let closed = std::fs::Permissions::from_mode(0o555);
    std::fs::set_permissions(fix.join("data"), closed).unwrap();
    let done = remove(&app, "fix", How::default()).await.unwrap();
    assert!(done.ends_with("and its branch"), "{done}");
    assert!(!fix.exists());
    std::fs::remove_dir_all(&root).unwrap();
}
