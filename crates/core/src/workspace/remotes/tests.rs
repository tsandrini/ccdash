use std::fs;

use super::*;
use crate::workspace::git::tests::fixture;

fn s(key: &str, value: &str) -> Setting {
    (key.to_owned(), value.to_owned())
}

#[test]
fn only_known_keys_without_secrets_travel() {
    let all = [
        s("remote.origin.url", "git@github.com:o/r.git"),
        s("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
        s(
            "remote.origin.uploadpack",
            "touch /tmp/pwned; git-upload-pack",
        ),
        s("remote.origin.receivepack", "evil"),
        s("remote.origin.proxy", "http://proxy"),
        s(
            "remote.mirror.url",
            "https://user:hunter2@example.com/r.git",
        ),
        s("remote.mirror.fetch", "+refs/*:refs/*"),
        s("remote.tok.pushurl", "https://ghp_token@github.com/o/r.git"),
        s("remote.ssh.url", "ssh://git@host:2222/r.git"),
        s("remote.dotted.name.url", "/srv/r with space.git"),
        s("branch.main.remote", "origin"),
        s("branch.main.merge", "refs/heads/main"),
        s("branch.main.rebase", "true"),
        s("branch.mirrored.remote", "mirror"),
        s("branch.mirrored.merge", "refs/heads/x"),
        s("branch.feat/v1.2.merge", "refs/heads/feat/v1.2"),
        s("branch.nl.merge", "refs/heads/a\nb"),
        s("core.sshcommand", "evil"),
        s("url.evil.insteadof", "git@github.com:"),
    ];
    let kept = travelling(&all);
    let kept: Vec<&str> = kept.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        kept,
        [
            "remote.origin.url",
            "remote.origin.fetch",
            "remote.ssh.url",
            "remote.dotted.name.url",
            "branch.main.remote",
            "branch.main.merge",
            "branch.feat/v1.2.merge",
        ]
    );
    assert_eq!(
        group("branch.feat/v1.2.merge"),
        Some(("branch.feat/v1.2", "merge"))
    );
    assert_eq!(
        group("remote.dotted.name.url"),
        Some(("remote.dotted.name", "url"))
    );
    assert!(!carries_secret("git@github.com:o/r.git"));
    assert!(carries_secret("HTTPS://x-access-token:t@github.com/o/r"));
}

/// A group this host has in any form is left alone; whole groups it
/// lacks are added.
#[test]
fn only_whole_missing_groups_are_added() {
    let ours = [
        s("remote.origin.url", "git@example.com:mine.git"),
        s("branch.main.rebase", "true"),
    ];
    let theirs = [
        s("remote.origin.url", "git@example.com:theirs.git"),
        s("remote.origin.pushurl", "git@example.com:push.git"),
        s("remote.upstream.url", "git@example.com:up.git"),
        s(
            "remote.upstream.fetch",
            "+refs/heads/*:refs/remotes/upstream/*",
        ),
        s("remote.upstream.fetch", "+refs/tags/*:refs/tags/*"),
        s("branch.main.remote", "origin"),
        s("branch.main.merge", "refs/heads/main"),
    ];
    assert_eq!(
        missing(&ours, &theirs),
        [
            s("remote.upstream.url", "git@example.com:up.git"),
            s(
                "remote.upstream.fetch",
                "+refs/heads/*:refs/remotes/upstream/*"
            ),
            s("remote.upstream.fetch", "+refs/tags/*:refs/tags/*"),
            s("branch.main.remote", "origin"),
            s("branch.main.merge", "refs/heads/main"),
        ]
    );
    assert!(missing(&theirs, &theirs).is_empty());
}

#[test]
fn adds_to_a_real_repository() {
    let (dir, git, repo) = fixture("remotes");
    assert!(read(&git, &repo).unwrap().is_empty(), "nothing set yet");
    git.ok(
        Some(&repo),
        &["remote", "add", "origin", "git@example.com:mine.git"],
        &Opts::default(),
    )
    .unwrap();
    let theirs = [
        s("remote.origin.url", "git@example.com:theirs.git"),
        s("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
        s("remote.up.url", "-starts-with-a-dash"),
        s("remote.up.uploadpack", "evil"),
        s("branch.main.remote", "origin"),
        s("branch.main.merge", "refs/heads/main"),
    ];
    assert_eq!(
        add_missing(&git, &repo, &theirs).unwrap(),
        ["remote.up", "branch.main"]
    );
    let now = read(&git, &repo).unwrap();
    assert!(now.contains(&s("remote.origin.url", "git@example.com:mine.git")));
    assert!(!now.contains(&s("remote.origin.url", "git@example.com:theirs.git")));
    assert!(now.contains(&s("remote.up.url", "-starts-with-a-dash")));
    assert!(now.contains(&s("branch.main.merge", "refs/heads/main")));
    let config = fs::read_to_string(repo.git_dir.join("config")).unwrap();
    assert!(!config.contains("uploadpack"), "{config}");
    assert!(
        add_missing(&git, &repo, &theirs).unwrap().is_empty(),
        "settled"
    );
    fs::remove_dir_all(&dir).unwrap();
}
