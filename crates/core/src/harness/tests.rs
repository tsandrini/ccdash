use std::collections::BTreeSet;

use serde_json::json;

use super::*;
use crate::visibility::{Private, Viewer};

/// The refusal of `files` as a version of the entry `name`.
fn refused(kind: Kind, name: &str, files: &[File]) -> String {
    check_files(kind, name, files).expect_err("a version that is refused")
}

/// The warnings of an accepted version.
fn accepted(kind: Kind, name: &str, files: &[File]) -> Vec<String> {
    check_files(kind, name, files).unwrap_or_else(|why| panic!("refused: {why}"))
}

fn instruction_of(text: &str) -> Vec<File> {
    vec![File::text("commits.md", text)]
}

fn skill_of(text: &str) -> Vec<File> {
    vec![File::text(SKILL_FILE, text)]
}

const DESCRIBED: &str = "---\nname: release\ndescription: Cut a release.\n---\n\n# Release\n";

#[test]
fn a_name_is_lower_case_letters_digits_and_three_marks() {
    for name in [
        "a",
        "7",
        "commit-messages",
        "rust_2024",
        "v1.2-notes",
        "0day",
        &"a".repeat(MAX_NAME),
    ] {
        assert_eq!(check_name(name), Ok(()), "{name}");
    }
    for name in [
        "",
        "Commits",
        "commit messages",
        "-dash",
        ".hidden",
        "_under",
        "a/b",
        "a\\b",
        "ünicode",
        "a\n",
        &"a".repeat(MAX_NAME + 1),
    ] {
        let why = check_name(name).expect_err(name);
        assert!(why.contains("is no name"), "{name}: {why}");
    }
}

#[test]
fn a_name_ends_in_no_dot_and_is_none_that_is_taken() {
    assert!(check_name("notes.").unwrap_err().contains("ends in a dot"));
    assert_eq!(check_name("notes.v2"), Ok(()));
    // Claude Code's own directory of the account's skills
    assert!(check_name("synced").unwrap_err().contains("is taken"));
    assert_eq!(check_name("synced-notes"), Ok(()));
    for name in ["con", "nul", "aux", "prn", "com1", "lpt9", "nul.rules"] {
        let why = check_name(name).expect_err(name);
        assert!(why.contains("device's name on Windows"), "{name}: {why}");
    }
    for name in ["console", "com", "com10", "null", "auxiliary"] {
        assert_eq!(check_name(name), Ok(()), "{name}");
    }
}

#[test]
fn a_path_is_relative_with_plain_segments() {
    for path in [
        "SKILL.md",
        "scripts/run.sh",
        "Reference Notes/API v2.md",
        "a/b/c/d/e/f.txt",
        ".hidden",
        "a.b.c",
        "x_y-z 1.TXT",
    ] {
        assert_eq!(check_path(path), Ok(()), "{path}");
    }
    for (path, why) in [
        ("", "a file has a path"),
        ("/etc/passwd", "relative"),
        ("a//b", "relative"),
        ("a/", "relative"),
        ("../up.md", "`.` and `..`"),
        ("a/../b", "`.` and `..`"),
        ("./a", "`.` and `..`"),
        ("a\\b", "letters, digits"),
        ("C:/x", "letters, digits"),
        ("é.md", "letters, digits"),
        ("a\tb", "letters, digits"),
        ("a\0b", "letters, digits"),
        ("a*b", "letters, digits"),
        (" lead.md", "space"),
        ("trail.md ", "space"),
        ("dir /x.md", "space"),
        ("dir/ x.md", "space"),
        ("trail.", "dot"),
        ("dir./x.md", "dot"),
        ("NUL", "Windows"),
        ("scripts/Con.txt", "Windows"),
        ("aux/helper.py", "Windows"),
        ("a/b/c/d/e/f/g.txt", "at most 6 segments"),
    ] {
        let refused = check_path(path).expect_err(path);
        assert!(refused.contains(why), "{path:?}: {refused}");
    }
    let long = format!("{}.md", "a".repeat(MAX_PATH));
    assert!(check_path(&long).unwrap_err().contains("at most 255"));
    assert_eq!(
        check_path(&format!("{}.md", "a".repeat(MAX_PATH - 3))),
        Ok(())
    );
}

#[test]
fn two_paths_that_differ_only_in_case_are_refused() {
    let files = |paths: &[&str]| -> Vec<File> {
        std::iter::once(File::text(SKILL_FILE, DESCRIBED))
            .chain(paths.iter().map(|path| File::text(path, "x")))
            .collect()
    };
    for (paths, why) in [
        (
            &["notes.md", "Notes.md"][..],
            "`notes.md` and `Notes.md` differ only in case",
        ),
        (
            &["skill.md"],
            "`SKILL.md` and `skill.md` differ only in case",
        ),
        (
            &["Scripts/a.sh", "scripts/b.sh"],
            "`Scripts` and `scripts` differ only in case",
        ),
        (&["a/b.md", "a/b.md"], "`a/b.md` is there twice"),
        (
            &["tools", "tools/run.sh"],
            "`tools` is a file and a directory",
        ),
        (
            &["tools/run.sh", "tools"],
            "`tools` is a file and a directory",
        ),
        (
            &["Tools", "tools/run.sh"],
            "`Tools` and `tools` differ only in case",
        ),
    ] {
        assert_eq!(refused(Kind::Skill, "release", &files(paths)), why);
    }
    assert!(
        accepted(
            Kind::Skill,
            "release",
            &files(&["a/b.md", "a/c.md", "b.md"])
        )
        .is_empty()
    );
}

