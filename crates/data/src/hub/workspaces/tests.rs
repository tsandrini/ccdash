use super::*;

fn used(path: &str, seen_at: Option<i64>) -> Standing {
    Standing::Used {
        path: path.to_owned(),
        real: None,
        seen_at,
    }
}

fn place(home: &str) -> Place {
    Place {
        home: Some(home.into()),
        root: None,
    }
}

/// The live table as the rows have it, with the machines `desk` and `lap`.
fn table(conn: &Connection) -> Workspaces {
    let workspaces = Workspaces::default();
    workspaces.place("desk", place("/home/me"));
    workspaces.place("lap", place("/home/me"));
    workspaces.set(&kept(conn).unwrap());
    workspaces
}

/// A store with the workspaces `shop` (`~/code/shop` on `desk`) and `blog`,
/// and of `shop` one row of everything the hub keeps by a workspace.
fn shop() -> Connection {
    let conn = crate::store::memory();
    add(
        &conn,
        ("shop", "Shop"),
        "~/code/shop",
        Origin::Created,
        "panel",
        1,
    )
    .unwrap();
    add(
        &conn,
        ("blog", "blog"),
        "/srv/blog",
        Origin::Existing,
        "panel",
        2,
    )
    .unwrap();
    stand(
        &conn,
        "shop",
        "desk",
        Some(&used("/home/me/code/shop", Some(1))),
        1,
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO notes (workspace, slug, kind, project, title, created_at, updated_at, body)
            VALUES ('shop', 'one', 'memory', 'app', 'Shipping', 1, 1, 'parcels'),
                ('shop', 'two', 'issue', NULL, 'Returns', 1, 1, 'x'),
                ('shop', 'three', 'report', NULL, 'Q4', 1, 1, 'x'),
                ('blog', 'one', 'memory', NULL, 'Blog', 1, 1, 'x');
        INSERT INTO projects (workspace, name, added_at, added_by, origin)
            VALUES ('shop', 'app', 1, 'panel', 'created'),
                ('shop', 'secret', 1, 'panel', 'created');
        INSERT INTO project_requests (id, workspace, name, kind, session, host, at, state)
            VALUES ('r', 'shop', 'new', 'create', 's1', 'desk', 1, 'pending');
        INSERT INTO project_removals (workspace, project, host, force, at)
            VALUES ('shop', 'gone', 'lap', 0, 1);
        INSERT INTO project_renames (workspace, old, new, host, at)
            VALUES ('shop', 'a', 'b', 'lap', 1);
        INSERT INTO project_aliases (workspace, old, new, at)
            VALUES ('shop', 'a', 'b', 1), ('shop', 'hush', 'secret', 1);
        INSERT INTO harness_entries (id, kind, scope, workspace, name, created_at, updated_at)
            VALUES (1, 'skill', 'workspace', 'shop', 'tag', 1, 1);
        INSERT INTO harness_found (workspace, kind, path, digest, files, bytes, applies)
            VALUES ('shop', 'skill', 'p', 'd', 1, 1, '{}');
        INSERT INTO session_messages (workspace, from_label, to_session, text, sent_at)
            VALUES ('shop', 'panel', 's1', 'hi', 1);
        INSERT INTO sessions (id, host, cwd, kind, started_at, workspace, place)
            VALUES ('s1', 'desk', '/home/me/code/shop/app', 'interactive', 1, 'shop', 'app'),
                ('s2', 'desk', '/home/me/code/shop/secret', 'interactive', 1, 'shop', 'secret'),
                ('s3', 'desk', '/tmp', 'interactive', 1, '', NULL);
        INSERT INTO attachments (id, name, kind, mime, bytes, sha256, session, workspace, created_at)
            VALUES ('f1', 'a.png', 'image', 'image/png', 1, 'x', 's1', 'shop', 1),
                ('f2', 'b.png', 'image', 'image/png', 1, 'x', 's2', 'shop', 1);
        INSERT INTO worktree_log (host, path, workspace, project, name, first_at, known_start, last_at)
            VALUES ('desk', '/home/me/code/shop/app/.claude/worktrees/x', 'shop', 'app', 'x', 1, 1, 1);
        INSERT INTO settings (scope, scope_id, key, value, updated_at)
            VALUES ('workspace', 'shop', 'knowledge.worktrees', 'true', 1),
                ('project', 'shop/app', 'knowledge.worktrees', 'true', 1),
                ('project', 'shop/secret', 'private.project', 'true', 1),
                ('project', 'shop2/x', 'private.project', 'true', 1),
                ('everywhere', '', 'notify.workspaces', '[\"shop\",\"blog\"]', 1);
        INSERT INTO ui_tokens (token_hash, label, created_at, workspaces)
            VALUES ('a', 'phone', 1, '[\"shop\"]'), ('b', 'tv', 1, '[\"blog\",\"shop\"]'),
                ('c', 'desk', 1, NULL);",
    )
    .unwrap();
    conn
}

