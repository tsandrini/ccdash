use std::path::{Path, PathBuf};

use super::*;
use crate::{
    catalog::Catalog,
    claims::ClaimRecord,
    db::{
        Record,
        guard::{self, ran, source},
    },
    drafts::DraftRecord,
    fsx::Scratch,
    hub::{
        projects::{ProjectRecord, RequestRecord},
        removals::{AliasRecord, RemovalRecord, RenameRecord},
        workspaces::{DirRecord, OwedRecord, WorkspaceRecord},
    },
    messages::MessageRecord,
    settings::{SeededRecord, SettingRecord},
    store,
    worktrees::log::WorktreeRecord,
};

type Check = fn(&Connection) -> Vec<String>;

/// Every record of the hub's database. A new one is added here.
const RECORDS: &[(&str, Check)] = &[
    of::<AliasRecord>(),
    of::<ClaimRecord>(),
    of::<DirRecord>(),
    of::<DraftRecord>(),
    of::<MessageRecord>(),
    of::<OwedRecord>(),
    of::<ProjectRecord>(),
    of::<RemovalRecord>(),
    of::<RenameRecord>(),
    of::<RequestRecord>(),
    of::<SeededRecord>(),
    of::<SettingRecord>(),
    of::<WorkspaceRecord>(),
    of::<WorktreeRecord>(),
];

const fn of<T: Record>() -> (&'static str, Check) {
    (T::TABLE, guard::record::<T>)
}

/// Tables from before there were records, still read column by column. One
/// goes from here when its code is next worked on; none is added.
const WITHOUT_RECORD: &[&str] = &[
    "attachments",
    "event_facts",
    "events",
    "harness_contents",
    "harness_entries",
    "harness_files",
    "harness_found",
    "harness_found_files",
    "harness_found_on",
    "harness_log",
    "harness_on",
    "harness_versions",
    "hosts",
    "limit_samples",
    "links",
    "notes",
    "proc_samples",
    "push_subscriptions",
    "replayed",
    "samples",
    "sessions",
    "sync_conflicts",
    "sync_files",
    "sync_growth",
    "sync_history",
    "telemetry",
    "ui_tokens",
    "workspace_config",
    "workspace_conflicts",
    "workspace_cost",
    "workspace_events",
    "workspace_refs",
    "workspace_removed",
    "workspace_seen",
    "workspace_traffic",
    "workspace_transfers",
    "workspace_units",
    "worktree_log_hosts",
];