#[test]
fn a_version_is_held_to_its_sizes() {
    let big = |bytes: usize| File {
        path: "data.bin".into(),
        content: vec![0; bytes],
        executable: false,
    };
    let with = |files: Vec<File>| -> Vec<File> {
        std::iter::once(File::text(SKILL_FILE, DESCRIBED))
            .chain(files)
            .collect()
    };
    assert!(accepted(Kind::Skill, "release", &with(vec![big(MAX_FILE_BYTES)])).is_empty());
    let why = refused(Kind::Skill, "release", &with(vec![big(MAX_FILE_BYTES + 1)]));
    assert!(why.contains("a file has at most 524288"), "{why}");

    let many = |n: usize| -> Vec<File> {
        (0..n)
            .map(|i| File::text(&format!("f{i}.txt"), "x"))
            .collect()
    };
    assert!(accepted(Kind::Skill, "release", &with(many(MAX_FILES - 1))).is_empty());
    let why = refused(Kind::Skill, "release", &with(many(MAX_FILES)));
    assert!(why.contains("65 files: a version has at most 64"), "{why}");

    let parts = |n: usize| -> Vec<File> {
        (0..n)
            .map(|i| File {
                path: format!("part{i}.bin"),
                content: vec![0; MAX_FILE_BYTES],
                executable: false,
            })
            .collect()
    };
    // four full files and the skill's own text are over the whole version's size
    let why = refused(Kind::Skill, "release", &with(parts(4)));
    assert!(why.contains("a version has at most 2097152"), "{why}");
    assert!(accepted(Kind::Skill, "release", &with(parts(3))).is_empty());
    assert_eq!(
        refused(Kind::Skill, "release", &[]),
        "a version has at least one file"
    );
}

#[test]
fn an_instruction_is_one_file_named_after_it() {
    assert!(
        accepted(
            Kind::Instruction,
            "commits",
            &instruction_of("Write them short.\n")
        )
        .is_empty()
    );
    let two = vec![File::text("commits.md", "x"), File::text("more.md", "y")];
    assert_eq!(
        refused(Kind::Instruction, "commits", &two),
        "an instruction is one file, `commits.md`"
    );
    let why = refused(Kind::Instruction, "commits", &[File::text("rules.md", "x")]);
    assert!(why.contains("`commits.md`, not `rules.md`"), "{why}");
    let why = refused(
        Kind::Instruction,
        "commits",
        &[File::text("docs/commits.md", "x")],
    );
    assert!(why.contains("not `docs/commits.md`"), "{why}");
    let binary = File {
        path: "commits.md".into(),
        content: vec![0xff, 0xfe, 0x00],
        executable: false,
    };
    assert_eq!(
        refused(Kind::Instruction, "commits", &[binary]),
        "`commits.md` is not UTF-8 text"
    );
    // a text of nothing is taken, and said
    for empty in ["", "  \n", "---\npaths: [\"src/**\"]\n---\n"] {
        assert_eq!(
            accepted(Kind::Instruction, "commits", &instruction_of(empty)),
            ["the instruction says nothing"],
            "{empty:?}"
        );
    }
}

/// An instruction `commits` whose frontmatter is `front`.
fn ruled(front: &str) -> Vec<File> {
    instruction_of(&format!("---\n{front}\n---\n\nKeep it short.\n"))
}

/// A skill `release` whose frontmatter is `front` and a description.
fn released(front: &str) -> Vec<File> {
    skill_of(&format!(
        "---\n{front}\ndescription: Cut a release.\n---\n# Release\n"
    ))
}

/// The one warning of an accepted version.
fn warned(kind: Kind, name: &str, files: &[File]) -> String {
    let mut warnings = accepted(kind, name, files);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    warnings.remove(0)
}

#[test]
fn a_frontmatter_is_found_as_claude_code_finds_it() {
    use front::Fence;
    let found = |block, line, body| Fence::Found { block, line, body };
    assert_eq!(
        front::fence("---\na: b\n---\ntext\n"),
        found("a: b\n", 2, "text\n")
    );
    // blanks after either fence, and lines of nothing before the block
    assert_eq!(
        front::fence("--- \na: b\n---  \ntext"),
        found("a: b\n", 2, "text")
    );
    assert_eq!(
        front::fence("---\t\r\na: b\r\n---\r\n\r\ntext"),
        found("a: b\r\n", 2, "text")
    );
    assert_eq!(front::fence("---\n\n\na: b\n---"), found("a: b\n", 4, ""));
    assert_eq!(front::fence("---\n  a: b\n---\n"), found("  a: b\n", 2, ""));
    assert_eq!(front::fence("---\n---\n"), found("", 2, ""));
    // the block ends at the first `---`, wherever on a line it stands
    assert_eq!(
        front::fence("---\na: b --- c\n---\n"),
        found("a: b ", 2, "c\n---\n")
    );
    assert_eq!(
        front::fence("---\na: b\n----\ntext"),
        found("a: b\n", 2, "-\ntext")
    );
    assert_eq!(front::fence("---\na: b\n"), Fence::Open);
    for none in [
        "",
        "text\n---\na: b\n---\n",
        "----\na: b\n---\n",
        "---a: b\n---\n",
        " ---\na: b\n---\n",
        "--- a\n---\n",
        "\n---\na: b\n---\n",
    ] {
        assert_eq!(front::fence(none), Fence::Absent, "{none:?}");
    }

    // so a name behind a fence with a blank after it is read
    for text in [
        "--- \nname: other\n---\n",
        "---\t \r\nname: other\r\n--- \r\n",
        "---\n\n\nname: other\n---",
    ] {
        assert_eq!(
            refused(Kind::Skill, "release", &skill_of(text)),
            "`name:` in `SKILL.md` is \"other\", and the entry is `release`",
            "{text:?}"
        );
    }
    // and one after the block's end is text
    let after = "---\ndescription: Cut a release. ---\nname: other\n---\n";
    assert!(accepted(Kind::Skill, "release", &skill_of(after)).is_empty());
    // a line of four dashes opens none
    let warning = warned(
        Kind::Skill,
        "release",
        &skill_of("----\nname: other\n---\n"),
    );
    assert!(warning.contains("no `description:`"), "{warning}");
}

