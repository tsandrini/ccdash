use super::*;

fn picked(typed: &str, names: &[(&str, bool)]) -> Vec<String> {
    let mut pick = Pick::new(typed);
    for (name, dir) in names {
        if pick.wants(name) {
            pick.add((*name).to_owned(), *dir);
        }
    }
    pick.done().0.into_iter().map(|e| e.name).collect()
}

#[test]
fn directories_come_first_and_hidden_names_last() {
    let names = [
        ("README.md", false),
        (".github", true),
        ("src", true),
        ("Cargo.toml", false),
        (".envrc", false),
        ("docs", true),
    ];
    assert_eq!(
        picked("", &names),
        [
            "docs",
            "src",
            "Cargo.toml",
            "README.md",
            ".github",
            ".envrc"
        ]
    );
    assert_eq!(picked(".", &names)[..2], [".github", ".envrc"]);
}

#[test]
fn a_name_is_found_in_any_case_and_from_its_middle_after_its_start() {
    let names = [
        ("old-readme.txt", false),
        ("README.md", false),
        ("src", true),
        ("ready", true),
    ];
    assert_eq!(
        picked("rea", &names),
        ["ready", "README.md", "old-readme.txt"]
    );
    assert!(picked("nope", &names).is_empty());
}

#[test]
fn a_name_that_breaks_a_line_is_never_offered() {
    assert_eq!(picked("", &[("a\nb", false), ("ab", false)]), ["ab"]);
}

#[test]
fn a_long_directory_is_cut_and_says_so() {
    let names: Vec<String> = (0..=MAX_ENTRIES).map(|n| format!("f{n:04}")).collect();
    let pick = |count: usize| {
        let mut pick = Pick::new("f");
        for name in &names[..count] {
            pick.add(name.clone(), false);
        }
        pick.done()
    };
    let (kept, more) = pick(MAX_ENTRIES + 1);
    assert_eq!((kept.len(), more), (MAX_ENTRIES, true));
    assert_eq!(kept[0].name, "f0000");
    assert!(!pick(MAX_ENTRIES).1);
}
