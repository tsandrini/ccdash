use super::*;
use crate::workspace::git::{Opts, tests::fixture};

fn md(text: &str) -> Vec<File> {
    vec![File::text("SKILL.md", text)]
}

fn merged(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let files = merge(&md(base), &md(ours), &md(theirs)).ok()?;
    Some(String::from_utf8(files[0].content.clone()).unwrap())
}

#[test]
fn what_lies_apart_is_merged_and_what_touches_is_not() {
    let base = "a\nb\nc\nd\ne\n";
    let both = |ours, theirs| merged(base, ours, theirs);
    assert_eq!(
        both("A\nb\nc\nd\ne\n", "a\nb\nc\nd\nE\n").as_deref(),
        Some("A\nb\nc\nd\nE\n")
    );
    // one puts lines in, the other takes some out
    assert_eq!(
        both("new\na\nb\nc\nd\ne\n", "a\nb\nc\ne\n").as_deref(),
        Some("new\na\nb\nc\ne\n")
    );
    // the same change of both is one
    assert_eq!(
        both("a\nX\nc\nd\ne\n", "a\nX\nc\nd\nE\n").as_deref(),
        Some("a\nX\nc\nd\nE\n")
    );
    for (ours, theirs, why) in [
        ("a\nX\nc\nd\ne\n", "a\nY\nc\nd\ne\n", "one line in two ways"),
        ("a\nX\nc\nd\ne\n", "a\nb\nY\nd\ne\n", "lines side by side"),
        (
            "a\nb\nc\nd\ne\nX\n",
            "a\nb\nc\nd\ne\nY\n",
            "both at the end",
        ),
        ("a\nc\nd\ne\n", "a\nB\nc\nd\ne\n", "taken out and changed"),
    ] {
        assert_eq!(both(ours, theirs), None, "{why}");
        assert_eq!(both(theirs, ours), None, "{why}, the other way round");
    }
    // a last line without its end, and line ends that differ, are lines like any other
    assert_eq!(
        merged("a\r\nb\r\nc", "a\r\nb\r\nC", "A\r\nb\r\nc").as_deref(),
        Some("A\r\nb\r\nC")
    );
}

#[test]
fn files_are_merged_by_path_and_the_clashing_ones_named() {
    let file = |path: &str, text: &str| File::text(path, text);
    let base = [
        file("SKILL.md", "a\n"),
        file("b.sh", "b\n"),
        file("c.md", "c\n"),
    ];
    let mut runs = file("b.sh", "b\n");
    runs.executable = true;
    let ours = [file("SKILL.md", "A\n"), runs.clone(), file("c.md", "c\n")];
    let theirs = [
        file("SKILL.md", "a\n"),
        file("b.sh", "B\n"),
        file("new.md", "n\n"),
    ];
    runs.content = b"B\n".to_vec();
    assert_eq!(
        merge(&base, &ours, &theirs).unwrap(),
        [file("SKILL.md", "A\n"), runs, file("new.md", "n\n")],
        "changed there, made to run here, taken out, new"
    );
    let ours = [
        file("SKILL.md", "A\n"),
        file("b.sh", "b\n"),
        file("new.md", "m\n"),
    ];
    let theirs = [
        file("SKILL.md", "Z\n"),
        file("c.md", "C\n"),
        file("new.md", "n\n"),
    ];
    assert_eq!(
        merge(&base, &ours, &theirs).unwrap_err(),
        ["SKILL.md", "c.md", "new.md"],
        "in two ways, changed and taken out, new in two ways"
    );
    let bytes = |content: &[u8]| {
        let content = content.to_vec();
        vec![File {
            content,
            ..file("a.bin", "")
        }]
    };
    let clash = merge(
        &bytes(b"\0a\nb\nc\n"),
        &bytes(b"\0A\nb\nc\n"),
        &bytes(b"\0a\nb\nC\n"),
    );
    assert_eq!(clash.unwrap_err(), ["a.bin"], "no text");
}

/// Random texts, compared with git: what is merged here git merges to the
/// same text, and what git finds in conflict is a clash here.
#[test]
fn git_merges_what_is_merged_here_to_the_same_text() {
    let (dir, git, _) = fixture("harness-merge");
    let mut seed = 7_u64;
    let mut next = |below: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(seed >> 33).unwrap() % below
    };
    let (mut clean, mut clashes) = (0, 0);
    for round in 0..120 {
        let base: Vec<String> = (0..30).map(|n| format!("line {n}\n")).collect();
        let mut change = |name: &str| {
            let mut lines = base.clone();
            for n in 0..=next(3) {
                let at = next(lines.len());
                match next(3) {
                    0 => lines[at] = format!("{name} {n}\n"),
                    1 => lines.insert(at, format!("{name} new {n}\n")),
                    _ => drop(lines.remove(at)),
                }
            }
            lines.concat()
        };
        let (ours, theirs) = (change("ours"), change("theirs"));
        let base = base.concat();
        for (name, text) in [("base", &base), ("ours", &ours), ("theirs", &theirs)] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let paths = ["ours", "base", "theirs"].map(|name| dir.join(name).display().to_string());
        let args = ["merge-file", "-p", &paths[0], &paths[1], &paths[2]];
        let theirs_is = git.run(None, &args, &Opts::default()).unwrap();
        match merged(&base, &ours, &theirs) {
            Some(text) => {
                assert!(theirs_is.ok, "round {round}: git finds a conflict");
                assert_eq!(
                    text,
                    String::from_utf8_lossy(&theirs_is.stdout),
                    "round {round}"
                );
                clean += 1;
            }
            None => clashes += 1,
        }
    }
    assert!(
        clean > 40 && clashes > 10,
        "{clean} merged, {clashes} clashed"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
