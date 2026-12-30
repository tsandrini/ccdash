use super::*;
use crate::workspace::{
    git::{Opts, Repo},
    snapshot::Meta,
};

/// What the hub kept of a removed worktree goes: its repository, the
/// directories that leaves empty, and what each host put into its
/// repository's store for it; the store and other worktrees stay.
#[test]
fn a_removed_worktrees_repository_and_store_refs_are_discarded() {
    let dir = std::env::temp_dir().join(format!("ccdash-wsdiscard-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let repos = Repos::open(&dir.join("workspace"), Travels::WORKTREES).unwrap();
    let store = repos.ensure("work/app").unwrap();
    let fix = repos.ensure("work/app/.claude/worktrees/fix").unwrap();
    let other = repos.ensure("work/app/.claude/worktrees/other").unwrap();
    let alone = repos.ensure("work/lib/.claude/worktrees/fix").unwrap();
    // NOTE: a ref may name any object: no commit is needed here
    let blob = git_ok(&["hash-object", "-w", "--stdin"], Some(&store))
        .unwrap()
        .trim()
        .to_owned();
    let tips = [
        "refs/sync-tips/navi/store/fix",
        "refs/sync-tips/flat/store/fix",
        "refs/sync-tips/navi/store/other",
        "refs/sync-tips/navi/heads/fix",
    ];
    for tip in tips {
        git_ok(&["update-ref", tip, &blob], Some(&store)).unwrap();
    }
    let listed = || -> Vec<String> {
        git_ok(&["for-each-ref", "--format=%(refname)"], Some(&store))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    };

    repos.discard("work/app/.claude/worktrees/fix").unwrap();
    assert!(!fix.exists() && other.exists() && store.exists());
    assert_eq!(
        listed(),
        [
            "refs/sync-tips/navi/heads/fix",
            "refs/sync-tips/navi/store/other"
        ]
    );
    // a second time, and for one never pushed: nothing to do
    repos.discard("work/app/.claude/worktrees/fix").unwrap();
    repos.discard("work/app/.claude/worktrees/none").unwrap();
    // the last worktree of a repository without a store: its directories go
    repos.discard("work/lib/.claude/worktrees/fix").unwrap();
    assert!(!alone.exists() && !dir.join("workspace/work/lib").exists());
    assert!(dir.join("workspace/work").is_dir());
    // anything that is no worktree is refused
    for no in ["work/app", "work/app/.claude/worktrees", "../x"] {
        assert!(repos.discard(no).is_err(), "{no}");
    }
    assert!(store.exists());
    fs::remove_dir_all(&dir).unwrap();
}

/// A worktree's repository borrows its repository's objects, so a
/// push holds only what is new; and a store that lends is never
/// pruned.
#[test]
fn a_worktrees_repository_borrows_and_its_store_is_not_pruned() {
    let dir = std::env::temp_dir().join(format!("ccdash-wsborrow-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let repos = Repos::open(&dir.join("workspace"), Travels::BOTH).unwrap();
    let store = repos.ensure("ts/app").unwrap();
    let alone = repos.ensure("ts/alone").unwrap();

    // a source repository: a first commit with a file, then two on top
    let src = dir.join("src");
    fs::create_dir_all(&src).unwrap();
    let git = |args: &[&str]| git_ok(args, Some(&src)).unwrap().trim().to_owned();
    git(&["init", "-q", "-b", "main"]);
    fs::write(src.join("big.txt"), "x".repeat(100_000)).unwrap();
    git(&["add", "big.txt"]);
    let tree = git(&["write-tree"]);
    let commit = |parent: Option<&str>, message: &str| {
        let mut args = vec![
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit-tree",
            &tree,
        ];
        if let Some(p) = parent {
            args.extend(["-p", p]);
        }
        args.extend(["-m", message]);
        git_ok(&args, Some(&src)).unwrap().trim().to_owned()
    };
    let first = commit(None, "first");
    let second = commit(Some(&first), "second");
    let third = commit(Some(&second), "third");
    let push = |to: &Path, spec: &str| {
        git_ok(&["push", "-q", &to.to_string_lossy(), spec], Some(&src)).unwrap();
    };
    push(&store, &format!("{second}:refs/sync-tips/navi/heads/fix"));
    push(&alone, &format!("{second}:refs/sync-tips/navi/heads/fix"));

    // the worktree's repository: made with the link, the push stays small
    let wt = repos.ensure("ts/app/.claude/worktrees/fix").unwrap();
    assert_eq!(
        fs::read_to_string(wt.join("objects/info/alternates")).unwrap(),
        "../../../../../app.git/objects\n"
    );
    push(&wt, &format!("{third}:refs/sync/navi"));
    let held = |repo: &Path| -> u64 {
        git_ok(&["count-objects", "-v"], Some(repo))
            .unwrap()
            .lines()
            .filter_map(|l| l.split_once(": "))
            .filter(|(key, _)| matches!(*key, "count" | "in-pack"))
            .filter_map(|(_, n)| n.parse::<u64>().ok())
            .sum()
    };
    assert_eq!(held(&wt), 1, "the new commit; the rest is its repository's");
    assert_eq!(held(&store), 4, "two commits, a tree, a file");
    git_ok(&["cat-file", "-e", &format!("{third}^{{tree}}")], Some(&wt)).unwrap();

    // the store lets go of what the worktree stands on; so does a
    // repository nothing borrows from
    for repo in [&store, &alone] {
        git_ok(
            &["update-ref", "-d", "refs/sync-tips/navi/heads/fix"],
            Some(repo),
        )
        .unwrap();
        git_ok(&["config", "gc.pruneExpire", "now"], Some(repo)).unwrap();
    }
    gc(&dir.join("workspace")).unwrap();
    assert!(
        git_ok(&["cat-file", "-e", &second], Some(&alone)).is_err(),
        "pruned where nothing borrows"
    );
    git_ok(&["cat-file", "-e", &second], Some(&store)).unwrap();
    git_ok(&["rev-list", "--objects", "refs/sync/navi"], Some(&wt)).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_history_is_read_a_page_at_a_time() {
    let (dir, git, repo) = crate::workspace::git::tests::fixture("history");
    let repos = Repos::open(&dir.join("workspace"), Travels::BOTH).unwrap();
    let store = repos.ensure("ts/u").unwrap();
    let store = Repo {
        git_dir: store.clone(),
        work_tree: store,
    };
    // four snapshots, each with its number of files under work/
    let mut parents: Vec<String> = Vec::new();
    for (n, files) in [1, 2, 3, 3].into_iter().enumerate() {
        for file in 0..files {
            let path = repo.work_tree.join(format!("work/f {file}.txt"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, format!("{n}")).unwrap();
        }
        git.ok(Some(&repo), &["add", "work"], &Opts::default())
            .unwrap();
        let tree = git.write_tree(&repo, &repo.git_dir.join("index")).unwrap();
        let meta = Meta {
            branch: (n > 0).then(|| "refs/heads/fix".to_owned()),
            ..Meta::default()
        };
        let of: Vec<&str> = parents.iter().rev().take(1).map(String::as_str).collect();
        let host = if n % 2 == 0 { "navi" } else { "flat" };
        parents.push(
            git.commit_tree(&repo, &tree, &of, &meta.message(host))
                .unwrap(),
        );
    }
    let last = parents.last().unwrap();
    let to = store.git_dir.to_string_lossy();
    let spec = format!("{last}:refs/sync/navi");
    git.ok(Some(&repo), &["push", "-q", &to, &spec], &Opts::default())
        .unwrap();

    let page = |pairs: &[(&str, &str)]| {
        let page = repos
            .history("ts/u", &List::asked(&HISTORY, pairs))
            .unwrap();
        assert_eq!(page.total, 4);
        page.items
    };
    let all = page(&[]);
    // NOTE: made in the same second: which of them comes first is git's to say
    let commits: BTreeSet<_> = all.iter().map(|e| e.commit.clone()).collect();
    assert_eq!(commits, parents.iter().cloned().collect());
    let of = |commit: &str| all.iter().find(|e| e.commit == commit).unwrap();
    let first = of(&parents[0]);
    assert_eq!((first.host.as_str(), first.files), ("navi", 0));
    assert_eq!(first.branch, None, "a detached head");
    let third = of(&parents[2]);
    assert_eq!((third.host.as_str(), third.files), ("navi", 3));
    assert_eq!(third.branch.as_deref(), Some("fix"));
    assert!(!third.merge && third.at > 1_700_000_000_000);

    let (one, two) = (page(&[("limit", "3")]), page(&[("offset", "3")]));
    assert_eq!((one.len(), two.len()), (3, 1));
    let paged: Vec<_> = one.iter().chain(&two).map(|e| &e.commit).collect();
    assert_eq!(paged, all.iter().map(|e| &e.commit).collect::<Vec<_>>());
    assert!(page(&[("offset", "4")]).is_empty());
    assert!(page(&[("offset", "4294967296")]).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn repositories_are_created_bare_with_the_guard() {
    let dir = std::env::temp_dir().join(format!("ccdash-wsrepos-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let repos = Repos::open(&dir.join("workspace"), Travels::BOTH).unwrap();
    assert!(dir.join("workspace/.hooks/pre-receive").is_file());
    assert!(!repos.exists("ts/u"));
    let path = repos.ensure("ts/u").unwrap();
    assert!(repos.exists("ts/u") && path.ends_with("ts/u.git"));
    assert_eq!(
        git_ok(&["config", "receive.shallowUpdate"], Some(&path))
            .unwrap()
            .trim(),
        "true"
    );
    assert_eq!(
        git_ok(&["config", "core.hooksPath"], Some(&path))
            .unwrap()
            .trim(),
        dir.join("workspace").join(".hooks").to_string_lossy()
    );
    assert!(repos.sync_refs("ts/u").unwrap().is_empty());
    assert_eq!(
        repos
            .history("ts/u", &List::asked(&HISTORY, &[]))
            .unwrap()
            .total,
        0
    );
    assert!(repos.blob("ts/u", "zz").is_err());
    gc(&dir.join("workspace")).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}
