use super::*;
use crate::worktrees::tests::{fixture_commit, fixture_git};

#[test]
fn numstat_and_status_make_the_file_list() {
    let files = files_of(
        &["3\t1\tsrc/a.rs", "-\t-\timg/logo.png", "0\t7\told.txt", ""].join("\0"),
        "M\0src/a.rs\0A\0img/logo.png\0D\0old.txt\0",
    );
    let brief: Vec<_> = files
        .iter()
        .map(|f| (f.path.as_str(), f.status.as_str(), f.added, f.removed))
        .collect();
    assert_eq!(
        brief,
        [
            ("src/a.rs", "modified", Some(3), Some(1)),
            ("img/logo.png", "added", None, None),
            ("old.txt", "deleted", Some(0), Some(7)),
        ]
    );
}

#[tokio::test]
async fn the_changes_of_a_worktree_hold_committed_uncommitted_and_new_files() {
    let root = std::env::temp_dir().join(format!("ccdash-changes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let app = root.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    fixture_git(&app, &["init", "-q", "-b", "main"]);
    std::fs::write(app.join("src/a.rs"), "one\ntwo\n").unwrap();
    std::fs::write(app.join("gone.txt"), "bye\n").unwrap();
    std::fs::write(app.join(".gitignore"), "build/\n").unwrap();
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

    let none = of(&fix, true).await.unwrap();
    assert!(none.files.is_empty() && none.diff.is_empty() && !none.truncated);
    assert_eq!(none.base.len(), 8);

    std::fs::write(fix.join("src/a.rs"), "one\n2\nthree\n").unwrap();
    std::fs::remove_file(fix.join("gone.txt")).unwrap();
    std::fs::write(fix.join("new.md"), "# new\nline\n").unwrap();
    std::fs::create_dir_all(fix.join("build")).unwrap();
    std::fs::write(fix.join("build/out"), "ignored\n").unwrap();
    // the base checkout moves on: that is not the worktree's change
    std::fs::write(app.join("later.txt"), "later\n").unwrap();
    fixture_commit(&app, "later");

    let changes = of(&fix, true).await.unwrap();
    let brief: Vec<_> = changes
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.status.as_str(), f.added, f.removed))
        .collect();
    assert_eq!(
        brief,
        [
            ("gone.txt", "deleted", Some(0), Some(1)),
            ("src/a.rs", "modified", Some(2), Some(1)),
            ("new.md", "new", Some(2), Some(0)),
        ]
    );
    assert!(changes.diff.contains("+three") && changes.diff.contains("-two"));
    assert!(changes.diff.contains("+# new"), "{}", changes.diff);
    assert!(!changes.diff.contains("later") && !changes.diff.contains("ignored"));
    // without the diff: the same files and numbers, nothing of their content
    std::fs::write(fix.join("img.bin"), [0u8, 159, 146, 150]).unwrap();
    std::fs::write(fix.join("open.txt"), "no newline at its end").unwrap();
    let whole = of(&fix, true).await.unwrap();
    let brief = of(&fix, false).await.unwrap();
    assert_eq!(brief.files, whole.files);
    assert_eq!(
        brief.files.last().map(|f| (f.path.as_str(), f.added)),
        Some(("open.txt", Some(1)))
    );
    assert!(
        brief
            .files
            .iter()
            .any(|f| f.path == "img.bin" && f.added.is_none())
    );
    assert!(brief.diff.is_empty() && !brief.truncated && brief.base == whole.base);
    assert!(of(&root, true).await.is_err(), "no repository there");
    std::fs::remove_dir_all(&root).unwrap();
}
