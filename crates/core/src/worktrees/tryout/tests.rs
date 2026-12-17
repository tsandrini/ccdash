use super::*;
use crate::worktrees::tests::{fixture_commit, fixture_git};

/// A repository with a worktree `fix` that changed, removed and added
/// files, one of the changes committed.
fn fixture(tag: &str) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("ccdash-try-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let app = root.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    fixture_git(&app, &["init", "-q", "-b", "main"]);
    std::fs::write(app.join("src/a.rs"), "one\ntwo\n").unwrap();
    std::fs::write(app.join("src/b.rs"), "b\n").unwrap();
    std::fs::write(app.join("gone.txt"), "bye\n").unwrap();
    std::fs::write(app.join("own.txt"), "own\n").unwrap();
    std::fs::write(app.join(".gitignore"), "build/\n.claude/\n").unwrap();
    // NOTE: what is tested runs git as the machine has it set up, the fixture's git is cut
    // off from that: without this a restored file has other line ends than the fixture's
    // git expects (`core.autocrlf` on Windows) and reads as changed
    std::fs::write(app.join(".gitattributes"), "* -text\n").unwrap();
    fixture_commit(&app, "base");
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
    std::fs::write(fix.join("src/a.rs"), "one\n2\nthree\n").unwrap();
    std::fs::remove_file(fix.join("gone.txt")).unwrap();
    std::fs::create_dir_all(fix.join("docs/new")).unwrap();
    std::fs::write(fix.join("docs/new/page.md"), "# new\n").unwrap();
    std::fs::create_dir_all(fix.join("build")).unwrap();
    std::fs::write(fix.join("build/out"), "ignored\n").unwrap();
    (root.clone(), app, fix, root.join("state"))
}

/// A file's text. NOTE: without `\r`: a machine's git may write a
/// restored file with its own line ends (Windows).
fn read(path: &Path) -> Option<String> {
    Some(std::fs::read_to_string(path).ok()?.replace('\r', ""))
}

/// How the checkout stands, a line per file: nothing here is staged.
fn status(repo: &Path) -> Vec<String> {
    fixture_git(repo, &["status", "--porcelain"])
        .lines()
        .map(|line| line.trim().to_owned())
        .collect()
}

const CLEAN: [&str; 0] = [];