#[test]
fn an_instruction_s_paths_are_a_list_or_one_string() {
    for front in [
        "paths: \"src/**\"",
        "paths: \"src/**, lib/**\"",
        "paths: 'src/**'",
        "paths: src/**",
        "paths: src/**, lib/**",
        "paths: [\"src/**\"]",
        "paths: ['src/**', \"docs/*.{md,mdx}\"]",
        "paths: [src/**, docs/**]",
        "paths: [src/**,]",
        "paths: [\"a, b\", 'c]d'] # two",
        "paths:\n  - \"src/**\"\n  - docs/**",
        "paths:\n- src/**\n- 'a, b'",
        "paths:\n  # the code\n  - \"src/**\" # all of it\n\n  - \"{lib,bin}/**\"",
        "description: only a description",
        "pathsets: nothing this reads",
        // what YAML reads as a number or a truth value is not refused upon a guess
        "paths: [1, 2]",
        "paths: true",
        "paths:\n  - 7",
    ] {
        assert!(
            accepted(Kind::Instruction, "commits", &ruled(front)).is_empty(),
            "{front}"
        );
    }
    // surely neither: a table
    for front in [
        "paths:\n  glob: src/**",
        "paths: # which\n  include: \"src/**\"\n  exclude: x",
        "paths:\n\n  glob:",
    ] {
        let why = refused(Kind::Instruction, "commits", &ruled(front));
        assert!(
            why.contains(
                "`paths:` in the frontmatter of `commits.md` is a list or one string, not a table"
            ),
            "{front}: {why}"
        );
    }
    // CRLF line ends read the same
    let windows = "---\r\npaths:\r\n  - \"src/**\"\r\n---\r\n\r\nKeep it short.\r\n";
    assert!(accepted(Kind::Instruction, "commits", &instruction_of(windows)).is_empty());
    let windows = windows.replace("  - \"src/**\"", "  glob: x");
    let why = refused(Kind::Instruction, "commits", &instruction_of(&windows));
    assert!(why.contains("not a table (line 3)"), "{why}");
    // a table under another key is not this rule's, and one in a skill neither
    let warning = warned(Kind::Instruction, "commits", &ruled("hooks:\n  glob: x"));
    assert!(warning.contains("line 3 of `commits.md`"), "{warning}");
    let warning = warned(Kind::Skill, "release", &released("paths:\n  glob: x"));
    assert!(warning.contains("line 3 of `SKILL.md`"), "{warning}");
    // without a frontmatter a line `paths:` is text
    assert!(
        accepted(
            Kind::Instruction,
            "commits",
            &instruction_of("paths:\n  glob: src/**\n")
        )
        .is_empty()
    );
}

#[test]
fn an_empty_paths_is_taken_and_said_not_to_be_known() {
    for front in [
        "paths:",
        "paths: []",
        "paths: \"\"",
        "paths: ''",
        "paths: # none yet",
        "paths: [\"\"]",
        "paths:\n  - \"\"",
    ] {
        let warning = warned(Kind::Instruction, "commits", &ruled(front));
        assert!(
            warning.contains("`paths:` in `commits.md` is empty")
                && warning.contains("for every session or for none is not known"),
            "{front}: {warning}"
        );
    }
}

#[test]
fn a_frontmatter_in_a_form_that_is_not_read_is_taken_with_a_warning_that_names_the_line() {
    // a block and the line of it that is not read
    for (front, line) in [
        ("\"name\": other", 2),
        (" name: other", 2),
        ("name: release\n  other", 3),
        ("name: other\n  again", 3),
        ("name:\n  other", 3),
        ("name: |\n  other", 2),
        ("name: >-\n  other", 2),
        ("name: >2 # folded\n  other", 2),
        ("name: {a: b}", 2),
        ("name: other\nname: release", 3),
        ("name : other", 2),
        ("name:other", 2),
        ("name: other\n\tx: y", 3),
        // a line end to YAML, none to a split at `\n`: the name would hide behind the comment
        ("# note\rname: other\ndescription: x", 2),
        ("name: release\rname: other", 2),
        ("name: \"other", 2),
        ("name: \"oth\\u0065r\"", 2),
        ("name: \"other\" trailing", 2),
        ("name: 'other'# no blank", 2),
        ("tools: [a,\n  b]\nname: other", 2),
        ("tools: [a, [b]]\nname: other", 2),
        ("tools: [a,, b]\nname: other", 2),
        ("? name\n: other", 2),
        ("- name", 2),
        ("name: other\ntools:\n  - a\n   - b", 5),
        ("name: other\ntools:\n  -", 4),
        ("name: other\ntools:\n  - [a, b]", 4),
        ("name: other\nmetadata:\n  author: someone", 4),
        ("ünicode: other", 2),
        ("just words", 2),
    ] {
        let warning = warned(Kind::Skill, "release", &released(front));
        assert!(
            warning.starts_with(&format!("line {line} of `SKILL.md`: "))
                && warning.contains("`name` and `description` could not be checked"),
            "{front}: {warning}"
        );
    }
    for (front, line) in [
        ("paths:\n  src/**", 3),
        ("paths: >\n  src/**", 2),
        ("paths: [[\"a\"]]", 2),
        ("paths: [src/**, a[0]]", 2),
        ("paths: [\"src/**\",\n  \"lib/**\"]", 2),
        ("paths:\n  - src/**\n    lib/**", 4),
        ("paths: {a: b}", 2),
        ("paths: \"src/**\"\npaths: \"lib/**\"", 3),
    ] {
        let warning = warned(Kind::Instruction, "commits", &ruled(front));
        assert!(
            warning.starts_with(&format!("line {line} of `commits.md`: "))
                && warning.contains("`paths` could not be checked"),
            "{front}: {warning}"
        );
    }
    // a byte-order mark before the fence: not known whether it is read at all
    let warning = warned(
        Kind::Skill,
        "release",
        &skill_of("\u{feff}---\nname: other\n---\n"),
    );
    assert!(
        warning.contains("starts with a byte-order mark")
            && warning.contains("`name` and `description` could not be checked"),
        "{warning}"
    );
    assert!(
        accepted(
            Kind::Instruction,
            "commits",
            &instruction_of("\u{feff}# Commits\n")
        )
        .is_empty()
    );
}

