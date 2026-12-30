use super::*;
use crate::{hub::projects, store};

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
        &Actor::Panel(None),
        1,
    )
    .unwrap();
    add(
        &conn,
        ("blog", "blog"),
        "/srv/blog",
        Origin::Existing,
        &Actor::Panel(None),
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
    for name in ["app", "secret"] {
        projects::add(
            &conn,
            "shop",
            name,
            &Actor::Panel(None),
            projects::Origin::Created,
            1,
        )
        .unwrap();
    }
    for host in ["desk", "lap"] {
        machines::reserve(&conn, host, 1).unwrap();
    }
    conn.execute_batch(
        "INSERT INTO notes (workspace_id, slug, kind, title, created_at, updated_at, body)
            SELECT id, 'one', 'memory', 'Shipping', 1, 1, 'parcels' FROM workspaces
            UNION ALL SELECT id, 'two', 'issue', 'Returns', 1, 1, 'x' FROM workspaces
                WHERE identifier = 'shop'
            UNION ALL SELECT id, 'three', 'report', 'Q4', 1, 1, 'x' FROM workspaces
                WHERE identifier = 'shop';
        UPDATE notes SET version = 2, project_id = (SELECT id FROM projects WHERE name = 'app')
            WHERE slug = 'one' AND workspace_id = (SELECT id FROM workspaces WHERE identifier = 'shop');
        INSERT INTO sessions (uuid, machine_id, cwd, kind, started_at, created_at, updated_at)
            SELECT s.column1, m.id, s.column2, 'interactive', 1, 1, 1 FROM machines m,
                    (VALUES ('s1', '/home/me/code/shop/app'), ('s2', '/home/me/code/shop/secret'),
                        ('s3', '/tmp')) s
                WHERE m.name = 'desk';
        INSERT INTO project_requests (key, workspace_id, name, kind, session_id, machine_id, state,
                created_at, updated_at)
            SELECT 'r', w.id, 'new', 'create', s.id, m.id, 'pending', 1, 1
                FROM workspaces w, machines m, sessions s
                WHERE w.identifier = 'shop' AND m.name = 'desk' AND s.uuid = 's1';
        INSERT INTO project_removals (project_id, machine_id, force, created_at, updated_at)
            SELECT p.id, m.id, 0, 1, 1 FROM projects p, machines m WHERE m.name = 'lap';
        INSERT INTO project_renames (project_id, old, new, machine_id, created_at, updated_at)
            SELECT p.id, 'was-' || p.name, p.name, m.id, 1, 1 FROM projects p, machines m WHERE m.name = 'lap';
        INSERT INTO project_aliases (workspace_id, name, project_id, created_at, updated_at)
            SELECT workspace_id, 'was-' || name, id, 1, 1 FROM projects;
        INSERT INTO harness_entries (id, kind, workspace_id, name, created_at, updated_at)
            SELECT 1, 'skill', id, 'tag', 1, 1 FROM workspaces WHERE identifier = 'shop';
        INSERT INTO harness_found (at, workspace_id, kind, path, digest, files, bytes, applies, frontmatter)
            SELECT 1, id, 'skill', 'p', 'd', 1, 1, '{}', 0 FROM workspaces WHERE identifier = 'shop';
        INSERT INTO session_messages (workspace_id, sent_by_id, from_label, to_session_id, text, created_at,
                updated_at)
            SELECT w.id, w.created_by_id, 'the owner', s.id, 'hi', 1, 1 FROM workspaces w, sessions s
                WHERE w.identifier = 'shop' AND s.uuid = 's1';
        INSERT INTO attachments (key, name, kind, mime, bytes, sha256, session_id, workspace_id, source,
                created_at, updated_at)
            SELECT 'f' || substr(s.uuid, 2), 'a.png', 'image', 'image/png', 1, 'x', s.id, w.id, 'panel', 1, 1
                FROM workspaces w, sessions s WHERE w.identifier = 'shop' AND s.uuid IN ('s1', 's2');
        INSERT INTO worktree_log (machine_id, path, workspace_id, project_id, name, first_at, known_start,
                created_at, updated_at)
            SELECT m.id, '/home/me/code/shop/app/.claude/worktrees/x', p.workspace_id, p.id, 'x', 1, 1, 1, 1
                FROM projects p, machines m WHERE p.name = 'app' AND m.name = 'desk';
        INSERT INTO settings (key, workspace_id, project_id, value, created_at, updated_at)
            SELECT 'knowledge.worktrees', id, NULL, 'true', 1, 1 FROM workspaces
                WHERE identifier = 'shop'
            UNION ALL SELECT 'knowledge.worktrees', NULL, id, 'true', 1, 1 FROM projects
            UNION ALL SELECT 'private.project', NULL, id, 'true', 1, 1 FROM projects
                WHERE name = 'secret'
            UNION ALL SELECT 'notify.workspaces', NULL, NULL, '[\"shop\",\"blog\"]', 1, 1;
        INSERT INTO tokens (token_hash, label, kind, created_at, updated_at, workspaces)
            VALUES ('a', 'phone', 'device', 1, 1, '[\"shop\"]'),
                ('b', 'tv', 'device', 1, 1, '[\"blog\",\"shop\"]'),
                ('c', 'desk', 'device', 1, 1, NULL);",
    )
    .unwrap();
    store::put_in(&conn, "s1", "shop", Some("app"));
    store::put_in(&conn, "s2", "shop", Some("secret"));
    conn
}