#[tokio::test]
async fn a_worktree_s_changes_come_into_the_checkout_follow_it_and_go_back() {
    let (root, app, fix, state) = fixture("round");
    let said = start(&state, &app, &fix).await.unwrap();
    assert!(said.starts_with("3 files of fix are in app now"), "{said}");
    assert_eq!(
        read(&app.join("src/a.rs")).as_deref(),
        Some("one\n2\nthree\n")
    );
    assert_eq!(
        read(&app.join("docs/new/page.md")).as_deref(),
        Some("# new\n")
    );
    assert!(!app.join("gone.txt").exists());
    assert!(!app.join("build").exists(), "what git ignores stays out");
    assert!(is_tried(&tried(&state), &fix) && !is_tried(&tried(&state), &app));
    // uncommitted in the checkout, nothing staged
    assert_eq!(status(&app), ["D gone.txt", "M src/a.rs", "?? docs/"]);

    // a second one is refused, and the same one says so
    let again = start(&state, &app, &fix).await.unwrap_err();
    assert!(again.contains("tried there already"), "{again}");

    // the worktree moves on: an edit, a revert, a new file, a delete
    std::fs::write(fix.join("src/a.rs"), "one\n2\nthree\nfour\n").unwrap();
    std::fs::write(fix.join("gone.txt"), "bye\n").unwrap();
    std::fs::write(fix.join("src/c.rs"), "c\n").unwrap();
    std::fs::remove_file(fix.join("docs/new/page.md")).unwrap();
    assert_eq!(follow(&state).await.repos, std::slice::from_ref(&app));
    assert_eq!(
        read(&app.join("src/a.rs")).as_deref(),
        Some("one\n2\nthree\nfour\n")
    );
    assert_eq!(read(&app.join("gone.txt")).as_deref(), Some("bye\n"));
    assert_eq!(read(&app.join("src/c.rs")).as_deref(), Some("c\n"));
    assert!(
        !app.join("docs").exists(),
        "the directory that emptied went too"
    );
    // nothing moved: nothing is written
    assert_eq!(follow(&state).await, Followed::default());

    let said = stop(&state, &app).await.unwrap();
    assert_eq!(said, "app is as it was: 2 files put back");
    assert_eq!(status(&app), CLEAN);
    assert_eq!(read(&app.join("src/a.rs")).as_deref(), Some("one\ntwo\n"));
    assert!(tried(&state).is_empty());
    assert!(
        stop(&state, &app)
            .await
            .unwrap_err()
            .contains("nothing is tried")
    );
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn the_checkout_s_own_work_is_never_touched() {
    let (root, app, fix, state) = fixture("own");
    // the checkout has work of its own in a file the worktree changed
    std::fs::write(app.join("src/a.rs"), "mine\n").unwrap();
    let refused = start(&state, &app, &fix).await.unwrap_err();
    assert_eq!(refused, "app has changes of its own in: src/a.rs");
    assert_eq!(read(&app.join("src/a.rs")).as_deref(), Some("mine\n"));
    assert!(app.join("gone.txt").exists() && !app.join("docs").exists());
    assert!(tried(&state).is_empty(), "nothing was written at all");

    // elsewhere its own work is no obstacle, and stays through it all
    fixture_git(
        &app,
        &["restore", "--source=HEAD", "--worktree", "--", "src/a.rs"],
    );
    std::fs::write(app.join("own.txt"), "own, edited\n").unwrap();
    start(&state, &app, &fix).await.unwrap();

    // edited in the checkout while tried: the worktree's next change is left out
    std::fs::write(app.join("src/a.rs"), "edited here\n").unwrap();
    std::fs::write(fix.join("src/a.rs"), "edited there\n").unwrap();
    // a file of the checkout's own turns up where the worktree adds one later
    std::fs::write(app.join("clash.txt"), "the checkout's\n").unwrap();
    std::fs::write(fix.join("clash.txt"), "the worktree's\n").unwrap();
    follow(&state).await;
    assert_eq!(
        read(&app.join("src/a.rs")).as_deref(),
        Some("edited here\n")
    );
    assert_eq!(
        read(&app.join("clash.txt")).as_deref(),
        Some("the checkout's\n")
    );

    // and a tried file that is edited there and not touched again by the worktree
    std::fs::write(app.join("docs/new/page.md"), "# new, edited here\n").unwrap();
    // an edit that is undone is followed again
    std::fs::write(fix.join("src/b.rs"), "b, tried\n").unwrap();
    follow(&state).await;
    std::fs::write(app.join("src/b.rs"), "b, edited here\n").unwrap();
    std::fs::write(fix.join("src/b.rs"), "b, tried twice\n").unwrap();
    follow(&state).await;
    assert_eq!(
        read(&app.join("src/b.rs")).as_deref(),
        Some("b, edited here\n")
    );
    std::fs::write(app.join("src/b.rs"), "b, tried\n").unwrap();
    follow(&state).await;
    assert_eq!(
        read(&app.join("src/b.rs")).as_deref(),
        Some("b, tried twice\n")
    );

    let said = stop(&state, &app).await.unwrap();
    assert_eq!(
        said,
        "2 files put back in app; left as you changed them there: docs/new/page.md, src/a.rs"
    );
    assert_eq!(
        read(&app.join("src/a.rs")).as_deref(),
        Some("edited here\n")
    );
    assert_eq!(read(&app.join("own.txt")).as_deref(), Some("own, edited\n"));
    assert_eq!(
        read(&app.join("clash.txt")).as_deref(),
        Some("the checkout's\n")
    );
    assert_eq!(
        read(&app.join("docs/new/page.md")).as_deref(),
        Some("# new, edited here\n")
    );
    assert!(app.join("gone.txt").exists());
    assert!(tried(&state).is_empty());
    std::fs::remove_dir_all(&root).unwrap();
}

#[tokio::test]
async fn commits_on_both_sides_and_a_worktree_that_goes() {
    let (root, app, fix, state) = fixture("moved");
    // the worktree commits its work; the repository moves on in another file
    fixture_git(&fix, &["add", "-A"]);
    let tree = fixture_git(&fix, &["write-tree"]);
    let parent = fixture_git(&fix, &["rev-parse", "HEAD"]);
    let commit = fixture_git(&fix, &["commit-tree", &tree, "-p", &parent, "-m", "fix"]);
    fixture_git(&fix, &["update-ref", "refs/heads/fix", &commit]);
    fixture_git(&fix, &["reset", "-q", "--hard", "fix"]);
    std::fs::write(app.join("src/b.rs"), "b, later\n").unwrap();
    fixture_commit(&app, "later");

    start(&state, &app, &fix).await.unwrap();
    assert_eq!(
        read(&app.join("src/a.rs")).as_deref(),
        Some("one\n2\nthree\n")
    );
    assert_eq!(
        read(&app.join("src/b.rs")).as_deref(),
        Some("b, later\n"),
        "not undone"
    );
    stop(&state, &app).await.unwrap();
    assert_eq!(status(&app), CLEAN);

    // the repository moves on in a file the worktree changed: said, nothing written
    std::fs::write(app.join("src/a.rs"), "one\ntwo\nlater\n").unwrap();
    fixture_commit(&app, "the same file");
    let refused = start(&state, &app, &fix).await.unwrap_err();
    assert!(
        refused.starts_with("app has changed these since the worktree branched off: src/a.rs"),
        "{refused}"
    );
    assert_eq!(status(&app), CLEAN);

    // a worktree that is removed while tried takes its files with it
    let (root2, app2, fix2, state2) = fixture("gone");
    start(&state2, &app2, &fix2).await.unwrap();
    fixture_git(
        &app2,
        &["worktree", "remove", "--force", ".claude/worktrees/fix"],
    );
    assert_eq!(
        follow(&state2).await,
        Followed {
            repos: vec![app2.clone()],
            ended: 1
        }
    );
    assert_eq!(status(&app2), CLEAN);
    assert!(tried(&state2).is_empty());
    std::fs::remove_dir_all(&root).unwrap();
    std::fs::remove_dir_all(&root2).unwrap();
}
