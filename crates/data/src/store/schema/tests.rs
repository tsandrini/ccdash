use std::path::{Path, PathBuf};

use super::*;
use crate::{
    actors::ActorRecord,
    attachments::AttachmentRecord,
    catalog::Catalog,
    claims::ClaimRecord,
    db::{
        Record,
        guard::{self, ran, source},
    },
    drafts::DraftRecord,
    event::{Event, examples},
    events::{self, EventRecord, EventTexts, Happened},
    fsx::Scratch,
    harness::{
        self, ContentRecord, EntryRecord, LogRecord,
        found::{CopyRecord, FoundFileRecord, FoundOnRecord},
        machines::OnRecord,
    },
    hub::{
        machines::MachineRecord,
        projects::{ProjectRecord, RequestRecord},
        removals::{AliasRecord, RemovalRecord, RenameRecord},
        workspaces::{DirRecord, OwedRecord, WorkspaceRecord},
    },
    knowledge::records::{LinkRecord, NoteRecord, ReportRecord, VersionRecord},
    limit_readings::ReadingRecord,
    messages::MessageRecord,
    push::SubscriptionRecord,
    replay::ReplayedRecord,
    samples::{ProcSampleRecord, SampleRecord},
    sessions::SessionRecord,
    settings::{SeededRecord, SettingRecord},
    store,
    sync::{
        conflicts::FileConflictRecord,
        files::{self, CounterRecord, GrowthRecord},
        history::HistoryRecord,
    },
    telemetry::{ApiRequestRecord, MetricRecord},
    tokens::TokenRecord,
    workspace::{
        conflicts::ConflictRecord,
        setup::{ConfigRecord, HolderRecord, RefRecord, SeenRecord, UnitRecord},
        traffic::{CostRecord, PushRecord, TrafficRecord, TransferRecord},
    },
    worktrees::log::WorktreeRecord,
};

type Check = fn(&Connection) -> Vec<String>;

/// Every record of the hub's database. A new one is added here.
const RECORDS: &[(&str, Check)] = &[
    of::<ActorRecord>(),
    of::<AliasRecord>(),
    of::<ApiRequestRecord>(),
    of::<AttachmentRecord>(),
    of::<ClaimRecord>(),
    of::<ConfigRecord>(),
    of::<ConflictRecord>(),
    of::<ContentRecord>(),
    of::<CopyRecord>(),
    of::<CostRecord>(),
    of::<CounterRecord>(),
    of::<DirRecord>(),
    of::<DraftRecord>(),
    of::<EntryRecord>(),
    of::<EventRecord>(),
    of::<EventTexts>(),
    of::<FileConflictRecord>(),
    of::<FoundFileRecord>(),
    of::<FoundOnRecord>(),
    of::<GrowthRecord>(),
    of::<HistoryRecord>(),
    of::<HolderRecord>(),
    of::<LinkRecord>(),
    of::<LogRecord>(),
    of::<MachineRecord>(),
    of::<MessageRecord>(),
    of::<MetricRecord>(),
    of::<NoteRecord>(),
    of::<OnRecord>(),
    of::<OwedRecord>(),
    of::<ProcSampleRecord>(),
    of::<ProjectRecord>(),
    of::<PushRecord>(),
    of::<ReadingRecord>(),
    of::<RefRecord>(),
    of::<RemovalRecord>(),
    of::<RenameRecord>(),
    of::<ReplayedRecord>(),
    of::<ReportRecord>(),
    of::<RequestRecord>(),
    of::<SampleRecord>(),
    of::<SeededRecord>(),
    of::<SeenRecord>(),
    of::<SessionRecord>(),
    of::<SettingRecord>(),
    of::<SubscriptionRecord>(),
    of::<TokenRecord>(),
    of::<TrafficRecord>(),
    of::<TransferRecord>(),
    of::<UnitRecord>(),
    of::<VersionRecord>(),
    of::<WorkspaceRecord>(),
    of::<WorktreeRecord>(),
    of::<files::FileRecord>(),
    of::<harness::FileRecord>(),
    of::<harness::VersionRecord>(),
];

const fn of<T: Record>() -> (&'static str, Check) {
    (T::TABLE, guard::record::<T>)
}

fn at(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

#[test]
fn a_migration_that_landed_stays_as_it_is() {
    guard::landed(&at("migrations"), MIGRATIONS);
}

/// A database that ran every file, one after the other.
fn migrated() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    db::migrations::run(&conn, MIGRATIONS).unwrap();
    conn
}

#[test]
fn schema_sql_is_what_the_migrations_make() {
    guard::written(&migrated(), &at("schema.sql"));
}

#[test]
fn a_new_database_is_as_one_that_ran_every_file() {
    let (made, ran) = (store::memory(), migrated());
    assert_eq!(guard::schema(&made).unwrap(), guard::schema(&ran).unwrap());
    let version = |conn: &Connection| db::migrations::version(conn).unwrap();
    assert_eq!(version(&made), version(&ran));
    // what `schema.sql` cannot hold: rows of the files' own
    let rows = |table: &String| {
        let count = format!("SELECT count(*) FROM {table}");
        ran.query_row(&count, [], |r| r.get::<_, i64>(0)).unwrap()
    };
    let mut tables = guard::tables(&ran);
    tables.retain(|table| rows(table) > 0);
    assert!(tables.is_empty(), "a new database has rows in {tables:?}");
}

#[test]
fn every_record_is_its_table() {
    let conn = store::memory();
    let wrong: Vec<String> = RECORDS.iter().flat_map(|(_, check)| check(&conn)).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_table_has_a_record() {
    let known: Vec<&str> = {
        let mut known: Vec<&str> = RECORDS.iter().map(|(table, _)| *table).collect();
        known.sort_unstable();
        known
    };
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

#[test]
fn every_table_has_the_standard_columns() {
    let conn = store::memory();
    let wrong: Vec<String> = guard::tables(&conn)
        .iter()
        .map(|table| (table, guard::standard(&conn, table)))
        .filter(|(_, lacks)| !lacks.is_empty())
        .map(|(table, lacks)| format!("{table} lacks {}", lacks.join(", ")))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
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
    let conn = conn.reader().unwrap();
    wrong.extend(source::refused(&conn, &catalog));
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));

    let mut repeated = source::repeated_searches(&store::memory(), &hub);
    repeated.extend(source::repeated_searches(&conn, &catalog));
    assert!(
        repeated.is_empty(),
        "a search that runs again for every row, `+rowid IN (…)` makes it one: {repeated:?}"
    );
}

/// Tables whose `updated_at` is shown as when someone wrote what the row
/// says: a note's text, a setting's value. Counting a recall is no edit.
const WRITTEN_BY_SOMEONE: &[&str] = &["notes", "settings"];

