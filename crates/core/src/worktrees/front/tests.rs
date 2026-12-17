use super::*;

#[test]
fn a_project_is_a_directory_name_and_a_line_says_what_matters() {
    assert_eq!(
        repository(Path::new("/w"), Some("app")),
        Path::new("/w/app")
    );
    assert_eq!(repository(Path::new("/w/app"), None), Path::new("/w/app"));
    assert_eq!(
        repository(Path::new("/w/app"), Some(".")),
        Path::new("/w/app")
    );
    assert!(project_problem("app").is_none());
    for bad in ["../x", "a/b", r"a\b", "..", ".claude"] {
        assert!(project_problem(bad).is_some(), "{bad}");
    }
    let w = Worktree {
        workspace: "w".into(),
        project: Some("app".into()),
        name: "fix".into(),
        path: "/w/app/.claude/worktrees/fix".into(),
        branch: Some("fix".into()),
        head: "0123abcd".into(),
        base: Some("main".into()),
        ahead: Some(0),
        behind: Some(2),
        changed: 3,
        untracked: 0,
        size: None,
        changed_at: 0,
        missing: false,
        locked: false,
        made_by: Some("s1-and-more".into()),
        made_at: Some(1),
        tried: false,
    };
    assert_eq!(
        line(&w, Some("s1-and-more")),
        "app `fix` · branch fix · 3 changed · 2 behind main · made by this session · /w/app/.claude/worktrees/fix"
    );
    assert!(line(&w, None).contains("made by session s1-and-m"));
}
