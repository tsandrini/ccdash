use super::*;

fn key(command: &str) -> String {
    parse(command).key
}

#[test]
fn keys_name_program_and_subcommand() {
    assert_eq!(key("cargo test -q --all-targets"), "cargo test");
    assert_eq!(key("git -C ../repo status --short"), "git status");
    assert_eq!(key("ls -la /tmp"), "ls");
    assert_eq!(
        key("/tmp/ccdash-target/debug/ccdash daemon --config x"),
        "ccdash daemon"
    );
    assert_eq!(
        key("nix flake check --no-write-lock-file"),
        "nix flake check"
    );
    assert_eq!(key("gh pr view 12"), "gh pr view");
    assert_eq!(key("nix build .#ccdash"), "nix build");
    assert_eq!(key("python3 -c 'print(1)'"), "python3");
    assert_eq!(key(""), "");
}

#[test]
fn keys_look_through_wrappers_and_setup() {
    assert_eq!(
        key("CARGO_TARGET_DIR=/tmp/t direnv exec . cargo clippy -q"),
        "cargo clippy"
    );
    assert_eq!(
        key("cd ccdash && direnv exec . cargo test 2>&1 | tail -5"),
        "cargo test"
    );
    assert_eq!(key("timeout 60 nix run nixpkgs#dig -- +short x"), "nix run");
    assert_eq!(
        key("sudo -u root systemctl --user restart ccdash"),
        "systemctl restart"
    );
    assert_eq!(key("nix develop -c cargo build"), "cargo build");
    assert_eq!(key(", jq . file.json"), "jq");
    assert_eq!(key("cd /tmp"), "cd");
    assert_eq!(key("command -v tmux"), "command");
}

#[test]
fn rules_keep_what_claude_code_matches_literally() {
    let c = parse("cd x && direnv exec . cargo test -q");
    assert_eq!(c.rule(), "Bash(direnv exec . cargo test *)");
    assert_eq!(parse("timeout 30 npm test").rule(), "Bash(npm test *)");
    assert_eq!(
        parse("git -C ../repo push origin main").rule(),
        "Bash(git -C ../repo push *)"
    );
    assert_eq!(parse("ls -la").rule(), "Bash(ls *)");
}

#[test]
fn keys_look_into_substitutions_loops_and_conditions() {
    assert_eq!(
        key(r#"TOK=$(curl -s -X POST "http://x/login"); echo $TOK"#),
        "echo"
    );
    assert_eq!(key("cd /tmp && F=$(ls ~/.claude/x.jsonl)"), "ls");
    assert_eq!(key("for p in $(pgrep -x a); do echo $p; done"), "echo");
    assert_eq!(
        key("until timeout 30 ssh host true; do sleep 5; done"),
        "ssh"
    );
    assert_eq!(key("if grep -q x f; then echo y; fi"), "grep");
    assert_eq!(key("(timeout 300 python3 -m http.server)"), "python3");
    assert_eq!(
        key("end=$((SECONDS+180)); until [ 1 ]; do a=$(ssh h uptime); done"),
        "ssh"
    );
    assert_eq!(key("tmux -L ccchan send-keys -t t Enter"), "tmux send-keys");
    assert_eq!(key("b=/nix/store/x"), "");
}

#[test]
fn quotes_and_redirections_stay_inside_words() {
    assert_eq!(
        tokens(r#"echo "a && b" 2>&1; ls"#),
        [
            Some(("echo".into(), "echo".into())),
            Some((r#""a && b""#.into(), "a && b".into())),
            Some(("2>&1".into(), "2>&1".into())),
            None,
            Some(("ls".into(), "ls".into())),
        ]
    );
}