#[test]
fn a_change_to_a_row_says_when() {
    let (hub, catalog) = statements();
    let wrong: Vec<String> = source::untouched(&store::memory(), hub.iter().chain(&catalog))
        .into_iter()
        .filter(|(table, _)| !WRITTEN_BY_SOMEONE.contains(&table.as_str()))
        .map(|(table, at)| format!("{at} changes {table} and leaves its updated_at"))
        .collect();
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
            rusqlite::types::Value::Real(n) => Ok(format!("{n:?}")),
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

/// A database as version 9 left it, with a machine of the hub's (`desk`),
/// one whose status does not read any more (`odd`), one that was forgotten
/// (`lap`: only what waits for it and what ran there names it), and one
/// that only a worktree and a request name.
const AT_9: &str = "
    INSERT INTO hosts VALUES ('desk', '{\"name\":\"desk\"}'), ('odd', 'no json');
    INSERT INTO workspaces (id, identifier, name, usual, origin, created_at, created_by, updated_at)
        VALUES (4, 'acme', 'Acme', '~/acme', 'created', 10, 'panel', 10);
    INSERT INTO projects (id, workspace_id, name, state, origin, created_at, created_by, updated_at)
        VALUES (6, 4, 'shop', 'listed', 'created', 10, 'panel', 10);
    INSERT INTO workspace_dirs (id, workspace_id, host, state, path, since, seen_at, until)
        VALUES (1, 4, 'lap', 'used', '/l', 5, 7, 9), (2, 4, 'desk', 'used', '/acme', 10, 12, NULL);
    INSERT INTO project_removals (id, project_id, host, force, created_at, updated_at)
        VALUES (3, 6, 'lap', 1, 50, 51);
    INSERT INTO project_renames (id, project_id, host, old, new, created_at, updated_at, error)
        VALUES (4, 6, 'desk', 'store', 'shop', 40, 41, 'busy');
    INSERT INTO project_requests (id, workspace_id, name, kind, session, host, at, state)
        VALUES ('r2', 4, 'b', 'add', 's', 'far', 60, 'pending'), ('r1', 4, 'a', 'add', 's', 'desk', 61, 'refused');
    INSERT INTO sessions (id, host, cwd, kind, started_at) VALUES ('s', 'desk', '/acme', 'interactive', 3);
    INSERT INTO worktree_log (id, host, path, workspace_id, project_id, name, first_at, known_start, last_at, gone_at)
        VALUES (5, 'desk', '/acme/w', 4, 6, 'w', 20, 1, 25, NULL), (9, 'far', '/f/w', 4, 6, 'w', 21, 0, 22, 30);
    INSERT INTO worktree_log_hosts VALUES ('desk', 19), ('far', 21);
    INSERT INTO harness_entries (id, kind, workspace_id, name, created_at, updated_at)
        VALUES (1, 'skill', 4, 'deploy', 1, 1);
    INSERT INTO harness_on VALUES ('desk', 1, 2, 'written', NULL, NULL, 33);
    INSERT INTO harness_found (id, workspace_id, kind, path, digest, files, bytes, applies)
        VALUES (1, 4, 'skill', 'p', 'd', 1, 1, '{}');
    INSERT INTO harness_found_on VALUES ('desk', 1, '/link', 34);
";

#[test]
fn machines_are_told_by_their_ids_from_10_on() {
    let conn = Connection::open_in_memory().unwrap();
    db::migrations::run(&conn, &MIGRATIONS[..2]).unwrap();
    conn.execute_batch(AT_9).unwrap();
    assert_eq!(db::migrations::run(&conn, &MIGRATIONS[..3]).unwrap(), 1);

    // the hub's own first; a name something is kept under is a removed one
    assert_eq!(
        told(
            &conn,
            "SELECT id, name, status, worktrees_since, removed_at IS NULL FROM machines ORDER BY id"
        ),
        [
            "1|desk|{\"name\":\"desk\"}|19|1",
            "2|odd|-|-|1",
            "3|far|-|21|0",
            "4|lap|-|-|0",
        ]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT created_at FROM machines WHERE name IN ('desk', 'far') ORDER BY id"
        ),
        ["3", "21"],
        "since what is known of it"
    );
    for (sql, rows) in [
        (
            "SELECT id, machine_id, path, since, until, seen_at, created_at, updated_at FROM workspace_dirs",
            vec!["1|4|/l|5|9|7|5|9", "2|1|/acme|10|-|12|10|12"],
        ),
        (
            "SELECT id, machine_id, force, created_at, updated_at FROM project_removals",
            vec!["3|4|1|50|51"],
        ),
        (
            "SELECT id, machine_id, old, new, error FROM project_renames",
            vec!["4|1|store|shop|busy"],
        ),
        (
            "SELECT id, machine_id, state FROM project_requests ORDER BY rowid",
            vec!["r2|3|pending", "r1|1|refused"],
        ),
        (
            "SELECT id, machine_id, first_at, gone_at, created_at, updated_at FROM worktree_log",
            vec!["5|1|20|-|20|25", "9|3|21|30|21|30"],
        ),
        (
            "SELECT machine_id, entry, version, state, at FROM harness_on",
            vec!["1|1|2|written|33"],
        ),
        (
            "SELECT machine_id, found, link, updated_at FROM harness_found_on",
            vec!["1|1|/link|34"],
        ),
    ] {
        assert_eq!(told(&conn, sql), rows, "{sql}");
    }
}

/// A database as version 10 left it: sessions of a machine it knows and of
/// one only they name, one of none, copies of one it had and of one it
/// never had, and what refers to sessions it knows and does not.
const AT_10: &str = "
    INSERT INTO machines (id, name, created_at, updated_at) VALUES (3, 'desk', 1, 1);
    INSERT INTO workspaces (id, identifier, name, usual, origin, created_at, created_by, updated_at)
        VALUES (4, 'acme', 'Acme', '~/acme', 'created', 10, 'panel', 10);
    INSERT INTO sessions (id, host, cwd, kind, started_at, ended_at, title, parent, continues, launched, model_id,
            workspace_id, directory, placed_by)
        VALUES ('copy', 'lap', '/acme', 'background', 30, 35, 'Copy', 'first', 'first', 1, 'opus', 4, 'docs', 'pinned'),
            ('first', 'desk', '/acme', 'interactive', 20, NULL, 'First', NULL, 'never', NULL, NULL, NULL, NULL, NULL),
            ('odd', '', '/x', 'print', 25, 24, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL);
    INSERT INTO claims VALUES ('early', 'tests', '[]', 50, 60, 'an-issue'), ('copy', 'docs', '[]', 40, NULL, NULL);
    INSERT INTO session_messages (id, workspace_id, from_session, from_host, from_label, to_session, to_host, text,
            sent_at, delivered_at, read_at)
        VALUES (7, 4, 'copy', 'far', 'Copy', 'first', 'desk', 'hi', 41, 42, 43),
            (9, 4, NULL, NULL, 'the owner', 'gone', NULL, 'yo', 44, NULL, NULL);
    INSERT INTO attachments (id, name, kind, mime, bytes, sha256, session, workspace_id, created_at, fetched_at, pinned,
            source, caption, metadata)
        VALUES ('bb', 'b', 'sculpture', 't', 1, 's', NULL, NULL, 52, NULL, 0, 'drawn', NULL, 'no json'),
            ('aa', 'a.png', 'image', 'image/png', 2, 's', 'copy', 4, 51, 53, 1, 'seen', 'c', '{\"width\":3}');
    INSERT INTO project_requests (id, workspace_id, name, kind, session, machine_id, at, state, answered_at)
        VALUES ('r2', 4, 'b', 'add', 'first', 3, 62, 'pending', NULL), ('r1', 4, 'a', 'restore', 'copy', 3, 61, 'refused', 63);
";

#[test]
fn sessions_are_told_by_their_ids_from_11_on() {
    let conn = Connection::open_in_memory().unwrap();
    db::migrations::run(&conn, &MIGRATIONS[..3]).unwrap();
    conn.execute_batch(AT_10).unwrap();
    assert_eq!(db::migrations::run(&conn, &MIGRATIONS[..4]).unwrap(), 1);

    let of = |uuid: &str| format!("(SELECT id FROM sessions WHERE uuid = '{uuid}')");
    for (sql, rows) in [
        // in the order they began, then the ids that something refers to
        (
            "SELECT id, uuid, started_at, kind, launched FROM sessions ORDER BY id",
            vec![
                "1|first|20|interactive|0",
                "2|odd|25|interactive|0",
                "3|copy|30|background|1",
                "4|early|-|-|0",
                "5|gone|-|-|0",
                "6|never|-|-|0",
            ],
        ),
        (
            "SELECT uuid, host, workspace, project, placed_by, parent, continues, model_id, created_at, updated_at
                FROM sessions_named ORDER BY id",
            vec![
                "first|desk|-|-|-|-|never|-|20|20",
                "odd||-|-|-|-|-|-|25|25",
                "copy|lap|acme|docs|pinned|first|first|opus|30|35",
            ],
        ),
        (
            "SELECT name, created_at, removed_at IS NULL FROM machines ORDER BY id",
            vec!["desk|1|1", "far|41|0", "lap|30|0"],
        ),
        (
            "SELECT s.uuid, c.what, c.issue, c.until, c.created_at FROM claims c
                JOIN sessions s ON s.id = c.session_id ORDER BY c.id",
            vec!["copy|docs|-|-|40", "early|tests|an-issue|60|50"],
        ),
        (
            "SELECT m.id, f.uuid, h.name, t.uuid, m.to_machine_id, m.created_at, m.updated_at
                FROM session_messages m JOIN sessions t ON t.id = m.to_session_id
                LEFT JOIN sessions f ON f.id = m.from_session_id
                LEFT JOIN machines h ON h.id = m.from_machine_id ORDER BY m.id",
            vec!["7|copy|far|first|3|41|43", "9|-|-|gone|-|44|44"],
        ),
        (
            "SELECT a.key, a.kind, a.source, s.uuid, a.pinned, a.updated_at, a.metadata FROM attachments a
                LEFT JOIN sessions s ON s.id = a.session_id ORDER BY a.id",
            vec!["aa|image|seen|copy|1|53|{\"width\":3}", "bb|file|panel|-|0|52|{}"],
        ),
        (
            "SELECT r.id, r.key, s.uuid, r.state, r.created_at, r.updated_at FROM project_requests r
                JOIN sessions s ON s.id = r.session_id ORDER BY r.id",
            vec!["1|r1|copy|refused|61|63", "2|r2|first|pending|62|62"],
        ),
    ] {
        assert_eq!(told(&conn, sql), rows, "{sql}");
    }
    let sql = format!(
        "SELECT uuid FROM sessions WHERE continues_id = {}",
        of("first")
    );
    assert_eq!(told(&conn, &sql), ["copy"]);
}