#[test]
fn a_plain_value_yaml_reads_otherwise_is_taken_with_a_warning_to_quote_it() {
    // a block, the line and the value as it is named
    for (front, line, written) in [
        ("paths:\n  - *.md", 3, "*.md"),
        ("paths:\n  - src/**\n  - {a,b}/**", 4, "{a,b}/**"),
        ("paths: *.md", 2, "*.md"),
        ("paths: [*.md, src/**]", 2, "*.md"),
        ("paths:\n  - [a-z]*.md", 3, "[a-z]*.md"),
        ("paths: [a-z]*.md", 2, "[a-z]*.md"),
        ("paths:\n  - !docs/**", 3, "!docs/**"),
        ("paths:\n  - &all src/**", 3, "&all src/**"),
        ("paths:\n  - |x", 3, "|x"),
        ("paths:\n  - >x", 3, ">x"),
        ("paths:\n  - %x", 3, "%x"),
        ("paths:\n  - @x", 3, "@x"),
        ("paths:\n  - `x`", 3, "`x`"),
        ("paths:\n  - ]x", 3, "]x"),
        ("paths:\n  - }x", 3, "}x"),
        ("paths: ,x", 2, ",x"),
        ("paths:\n  - - nested", 3, "- nested"),
        ("paths:\n  - ? x", 3, "? x"),
        ("paths:\n  - : x", 3, ": x"),
        ("paths:\n  - glob: src/**", 3, "glob: src/**"),
        ("paths:\n  - src/** # all of it", 3, "src/** # all of it"),
        ("paths: src/**: x", 2, "src/**: x"),
        ("paths: src/**:", 2, "src/**:"),
        (
            "description: Use when: asked\npaths: \"src/**\"",
            2,
            "Use when: asked",
        ),
    ] {
        let warning = warned(Kind::Instruction, "commits", &ruled(front));
        assert!(
            warning.starts_with(&format!("line {line} of `commits.md`: `{written}` under `"))
                && warning.contains("put it in quotes")
                && warning.contains("Claude Code's documentation says")
                && warning.contains("would then load for every session"),
            "{front}: {warning}"
        );
    }
    // braces in a list written in one line: each half is named
    let warnings = accepted(
        Kind::Instruction,
        "commits",
        &ruled("paths: [docs/*.{md,mdx}]"),
    );
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings[0].contains("`docs/*.{md` under `paths:`"));
    assert!(warnings[1].contains("`mdx}` under `paths:`"));
    // without a `paths:`, nothing is said of sessions
    let warning = warned(
        Kind::Instruction,
        "commits",
        &ruled("description: Use when: asked"),
    );
    assert!(
        warning.contains("put it in quotes") && !warning.contains("every session"),
        "{warning}"
    );
}

/// When Claude Code has an instruction `commits` whose frontmatter is
/// `front`.
fn applies(front: &str) -> Applies {
    Applies::of(Kind::Instruction, "commits", &ruled(front))
}

fn to_paths(globs: &[&str]) -> Applies {
    Applies::Paths {
        globs: globs.iter().map(|glob| (*glob).to_owned()).collect(),
    }
}

