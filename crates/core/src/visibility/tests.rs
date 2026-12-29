use super::*;

fn private() -> Private {
    Private::listed(&[("w", "secret"), ("other", "diary")])
}

#[test]
fn a_private_project_is_seen_only_from_inside() {
    let p = private();
    let inside = Viewer::session("w", Some("secret")).sight(&p);
    let beside = Viewer::session("w", Some("blog")).sight(&p);
    let root = Viewer::session("w", None).sight(&p);
    assert!(inside.sees("w", Some("secret")));
    assert!(inside.sees("w", None), "the workspace stays in sight");
    assert!(inside.sees("w", Some("blog")));
    assert!(!inside.sees("other", Some("diary")));
    assert!(!beside.sees("w", Some("secret")));
    assert!(!root.sees("w", Some("secret")));
    assert!(beside.sees("w", Some("blog")));
    // NOTE: the same name in another workspace is another project
    assert!(
        Viewer::session("x", Some("secret"))
            .sight(&p)
            .sees("x", Some("secret"))
    );
}

#[test]
fn writes_from_inside_stay_inside() {
    let p = private();
    let inside = Viewer::session("w", Some("secret")).sight(&p);
    assert_eq!(inside.confined(), Some("secret"));
    assert!(inside.may_write("w", Some("secret")));
    assert!(!inside.may_write("w", None));
    assert!(!inside.may_write("w", Some("blog")));
    let beside = Viewer::session("w", Some("blog")).sight(&p);
    assert_eq!(beside.confined(), None);
    assert!(beside.may_write("w", None));
    assert!(!beside.may_write("w", Some("secret")));
}

#[test]
fn screens_see_all_or_none() {
    let p = private();
    assert!(Viewer::screen(true).sight(&p).is_clear());
    let hidden = Viewer::screen(false).sight(&p);
    assert!(!hidden.sees("w", Some("secret")));
    assert!(!hidden.sees("other", Some("diary")));
    assert!(hidden.sees("w", Some("blog")));
    assert_eq!(
        hidden.sql(),
        r#"{"hidden":["other/diary","w/secret"],"only":null}"#
    );
}

fn limited(shows: bool, only: &[&str]) -> Sight {
    Viewer::Screen {
        shows,
        only: Some(only.iter().map(|w| (*w).to_owned()).collect()),
    }
    .sight(&private())
}

#[test]
fn a_limit_shows_its_workspaces_and_nothing_else() {
    let sight = limited(true, &["w"]);
    assert!(!sight.is_clear() && sight.limited());
    assert!(sight.sees("w", None) && sight.sees("w", Some("secret")));
    assert!(!sight.sees("other", None), "whatever the project");
    assert!(!sight.sees("other", Some("blog")));
    assert!(!sight.may_write("other", None));
    assert!(sight.sees_placed(Some(("w", Some("blog")))));
    assert!(!sight.sees_placed(Some(("other", None))));
    assert!(!sight.sees_placed(None), "what is in no workspace is out");
    assert!(Viewer::screen(true).sight(&private()).sees_placed(None));
    // NOTE: private projects stay hidden inside the limit
    let both = limited(false, &["w"]);
    assert!(!both.sees("w", Some("secret")) && both.sees("w", Some("blog")));
    // NOTE: a limit to nothing shows nothing
    let none = limited(true, &[]);
    assert!(!none.sees("w", None) && !none.sees_placed(None));
    // NOTE: a session is never limited
    assert!(!Viewer::session("w", None).sight(&private()).limited());
}

#[test]
fn a_token_s_screen_drops_the_names_the_hub_does_not_know() {
    let known = ["w".to_owned(), "other".to_owned()];
    let names = |list: &[&str]| -> Vec<String> { list.iter().map(|n| (*n).to_owned()).collect() };
    let all = Viewer::token(true, None, &known).sight(&private());
    assert!(all.is_clear() && all.sees_placed(None));
    let held = Viewer::token(true, Some(&names(&["w", "gone"])), &known).sight(&private());
    assert!(held.sees("w", None) && !held.sees("other", None) && !held.sees("gone", None));
    // NOTE: a limit to a workspace that is no more is a limit to nothing, not to all
    let stale = Viewer::token(true, Some(&names(&["gone"])), &known).sight(&private());
    assert!(stale.limited() && !stale.sees("w", None) && !stale.sees_placed(None));
    let hidden = Viewer::token(false, Some(&names(&["w"])), &known).sight(&private());
    assert!(!hidden.sees("w", Some("secret")) && hidden.sees("w", Some("blog")));
}

#[test]
fn nothing_private_is_clear() {
    let none = Private::default();
    assert!(none.is_empty());
    assert!(Viewer::screen(false).sight(&none).is_clear());
    assert!(!none.holds("w", Some("x")));
    assert!(!private().holds("w", None));
}

#[test]
fn the_sql_filters_match_sees() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE workspaces (id INTEGER PRIMARY KEY, identifier TEXT NOT NULL);
            INSERT INTO workspaces VALUES (1, 'w'), (2, 'x'), (3, 'other');
            CREATE TABLE projects (id INTEGER PRIMARY KEY, workspace_id INTEGER, name TEXT);
            INSERT INTO projects VALUES (1, 1, 'secret'), (2, 1, 'blog'), (3, 2, 'secret');
            CREATE TABLE notes (workspace_id INTEGER, project_id INTEGER, slug TEXT);
            INSERT INTO notes VALUES (1, 1, 'a'), (1, NULL, 'b'), (1, 2, 'c'), (2, 3, 'd'),
                (3, NULL, 'e');
            CREATE TABLE sessions (id TEXT, workspace_id INTEGER, project_id INTEGER);
            INSERT INTO sessions VALUES ('a', 1, 1), ('b', 1, NULL), ('c', 1, 2), ('d', 2, 3),
                ('e', 3, NULL), ('f', NULL, NULL);",
    )
    .unwrap();
    let read = |sql: String, sight: &Sight| -> Vec<String> {
        conn.prepare(&sql)
            .unwrap()
            .query_map(rusqlite::named_params! { ":sight": sight.sql() }, |r| {
                r.get(0)
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let notes = |s: &Sight| {
        read(
            format!("SELECT slug FROM notes n WHERE {SQL_NOTE_SEEN} ORDER BY slug"),
            s,
        )
    };
    let sessions = |s: &Sight| {
        read(
            format!("SELECT id FROM sessions x WHERE {SQL_SESSION_SEEN} ORDER BY id"),
            s,
        )
    };
    let beside = Viewer::session("w", Some("blog")).sight(&private());
    assert_eq!(notes(&beside), ["b", "c", "d", "e"]);
    assert_eq!(sessions(&beside), ["b", "c", "d", "e", "f"]);
    let held = limited(false, &["w", "x"]);
    assert_eq!(notes(&held), ["b", "c", "d"]);
    assert_eq!(sessions(&held), ["b", "c", "d"], "none of no workspace");
    let shown = limited(true, &["w"]);
    assert_eq!(notes(&shown), ["a", "b", "c"]);
    assert_eq!(sessions(&shown), ["a", "b", "c"]);
    let none = limited(true, &[]);
    assert!(notes(&none).is_empty() && sessions(&none).is_empty());
}
