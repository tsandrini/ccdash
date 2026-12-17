use super::*;

#[test]
fn branches_of_repos_worktrees_and_detached_heads() {
    let root = std::env::temp_dir().join(format!("ccdash-git-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let repo = root.join("repo");
    std::fs::create_dir_all(repo.join(".git/worktrees/feature")).unwrap();
    std::fs::create_dir_all(repo.join("src/deep")).unwrap();
    std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
    assert_eq!(branch(&repo).as_deref(), Some("main"));
    assert_eq!(branch(&repo.join("src/deep")).as_deref(), Some("main"));

    let tree = root.join("feature");
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::write(
        tree.join(".git"),
        format!(
            "gitdir: {}\n",
            repo.join(".git/worktrees/feature").display()
        ),
    )
    .unwrap();
    std::fs::write(
        repo.join(".git/worktrees/feature/HEAD"),
        "ref: refs/heads/feat/x\n",
    )
    .unwrap();
    assert_eq!(branch(&tree).as_deref(), Some("feat/x"));

    let sub = repo.join("src/sub");
    std::fs::create_dir_all(repo.join(".git/modules/sub")).unwrap();
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join(".git"), "gitdir: ../../.git/modules/sub\n").unwrap();
    std::fs::write(
        repo.join(".git/modules/sub/HEAD"),
        "0123456789abcdef0123456789abcdef01234567\n",
    )
    .unwrap();
    assert_eq!(branch(&sub).as_deref(), Some("01234567"));

    std::fs::write(repo.join(".git/HEAD"), "garbage\n").unwrap();
    assert_eq!(branch(&repo), None);
    assert_eq!(branch(&root), None);
    std::fs::remove_dir_all(&root).unwrap();
}