#[test]
fn a_version_applies_to_the_paths_its_main_file_names_beyond_doubt() {
    for (front, globs) in [
        // a list of `- item` lines, quoted or not: each item as written
        (
            "paths:\n  - \"src/**/*.ts\"\n  - 'docs/**'\n  - lib/**",
            &["src/**/*.ts", "docs/**", "lib/**"][..],
        ),
        (
            "paths:\n# the code\n- \"src/**/*.{ts,tsx}\" # both\n\n- 'a, b'",
            &["src/**/*.{ts,tsx}", "a, b"],
        ),
        // a list written in one line
        (
            "paths: [\"src/**\", 'docs/*.{md,mdx}', lib/**]",
            &["src/**", "docs/*.{md,mdx}", "lib/**"],
        ),
        ("paths: [src/**,] # one", &["src/**"]),
        // one string: its parts between the commas that stand in no braces
        (
            "paths: \"src/**/*.{ts,tsx}, docs/**\"",
            &["src/**/*.{ts,tsx}", "docs/**"],
        ),
        (
            "paths: src/**/*.{ts,tsx}, docs/**",
            &["src/**/*.{ts,tsx}", "docs/**"],
        ),
        ("paths: 'src/**'", &["src/**"]),
        ("paths: src/**", &["src/**"]),
        (
            "paths: \" a/** ,, {b,{c,d}}/**,e}/** , \"",
            &["a/**", "{b,{c,d}}/**", "e}/**"],
        ),
        // whatever else the block holds, and an item of nothing among the others
        (
            "description: Tests.\npaths: \"storefront/**\"\nowner: 7",
            &["storefront/**"],
        ),
        ("paths: [\"\", \"src/**\", ' ']", &["src/**"]),
    ] {
        assert_eq!(applies(front), to_paths(globs), "{front}");
    }
    // CR LF line ends read the same
    let windows = "---\r\npaths:\r\n  - \"src/**\"\r\n---\r\n\r\nKeep it short.\r\n";
    assert_eq!(
        Applies::of(Kind::Instruction, "commits", &instruction_of(windows)),
        to_paths(&["src/**"])
    );

    assert_eq!(json!(Applies::Always), json!({ "when": "always" }));
    assert_eq!(json!(Applies::Unread), json!({ "when": "unread" }));
    let some = to_paths(&["src/**/*.{ts,tsx}", "docs/**"]);
    assert_eq!(
        json!(some),
        json!({ "when": "paths", "globs": ["src/**/*.{ts,tsx}", "docs/**"] })
    );
    for one in [Applies::Always, Applies::Unread, some] {
        let read: Applies = serde_json::from_value(json!(one)).unwrap();
        assert_eq!(read, one);
    }
}

#[test]
fn a_version_whose_main_file_names_no_paths_applies_always() {
    for front in [
        "description: only a description",
        "pathsets: nothing this reads",
        "Paths: \"src/**\"",
        // a value in doubt beside no `paths`: read or ignored, the block names none
        "description: Use when: asked",
        "tools:\n  - *all",
    ] {
        assert_eq!(applies(front), Applies::Always, "{front}");
    }
    for text in [
        "",
        "Keep it short.\n",
        "---\n---\n",
        // without a frontmatter a line `paths:` is text, and so is one never closed
        "paths:\n  - \"src/**\"\n",
        "---\npaths:\n  - \"src/**\"\n\nKeep it short.\n",
        "\n---\npaths: \"src/**\"\n---\n",
        "\u{feff}# Commits\n",
    ] {
        assert_eq!(
            Applies::of(Kind::Instruction, "commits", &instruction_of(text)),
            Applies::Always,
            "{text:?}"
        );
    }
    // a main file that is not there or no text holds the version to no paths
    let scoped = "---\npaths: \"src/**\"\n---\nKeep it short.\n";
    let other = [File::text("other.md", scoped)];
    assert_eq!(
        Applies::of(Kind::Instruction, "commits", &other),
        Applies::Always
    );
    assert_eq!(
        Applies::of(Kind::Skill, "commits", &instruction_of(scoped)),
        Applies::Always
    );
    let binary = File {
        path: "commits.md".into(),
        content: vec![0xff, 0xfe, 0x00],
        executable: false,
    };
    assert_eq!(
        Applies::of(Kind::Instruction, "commits", &[binary]),
        Applies::Always
    );
}

#[test]
fn a_paths_that_is_empty_or_not_read_beyond_doubt_is_unread() {
    for front in [
        // empty: every session or none, Claude Code's documentation does not say
        "paths:",
        "paths: []",
        "paths: \"\"",
        "paths: ''",
        "paths: # none yet",
        "paths: [\"\"]",
        "paths:\n  - \"\"",
        "paths: \" , \"",
        // what YAML reads as a number, a truth value or nothing
        "paths: true",
        "paths: 12",
        "paths: ~",
        "paths: [1, 2]",
        "paths: [src/**, 7]",
        "paths:\n  - src/**\n  - null",
        // a plain value YAML reads otherwise, of `paths` or of another key
        "paths: *.md",
        "paths:\n  - src/**\n  - {a,b}/**",
        "paths: [docs/*.{md,mdx}]",
        "paths:\n  - src/** # all of it",
        "description: Use when: asked\npaths: \"src/**\"",
        // a form that is not read, of `paths` or of another line
        "paths:\n  glob: src/**",
        "paths: >\n  src/**",
        "paths:\n  src/**",
        "paths: [[\"a\"]]",
        "paths: {a: b}",
        "paths: [\"src/**\",\n  \"lib/**\"]",
        "paths: \"src/**\"\npaths: \"lib/**\"",
        "paths: \"src/**\"\nhooks:\n  glob: x",
        "\"paths\": \"src/**\"",
        "description: |\n  Keep it short.",
        // a control character in a glob
        "paths: \"src/\u{7}**\"",
        "paths:\n  - \"src/**\"\n  - \"lib/\u{1b}[0m**\"",
    ] {
        assert_eq!(applies(front), Applies::Unread, "{front}");
    }
    // a byte-order mark before the fence: whether the block is read at all is not known
    let marked = "\u{feff}---\npaths: \"src/**\"\n---\nKeep it short.\n";
    assert_eq!(
        Applies::of(Kind::Instruction, "commits", &instruction_of(marked)),
        Applies::Unread
    );
}

