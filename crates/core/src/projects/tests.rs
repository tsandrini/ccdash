use super::*;

fn root(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ccdash-projects-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_repositorys_own_checkout_is_never_a_linked_worktree() {
    // NOTE: as git for Windows writes it, whatever the directory is called here
    let list = "worktree C:/Users/runneradmin/AppData/Local/Temp/p\nHEAD abc\nbranch refs/heads/main\n\n\
            worktree C:/Users/runneradmin/AppData/Local/Temp/p/.claude/worktrees/fix\nHEAD abc\n";
    assert_eq!(
        listed_worktrees(list),
        ["C:/Users/runneradmin/AppData/Local/Temp/p/.claude/worktrees/fix"]
    );
    assert!(listed_worktrees("").is_empty());
}

#[test]
fn names_are_one_plain_directory() {
    for good in ["blog", "my-site", "a.b_c", "x1"] {
        assert!(valid_name(good), "{good}");
    }
    for bad in [
        "",
        ".",
        "..",
        ".hidden",
        "-x",
        "a/b",
        "a b",
        "ä",
        &"x".repeat(101),
    ] {
        assert!(!valid_name(bad), "{bad:?}");
    }
}

#[test]
fn made_once_as_an_empty_repository() {
    let root = root("create");
    create(&root, "test-private").unwrap();
    assert!(root.join("test-private/.git").is_dir());
    assert!(
        create(&root, "test-private")
            .unwrap_err()
            .contains("exists already")
    );
    assert!(create(&root, "../escape").is_err());
    assert!(
        create(&root.join("nope"), "x")
            .unwrap_err()
            .contains("no directory")
    );
    let facts = inspect(&root, "test-private", &[]).unwrap();
    assert!(facts.exists && facts.git);
    assert_eq!((facts.dirty, facts.unpushed, facts.stashes), (0, 0, 0));
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn renaming_moves_the_directory_and_repairs_its_worktrees() {
    let root = root("rename");
    create(&root, "old").unwrap();
    let old = root.join("old");
    let ok = |args: &[&str]| assert!(git(&old, args).is_some(), "git {args:?}");
    ok(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "--allow-empty",
        "-qm",
        "x",
    ]);
    ok(&["worktree", "add", "-q", ".claude/worktrees/fix"]);
    let outside = root.join("elsewhere-wt");
    ok(&["worktree", "add", "-q", outside.to_str().unwrap()]);
    assert!(
        rename(
            &root,
            "old",
            "new",
            &[root.join("old/x").display().to_string()]
        )
        .is_err()
    );
    assert!(
        rename(&root, "missing", "new", &[])
            .unwrap()
            .contains("was not here")
    );
    let done = rename(&root, "old", "new", &[]).unwrap();
    assert!(done.contains("moved") && !done.contains("failed"), "{done}");
    let new = root.join("new");
    assert!(!old.exists() && new.join(".git").is_dir());
    let list = git(&new, &["worktree", "list", "--porcelain"]).unwrap();
    assert!(list.contains("new/.claude/worktrees/fix"), "{list}");
    assert!(!list.contains("prunable"), "every link repaired: {list}");
    assert!(git(&new.join(".claude/worktrees/fix"), &["status"]).is_some());
    assert!(
        git(&outside, &["status"]).is_some(),
        "the outside worktree finds its repository"
    );
    assert!(
        rename(&root, "old", "new", &[])
            .unwrap()
            .contains("there already")
    );
    create(&root, "taken").unwrap();
    assert!(
        rename(&root, "new", "taken", &[])
            .unwrap_err()
            .contains("exists already")
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn deleting_guards_work_and_sessions() {
    let root = root("delete");
    create(&root, "p").unwrap();
    let dir = root.join("p");
    fs::write(dir.join("notes.txt"), "work").unwrap();
    let facts = inspect(&root, "p", &[]).unwrap();
    assert_eq!(facts.dirty, 1);
    assert_eq!(facts.at_stake(), ["1 uncommitted file(s)"]);
    let refused = delete(&root, "p", &[], false).unwrap_err();
    assert!(refused.contains("uncommitted"), "{refused}");
    let live = [dir.join("sub").display().to_string()];
    let busy = delete(&root, "p", &live, true).unwrap_err();
    assert!(busy.contains("session"), "{busy}");
    assert!(dir.exists());
    delete(&root, "p", &[], true).unwrap();
    assert!(!dir.exists());
    assert!(
        delete(&root, "p", &[], false)
            .unwrap()
            .contains("was not here")
    );
    // NOTE: a clean repository goes without force
    create(&root, "clean").unwrap();
    delete(&root, "clean", &[], false).unwrap();
    assert!(!root.join("clean").exists());
    let _ = fs::remove_dir_all(&root);
}