/// Every kind of event as it was kept before 12, the fields that were null
/// too; each says what the event of its kind in `event::examples` does.
const AT_11: &[(&str, &str)] = &[
    ("activity", r#"{"from":"working","to":"your_turn"}"#),
    (
        "agent_message",
        r#"{"agent_type":"Explore","name":"Find callers","text":"<agent-message from=\"a1\">done</agent-message>"}"#,
    ),
    (
        "agent_start",
        r#"{"agent":"a1","agent_type":"Explore","by":"a0","description":"Find callers","text":"Who calls it?"}"#,
    ),
    (
        "agent_told",
        r#"{"agent":"a1","by":"a0","description":"Find callers","first":true,"text":"Who calls it?"}"#,
    ),
    (
        "agent_tool",
        r#"{"agent":"a1","command":"cargo test --all","description":"Run the tests","ms":1200,"name":"Bash","ok":false,"output":"1 failed","pictures":[{"height":null,"id":"0123456789abcdef01234567","name":"a.png","width":800}],"summary":"cargo test"}"#,
    ),
    (
        "answered",
        r#"{"action":"allow","tool":"Bash","via":"web"}"#,
    ),
    (
        "compact",
        r#"{"summary":"So far: everything","trigger":"auto"}"#,
    ),
    (
        "continues",
        r#"{"effort":"xhigh","from_effort":"high","from_model":"Opus 5.5","model":"claude-fable-5-2","session":"s0"}"#,
    ),
    (
        "denied",
        r#"{"reason":"not that","summary":"rm -rf /","tool":"Bash"}"#,
    ),
    ("end", r#"{"reason":"exited"}"#),
    ("error", r#"{"error":"rate_limit"}"#),
    ("interrupted", r#"{"via":"ccdash"}"#),
    ("message", r#"{"text":"Let me look."}"#),
    (
        "moved",
        r#"{"behind":["w/p"],"effort":"low","from":"navi","from_effort":"high","from_model":"Opus 5.5","model":"Fable 5.2","to":"flat"}"#,
    ),
    (
        "notification",
        r#"{"message":"Claude is waiting for your input","type":"idle_prompt"}"#,
    ),
    ("permission", r#"{"summary":"git push","tool":"Bash"}"#),
    ("prompt", r#"{"text":"Fix it","via":"ccdash"}"#),
    (
        "proposal",
        r#"{"entry":7,"kind":"skill","name":"ship","version":3,"workspace":"acme"}"#,
    ),
    ("reply", r#"{"text":"Fixed."}"#),
    (
        "report",
        r#"{"bytes":10,"replaced":true,"slug":"x--2026-11-04","title":"X","workspace":"acme"}"#,
    ),
    ("resolved", r#"{"keep":true}"#),
    (
        "shown",
        r#"{"caption":"the bug","file":"89abcdef0123456789abcdef","name":"clip.mp4"}"#,
    ),
    ("start", r#"{"source":"startup"}"#),
    (
        "subagent",
        r#"{"agent":"a1","agent_type":"Explore","by":"a0","description":"Find callers","ms":60,"text":"3 callers","tools":7}"#,
    ),
    (
        "task",
        r#"{"active_form":"Shipping","id":"1","status":"deleted","subject":"Ship"}"#,
    ),
    (
        "task_notification",
        r#"{"text":"<task-notification>done</task-notification>"}"#,
    ),
    (
        "tool",
        r#"{"command":"cargo test --all","description":"Run the tests","ms":1200,"name":"Bash","ok":false,"output":"1 failed","pictures":[{"height":null,"id":"0123456789abcdef01234567","name":"a.png","width":800}],"summary":"cargo test"}"#,
    ),
];

#[test]
fn an_event_is_one_row_with_a_type_from_12_on() {
    let conn = Connection::open_in_memory().unwrap();
    db::migrations::run(&conn, &MIGRATIONS[..4]).unwrap();
    let add = |at: i64, host: &str, session: &str, kind: &str, data: &str| {
        conn.execute(
            "INSERT INTO events (ts, host, session, kind, data) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![at, host, session, kind, data],
        )
        .unwrap();
    };
    conn.execute_batch(
        "INSERT INTO sessions (uuid, cwd, kind, started_at, created_at, updated_at)
            VALUES ('known', '/w', 'interactive', 1, 1, 1);",
    )
    .unwrap();
    for (at, (kind, data)) in (0..).zip(AT_11) {
        add(at, "desk", "known", kind, data);
    }
    // of a session and a machine that only events name; from a transcript that names no machine
    add(100, "lap", "held", "interrupted", "{}");
    add(
        101,
        "",
        "held",
        "subagent",
        r#"{"agent_type":"","description":null,"ms":null,"text":""}"#,
    );
    // two whose texts are past their age, and a row number that was given again
    add(50, "lap", "held", "error", r#"{"error":"overloaded"}"#);
    add(
        51,
        "lap",
        "held",
        "tool",
        r#"{"name":"Bash","ok":true,"output":"x","summary":"ls"}"#,
    );
    conn.execute("DELETE FROM events WHERE ts IN (50, 51)", [])
        .unwrap();
    add(102, "lap", "held", "prompt", r#"{"text":"again"}"#);
    assert_eq!(db::migrations::run(&conn, &MIGRATIONS[..5]).unwrap(), 1);

    let of = |session: &str| {
        format!("JOIN sessions s ON s.id = e.session_id WHERE s.uuid = '{session}' ORDER BY e.id")
    };
    let rows = |happened: Vec<Happened>| -> Vec<(i64, Event)> {
        happened.into_iter().map(|h| (h.at, h.event)).collect()
    };
    let expected: Vec<(i64, Event)> = (0..).zip(examples::all()).collect();
    let whole = rows(events::with_texts(&conn, &of("known"), []).unwrap());
    assert_eq!(whole, expected[1..], "a change of state has no texts");
    let bare = rows(events::without_texts(&conn, &of("known"), []).unwrap());
    assert_eq!(bare[0], expected[0]);
    assert_eq!(bare.len(), expected.len());

    assert_eq!(
        told(
            &conn,
            "SELECT e.at, m.name, e.kind, e.tool, e.ok, e.summary, e.data, t.id = e.id, t.text, t.output
                FROM events e JOIN sessions s ON s.id = e.session_id
                LEFT JOIN machines m ON m.id = e.machine_id
                LEFT JOIN event_texts t ON t.id = e.id AND t.at = e.at
                WHERE s.uuid = 'held' ORDER BY e.at"
        ),
        [
            "50|lap|error|-|-|-|{\"error\":\"\"}|-|-|-",
            "51|lap|tool|Bash|1|ls|{}|-|-|-",
            "100|lap|interrupted|-|-|-|{}|1|-|-",
            "101|-|subagent|-|-|-|{\"agent_type\":\"\"}|1||-",
            "102|lap|prompt|-|-|-|{}|1|again|-",
        ]
    );
    assert_eq!(
        told(&conn, "SELECT uuid, started_at FROM sessions ORDER BY id"),
        ["known|1", "held|-"]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT name, removed_at IS NULL FROM machines ORDER BY id"
        ),
        ["desk|0", "lap|0"]
    );
}

/// Notes as version 12 left them: `extra` as writers of every age made it.
const AT_12: &str = r#"
    INSERT INTO workspaces (id, identifier, name, usual, origin, created_at, created_by, updated_at)
        VALUES (4, 'acme', 'Acme', '~/acme', 'created', 1, 'panel', 1),
            (5, 'blog', 'Blog', '~/blog', 'created', 1, 'panel', 1);
    INSERT INTO machines (id, name, created_at, updated_at) VALUES (1, 'desk', 1, 1);
    INSERT INTO notes (id, workspace_id, slug, kind, title, status, version, created_at, updated_at, created_by,
            updated_by, extra, body)
        VALUES
        (3, 4, 'open', 'issue', 'Open', 'active', 1, 10, 11, 's1', 's1',
            jsonb('{"priority":"high","opened_by":"s1"}'), 'carts [[plan]]'),
        (4, 4, 'closed', 'issue', 'Closed', 'archived', 3, 10, 40, 's1', 's3',
            jsonb('{"priority":"low","opened_by":"s1","closed_at":30,"closed_by":"s2"}'), ''),
        (5, 4, 'reopened', 'issue', 'Reopened', 'active', 3, 10, 40, 's1', 's3',
            jsonb('{"priority":"urgent","opened_by":"s9","closed_at":30,"closed_by":"s2"}'), ''),
        (6, 4, 'by-hand', 'issue', 'By hand', 'archived', 2, 10, 40, 's1', 'panel', NULL, ''),
        (7, 4, 'ticked', 'issue', 'Ticked', 'archived', 1, 10, 10, 'import', 'import',
            jsonb('{"source":"plan","doc":"plan","checked":true}'), 'From [[plan]]'),
        (8, 4, 'ticked-later', 'issue', 'Ticked later', 'archived', 2, 10, 20, 'import', 'import',
            jsonb('{"source":"plan","doc":"plan","checked":true}'), 'From [[plan]]'),
        (9, 4, 'plan', 'doc', 'Plan', 'active', 5, 10, 20, 'import', 's1', jsonb('{"source":"plan"}'), ''),
        (10, 5, 'open', 'issue', 'Of another', 'active', 1, 10, 11, NULL, NULL, jsonb('{}'), ''),
        (11, 4, 'on', 'progress', 'On', 'active', 1, 12, 12, 's1', 's1', jsonb('{"issue":"open"}'), ''),
        (12, 4, 'on-none', 'progress', 'On none', 'active', 1, 13, 13, 's1', 's1', jsonb('{"issue":null}'), ''),
        (13, 4, 'on-gone', 'progress', 'On gone', 'active', 1, 14, 14, 's1', 's1', jsonb('{"issue":"gone"}'), ''),
        (14, 4, 'old', 'memory', 'Old', 'archived', 2, 10, 50, 's1', 's2', jsonb('{"source":"memory"}'), ''),
        (15, 4, 'report', 'report', 'Report', 'active', 2, 10, 60, NULL, NULL,
            jsonb('{"bytes":9,"sha256":"ab","host":"desk","path":"/r","published_at":60,"date":"2026-12-01","rebuilt_at":70}'), ''),
        (16, 4, 'elsewhere', 'report', 'Elsewhere', 'active', 1, 10, 61, NULL, NULL,
            jsonb('{"bytes":9,"sha256":"ab","host":"lap","path":null,"published_at":61,"date":null}'), ''),
        (17, 4, 'odd', 'report', 'Odd', 'active', 1, 10, 62, NULL, NULL,
            jsonb('{"bytes":"big","sha256":"ab","host":"desk","published_at":62}'), '');
    INSERT INTO links (src, dst, kind, pos) VALUES (3, 'plan', 'mentions', 6), (7, 'plan', 'mentions', 5),
        (7, 'plan', 'relates', 0), (8, 'plan', 'mentions', 5), (11, 'open', 'relates', 0);
"#;

#[test]
fn a_note_has_columns_for_what_is_asked_of_it_from_13_on() {
    let conn = Connection::open_in_memory().unwrap();
    db::migrations::run(&conn, &MIGRATIONS[..5]).unwrap();
    conn.execute_batch(AT_12).unwrap();
    assert_eq!(db::migrations::run(&conn, &MIGRATIONS[..6]).unwrap(), 1);

    assert_eq!(
        told(
            &conn,
            "SELECT id, priority, archived_at, archived_by, issue, metadata FROM notes_named
                WHERE kind <> 'report' ORDER BY id"
        ),
        [
            "3|high|-|-|-|{}",
            "4|low|30|s2|-|{}",
            // no priority there is, and not opened by who made it: neither is lost
            r#"5|-|-|-|-|{"priority":"urgent","opened_by":"s9"}"#,
            "6|-|40|panel|-|{}",
            r#"7|-|-|-|-|{"source":"plan","doc":"plan","checked":true}"#,
            r#"8|-|20|import|-|{"source":"plan","doc":"plan","checked":true}"#,
            r#"9|-|-|-|-|{"source":"plan"}"#,
            "10|-|-|-|-|{}",
            "11|-|-|-|open|{}",
            "12|-|-|-|-|{}",
            r#"13|-|-|-|-|{"issue":"gone"}"#,
            r#"14|-|50|s2|-|{"source":"memory"}"#,
        ]
    );
    assert_eq!(
        told(&conn, "SELECT issue_id FROM notes WHERE slug = 'on'"),
        ["3"],
        "of its own workspace"
    );
    assert_eq!(
        told(
            &conn,
            "SELECT id, published_at, made_on, bytes, sha256, host, path, rebuilt_at, metadata
                FROM notes_named WHERE kind = 'report' ORDER BY id"
        ),
        [
            "15|60|2026-12-01|9|ab|desk|/r|70|{}",
            "16|61|-|9|ab|lap|-|-|{}",
            r#"17|-|-|-|-|-|-|-|{"bytes":"big","sha256":"ab","host":"desk","published_at":62}"#,
        ]
    );
    assert_eq!(
        told(&conn, "SELECT id, created_at, updated_at FROM reports"),
        ["15|10|70", "16|10|61"]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT name, removed_at IS NULL FROM machines ORDER BY id"
        ),
        ["desk|1", "lap|0"]
    );
    // the link to its document that an edit lost is back
    assert_eq!(
        told(
            &conn,
            "SELECT note_id, slug, kind, pos, created_at FROM note_links ORDER BY note_id, kind"
        ),
        [
            "3|plan|mentions|6|11",
            "7|plan|mentions|5|10",
            "7|plan|relates|0|10",
            "8|plan|mentions|5|20",
            "8|plan|relates|0|20",
            "11|open|relates|0|12",
        ]
    );
    let found = "SELECT rowid FROM notes_fts WHERE notes_fts MATCH 'carts'";
    assert_eq!(told(&conn, found), ["3"]);
    conn.execute_batch("INSERT INTO notes_fts (notes_fts, rank) VALUES ('integrity-check', 1)")
        .unwrap();
}

/// Numbers as version 13 had them. `a` works, `b` repeats the limits of
/// its last request, `c` has no cost, but its limits change; nobody heard
/// of `held`, and `poll` is ccdash's own question for the limits.
const AT_13: &str = r#"
INSERT INTO machines (id, name, created_at, updated_at) VALUES (1, 'desk', 1, 1);
INSERT INTO sessions (id, uuid, machine_id, cwd, kind, started_at, created_at, updated_at)
    VALUES (1, 'a', 1, '/w', 'interactive', 1, 1, 1), (2, 'b', 1, '/w', 'interactive', 1, 1, 1),
        (3, 'c', NULL, '/w', 'interactive', 1, 1, 1);
INSERT INTO samples (ts, host, session, context_pct, cost_usd, five_hour, seven_day, model, lines_added, lines_removed)
    VALUES (10, 'desk', 'a', 5.0, 1.0, 1.0, 20.0, 'Opus 5.5', 3, 1), (10, 'desk', 'b', 5.0, 5.0, 90.0, 50.0, NULL, 0, 0),
        (10, 'lap', 'c', NULL, NULL, NULL, 30.0, NULL, NULL, NULL), (20, 'desk', 'a', 6.0, 1.5, 1.0, 20.0, 'Opus 5.5', 4, 1),
        (20, 'desk', 'b', 5.0, 5.0, 90.0, 50.0, NULL, 0, 0), (30, 'lap', 'c', NULL, NULL, NULL, 31.0, NULL, NULL, NULL),
        (40, 'desk', 'a', 7.0, NULL, NULL, NULL, 'Opus 5.5', NULL, NULL);
INSERT INTO limit_samples VALUES (15, 'Fable', 40.0, 1792026000), (25, 'Fable', 41.0, 0);
INSERT INTO proc_samples VALUES (11, 'desk', 'a', 50.0, 1048576, 3), (12, '', 'held', 1.0, 2, 1);
INSERT INTO telemetry (ts, host, session, name, data) VALUES
    (1, 'desk', 'a', 'api_request', '{"model":"opus","source":"compact","ms":2300.0,"ttft":null,"cost":0.5,"input":120.0,"output":7.0,"cache_read":48000.0}'),
    (2, 'desk', 'a', 'api_error', '{"model":"opus","status":"529","ms":10.0}'),
    (3, 'desk', 'a', 'tool_decision', '{"tool":"Bash","decision":"accept","source":"config"}'),
    (4, 'desk', 'a', 'edit_decision', '{"tool":"Edit","decision":"accept","source":"config","language":"Rust","n":2.0}'),
    (5, 'desk', 'a', 'commit', '{"n":2.0}'), (5, 'desk', 'a', 'commit', 'no JSON'),
    (6, 'desk', 'a', 'active_time', '{"type":"cli","secs":1.5}'),
    (7, 'desk', 'poll', 'active_time', '{"type":"cli","secs":0.7}'),
    (8, 'desk', 'held', 'active_time', '{"type":"cli","secs":4.0}'), (9, 'desk', 'held', 'active_time', '{"type":"cli","secs":5.0}');
"#;

#[test]
fn numbers_go_by_ids_and_limits_are_their_own_from_14_on() {
    let conn = Connection::open_in_memory().unwrap();
    db::migrations::run(&conn, &MIGRATIONS[..6]).unwrap();
    conn.execute_batch(AT_13).unwrap();
    assert_eq!(db::migrations::run(&conn, &MIGRATIONS[..7]).unwrap(), 1);

    assert_eq!(
        told(
            &conn,
            "SELECT id, uuid, started_at FROM sessions ORDER BY id"
        ),
        ["1|a|1", "2|b|1", "3|c|1", "4|held|-"],
        "what asked for the limits is no session"
    );
    assert_eq!(
        told(
            &conn,
            "SELECT name, created_at, removed_at IS NULL FROM machines ORDER BY id"
        ),
        ["desk|1|1", "lap|10|0"]
    );
    // not `b`'s, and nobody's first
    assert_eq!(
        told(
            &conn,
            "SELECT r.at, m.name, r.key, r.used_pct, r.resets_at FROM limit_readings r
                LEFT JOIN machines m ON m.id = r.machine_id ORDER BY r.id"
        ),
        [
            "15|-|Fable|40.0|1792026000000",
            "20|desk|five_hour|1.0|-",
            "20|desk|seven_day|20.0|-",
            "25|-|Fable|41.0|-",
            "30|lap|seven_day|31.0|-",
        ]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT at, session_id, machine_id, model, context_pct, cost_usd, lines_added, lines_removed
                FROM samples WHERE session_id <> 2 ORDER BY id"
        ),
        [
            "10|1|1|Opus 5.5|5.0|1.0|3|1",
            "10|3|2|-|-|-|-|-",
            "20|1|1|Opus 5.5|6.0|1.5|4|1",
            "30|3|2|-|-|-|-|-",
            "40|1|1|Opus 5.5|7.0|-|-|-",
        ]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT at, session_id, machine_id, cpu_pct, mem_bytes, procs FROM proc_samples ORDER BY id"
        ),
        ["11|1|1|50.0|1048576|3", "12|4|-|1.0|2|1"]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT at, session_id, machine_id, model, source, ok, status, ms, ttft_ms, input_tokens,
                    output_tokens, cache_read_tokens, cache_write_tokens, cost_usd
                FROM api_requests ORDER BY id"
        ),
        [
            "1|1|1|opus|compact|1|-|2300|-|120|7|48000|0|0.5",
            "2|1|1|opus|-|0|529|10|-|0|0|0|0|-",
        ]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT at, session_id, kind, value, tool, decision, source, language FROM metrics ORDER BY id"
        ),
        [
            "3|1|tool_decision|1.0|Bash|accept|config|-",
            "4|1|edit_decision|2.0|Edit|accept|config|Rust",
            "5|1|commit|2.0|-|-|-|-",
            "6|1|active_time|1.5|-|-|cli|-",
            "8|4|active_time|4.0|-|-|cli|-",
            "9|4|active_time|5.0|-|-|cli|-",
        ]
    );
}

/// Everyone who could have done something, as a database of before 15 has
/// them. The first `Phone` had been revoked when the second came, number 9
/// was another device's once, and `s2`, `lap` and `Gone` are known by name
/// alone.
const AT_14: &str = r#"
    INSERT INTO ui_tokens (id, token_hash, label, created_at, last_seen_at, revoked_at, kind)
        VALUES (3, 'h3', 'Phone', 100, 150, 200, 'device'), (4, 'h4', 'Tablet', 5, NULL, NULL, 'device'),
            (7, 'h7', 'Phone', 300, NULL, NULL, 'device'), (9, 'h9', 'Laptop', 1000, NULL, NULL, 'key');
    INSERT INTO sessions (id, uuid, cwd, kind, started_at, created_at, updated_at)
        VALUES (1, 's1', '/ws', 'interactive', 1, 1, 1);
    INSERT INTO machines (id, name, created_at, updated_at) VALUES (1, 'desk', 1, 1);
    INSERT INTO workspaces (id, identifier, name, usual, origin, created_at, created_by, updated_at, archived_at,
            archived_by)
        VALUES (1, 'ws', 'ws', '~/ws', 'migration', 1, 'ccdash', 1, NULL, NULL),
            (2, 'old', 'old', '~/old', 'created', 2, 'panel', 9, 9, 'panel:Tablet');
    INSERT INTO projects (id, workspace_id, name, state, origin, created_at, created_by, updated_at)
        VALUES (1, 1, 'app', 'listed', 'migration', 1, 'migration', 1),
            (2, 1, 'blog', 'listed', 'session', 2, 'session:s1', 2),
            (3, 1, 'cv', 'listed', 'existing', 3, 'panel:Phone', 3),
            (4, 1, 'docs', 'listed', 'session', 4, 'session:?', 4);
    INSERT INTO project_requests (id, key, workspace_id, name, kind, session_id, machine_id, state, answered_by,
            answered_at, created_at, updated_at)
        VALUES (1, 'r1', 1, 'x', 'add', 1, 1, 'approved', 'notification', 8, 7, 8),
            (2, 'r2', 1, 'y', 'add', 1, 1, 'pending', NULL, NULL, 7, 7);
    INSERT INTO notes (id, workspace_id, slug, kind, title, created_at, created_by, updated_at, updated_by, body)
        VALUES (1, 1, 'one', 'memory', 'One', 10, 's1', 11, 's2', ''), (2, 1, 'two', 'memory', 'Two', 20, NULL, 21, NULL, ''),
            (3, 1, 'three', 'memory', 'Three', 30, 'import', 31, 'panel:Gone', '');
    INSERT INTO notes (id, workspace_id, slug, kind, title, status, created_at, created_by, updated_at, updated_by,
            archived_at, archived_by, body)
        VALUES (4, 1, 'four', 'issue', 'Four', 'archived', 40, 's1', 41, 'ccdash', 41, 'panel', '');
    INSERT INTO note_versions (id, note_id, version, at, written_by, title, status, metadata, body)
        VALUES (1, 1, 1, 10, 'panel:Phone', 'One', 'active', '{}', '');
    INSERT INTO worktree_log (id, machine_id, path, workspace_id, name, first_at, known_start, made_by, created_at,
            updated_at)
        VALUES (1, 1, '/ws/a', 1, 'a', 1, 1, 's1', 1, 1), (2, 1, '/ws/b', 1, 'b', 2, 1, NULL, 2, 2);
    INSERT INTO settings (id, key, value, created_at, updated_at, updated_by)
        VALUES (1, 'a', '1', 1, 500, 4), (2, 'b', '1', 1, 500, 9), (3, 'c', '1', 1, 500, NULL);
    INSERT INTO session_messages (id, workspace_id, from_session_id, from_label, to_session_id, text, created_at,
            updated_at)
        VALUES (1, 1, 1, 'A session', 1, 'x', 1, 1), (2, 1, NULL, 'the owner', 1, 'x', 2, 2),
            (3, 1, NULL, 'ccdash', 1, 'x', 3, 3);
    INSERT INTO harness_entries (id, kind, name, created_at, updated_at, removed_at, removed_by_kind, removed_by,
            removed_by_id)
        VALUES (1, 'instruction', 'a', 1, 1, NULL, NULL, NULL, NULL),
            (2, 'instruction', 'b', 1, 600, 600, 'panel', 'the hub''s token', NULL);
    INSERT INTO harness_versions (entry, version, state, origin, origin_detail, origin_token, bytes, lines, created_at,
            decided_at, decided_by_kind, decided_by, decided_by_id)
        VALUES (1, 1, 'replaced', 'builtin', '', NULL, 1, 1, 1, 150, 'panel', 'Phone, as it was called', 3),
            (1, 2, 'published', 'panel', 'Old laptop', 9, 1, 1, 500, 1500, 'panel', 'Laptop', 9),
            (1, 3, 'draft', 'machine', 'lap', NULL, 1, 1, 700, NULL, NULL, NULL, NULL),
            (2, 1, 'published', 'import', '', NULL, 1, 1, 1, 1, 'session', 's1', NULL);
    INSERT INTO harness_log (id, entry, at, what, version, by_kind, by_detail, by_token)
        VALUES (1, 1, 1, 'made', 1, 'builtin', '', NULL), (2, 1, 150, 'published', 1, 'panel', 'Phone', 3);
"#;

#[test]
fn who_did_it_is_a_row_everything_refers_to_from_15_on() {
    let conn = Connection::open_in_memory().unwrap();
    db::migrations::run(&conn, &MIGRATIONS[..7]).unwrap();
    conn.execute_batch(AT_14).unwrap();
    assert_eq!(db::migrations::run(&conn, &MIGRATIONS[..8]).unwrap(), 1);

    // the tokens there were, and one for each name nothing else is left of
    assert_eq!(
        told(
            &conn,
            "SELECT id, kind, label, token_hash, created_at, updated_at, revoked_at FROM tokens ORDER BY id"
        ),
        [
            "3|device|Phone|h3|100|200|200",
            "4|device|Tablet|h4|5|5|-",
            "7|device|Phone|h7|300|300|-",
            "9|key|Laptop|h9|1000|1000|-",
            "10|device|Gone|-|31|31|31",
            "11|device|Old laptop|-|500|500|500",
        ]
    );
    // held by their names: no session, and no machine that is listed
    assert_eq!(
        told(&conn, "SELECT uuid, started_at FROM sessions ORDER BY id"),
        ["s1|1", "s2|-"]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT name, removed_at IS NULL FROM machines ORDER BY id"
        ),
        ["desk|1", "lap|0"]
    );
    let by = |table: &str, column: &str| {
        told(
            &conn,
            &format!(
                "SELECT t.id, a.kind, a.name, a.token_id FROM {table} t
                    LEFT JOIN actors_named a ON a.id = t.{column} ORDER BY t.id"
            ),
        )
    };
    let hub = "ccdash|-|-";
    assert_eq!(
        by("workspaces", "created_by_id"),
        [format!("1|{hub}"), "2|panel|-|-".into()]
    );
    assert_eq!(
        by("workspaces", "archived_by_id"),
        ["1|-|-|-", "2|panel|Tablet|4"]
    );
    assert_eq!(
        by("projects", "created_by_id"),
        [
            &format!("1|{hub}"),
            "2|session|s1|-",
            "3|panel|Phone|7",
            "4|-|-|-"
        ]
    );
    assert_eq!(
        by("project_requests", "answered_by_id"),
        ["1|panel|-|-", "2|-|-|-"]
    );
    assert_eq!(
        by("notes", "created_by_id"),
        [
            "1|session|s1|-",
            "2|-|-|-",
            "3|import|-|-",
            "4|session|s1|-"
        ]
    );
    assert_eq!(
        by("notes", "updated_by_id"),
        [
            "1|session|s2|-",
            "2|-|-|-",
            "3|panel|Gone|10",
            &format!("4|{hub}")
        ]
    );
    assert_eq!(by("notes", "archived_by_id")[3], "4|panel|-|-");
    assert_eq!(by("note_versions", "written_by_id"), ["1|panel|Phone|7"]);
    assert_eq!(
        by("worktree_log", "made_by_id"),
        ["1|session|s1|-", "2|-|-|-"]
    );
    // number 9 was another's then, and nobody kept whose
    assert_eq!(
        by("settings", "updated_by_id"),
        ["1|panel|Tablet|4", "2|panel|-|-", "3|-|-|-"]
    );
    assert_eq!(
        by("session_messages", "sent_by_id"),
        ["1|session|s1|-", "2|panel|-|-", &format!("3|{hub}")]
    );
    assert_eq!(
        by("harness_entries", "removed_by_id"),
        ["1|-|-|-", "2|panel|-|-"]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT v.entry, v.version, o.kind, o.name, d.kind, d.name, d.token_id FROM harness_versions v
                JOIN actors_named o ON o.id = v.created_by_id
                LEFT JOIN actors_named d ON d.id = v.decided_by_id ORDER BY v.entry, v.version"
        ),
        [
            "1|1|ccdash|-|panel|Phone|3",
            "1|2|panel|Old laptop|panel|Laptop|9",
            "1|3|machine|lap|-|-|-",
            "2|1|import|-|session|s1|-",
        ]
    );
    assert_eq!(
        by("harness_log", "by_id"),
        [format!("1|{hub}"), "2|panel|Phone|3".into()]
    );
    // one row for each, however often and wherever it was named
    assert_eq!(
        told(
            &conn,
            "SELECT kind, count(*), count(DISTINCT coalesce(name, '') || coalesce(token_id, 0)) FROM actors_named
                GROUP BY kind ORDER BY kind"
        ),
        ["ccdash|1|1", "import|1|1", "machine|1|1", "panel|7|7", "session|2|2"]
    );
    // a note is still found by its words, and keeps its former version
    conn.execute(
        "UPDATE notes SET body = 'a lighthouse', version = 2, updated_at = 50 WHERE id = 2",
        [],
    )
    .unwrap();
    assert_eq!(
        told(
            &conn,
            "SELECT rowid FROM notes_fts WHERE notes_fts MATCH 'lighthouse'"
        ),
        ["2"]
    );
    assert_eq!(
        told(
            &conn,
            "SELECT version, at FROM note_versions WHERE note_id = 2"
        ),
        ["1|21"]
    );
}

/// The two syncs and the last tables of the first days, as a database of
/// before 16 has them. `lap` is known by its name alone.
const AT_15: &str = r#"
    INSERT INTO machines (id, name, created_at, updated_at) VALUES (1, 'desk', 1, 1), (2, 'krup', 1, 1);
    INSERT INTO workspaces (id, identifier, name, usual, origin, created_at, updated_at)
        VALUES (1, 'ws', 'ws', '~/ws', 'migration', 1, 1);
    INSERT INTO tokens (id, kind, label, token_hash, created_at, updated_at) VALUES (3, 'device', 'Phone', 'h', 1, 1);
    INSERT INTO actors (id, kind, created_at, updated_at) VALUES (1, 'ccdash', 1, 1);

    INSERT INTO sync_files (path, size, version, base, host, session, at)
        VALUES ('plans/b.md', 5, 7, 7, 'desk', NULL, 70), ('projects/-w/s1.jsonl', 9, 4, 2, 'lap', 's1', 40);
    INSERT INTO sync_growth (day, grp, bytes, files) VALUES ('2026-07-01', 'plans', 5, 1);
    INSERT INTO sync_history (id, host, digest, line, at) VALUES (2, 'desk', x'01', '{}', 5), (9, 'lap', x'02', '{}', 6);
    INSERT INTO sync_conflicts (id, path, host, size, copy, at, dismissed_at, details, former_hub, pending, error,
            resolved_at, resolution)
        VALUES (1, 'a', 'desk', 1, 'a.conflict', 10, 12, NULL, NULL, NULL, NULL, NULL, NULL),
            (2, 'b', 'desk', 1, 'b.conflict', 20, NULL, '{"hub":{}}', 1, 'hub', 'busy', NULL, NULL),
            (3, 'c', 'krup', 1, 'c.conflict', 30, NULL, NULL, NULL, NULL, NULL, 33, 'kept the hub''s');
    INSERT INTO workspace_config (scope, json, version, at) VALUES ('root', '{"include":["ts/*"]}', 6, 60);
    INSERT INTO workspace_units (unit, workspace, kind, state, size, version, at, removed_by, removed_at)
        VALUES ('ts/app', 'ts', 'git', 'included', 100, 3, 50, NULL, NULL),
            ('ts/app/.claude/worktrees/x', 'ts', 'worktree', 'removed', 10, 1, 90, 'krup', 80);
    INSERT INTO workspace_removed (unit, host, why, at) VALUES ('ts/app/.claude/worktrees/x', 'desk', 'changed files', 85);
    INSERT INTO workspace_refs (unit, host, ref, commit_id, at)
        VALUES ('ts/app', 'desk', 'sync', 'c1', 51), ('ts/app', 'lap', 'sync', 'c2', 52);
    INSERT INTO workspace_seen (host, unit, kind, size, selected, at, excluded, unsyncable)
        VALUES ('desk', 'ts/app', 'git', 100, 1, 50, '{"target":4}', NULL), ('krup', 'x', 'plain', 1, 0, 50, NULL, 'no');
    INSERT INTO workspace_conflicts (id, unit, host, path, kind, ours, theirs, other_host, at, resolved_at, how, pending,
            error)
        VALUES (4, 'ts/app', 'desk', 'f', 'text', 'o', 't', 'krup', 20, 25, 'mine', 'mine', NULL),
            (5, 'ts/app', 'desk', 'g', 'text', 'o', 't', '', 30, NULL, NULL, 'theirs', 'busy');
    INSERT INTO workspace_events (id, unit, host, kind, files, bytes, at) VALUES (8, 'ts/app', 'desk', 'merge', 0, 77, 30);
    INSERT INTO workspace_transfers (id, host, unit, kind, bytes, ms, at) VALUES (6, 'krup', 'ts/app', 'fetch', 5, 6, 31);
    INSERT INTO workspace_traffic (host, hour, kind, requests, bytes_in) VALUES ('desk', 3600000, 'push', 2, 300);
    INSERT INTO workspace_cost (host, hour, cpu_ms, watches) VALUES ('desk', 3600000, 12, 4);

    INSERT INTO drafts (key, text, updated_at) VALUES ('new', 'half a prompt', 44);
    INSERT INTO push_subscriptions (id, endpoint, p256dh, auth, created_at, last_success_at, token_id, categories, desk)
        VALUES (1, 'https://p/1', 'p', 'a', 5, 9, 3, '["waiting"]', 1), (2, 'https://p/2', 'p', 'a', 6, NULL, 99, NULL, NULL),
            (3, 'https://p/3', 'p', 'a', 7, NULL, NULL, NULL, NULL);
    INSERT INTO replayed (session, at, events, until) VALUES ('gone', 3, 12, 2);
    INSERT INTO workspaces_owed (since) VALUES (11), (10);
    INSERT INTO harness_entries (id, kind, workspace_id, name, created_at, updated_at)
        VALUES (1, 'skill', 1, 'release', 10, 30), (2, 'instruction', NULL, 'commits', 5, 5);
    INSERT INTO harness_contents (digest, content) VALUES ('d1', x'61'), ('d2', x'62'), ('d3', x'63');
    INSERT INTO harness_versions (entry, version, state, base, note, bytes, lines, created_at, created_by_id, decided_at,
            decided_by_id)
        VALUES (1, 1, 'replaced', NULL, 'first', 1, 1, 10, 1, 30, 1), (1, 2, 'published', 1, '', 2, 1, 20, 1, 30, 1),
            (2, 1, 'draft', NULL, '', 1, 1, 5, 1, NULL, NULL);
    INSERT INTO harness_files (entry, version, path, digest, executable)
        VALUES (1, 1, 'SKILL.md', 'd1', 0), (1, 2, 'SKILL.md', 'd2', 0), (1, 2, 'run.sh', 'd1', 1),
            (2, 1, 'commits.md', 'd1', 0);
    INSERT INTO harness_log (id, entry, at, what, version, replaced, by_id) VALUES (7, 1, 30, 'published', 2, 1, 1);
    INSERT INTO harness_on (id, machine_id, entry, version, state, at) VALUES (1, 1, 1, 2, 'written', 31);
    INSERT INTO harness_found (id, workspace_id, kind, path, digest, files, bytes, applies)
        VALUES (4, 1, 'rule', '.claude/rules/a.md', 'f', 1, 1, '{"when":"always"}'), (8, NULL, 'skill', 's', 'g', 1, 1, '{}');
    DELETE FROM harness_found WHERE id = 8;
    INSERT INTO harness_found_on (id, machine_id, found, created_at, updated_at) VALUES (1, 1, 4, 15, 16), (2, 2, 4, 14, 16);
    INSERT INTO harness_found_files (found, path, digest) VALUES (4, 'a.md', 'd3');
"#;

/// A database of version 15 with [`AT_15`] in it, taken to `version`.
fn from_15(version: usize) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    // NOTE: the first file makes version 8
    db::migrations::run(&conn, &MIGRATIONS[..8]).unwrap();
    conn.execute_batch(AT_15).unwrap();
    let files = version - 15;
    let ran = db::migrations::run(&conn, &MIGRATIONS[..8 + files]).unwrap();
    assert_eq!(ran, files);
    let broken: i64 = conn
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(broken, 0);
    conn
}

#[test]
fn a_note_of_before_is_found_by_its_slug_from_18_on() {
    let conn = Connection::open_in_memory().unwrap();
    db::migrations::run(&conn, &MIGRATIONS[..10]).unwrap();
    conn.execute_batch(
        "INSERT INTO workspaces (id, identifier, name, usual, created_at, updated_at, origin)
            VALUES (1, 'acme', 'Acme', '~/acme', 1, 1, 'created');
        INSERT INTO notes (id, workspace_id, slug, kind, title, status, version, created_at, updated_at, body, metadata)
            VALUES (3, 1, 'shop--panel-dev', 'memory', 'The front end', 'active', 1, 1, 1, 'npm', '{}');",
    )
    .unwrap();
    let found = |text: &str| -> i64 {
        conn.query_row(
            "SELECT count(*) FROM notes_fts WHERE notes_fts MATCH ?1",
            [text],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!((found("\"shop--panel-dev\""), found("npm")), (0, 1));
    db::migrations::run(&conn, &MIGRATIONS[..11]).unwrap();
    assert_eq!((found("\"shop--panel-dev\""), found("npm")), (1, 1));
    conn.execute_batch("INSERT INTO notes_fts (notes_fts, rank) VALUES ('integrity-check', 1)")
        .unwrap();
}

#[test]
fn the_syncs_tell_a_machine_by_its_row_from_16_on() {
    let conn = from_15(16);
    let told = |sql: &str| told(&conn, sql);
    // a machine only these tables knew is held by its name, and is in no list
    assert_eq!(
        told("SELECT name, created_at, removed_at IS NULL FROM machines ORDER BY id"),
        ["desk|1|1", "krup|1|1", "lap|6|0"]
    );
    let of = |table: &str, columns: &str, order: &str| {
        told(&format!(
            "SELECT m.name, {columns} FROM {table} t JOIN machines m ON m.id = t.machine_id ORDER BY {order}"
        ))
    };
    assert_eq!(
        of(
            "sync_files",
            "path, size, version, base, session_uuid, t.created_at, t.updated_at",
            "t.id"
        ),
        [
            "lap|projects/-w/s1.jsonl|9|4|2|s1|40|40",
            "desk|plans/b.md|5|7|7|-|70|70"
        ]
    );
    assert_eq!(
        told("SELECT id, version, created_at, updated_at FROM sync_counter"),
        ["1|7|40|70"]
    );
    let growth = "SELECT directory, bytes, files, date(created_at / 1000, 'unixepoch', 'localtime'), updated_at = created_at
        FROM sync_growth";
    assert_eq!(told(growth), ["plans|5|1|2026-07-01|1"]);
    assert_eq!(
        of("sync_history", "t.id, hex(digest), line, at", "t.id"),
        ["desk|2|01|{}|5", "lap|9|02|{}|6"]
    );
    assert_eq!(
        of(
            "sync_conflicts",
            "t.id, path, details, former_hub, pending, error, dismissed_at, resolved_at, resolution, t.created_at,
                t.updated_at",
            "t.id"
        ),
        [
            "desk|1|a|-|0|-|-|12|-|-|10|12",
            r#"desk|2|b|{"hub":{}}|1|hub|busy|-|-|-|20|20"#,
            "krup|3|c|-|0|-|-|-|33|kept the hub's|30|33",
        ]
    );
    assert_eq!(
        told("SELECT id, config, version, created_at, updated_at FROM workspace_config"),
        [r#"1|{"include":["ts/*"]}|6|60|60"#]
    );
    // a unit is as old as the first push of it; who removed one is an actor
    assert_eq!(
        told(
            "SELECT u.path, u.kind, u.state, u.size, u.version, u.created_at, u.updated_at, u.removed_at, a.kind, a.name
                FROM workspace_units u LEFT JOIN actors_named a ON a.id = u.removed_by_id ORDER BY u.id"
        ),
        [
            "ts/app|git|included|100|3|30|50|-|-|-",
            "ts/app/.claude/worktrees/x|worktree|removed|10|1|90|90|80|machine|krup",
        ]
    );
    assert_eq!(
        told(
            "SELECT u.path, m.name, h.why, h.created_at FROM workspace_holders h
                JOIN workspace_units u ON u.id = h.unit_id JOIN machines m ON m.id = h.machine_id"
        ),
        ["ts/app/.claude/worktrees/x|desk|changed files|85"]
    );
    assert_eq!(
        of("workspace_refs", "unit, commit_sha, t.updated_at", "t.id"),
        ["desk|ts/app|c1|51", "lap|ts/app|c2|52"]
    );
    assert_eq!(
        of(
            "workspace_seen",
            "unit, kind, size, excluded, unsyncable, at",
            "t.id"
        ),
        [
            r#"desk|ts/app|git|100|{"target":4}|-|50"#,
            "krup|x|plain|1|-|no|50"
        ]
    );
    assert_eq!(
        of(
            "workspace_conflicts",
            "t.id, path, (SELECT name FROM machines WHERE id = other_machine_id), pending, error, resolved_at,
                resolution, t.created_at, t.updated_at",
            "t.id"
        ),
        [
            "desk|4|f|krup|mine|-|25|mine|20|25",
            "desk|5|g|-|theirs|busy|-|-|30|30"
        ]
    );
    assert_eq!(
        of("workspace_pushes", "t.id, unit, kind, bytes, at", "t.id"),
        ["desk|8|ts/app|merge|77|30"]
    );
    assert_eq!(
        of(
            "workspace_transfers",
            "t.id, unit, kind, bytes, ms, at",
            "t.id"
        ),
        ["krup|6|ts/app|fetch|5|6|31"]
    );
    assert_eq!(
        of(
            "workspace_traffic",
            "hour, kind, requests, bytes_in, bytes_out, t.created_at",
            "t.id"
        ),
        ["desk|3600000|push|2|300|0|3600000"]
    );
    assert_eq!(
        of(
            "workspace_cost",
            "hour, cpu_ms, git_calls, watches, t.updated_at",
            "t.id"
        ),
        ["desk|3600000|12|0|4|3600000"]
    );
}

#[test]
fn no_table_of_the_first_days_is_left_from_17_on() {
    let conn = from_15(17);
    let told = |sql: &str| told(&conn, sql);
    assert_eq!(
        told("SELECT id, key, text, created_at, updated_at, metadata FROM drafts"),
        ["1|new|half a prompt|44|44|{}"]
    );
    // the device whose token is gone gets nothing; the hub's own token has none
    assert_eq!(
        told(
            "SELECT id, token_id, endpoint, categories, desk, created_at, updated_at FROM push_subscriptions ORDER BY id"
        ),
        [
            r#"1|3|https://p/1|["waiting"]|1|5|9"#,
            "3|-|https://p/3|-|-|7|7"
        ]
    );
    assert_eq!(
        told("SELECT session_uuid, at, events, until FROM replayed"),
        ["gone|3|12|2"]
    );
    assert_eq!(told("SELECT id, at FROM workspaces_owed"), ["1|10"]);
    assert_eq!(
        told(
            "SELECT id, kind, workspace_id, name, created_at, updated_at FROM harness_entries ORDER BY id"
        ),
        ["1|skill|1|release|10|30", "2|instruction|-|commits|5|5"]
    );
    assert_eq!(
        told(
            "SELECT entry_id, version, state, base, note, created_at, updated_at, decided_at FROM harness_versions
                ORDER BY id"
        ),
        [
            "2|1|draft|-||5|5|-",
            "1|1|replaced|-|first|10|30|30",
            "1|2|published|1||20|30|30",
        ]
    );
    // a file is of a version, and its content is as old as the first that had it
    assert_eq!(
        told(
            "SELECT v.entry_id, v.version, f.path, c.digest, hex(c.content), f.executable, f.at, c.at FROM harness_files f
                JOIN harness_versions v ON v.id = f.version_id JOIN harness_contents c ON c.id = f.content_id
                ORDER BY f.id"
        ),
        [
            "2|1|commits.md|d1|61|0|5|5",
            "1|1|SKILL.md|d1|61|0|10|5",
            "1|2|SKILL.md|d2|62|0|20|20",
            "1|2|run.sh|d1|61|1|20|5",
        ]
    );
    assert_eq!(
        told("SELECT id, entry_id, at, what, version, replaced FROM harness_log"),
        ["7|1|30|published|2|1"]
    );
    assert_eq!(
        told("SELECT machine_id, entry_id, version, state, at FROM harness_on"),
        ["1|1|2|written|31"]
    );
    assert_eq!(
        told(
            "SELECT f.id, f.at, f.workspace_id, f.kind, f.path, f.digest, p.path, c.digest, p.at, c.at FROM harness_found f
                JOIN harness_found_files p ON p.found_id = f.id JOIN harness_contents c ON c.id = p.content_id"
        ),
        ["4|14|1|rule|.claude/rules/a.md|f|a.md|d3|14|14"]
    );
    assert_eq!(
        told("SELECT machine_id, found_id FROM harness_found_on ORDER BY id"),
        ["1|4", "2|4"]
    );
    // the number of a copy that is gone is given to no other
    conn.execute(
        "INSERT INTO harness_found (at, kind, path, digest, files, bytes, applies, frontmatter)
            VALUES (1, 'rule', 'x', 'x', 1, 1, '{}', 0)",
        [],
    )
    .unwrap();
    assert_eq!(told("SELECT max(id) FROM harness_found"), ["9"]);
    for table in [
        "claims",
        "project_requests",
        "session_messages",
        "settings",
        "worktree_log",
    ] {
        let column =
            format!("SELECT count(*) FROM pragma_table_info('{table}') WHERE name = 'metadata'");
        assert_eq!(told(&column), ["1"], "{table}");
    }
}
