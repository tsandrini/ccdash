use super::*;
use crate::{hub::projects::Origin, store};

#[test]
fn a_rename_moves_what_the_hub_keeps() {
    let conn = crate::store::memory();
    projects::add(&conn, "w", "old", "panel", Origin::Created, 1).unwrap();
    conn.execute_batch(
        "INSERT INTO notes (workspace_id, project_id, slug, kind, title, created_at, updated_at, body)
            SELECT workspace_id, id, 'n', 'memory', 'N', 1, 1, 'x' FROM projects;
        INSERT INTO settings (key, project_id, value, created_at, updated_at)
            SELECT 'private.project', id, 'true', 1, 1 FROM projects;
        INSERT INTO sessions (id, host, cwd, kind, started_at)
            VALUES ('s', 'navi', '/w/old', 'interactive', 1),
                ('later', 'navi', '/w/new', 'interactive', 1);",
    )
    .unwrap();
    store::put_in(&conn, "s", "w", Some("old"));
    store::put_in(&conn, "later", "w", Some("new"));
    assert_eq!(relabel(&conn, "w", "old", "mid", 2).unwrap(), 1);
    relabel(&conn, "w", "mid", "new", 3).unwrap();
    let one = |sql: &str| -> String { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(one("SELECT project FROM notes_named"), "new");
    assert_eq!(
        one("SELECT p.name FROM settings s JOIN projects p ON p.id = s.project_id"),
        "new"
    );
    // NOTE: with what ran in a directory of that name before
    assert_eq!(
        one("SELECT group_concat(project) FROM sessions_named WHERE project_id IS NOT NULL"),
        "new,new"
    );
    let aliases = "SELECT group_concat(a.name || '>' || p.name)
        FROM project_aliases a JOIN projects p ON p.id = a.project_id";
    assert_eq!(one(aliases), "old>new,mid>new");
    // a session placed by an old directory's name is the project's
    store::put_in(&conn, "s", "w", Some("mid"));
    assert_eq!(
        one("SELECT project FROM sessions_named WHERE id = 's'"),
        "new"
    );
    // NOTE: renamed back, the name is no alias any more
    relabel(&conn, "w", "new", "old", 4).unwrap();
    assert_eq!(one(aliases), "mid>old,new>old");
    assert!(relabel(&conn, "w", "none", "x", 5).is_err());
}

#[test]
fn a_removal_waits_for_each_machine() {
    let conn = crate::store::memory();
    assert!(add(&conn, "w", "p", "flat", true, 1).is_err());
    for name in ["p", "q", "new"] {
        projects::add(&conn, "w", name, "panel", Origin::Created, 1).unwrap();
    }
    add(&conn, "w", "p", "flat", false, 1).unwrap();
    add(&conn, "w", "p", "flat", true, 1).unwrap();
    add(&conn, "w", "p", "krup", false, 1).unwrap();
    let flat = of_host(&conn, "flat").unwrap();
    assert_eq!(
        flat,
        [Removal {
            workspace: "w".into(),
            project: "p".into(),
            force: true
        }]
    );
    let krup = of_host(&conn, "krup").unwrap().remove(0);
    assert!(
        !answered(
            &conn,
            &krup,
            "krup",
            Some("1 uncommitted file(s)".into()),
            2
        )
        .unwrap()
    );
    assert_eq!(
        of_project(&conn, "w", "p").unwrap(),
        [
            ("flat".into(), None),
            ("krup".into(), Some("1 uncommitted file(s)".into()))
        ]
    );
    assert!(!answered(&conn, &flat[0], "flat", None, 3).unwrap());
    assert!(answered(&conn, &krup, "krup", None, 4).unwrap());
    let moving = Rename {
        workspace: "w".into(),
        from: "old".into(),
        to: "new".into(),
    };
    add_rename(&conn, &moving, "flat", 5).unwrap();
    assert_eq!(
        renames_of_host(&conn, "flat").unwrap(),
        std::slice::from_ref(&moving)
    );
    assert!(!renamed(&conn, &moving, "flat", Some("it is open".into()), 6).unwrap());
    assert_eq!(
        renames_of(&conn, "w", "old").unwrap(),
        [("flat".into(), Some("it is open".into()))]
    );
    assert!(renamed(&conn, &moving, "flat", None, 7).unwrap());
    add(&conn, "w", "q", "flat", false, 5).unwrap();
    cancel(&conn, "w", "q").unwrap();
    assert!(of_host(&conn, "flat").unwrap().is_empty());
}