fn text(conn: &Connection, sql: &str) -> String {
    conn.query_row(sql, [], |r| r.get::<_, Option<String>>(0))
        .unwrap()
        .unwrap_or_default()
}

/// The rows of every table that names `workspace` in some column.
fn mentions(conn: &Connection, workspace: &str) -> Vec<String> {
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table'
                AND name NOT LIKE '%_fts%' AND name NOT LIKE 'sqlite_%'",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let mut found = Vec::new();
    for table in tables {
        let columns: Vec<String> = conn
            .prepare("SELECT name FROM pragma_table_info(?1)")
            .unwrap()
            .query_map([&table], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        for column in columns {
            let sql = format!(
                "SELECT COUNT(*) FROM {table} WHERE CAST({column} AS TEXT) = ?1
                    OR CAST({column} AS TEXT) LIKE ?1 || '/%'
                    OR CAST({column} AS TEXT) LIKE '%\"' || ?1 || '\"%'"
            );
            let count: i64 = conn.query_row(&sql, [workspace], |r| r.get(0)).unwrap();
            if count > 0 {
                found.push(format!("{table}.{column}"));
            }
        }
    }
    found
}

/// Every table with a `workspace` column is either emptied with the
/// workspace, or known to be something else.
#[test]
fn no_table_that_names_a_workspace_is_forgotten() {
    let conn = crate::store::memory();
    let tables: Vec<String> = conn
        .prepare(
            "SELECT s.name FROM sqlite_schema s, pragma_table_info(s.name) c
                WHERE s.type = 'table' AND c.name = 'workspace' ORDER BY s.name",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let mut known: Vec<&str> = [HELD, HISTORY, ELSEWHERE].concat();
    known.sort_unstable();
    assert_eq!(tables, known, "add it to HELD, HISTORY or ELSEWHERE");
}

#[test]
fn a_rename_is_the_name_alone() {
    let conn = shop();
    let before = mentions(&conn, "shop");
    rename(&conn, "shop", "Acme's shop (EU)").unwrap();
    assert_eq!(mentions(&conn, "shop"), before, "all of it stays put");
    let row = find(&conn, "shop").unwrap().unwrap();
    assert_eq!((&*row.id, &*row.name), ("shop", "Acme's shop (EU)"));

    let refused = |to: &str| rename(&conn, "shop", to).unwrap_err().to_string();
    assert_eq!(refused("Blog"), "there is a workspace blog already");
    rename(&conn, "shop", "SHOP").unwrap();
    assert!(rename(&conn, "none", "new").is_err());
    // neither the name nor the identifier of another can be a new one's
    rename(&conn, "shop", "Store").unwrap();
    for (id, name) in [("store", "x"), ("x", "shop"), ("SHOP", "x")] {
        let added = add(&conn, (id, name), "~/x", Origin::Created, "panel", 3);
        assert!(
            added.unwrap_err().to_string().contains("Store already"),
            "{id}/{name}"
        );
    }
}

#[test]
fn a_directory_is_recorded_for_each_machine() {
    let conn = shop();
    let on = |host: &str| {
        let all = bound(&conn).unwrap();
        all.into_iter()
            .find(|b| b.workspace == "shop" && b.host == host)
            .map(|b| b.standing)
    };
    let rows = || -> i64 {
        conn.query_row("SELECT COUNT(*) FROM workspace_dirs", [], |r| r.get(0))
            .unwrap()
    };
    // another machine's directory of that very path is nothing of it
    let ws = table(&conn);
    let cwd = "/home/me/code/shop/app";
    assert!(ws.locate("desk", cwd).is_some() && ws.locate("lap", cwd).is_none());

    // seen again: the same record, with where it leads
    let linked = Standing::Used {
        path: "/home/me/code/shop".into(),
        real: Some("/disk/shop".into()),
        seen_at: Some(7),
    };
    stand(&conn, "shop", "desk", Some(&linked), 7).unwrap();
    assert_eq!((on("desk"), rows()), (Some(linked), 1));
    assert!(table(&conn).locate("desk", "/disk/shop/app").is_some());

    // it moved: what ran in the old place is the workspace's still
    let moved = used("/home/me/work/shop", Some(50));
    stand(&conn, "shop", "desk", Some(&moved), 50).unwrap();
    assert_eq!((on("desk"), rows()), (Some(moved), 2));
    let ws = table(&conn);
    assert_eq!(ws.locate("desk", cwd), None);
    assert_eq!(ws.locate_at("desk", cwd, 20).unwrap().0, "shop");
    assert_eq!(ws.locate_at("desk", cwd, 60), None);
    assert_eq!(
        ws.on(("desk", cwd), 20, "desk").as_deref(),
        Some("/home/me/work/shop/app")
    );

    // a machine that is off is to make it; the owner leaves it out after all
    let later = Standing::ToMake {
        path: "/home/me/code/shop".into(),
    };
    stand(&conn, "shop", "lap", Some(&later), 60).unwrap();
    assert_eq!(on("lap"), Some(later));
    assert_eq!(table(&conn).dir_on("lap", "shop"), None, "not yet");
    stand(&conn, "shop", "lap", Some(&Standing::LeftOut), 61).unwrap();
    assert_eq!((on("lap"), rows()), (Some(Standing::LeftOut), 3));
    assert_eq!(kept(&conn).unwrap()[0].left_out, ["lap"]);

    // the record goes: one never seen leaves nothing, one that was had is kept
    stand(&conn, "shop", "lap", Some(&used("/x", None)), 62).unwrap();
    stand(&conn, "shop", "lap", None, 63).unwrap();
    assert_eq!((on("lap"), rows()), (None, 2));
    forget_host(&conn, "desk", 70).unwrap();
    assert_eq!((on("desk"), rows()), (None, 2));
    assert!(table(&conn).locate_at("desk", cwd, 20).is_some());
    assert!(stand(&conn, "none", "desk", None, 1).is_err());
}

#[test]
fn a_deletion_leaves_only_what_keeps_private_projects_private() {
    let conn = shop();
    let stakes = stakes(&conn, "shop").unwrap();
    assert_eq!((stakes.projects, stakes.sessions), (2, 2));
    assert_eq!((stakes.harness, stakes.settings), (1, 3));
    assert_eq!(stakes.notes["memory"], 1);
    assert_eq!(stakes.tokens, ["phone", "tv"]);

    delete(&conn, "shop", 100).unwrap();
    let mut left = mentions(&conn, "shop");
    left.sort_unstable();
    assert_eq!(
        left,
        [
            "attachments.workspace",
            "project_aliases.workspace",
            "sessions.workspace",
            "settings.scope_id",
            "workspace_traces.identifier",
        ]
    );
    assert_eq!(text(&conn, "SELECT group_concat(slug) FROM notes"), "one");
    assert_eq!(
        text(
            &conn,
            "SELECT group_concat(id || ':' || workspace) FROM sessions"
        ),
        "s1:,s2:shop,s3:"
    );
    assert_eq!(
        text(
            &conn,
            "SELECT group_concat(id) FROM attachments WHERE workspace IS NULL"
        ),
        "f1"
    );
    assert_eq!(
        text(&conn, "SELECT group_concat(old) FROM project_aliases"),
        "hush"
    );
    assert_eq!(
        text(&conn, "SELECT group_concat(workspaces, ';') FROM ui_tokens"),
        r#"[];["blog"]"#,
        "a token held to it alone sees nothing, not everything"
    );
    let workspaces = table(&conn);
    assert_eq!(workspaces.names(), ["blog"]);
    let secret = "/home/me/code/shop/secret";
    assert_eq!(workspaces.locate("desk", "/home/me/code/shop/app"), None);
    assert!(workspaces.locate("desk", secret).is_some());

    // made again in its place: what runs there now is the new one's, what ran before stays
    // out of sight
    let id = ("shop", "Shop");
    add(&conn, id, "~/code/shop", Origin::Existing, "panel", 200).unwrap();
    let there = used("/home/me/code/shop", Some(200));
    stand(&conn, "shop", "desk", Some(&there), 200).unwrap();
    workspaces.set(&kept(&conn).unwrap());
    assert_eq!(
        workspaces.dir_of("desk", secret),
        Some("/home/me/code/shop".into())
    );
    assert_eq!(place_again(&conn, &workspaces).unwrap(), 1);
    assert_eq!(
        text(&conn, "SELECT place FROM sessions WHERE id = 's1'"),
        "app"
    );
    assert!(delete(&conn, "none", 1).is_err());
}

#[test]
fn an_archived_workspace_comes_back() {
    let conn = shop();
    assert!(archive(&conn, "shop", "panel", 5).unwrap());
    assert!(!archive(&conn, "shop", "panel", 6).unwrap());
    let row = find(&conn, "shop").unwrap().unwrap();
    assert_eq!(row.archived_at, Some(5));
    assert_eq!(kept(&conn).unwrap()[0].reach, Reach::Archived);
    assert_eq!(taken(&conn, "SHOP", None).unwrap().unwrap().id, "shop");
    assert!(restore(&conn, "shop").unwrap());
    assert!(!restore(&conn, "shop").unwrap());
}

#[test]
fn a_hub_from_before_is_moved_once() {
    let conn = crate::store::memory();
    let named = ["/home/me/pb/a", "~/b", "/Users/me/pb/a", r"C:\w\c", "~/.."].map(str::to_owned);
    let machines = [
        ("desk".to_owned(), place("/home/me")),
        ("mac".to_owned(), place("/Users/me")),
        ("win".to_owned(), place(r"C:\Users\me")),
        ("old".to_owned(), Place::default()),
    ];
    let migrate = |dirs: &[String], now| migrate(&conn, dirs, &machines, now).unwrap();
    assert_eq!(migrate(&named, 1), None, "a new hub");

    owe(&conn, 1).unwrap();
    conn.execute_batch(
        "INSERT INTO notes (workspace, slug, kind, title, created_at, updated_at, body)
            VALUES ('a', 'x', 'memory', 'X', 1, 1, 'x')",
    )
    .unwrap();
    assert_eq!(migrate(&[], 1), None);
    assert_eq!(
        unclaimed(&conn).unwrap(),
        ["a"],
        "the list was taken out too early"
    );
    assert_eq!(migrate(&named, 1).unwrap(), ["a", "b", "c"]);
    assert!(unclaimed(&conn).unwrap().is_empty());
    let usual: Vec<String> = all(&conn).unwrap().into_iter().map(|w| w.usual).collect();
    assert_eq!(usual, ["/home/me/pb/a", "~/b", "C:/w/c"]);
    // each machine has what counted as its directory until now, unseen
    let standing: Vec<(String, String, String)> = bound(&conn)
        .unwrap()
        .into_iter()
        .map(|b| match b.standing {
            Standing::Used {
                path,
                seen_at: None,
                ..
            } => (b.workspace, b.host, path),
            other => panic!("{other:?}"),
        })
        .collect();
    let is = |ws: &str, host: &str, path: &str| (ws.into(), host.into(), path.into());
    assert_eq!(
        standing,
        [
            is("a", "desk", "/home/me/pb/a"),
            is("a", "mac", "/Users/me/pb/a"),
            is("a", "old", "/home/me/pb/a"),
            is("b", "desk", "/home/me/b"),
            is("b", "mac", "/Users/me/b"),
            is("b", "win", "C:/Users/me/b"),
            is("c", "old", "C:/w/c"),
            is("c", "win", "C:/w/c"),
        ]
    );

    delete(&conn, "a", 2).unwrap();
    assert_eq!(migrate(&named, 2), None, "never again");
    assert_eq!(all(&conn).unwrap().len(), 2);
}