#[test]
fn a_paths_is_listed_up_to_so_many_globs_and_bytes_and_no_further() {
    let many = |n: usize| -> Vec<String> { (0..n).map(|i| format!("src/{i}/**")).collect() };
    let listed = |globs: &[String]| {
        let items: String = globs.iter().map(|g| format!("\n  - \"{g}\"")).collect();
        (
            applies(&format!("paths:{items}")),
            applies(&format!("paths: \"{}\"", globs.join(", "))),
        )
    };
    let full = Applies::Paths {
        globs: many(MAX_GLOBS),
    };
    assert_eq!(listed(&many(MAX_GLOBS)), (full.clone(), full));
    assert_eq!(
        listed(&many(MAX_GLOBS + 1)),
        (Applies::Unread, Applies::Unread)
    );
    // few globs, and long ones: by what they weigh together
    let long = |bytes: usize| vec!["a".repeat(bytes / 2), "b".repeat(bytes - bytes / 2)];
    let fits = Applies::Paths {
        globs: long(MAX_GLOBS_BYTES),
    };
    assert_eq!(listed(&long(MAX_GLOBS_BYTES)), (fits.clone(), fits));
    assert_eq!(
        listed(&long(MAX_GLOBS_BYTES + 1)),
        (Applies::Unread, Applies::Unread)
    );
}

#[test]
fn a_skill_applies_as_its_skill_file_says() {
    let of = |files: &[File]| Applies::of(Kind::Skill, "release", files);
    assert_eq!(of(&skill_of(DESCRIBED)), Applies::Always);
    assert_eq!(
        of(&released("paths: \"storefront/**\"")),
        to_paths(&["storefront/**"])
    );
    assert_eq!(
        of(&released(
            "name: release\npaths:\n  - \"storefront/src/**\"\n  - billing/**"
        )),
        to_paths(&["storefront/src/**", "billing/**"])
    );
    // the files beside it say nothing of it
    let beside = vec![
        File::text(SKILL_FILE, DESCRIBED),
        File::text("release.md", "---\npaths: \"docs/**\"\n---\n"),
        File::text("reference/SKILL.md", "---\npaths: \"docs/**\"\n---\n"),
    ];
    assert_eq!(of(&beside), Applies::Always);
    for front in [
        "paths:",
        "paths:\n  glob: x",
        "paths: \"src/**\"\nmetadata:\n  author: someone",
        "name: |\n  release",
    ] {
        assert_eq!(of(&released(front)), Applies::Unread, "{front}");
    }
}

#[test]
fn a_frontmatter_never_closed_is_text_and_said() {
    let open = "---\npaths:\n  glob: nonsense\n\nKeep it short.\n";
    let warning = warned(Kind::Instruction, "commits", &instruction_of(open));
    assert!(warning.contains("`commits.md` is not closed"), "{warning}");
    let warnings = accepted(Kind::Skill, "release", &skill_of("---\nname: other\n"));
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings[0].contains("`SKILL.md` is not closed"));
    assert!(warnings[1].contains("no `description:`"));
}

#[test]
fn a_skill_has_a_skill_file_whose_name_is_the_entry_s() {
    assert!(accepted(Kind::Skill, "release", &skill_of(DESCRIBED)).is_empty());
    let beside = vec![
        File::text(SKILL_FILE, DESCRIBED),
        File::text("checklist.md", "- tag\n"),
        File {
            path: "scripts/tag.sh".into(),
            content: b"#!/bin/sh\nexit 0\n".to_vec(),
            executable: true,
        },
        File {
            path: "assets/logo.png".into(),
            content: vec![0x89, 0x50, 0x4e, 0x47, 0xff],
            executable: false,
        },
    ];
    assert!(accepted(Kind::Skill, "release", &beside).is_empty());

    assert_eq!(
        refused(Kind::Skill, "release", &[File::text("README.md", "x")]),
        "a skill has a `SKILL.md`"
    );
    assert_eq!(
        refused(
            Kind::Skill,
            "release",
            &[File::text("docs/SKILL.md", DESCRIBED)]
        ),
        "a skill has a `SKILL.md`"
    );
    assert_eq!(
        refused(Kind::Skill, "release", &[File::text("skill.md", DESCRIBED)]),
        "a skill has a `SKILL.md`"
    );
    let binary = File {
        path: SKILL_FILE.into(),
        content: vec![0xc3, 0x28],
        executable: false,
    };
    assert_eq!(
        refused(Kind::Skill, "release", &[binary]),
        "`SKILL.md` is not UTF-8 text"
    );
}

#[test]
fn a_skill_s_name_is_refused_only_where_it_is_read_beyond_doubt_and_differs() {
    for (front, given) in [
        ("name: deploy", "deploy"),
        ("name: \"Release\"", "Release"),
        ("name: 'release '", "release "),
        ("name: \"re\\\"lease\"", "re\"lease"),
        ("name: 'it''s'", "it's"),
        ("name: \"deploy\" # the old one", "deploy"),
        ("# which\n\nname:   deploy  ", "deploy"),
        ("tools: [Read, \"Bash(git *)\"]\nname: deploy", "deploy"),
        ("tools:\n  - Read\nname: deploy", "deploy"),
    ] {
        assert_eq!(
            refused(Kind::Skill, "release", &released(front)),
            format!("`name:` in `SKILL.md` is {given:?}, and the entry is `release`"),
            "{front}"
        );
    }
    for front in [
        "name: release",
        "name: \"release\"",
        "name: 'release'",
        "name: \"release\" # as the directory",
        "nickname: other",
        // nothing, a number, a truth value, a list: what Claude Code makes of it is not known
        "name:",
        "name: # to come",
        "name: 12",
        "name: true",
        "name: [other]",
        "name:\n  - other",
    ] {
        assert!(
            accepted(Kind::Skill, "release", &released(front)).is_empty(),
            "{front}"
        );
    }
    // a value of the block YAML reads otherwise: the block is in doubt, the name with it
    for front in [
        "name: other # the old one",
        "name: other: one",
        "name: other\nhint: Use when: asked",
        "name: other\ntools:\n  - *all",
    ] {
        let warning = warned(Kind::Skill, "release", &released(front));
        assert!(
            warning.contains("put it in quotes") && !warning.contains("every session"),
            "{front}: {warning}"
        );
    }
}

