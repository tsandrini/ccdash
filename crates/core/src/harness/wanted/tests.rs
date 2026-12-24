use super::*;

fn proposal() -> Proposal {
    Proposal {
        kind: Kind::Skill,
        name: "release".into(),
        everywhere: false,
        why: "a step was missing".into(),
        edits: Vec::new(),
        files: Vec::new(),
        remove: Vec::new(),
    }
}

fn skill() -> Vec<File> {
    vec![
        File::text("SKILL.md", "one\ntwo\ntwo\n"),
        File::text("notes.md", "a note\n"),
    ]
}

fn edit(path: Option<&str>, old: &str, new: &str) -> Edit {
    Edit {
        path: path.map(str::to_owned),
        old: old.into(),
        new: new.into(),
    }
}

#[test]
fn a_proposal_changes_only_what_it_names() {
    let mut asked = proposal();
    asked.edits = vec![edit(None, "one\n", "ONE\n"), edit(None, "ONE", "1")];
    asked.files = vec![NewFile {
        path: Some("scripts/tag.sh".into()),
        content: "#!/bin/sh\n".into(),
        executable: true,
    }];
    asked.remove = vec!["notes.md".into()];
    let made = asked.apply(&skill()).unwrap();
    let paths: Vec<&str> = made.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["SKILL.md", "scripts/tag.sh"]);
    assert_eq!(made[0].content, b"1\ntwo\ntwo\n");
    assert!(made[1].executable);
}

#[test]
fn an_edit_that_does_not_fit_says_why() {
    let refused = |edits: Vec<Edit>, remove: Vec<String>| {
        let asked = Proposal {
            edits,
            remove,
            ..proposal()
        };
        asked.apply(&skill()).unwrap_err()
    };
    assert!(refused(vec![edit(None, "three", "3")], vec![]).contains("not in `SKILL.md`"));
    assert!(refused(vec![edit(None, "two", "2")], vec![]).contains("2 times"));
    assert!(refused(vec![edit(None, "", "2")], vec![]).contains("empty"));
    assert!(refused(vec![edit(Some("x.md"), "a", "b")], vec![]).contains("`x.md`"));
    assert!(refused(vec![], vec!["x.md".into()]).contains("`x.md`"));
    assert!(refused(vec![edit(None, "one", "one")], vec![]).contains("nothing"));
}

#[test]
fn what_is_wanted_stays_in_its_place() {
    let wanted = |kind: Kind, name: &str, paths: &[&str]| Wanted {
        id: 1,
        kind,
        scope: Scope::Everywhere,
        name: name.into(),
        version: 1,
        files: paths
            .iter()
            .map(|path| WantedFile {
                path: (*path).into(),
                digest: digest(b""),
                executable: false,
            })
            .collect(),
        refused: Vec::new(),
    };
    assert!(
        wanted(Kind::Skill, "x", &["SKILL.md", "a/b.md"])
            .check()
            .is_ok()
    );
    assert!(wanted(Kind::Instruction, "x", &["x.md"]).check().is_ok());
    for (kind, name, paths) in [
        (Kind::Skill, "x", &["SKILL.md", "../b.md"][..]),
        (Kind::Skill, "x", &["SKILL.md", "/etc/b"]),
        (Kind::Skill, "x", &["b.md"]),
        (Kind::Skill, "../x", &["SKILL.md"]),
        (Kind::Instruction, "x", &["x.md", "y.md"]),
        (Kind::Instruction, "x", &["y.md"]),
        (Kind::Instruction, "x", &[]),
    ] {
        assert!(
            wanted(kind, name, paths).check().is_err(),
            "{name} {paths:?}"
        );
    }
}

#[test]
fn a_tree_is_told_by_its_files_and_not_by_their_order() {
    let mut files = skill();
    let one = tree_of(&files);
    files.reverse();
    assert_eq!(tree_of(&files), one);
    files[0].content.push(b'x');
    assert_ne!(tree_of(&files), one);
}