fn at(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

#[test]
fn a_migration_that_landed_stays_as_it_is() {
    guard::landed(&at("migrations"), MIGRATIONS);
}

#[test]
fn schema_sql_is_what_the_migrations_make() {
    guard::written(&store::memory(), &at("schema.sql"));
}

#[test]
fn every_record_is_its_table() {
    let conn = store::memory();
    let wrong: Vec<String> = RECORDS.iter().flat_map(|(_, check)| check(&conn)).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_table_has_a_record_or_is_from_before_there_were_any() {
    let mut known: Vec<&str> = RECORDS
        .iter()
        .map(|(table, _)| *table)
        .chain(WITHOUT_RECORD.iter().copied())
        .collect();
    known.sort_unstable();
    let tables = guard::tables(&store::memory());
    let without: Vec<&String> = tables
        .iter()
        .filter(|table| !known.contains(&table.as_str()))
        .collect();
    assert!(
        without.is_empty(),
        "no record for {without:?}: declare one with `record!`, and add it to RECORDS"
    );
    assert_eq!(tables, known, "a table that is gone, or is named twice");
}

/// Tables from before the standard columns (docs/database.md §4). One goes
/// from here when it is rebuilt; none is added.
const NOT_STANDARD: &[&str] = &[
    "attachments",
    "claims",
    "drafts",
    "event_facts",
    "events",
    "harness_contents",
    "harness_files",
    "harness_found",
    "harness_found_files",
    "harness_found_on",
    "harness_log",
    "harness_on",
    "harness_versions",
    "hosts",
    "limit_samples",
    "links",
    "proc_samples",
    "push_subscriptions",
    "replayed",
    "samples",
    "session_messages",
    "sessions",
    "sync_conflicts",
    "sync_files",
    "sync_growth",
    "sync_history",
    "telemetry",
    "ui_tokens",
    "workspace_config",
    "workspace_conflicts",
    "workspace_cost",
    "workspace_dirs",
    "workspace_events",
    "workspace_refs",
    "workspace_removed",
    "workspace_seen",
    "workspace_traffic",
    "workspace_transfers",
    "workspace_units",
    "workspaces_owed",
    "worktree_log",
    "worktree_log_hosts",
];

#[test]
fn a_new_table_has_the_standard_columns() {
    let conn = store::memory();
    let (mut wrong, mut lacking) = (Vec::new(), Vec::new());
    for table in guard::tables(&conn) {
        let lacks = guard::standard(&conn, &table);
        if !lacks.is_empty() {
            if !NOT_STANDARD.contains(&table.as_str()) {
                wrong.push(format!("{table} lacks {}", lacks.join(", ")));
            }
            lacking.push(table);
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(
        lacking, NOT_STANDARD,
        "take what is gone or standard now out"
    );
}

/// The statements of this crate, those that read `catalog.db` apart: it has
/// a schema of its own.
fn statements() -> (Vec<source::Statement>, Vec<source::Statement>) {
    source::statements(&at("src"))
        .into_iter()
        // NOTE: they run on tables as they were
        .filter(|s| !s.at.starts_with("store/legacy.rs"))
        .partition(|s| {
            !["catalog/", "replay/"]
                .iter()
                .any(|dir| s.at.starts_with(dir))
        })
}

#[test]
fn the_schema_takes_every_statement() {
    let (hub, catalog) = statements();
    assert!(hub.len() > 250, "{} statements found", hub.len());
    let mut wrong = source::refused(&store::memory(), &hub);
    // the catalog's are run with the store beside it
    let dir = Scratch::new("ccdash-schema-catalog");
    let store = dir.join("hub.db");
    store::open_writer(&store).unwrap();
    let conn = Catalog::open(&dir.join("catalog.db"), &store).unwrap();
    wrong.extend(source::refused(&conn.reader().unwrap(), &catalog));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Run by `scripts/test.sh` once every test has run.
#[test]
#[ignore = "reads what the other tests ran"]
fn every_statement_is_run_by_a_test() {
    let (mut all, catalog) = statements();
    all.extend(catalog);
    ran::all(&all);
}

/// A database as version 8 left it: a project `shop` that was `store` before,
/// one in a workspace that is no more, sessions pinned and not, and names
/// that only a note, a setting or a deleted workspace's trace still hold.
const AT_8: &str = "
    INSERT INTO workspaces (id, identifier, name, usual, added_at, added_by, origin, archived_at, archived_by)
        VALUES (4, 'acme', 'Acme', '~/acme', 10, 'panel', 'created', NULL, NULL),
            (7, 'old', 'Old', '~/old', 11, 'panel', 'existing', 90, 'panel');
    INSERT INTO workspace_dirs (id, workspace_id, host, state, path, since)
        VALUES (1, 4, 'desk', 'used', '/acme', 10);
    INSERT INTO workspace_traces VALUES ('gone', 'desk', '/gone', NULL, 5, 60, '[\"secret\"]');
    INSERT INTO projects VALUES ('acme', 'shop', 12, 'panel', 'created', NULL, NULL),
        ('acme', 'dropped', 13, 'panel', 'existing', 50, '[\"n\"]');
    INSERT INTO project_aliases VALUES ('acme', 'store', 'shop', 40);
    INSERT INTO project_removals VALUES ('acme', 'dropped', 'lap', 1, 50, NULL);
    INSERT INTO project_renames VALUES ('acme', 'store', 'shop', 'lap', 40, 'busy');
    INSERT INTO settings VALUES ('everywhere', '', 'a.key', '1', 20, NULL),
        ('workspace', 'acme', 'a.key', '2', 21, 3), ('project', 'acme/shop', 'a.key', '3', 22, NULL),
        ('project', 'gone/secret', 'private.project', 'true', 23, NULL),
        ('seeded', '', 'a.key', 'null', 24, NULL);
    INSERT INTO notes (id, workspace, slug, kind, project, title, created_at, updated_at, body)
        VALUES (3, 'acme', 'plan', 'doc', 'shop', 'Plan', 1, 2, 'carts'),
            (5, 'acme', 'wide', 'memory', NULL, 'Wide', 1, 2, 'x'),
            (8, 'acme', 'lone', 'memory', 'nowhere', 'Lone', 1, 2, 'x'),
            (9, 'left', 'stray', 'memory', NULL, 'Stray', 1, 2, 'x');
    INSERT INTO sessions (id, host, cwd, kind, started_at, workspace, place, project)
        VALUES ('in-shop', 'desk', '/acme/shop', 'interactive', 1, 'acme', 'shop', NULL),
            ('in-store', 'desk', '/acme/store', 'interactive', 1, 'acme', 'store', NULL),
            ('in-docs', 'desk', '/acme/docs', 'interactive', 1, 'acme', 'docs', NULL),
            ('pinned', 'desk', '/acme/docs', 'interactive', 1, 'acme', 'docs', 'shop'),
            ('at-the-top', 'desk', '/acme', 'interactive', 1, 'acme', NULL, NULL),
            ('outside', 'desk', '/tmp', 'interactive', 1, '', NULL, NULL),
            ('unknown', 'desk', '/x', 'interactive', 1, NULL, NULL, NULL);
    INSERT INTO worktree_log (host, path, workspace, project, name, first_at, known_start, last_at)
        VALUES ('desk', '/acme/store/w', 'acme', 'store', 'w', 1, 1, 2),
            ('desk', '/acme/docs/w', 'acme', 'docs', 'w', 1, 1, 2);
    INSERT INTO session_messages (id, workspace, from_label, to_session, text, sent_at)
        VALUES (1, 'acme', 'x', 'in-shop', 'hi', 3);
    INSERT INTO attachments (id, name, kind, mime, bytes, sha256, workspace, created_at)
        VALUES ('f1', 'a.png', 'image', 'image/png', 1, 's', 'acme', 1), ('f2', 'b', 'file', 't', 1, 's', NULL, 1);
    INSERT INTO harness_entries (id, kind, scope, workspace, name, created_at, updated_at)
        VALUES (1, 'skill', 'everywhere', '', 'deploy', 1, 1), (2, 'skill', 'workspace', 'acme', 'deploy', 1, 1);
    INSERT INTO harness_found (id, workspace, project, kind, path, digest, files, bytes, applies)
        VALUES (1, '', '', 'skill', 'p', 'd', 1, 1, '{}'), (2, 'acme', 'shop', 'skill', 'p', 'd', 1, 1, '{}');
";

/// Every row `sql` gives, its columns joined with `|`, NULL as `-`.
fn told(conn: &Connection, sql: &str) -> Vec<String> {
    let mut stmt = conn.prepare(sql).unwrap();
    let columns = stmt.column_count();
    let row = |r: &rusqlite::Row<'_>| {
        let cell = |n| match r.get::<_, rusqlite::types::Value>(n)? {
            rusqlite::types::Value::Null => Ok("-".to_owned()),
            rusqlite::types::Value::Integer(n) => Ok(n.to_string()),
            rusqlite::types::Value::Text(text) => Ok(text),
            other => panic!("{other:?}"),
        };
        let cells = (0..columns)
            .map(cell)
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(cells.join("|"))
    };
    let rows = stmt.query_map([], row).unwrap();
    rows.collect::<rusqlite::Result<_>>().unwrap()
}

#[test]
fn workspaces_and_projects_are_told_by_their_ids_from_9_on() {
    let conn = Connection::open_in_memory().unwrap();
    db::migrations::run(&conn, &MIGRATIONS[..1]).unwrap();
    conn.execute_batch(AT_8).unwrap();
    assert_eq!(db::migrations::run(&conn, &MIGRATIONS[..2]).unwrap(), 1);

    // the ids stay; what only a name was kept under is a removed row, and none twice
    assert_eq!(
        told(
            &conn,
            "SELECT id, identifier, name, removed_at IS NOT NULL, updated_at < 100 FROM workspaces"
        ),
        [
            "4|acme|Acme|0|1",
            "7|old|Old|0|1",
            "8|gone|gone|1|0",
            "9|left|left|1|0"
        ]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT workspace_id, state, path, until FROM workspace_dirs"
        ),
        ["4|used|/acme|-", "8|left|/gone|60"]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT w.identifier, p.name, p.state, p.origin, p.removed_at FROM projects p
                JOIN workspaces w ON w.id = p.workspace_id ORDER BY p.id"
        ),
        [
            "acme|shop|listed|created|-",
            "acme|dropped|removed|existing|50",
            "acme|nowhere|reserved|migration|-",
            "gone|secret|reserved|migration|-"
        ]
    );
    let of_shop = "(SELECT id FROM projects WHERE name = 'shop')";
    for (table, rows) in [("project_aliases", "store"), ("project_renames", "store")] {
        let name = if table == "project_aliases" {
            "name"
        } else {
            "old"
        };
        assert_eq!(
            told(
                &conn,
                &format!("SELECT {name} FROM {table} WHERE project_id = {of_shop}")
            ),
            [rows]
        );
    }
    assert_eq!(
        told(&conn, "SELECT host, force FROM project_removals"),
        ["lap|1"]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT s.key, w.identifier, p.name, s.value, s.updated_by FROM settings s
                LEFT JOIN workspaces w ON w.id = s.workspace_id
                LEFT JOIN projects p ON p.id = s.project_id ORDER BY s.updated_at"
        ),
        [
            "a.key|-|-|1|-",
            "a.key|acme|-|2|3",
            "a.key|-|shop|3|-",
            "private.project|-|secret|true|-"
        ]
    );
    assert_eq!(
        told(&conn, "SELECT key, at FROM settings_seeded"),
        ["a.key|24"]
    );

    // a note keeps its id, and the search finds it by that
    assert_eq!(
        told(
            &conn,
            "SELECT id, workspace, project, slug FROM notes_named ORDER BY id"
        ),
        [
            "3|acme|shop|plan",
            "5|acme|-|wide",
            "8|acme|nowhere|lone",
            "9|left|-|stray"
        ]
    );
    let found = "SELECT rowid FROM notes_fts WHERE notes_fts MATCH 'carts'";
    assert_eq!(told(&conn, found), ["3"]);
    conn.execute_batch("INSERT INTO notes_fts (notes_fts) VALUES ('integrity-check')")
        .unwrap();

    // a session is in the project it was pinned to, else in its directory's, by its old name too
    assert_eq!(
        told(
            &conn,
            "SELECT id, workspace, project, project_id IS NOT NULL, directory, placed_by
                FROM sessions_named ORDER BY id"
        ),
        [
            "at-the-top|acme|-|0|-|directory",
            "in-docs|acme|docs|0|docs|directory",
            "in-shop|acme|shop|1|-|directory",
            "in-store|acme|shop|1|-|directory",
            "outside|-|-|0|-|-",
            "pinned|acme|shop|1|-|pinned",
            "unknown|-|-|0|-|-"
        ]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT project_id IS NOT NULL, directory FROM worktree_log ORDER BY id"
        ),
        ["1|-", "0|docs"]
    );
    for sql in [
        "SELECT workspace_id FROM session_messages",
        "SELECT workspace_id FROM attachments WHERE id = 'f1'",
        "SELECT workspace_id FROM harness_entries WHERE id = 2",
        "SELECT workspace_id FROM harness_found WHERE directory = 'shop'",
    ] {
        assert_eq!(told(&conn, sql), ["4"], "{sql}");
    }
    assert_eq!(
        told(
            &conn,
            "SELECT id FROM harness_entries WHERE workspace_id IS NULL"
        ),
        ["1"],
        "one of a workspace never becomes everywhere's"
    );
}