fn text(conn: &Connection, sql: &str) -> String {
    conn.query_row(sql, [], |r| r.get::<_, Option<String>>(0))
        .unwrap()
        .unwrap_or_default()
}

/// The tables with rows of `workspace`, or of a project of it, as their
/// foreign keys say.
fn holding(conn: &Connection, workspace: &str) -> Vec<String> {
    let keys: Vec<(String, String, String)> = conn
        .prepare(
            "SELECT m.name, f.\"from\", f.\"table\" FROM sqlite_schema m,
                    pragma_foreign_key_list(m.name) f
                WHERE m.type = 'table' AND f.\"table\" IN ('workspaces', 'projects')",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let mut found = BTreeSet::new();
    for (table, column, of) in keys {
        let of = match of.as_str() {
            "projects" => "SELECT p.id FROM projects p JOIN workspaces w ON w.id = p.workspace_id",
            _ => "SELECT w.id FROM workspaces w",
        };
        let sql = format!(
            "SELECT EXISTS (SELECT 1 FROM {table} WHERE {column} IN ({of} WHERE w.identifier = ?1))"
        );
        if conn.query_row(&sql, [workspace], |r| r.get(0)).unwrap() {
            found.insert(table);
        }
    }
    found.into_iter().collect()
}

/// `shop` has a row of everything that goes with a workspace, so its
/// deletion is tried on all of it.
#[test]
fn a_workspace_holds_what_the_schema_says() {
    let conn = shop();
    let mut all = going_with(&conn).unwrap();
    assert!(all.len() > 9, "{all:?}");
    all.extend(
        [
            "attachments",
            "project_removals",
            "project_renames",
            "sessions",
        ]
        .map(str::to_owned),
    );
    all.sort_unstable();
    assert_eq!(holding(&conn, "shop"), all, "give `shop` a row of it");
}

#[test]
fn a_rename_is_the_name_alone() {
    let conn = shop();
    let before = holding(&conn, "shop");
    rename(&conn, "shop", "Acme's shop (EU)", 9).unwrap();
    assert_eq!(holding(&conn, "shop"), before, "all of it stays put");
    let row = find(&conn, "shop").unwrap().unwrap();
    assert_eq!((&*row.id, &*row.name), ("shop", "Acme's shop (EU)"));

    let refused = |to: &str| rename(&conn, "shop", to, 9).unwrap_err().to_string();
    assert_eq!(refused("Blog"), "there is a workspace blog already");
    rename(&conn, "shop", "SHOP", 9).unwrap();
    assert!(rename(&conn, "none", "new", 9).is_err());
    // neither the name nor the identifier of another can be a new one's
    rename(&conn, "shop", "Store", 9).unwrap();
    for (id, name) in [("store", "x"), ("x", "shop"), ("SHOP", "x")] {
        let added = add(
            &conn,
            (id, name),
            "~/x",
            Origin::Created,
            &Actor::Panel(None),
            3,
        );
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
    machines::forget(&conn, "desk", 70).unwrap();
    assert_eq!((on("desk"), rows()), (None, 2));
    assert!(table(&conn).locate_at("desk", cwd, 20).is_some());
    assert!(stand(&conn, "none", "desk", None, 1).is_err());
}

#[test]
fn a_deletion_leaves_only_what_keeps_private_projects_private() {
    let conn = shop();
    let stakes = stakes(&conn, "shop").unwrap();
    assert_eq!((stakes.projects, stakes.sessions), (2, 2));
    assert_eq!((stakes.harness, stakes.settings), (1, 4));
    assert_eq!(stakes.notes["memory"], 1);
    assert_eq!(stakes.tokens, ["phone", "tv"]);

    delete(&conn, "shop", 100).unwrap();
    assert!(find(&conn, "shop").unwrap().is_none());
    assert_eq!(
        holding(&conn, "shop"),
        [
            "attachments",
            "project_aliases",
            "projects",
            "sessions",
            "settings",
            "workspace_dirs",
        ]
    );
    let is = |sql: &str, what: &str| assert_eq!(text(&conn, sql), what, "{sql}");
    is("SELECT group_concat(slug) FROM notes", "one");
    is(
        "SELECT group_concat(name || ':' || state) FROM projects",
        "secret:reserved",
    );
    is(
        "SELECT group_concat(name) FROM project_aliases",
        "was-secret",
    );
    is(
        "SELECT group_concat(key) FROM settings WHERE project_id IS NOT NULL",
        "private.project",
    );
    is("SELECT group_concat(state) FROM workspace_dirs", "left");
    is(
        "SELECT group_concat(uuid || ':' || coalesce(workspace || '/' || project, '')) FROM sessions_named",
        "s1:,s2:shop/secret,s3:",
    );
    is(
        "SELECT group_concat(key) FROM attachments WHERE workspace_id IS NULL",
        "f1",
    );
    assert_eq!(
        text(&conn, "SELECT group_concat(workspaces, ';') FROM tokens"),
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
    add(
        &conn,
        id,
        "~/code/shop",
        Origin::Existing,
        &Actor::Panel(None),
        200,
    )
    .unwrap();
    let there = used("/home/me/code/shop", Some(200));
    stand(&conn, "shop", "desk", Some(&there), 200).unwrap();
    workspaces.set(&kept(&conn).unwrap());
    assert_eq!(
        workspaces.dir_of("desk", secret),
        Some("/home/me/code/shop".into())
    );
    assert_eq!(
        crate::sessions::place_sessions(&conn, &workspaces).unwrap(),
        1
    );
    assert_eq!(
        text(
            &conn,
            "SELECT project FROM sessions_named WHERE uuid = 's1'"
        ),
        "app"
    );
    assert!(projects::listed(&conn, "shop").unwrap().is_empty());
    assert!(delete(&conn, "none", 1).is_err());

    // one without private projects goes with its row
    delete(&conn, "blog", 300).unwrap();
    assert!(id_of(&conn, "blog").unwrap().is_none());
    assert_eq!(text(&conn, "SELECT group_concat(slug) FROM notes"), "");
}

#[test]
fn an_archived_workspace_comes_back() {
    let conn = shop();
    assert!(archive(&conn, "shop", &Actor::Panel(None), 5).unwrap());
    assert!(!archive(&conn, "shop", &Actor::Panel(None), 6).unwrap());
    let row = find(&conn, "shop").unwrap().unwrap();
    assert_eq!(row.archived_at, Some(5));
    assert_eq!(kept(&conn).unwrap()[0].reach, Reach::Archived);
    assert_eq!(taken(&conn, "SHOP", None).unwrap().unwrap().id, "shop");
    assert!(restore(&conn, "shop", 7).unwrap());
    assert!(!restore(&conn, "shop", 7).unwrap());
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

    let owed = OwedRecord {
        id: Id::new(1),
        at: 1,
    };
    insert(&conn, &owed).unwrap();
    let a = reserve(&conn, "a", 1).unwrap();
    conn.execute(
        "INSERT INTO notes (workspace_id, slug, kind, title, created_at, updated_at, body)
            VALUES (?1, 'x', 'memory', 'X', 1, 1, 'x')",
        [a],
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
    assert_eq!(
        id_of(&conn, "a").unwrap(),
        Some(a),
        "what was kept under it is its own"
    );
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
