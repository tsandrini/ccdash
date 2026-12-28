use super::*;

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

#[test]
fn a_shell_at_its_prompt_is_told_from_one_that_runs_something() {
    let at = |tty: i64, args: &[&str]| {
        let raw = format!("7 (bash) S 1 7 7 {tty} 7 0 0 0 0 0 0 0 0 0 20 0 1 0 4242 0");
        let stat = parse_stat(&raw).unwrap();
        assert_eq!((stat.ppid, stat.start), (1, 4242));
        at_a_prompt(&stat, &strings(args))
    };
    assert!(at(34816, &["-bash"]) && at(34816, &["bash", "--login", "-i"]));
    assert!(at(34816, &["bash", "--rcfile", "/tmp/nix-shell.x"]));
    assert!(!at(0, &["bash"]), "no terminal: fed by a pipe");
    assert!(!at(34816, &["bash", "serve.sh"]));
    assert!(!at(34816, &["bash", "-lc", "make run"]));
}

#[test]
fn a_name_says_the_script_and_no_other_argument() {
    let name = |args: &[&str]| name("node", &strings(args));
    assert_eq!(
        name(&["node", "/w/node_modules/.bin/vite.js"]),
        "node vite.js"
    );
    assert_eq!(name(&["node", "hunter2"]), "node");
    assert_eq!(name(&["node", "--token=a/b"]), "node");
    assert_eq!(name(&["node", "TOKEN=a/b.c"]), "node");
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn what_uses_a_directory_is_found_and_ends_when_asked() {
    use std::process::{Command, Stdio};
    let root = std::env::temp_dir().join(format!("ccdash-holders-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (dir, beside) = (root.join("fix"), root.join("fix-2"));
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(&beside).unwrap();
    let log = fs::File::create(dir.join("log")).unwrap();
    let sleep = |secs: &str, cwd: &Path, out: Stdio| {
        let mut command = Command::new("sleep");
        command.arg(secs).current_dir(cwd).stdout(out);
        command.spawn().unwrap()
    };
    let works_there = sleep("60", &dir, Stdio::null());
    let writes_there = sleep("60", &beside, log.into());
    let mut elsewhere = sleep("60", &beside, Stdio::null());
    let short = sleep("0.1", &dir, Stdio::null());

    let found = of(&dir).await;
    let mut pids = [works_there.id(), writes_there.id()];
    pids.sort_unstable();
    assert_eq!(found.iter().map(|h| h.pid).collect::<Vec<_>>(), pids);

    // NOTE: a child nobody waits for keeps its pid, with no directory
    assert_eq!(stop(&dir, &found).await, []);
    assert!(elsewhere.try_wait().unwrap().is_none());

    let mut deaf = Command::new("sh")
        .args([
            "-c",
            "trap '' TERM; echo ready; while :; do sleep 0.05; done",
        ])
        .current_dir(&dir)
        .stdout(fs::File::create(beside.join("ready")).unwrap())
        .spawn()
        .unwrap();
    while fs::read(beside.join("ready")).unwrap().is_empty() {
        tokio::time::sleep(LOOK_AGAIN).await;
    }
    let left = stop(&dir, &of(&dir).await).await;
    assert_eq!(left.iter().map(|h| h.pid).collect::<Vec<_>>(), [deaf.id()]);

    for child in [&mut deaf, &mut elsewhere] {
        child.kill().unwrap();
        child.wait().unwrap();
    }
    for mut ended in [works_there, writes_there, short] {
        ended.wait().unwrap();
    }
    fs::remove_dir_all(&root).unwrap();
}