#[test]
fn a_skill_without_a_description_is_taken_with_a_warning() {
    let undescribed = |text: &str| -> bool {
        let warnings = accepted(Kind::Skill, "release", &skill_of(text));
        assert!(warnings.len() <= 1, "{warnings:?}");
        warnings
            .first()
            .is_some_and(|w| w.contains("no `description:`") && w.contains("when to load"))
    };
    for front in [
        "name: release",
        "description:",
        "description: \"\"",
        "description: ''",
        "description:   # to be written",
    ] {
        assert!(
            undescribed(&format!("---\n{front}\n---\n# Release\n")),
            "{front}"
        );
    }
    assert!(undescribed("# Release\n\nNo frontmatter at all.\n"));
    assert!(undescribed(""));
    for front in [
        "description: Cut a release.",
        "description: \"Cut a release: tag, build, publish.\"",
        "description: 'Cut a release'",
        "description: [cut, release]",
    ] {
        assert!(
            accepted(
                Kind::Skill,
                "release",
                &skill_of(&format!("---\n{front}\n---\n# Release\n"))
            )
            .is_empty(),
            "{front}"
        );
    }
    // a block that is not read says that, and nothing of a description it did not look for
    for front in [
        "description: |\n  Cut a release.\n  Use when asked to ship.",
        "description: >-\n  Cut a release.",
        "description:\n  Cut a release.",
        "metadata:\n  description: nested is not it",
    ] {
        let text = format!("---\n{front}\n---\n# Release\n");
        let warning = warned(Kind::Skill, "release", &skill_of(&text));
        assert!(
            warning.contains("could not be checked"),
            "{front}: {warning}"
        );
    }
}

#[test]
fn a_note_is_one_line() {
    assert_eq!(
        check_note("  shorter subject line \n"),
        Ok("shorter subject line".into())
    );
    assert_eq!(check_note(""), Ok(String::new()));
    assert!(check_note("one\ntwo").unwrap_err().contains("one line"));
    assert!(check_note("tab\there").unwrap_err().contains("one line"));
    assert_eq!(
        check_note(&"é".repeat(MAX_NOTE)).map(|n| n.chars().count()),
        Ok(MAX_NOTE)
    );
    assert!(
        check_note(&"a".repeat(MAX_NOTE + 1))
            .unwrap_err()
            .contains("at most 200")
    );
}

#[test]
fn a_note_holds_no_character_a_reader_does_not_see() {
    for hidden in [
        '\u{ad}',
        '\u{61c}',
        '\u{200b}',
        '\u{200d}',
        '\u{200f}',
        '\u{202e}',
        '\u{2060}',
        '\u{2066}',
        '\u{2069}',
        '\u{feff}',
        '\u{fffb}',
        '\u{1d173}',
        '\u{e0000}',
        '\u{e0001}',
        '\u{e0041}',
        '\u{e007f}',
    ] {
        assert!(unseen(hidden), "U+{:04X}", u32::from(hidden));
        let why = check_note(&format!("fix{hidden} a typo")).unwrap_err();
        assert!(
            why.contains("a character a reader does not see")
                && why.contains(&format!("(U+{:04X})", u32::from(hidden))),
            "{why}"
        );
    }
    // what is seen, a mark upon a letter and a blank of some width are none
    for seen in [
        'a',
        ' ',
        'é',
        '\u{301}',
        '日',
        '👍',
        '\u{a0}',
        '\u{2009}',
        '\u{200a}',
        '\u{2028}',
        '\u{2065}',
        '\u{fe0f}',
        '\u{e0080}',
        '\u{e0100}',
    ] {
        assert!(!unseen(seen), "U+{:04X}", u32::from(seen));
    }
    for note in ["naïve café", "日本語の説明", "ok 👍", "a\u{301} la carte"] {
        assert_eq!(check_note(note), Ok(note.to_owned()));
    }
}

#[test]
fn a_file_of_text_with_characters_a_reader_does_not_see_is_taken_with_a_warning_of_its_own() {
    let files = vec![
        File::text(SKILL_FILE, DESCRIBED),
        File::text(
            "steps.md",
            "one\ntwo\u{200b}\nthree \u{202e}reversed\u{202c}\n",
        ),
        File::text("family.md", "👨\u{200d}👩\u{200d}👧\n"),
        File::text("marked.md", "\u{feff}# A mark at the head is none\n"),
        File::text("plain.md", "naïve café, 日本語\n"),
        File {
            path: "logo.png".into(),
            // NOTE: U+200B and a byte that is no text
            content: vec![0xe2, 0x80, 0x8b, 0xff],
            executable: false,
        },
    ];
    let said = "what a diff shows of it is not all there is";
    assert_eq!(
        accepted(Kind::Skill, "release", &files),
        [
            format!(
                "`steps.md` holds 3 characters a reader does not see, the first on line 2 \
                (U+200B): {said}"
            ),
            format!(
                "`family.md` holds 2 characters a reader does not see, the first on line 1 \
                (U+200D): {said}"
            ),
        ]
    );
    let one = instruction_of("Keep it short.\n\nNo\u{2060}break here, \u{e0041}.\n");
    let warning = warned(Kind::Instruction, "commits", &one[..1]);
    assert!(
        warning.starts_with("`commits.md` holds 2 characters")
            && warning.contains("the first on line 3 (U+2060)"),
        "{warning}"
    );
    let one = instruction_of("Keep it short\u{feff}.\n");
    let warning = warned(Kind::Instruction, "commits", &one);
    assert!(
        warning.starts_with("`commits.md` holds 1 character a reader")
            && warning.contains("line 1 (U+FEFF)"),
        "{warning}"
    );
}

#[test]
fn a_content_s_digest_is_its_sha_256_in_hex() {
    assert_eq!(
        digest(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        digest(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    // the digest the state sync takes of a line
    let line: String = crate::sync::line_digest("abc")
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(digest(b"abc"), line);

    let file = File {
        path: "scripts/tag.sh".into(),
        content: b"abc".to_vec(),
        executable: true,
    };
    let kept = Kept::of(file.clone());
    assert_eq!(kept.digest, digest(b"abc"));
    assert_eq!(
        (kept.path.as_str(), kept.executable),
        ("scripts/tag.sh", true)
    );
    assert_eq!(kept.file(), file);
}

#[test]
fn a_token_is_the_same_one_whatever_it_is_called() {
    let phone = Origin::panel(Some(3), "Phone");
    assert_eq!(
        json!(phone),
        json!({ "kind": "panel", "detail": "Phone", "token": 3 })
    );
    assert!(phone.same(&Origin::panel(Some(3), "Phone, renamed")));
    assert!(!phone.same(&Origin::panel(Some(4), "Phone")));
    assert!(!phone.same(&Origin::panel(None, "Phone")));
    let hub = Origin::panel(None, "the hub's token");
    assert!(hub.same(&Origin::panel(None, "anything")));

    let session = Origin::new(OriginKind::Session, "5f2c");
    assert_eq!(
        json!(session),
        json!({ "kind": "session", "detail": "5f2c", "token": null })
    );
    assert!(session.same(&Origin::new(OriginKind::Session, "5f2c")));
    assert!(!session.same(&Origin::new(OriginKind::Session, "77aa")));
    assert!(!session.same(&Origin::new(OriginKind::Machine, "5f2c")));

    // a token's label is taken out, a session's id and a host stay
    let (mut phone, mut session) = (phone, session);
    phone.hide_label();
    session.hide_label();
    assert_eq!((phone.detail.as_deref(), phone.token), (None, Some(3)));
    assert_eq!(session.detail.as_deref(), Some("5f2c"));
}

#[test]
fn an_entry_for_everywhere_is_seen_only_by_a_viewer_held_to_no_workspace() {
    let sight = |only: Option<&[&str]>| {
        Viewer::Screen {
            shows: false,
            only: only.map(|names| {
                names
                    .iter()
                    .map(|n| (*n).to_owned())
                    .collect::<BTreeSet<_>>()
            }),
        }
        .sight(&Private::default())
    };
    let (all, held, none) = (sight(None), sight(Some(&["acme"])), sight(Some(&[])));
    assert!(Scope::Everywhere.seen_by(&all));
    assert!(!Scope::Everywhere.seen_by(&held));
    assert!(!Scope::Everywhere.seen_by(&none));
    assert!(Scope::workspace("acme").seen_by(&all));
    assert!(Scope::workspace("acme").seen_by(&held));
    assert!(!Scope::workspace("personal").seen_by(&held));
    assert!(!Scope::workspace("acme").seen_by(&none));
}

#[test]
fn a_machine_is_to_have_what_is_for_everywhere_and_for_its_workspaces() {
    let has = ["acme".to_owned()];
    assert!(Scope::Everywhere.reaches(&has));
    assert!(Scope::Everywhere.reaches(&[]));
    assert!(Scope::workspace("acme").reaches(&has));
    assert!(!Scope::workspace("personal").reaches(&has));
    assert!(!Scope::workspace("acme").reaches(&[]));
}

#[test]
fn the_names_the_store_and_the_api_use_read_back() {
    for kind in Kind::ALL {
        assert_eq!(Kind::parse(kind.name()), Some(kind));
        assert_eq!(json!(kind), json!(kind.name()));
    }
    for state in State::ALL {
        assert_eq!(State::parse(state.name()), Some(state));
        assert_eq!(json!(state), json!(state.name()));
    }
    for origin in OriginKind::ALL {
        assert_eq!(OriginKind::parse(origin.name()), Some(origin));
        assert_eq!(json!(origin), json!(origin.name()));
    }
    assert_eq!(Kind::parse("rule"), None);

    let everywhere = Scope::Everywhere;
    let acme = Scope::workspace("acme");
    assert_eq!(json!(everywhere), json!({ "at": "everywhere" }));
    assert_eq!(
        json!(acme),
        json!({ "at": "workspace", "workspace": "acme" })
    );
    for scope in [everywhere, acme] {
        let read: Scope = serde_json::from_value(json!(scope)).unwrap();
        assert_eq!(read, scope);
        let workspace = scope.of_workspace().unwrap_or_default();
        assert_eq!(Scope::stored(scope.name(), workspace), Some(scope.clone()));
        assert_eq!(scope.check(), Ok(()));
    }
    assert_eq!(Scope::stored("workspace", ""), None);
    assert_eq!(Scope::stored("everywhere", "acme"), None);
    assert_eq!(Scope::stored("project", "acme"), None);
    assert!(Scope::workspace("").check().is_err());
    assert!(Scope::workspace("a/b").check().is_err());

    assert_eq!(Kind::Instruction.main_file("commits"), "commits.md");
    assert_eq!(Kind::Skill.main_file("release"), "SKILL.md");
}
