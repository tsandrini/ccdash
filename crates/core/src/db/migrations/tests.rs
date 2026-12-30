use super::*;
use crate::fsx::Scratch;

const ONE: Migration = Migration {
    file: "0001-baseline",
    sql: "CREATE TABLE IF NOT EXISTS boxes (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS things (
            id INTEGER PRIMARY KEY,
            box_id INTEGER NOT NULL REFERENCES boxes (id) ON DELETE CASCADE
        );",
};
const FILL: Migration = Migration {
    file: "0003-boxes-with-a-size",
    sql:
        "CREATE TABLE boxes_new (id INTEGER PRIMARY KEY, name TEXT NOT NULL, size INTEGER NOT NULL);
        INSERT INTO boxes_new SELECT id, name, 1 FROM boxes;
        DROP TABLE boxes;
        ALTER TABLE boxes_new RENAME TO boxes;",
};

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn open(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    conn
}

fn with_things(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO boxes (id, name) VALUES (1, 'red'), (2, 'blue');
        INSERT INTO things (box_id) VALUES (1), (1), (2);",
    )
    .unwrap();
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| !n.ends_with("-wal") && !n.ends_with("-shm"))
        .collect();
    names.sort();
    names
}

#[test]
fn an_empty_database_is_made_at_once_and_no_other() {
    let conn = Connection::open_in_memory().unwrap();
    let schema = "CREATE TABLE boxes (id INTEGER PRIMARY KEY, name TEXT NOT NULL, size INTEGER);";
    let broken = format!("{schema}\nCREATE TABLE boxes (id);");
    let error = create(&conn, &broken, &[ONE, FILL])
        .unwrap_err()
        .to_string();
    assert!(error.starts_with("line 2: "), "{error}");
    assert!(is_empty(&conn).unwrap(), "nothing is half made");

    assert!(create(&conn, schema, &[ONE, FILL]).unwrap());
    assert_eq!(version(&conn).unwrap(), 3);
    assert_eq!(
        run(&conn, &[ONE, FILL]).unwrap(),
        0,
        "nothing is left to run"
    );
    assert!(!create(&conn, schema, &[ONE, FILL]).unwrap());
}

#[test]
fn a_new_database_runs_all_and_an_old_one_what_it_has_not() {
    let new = Connection::open_in_memory().unwrap();
    assert!(is_empty(&new).unwrap());
    assert_eq!(run(&new, &[ONE, FILL]).unwrap(), 2);
    assert_eq!(version(&new).unwrap(), 3);
    assert_eq!(run(&new, &[ONE, FILL]).unwrap(), 0);

    // tables from before there were files: the baseline takes them as they are
    let old = Connection::open_in_memory().unwrap();
    old.execute_batch(ONE.sql).unwrap();
    with_things(&old);
    assert_eq!(run(&old, &[ONE, FILL]).unwrap(), 2);
    assert_eq!((count(&old, "boxes"), version(&old).unwrap()), (2, 3));
}

#[test]
fn rebuilding_a_table_keeps_what_refers_to_it() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    run(&conn, &[ONE]).unwrap();
    with_things(&conn);
    run(&conn, &[ONE, FILL]).unwrap();
    assert_eq!(count(&conn, "things"), 3);
    // and what refers is enforced again
    conn.execute("DELETE FROM boxes WHERE id = 1", []).unwrap();
    assert_eq!(count(&conn, "things"), 1);
}

#[test]
fn a_migration_that_fails_changes_nothing() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    run(&conn, &[ONE]).unwrap();
    with_things(&conn);
    for (sql, says) in [
        ("DELETE FROM things; UPDATE nowhere SET a = 1;", "nowhere"),
        (
            "DELETE FROM boxes WHERE id = 1;",
            "2 rows refer to nothing, the first one of things to boxes",
        ),
    ] {
        let bad = Migration {
            file: "0002-bad",
            sql,
        };
        let error = format!("{:#}", run(&conn, &[ONE, bad, FILL]).unwrap_err());
        assert!(
            error.contains("0002-bad") && error.contains(says),
            "{error}"
        );
        assert_eq!((count(&conn, "things"), version(&conn).unwrap()), (3, 1));
        assert!(conn.is_autocommit(), "no transaction stays open");
        let enforced: bool = conn
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap();
        assert!(enforced);
    }
}

#[test]
fn a_database_in_use_is_copied_before_it_changes() {
    let dir = Scratch::new("ccdash-migrations-copy");
    let path = dir.join("t.db");
    let conn = open(&path);
    // new, and from before the files: nothing to go back to
    bring_up(&conn, &path, &[ONE], |_| Ok(())).unwrap();
    assert_eq!(names(&dir), ["t.db"]);
    with_things(&conn);

    std::fs::write(dir.join("t.v0.db"), "an earlier copy").unwrap();
    std::fs::write(dir.join("t.vacation.db"), "somebody's").unwrap();
    bring_up(&conn, &path, &[ONE, FILL], |_| Ok(())).unwrap();
    assert_eq!(names(&dir), ["t.db", "t.v1.db", "t.vacation.db"]);
    let copy = open(&dir.join("t.v1.db"));
    assert_eq!((count(&copy, "things"), version(&copy).unwrap()), (3, 1));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join("t.v1.db"))
            .unwrap()
            .permissions();
        assert_eq!(mode.mode() & 0o777, 0o600);
    }

    // up to date: no other copy
    drop(copy);
    std::fs::remove_file(dir.join("t.v1.db")).unwrap();
    bring_up(&conn, &path, &[ONE, FILL], |_| Ok(())).unwrap();
    assert_eq!(names(&dir), ["t.db", "t.vacation.db"]);
}

#[test]
fn a_migration_that_fails_at_every_start_makes_one_copy() {
    let dir = Scratch::new("ccdash-migrations-again");
    let path = dir.join("t.db");
    let copy = dir.join("t.v1.db");
    let bad = Migration {
        file: "0002-bad",
        sql: "UPDATE nothing SET a = 1",
    };
    let start = || {
        let conn = open(&path);
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        bring_up(&conn, &path, &[ONE, bad], |_| Ok(()))
    };
    let conn = open(&path);
    bring_up(&conn, &path, &[ONE], |_| Ok(())).unwrap();
    with_things(&conn);
    drop(conn);
    let made = || std::fs::metadata(&copy).unwrap().modified().unwrap();
    start().unwrap_err();
    let first = made();
    start().unwrap_err();
    assert_eq!(made(), first, "the copy is the database as it is");

    let conn = open(&path);
    conn.execute("DELETE FROM things", []).unwrap();
    drop(conn);
    start().unwrap_err();
    assert!(made() > first);
    assert_eq!(count(&open(&copy), "things"), 0);
}

#[test]
fn a_database_says_how_far_it_came_before_a_file_failed() {
    let dir = Scratch::new("ccdash-migrations-half");
    let path = dir.join("t.db");
    let conn = open(&path);
    bring_up(&conn, &path, &[ONE], |_| Ok(())).unwrap();
    with_things(&conn);
    let bad = Migration {
        file: "0004-bad",
        sql: "CREATE TABLE half (id INTEGER PRIMARY KEY); UPDATE nothing SET a = 1",
    };
    let failed = || {
        let error = bring_up(&conn, &path, &[ONE, FILL, bad], |_| Ok(())).unwrap_err();
        format!("{error:#}")
    };
    let first = failed();
    assert!(
        first.contains("is at version 3 now, it was at 1;") && first.contains("t.v1.db"),
        "{first}"
    );
    assert_eq!(count(&conn, "sqlite_master WHERE name = 'half'"), 0);
    // the next start begins where the last one ended, and leaves the first copy
    let next = failed();
    assert!(next.contains("is as it was;"), "{next}");
    assert_eq!(names(&dir), ["t.db", "t.v1.db", "t.v3.db"]);
}

#[test]
fn without_its_copy_a_database_is_not_changed() {
    let dir = Scratch::new("ccdash-migrations-no-copy");
    let path = dir.join("t.db");
    let conn = open(&path);
    bring_up(&conn, &path, &[ONE], |_| Ok(())).unwrap();
    // a directory where the copy goes
    std::fs::create_dir_all(dir.join("t.v1.db/in-the-way")).unwrap();
    let error = bring_up(&conn, &path, &[ONE, FILL], |_| Ok(())).unwrap_err();
    assert!(
        format!("{error:#}").contains("before it is changed"),
        "{error:#}"
    );
    assert_eq!(version(&conn).unwrap(), 1);
    assert_eq!(names(&dir), ["t.db", "t.v1.db"], "no partial copy stays");
}

#[test]
fn a_database_a_newer_ccdash_changed_is_refused() {
    let dir = Scratch::new("ccdash-migrations-newer");
    let path = dir.join("t.db");
    let conn = open(&path);
    bring_up(&conn, &path, &[ONE, FILL], |_| Ok(())).unwrap();
    let error = bring_up(&conn, &path, &[ONE], |_| panic!("nothing runs")).unwrap_err();
    let error = format!("{error:#}");
    assert!(
        error.contains("at version 3") && error.contains("up to 1"),
        "{error}"
    );
}

#[test]
fn two_processes_opening_at_once_run_each_file_once() {
    let dir = Scratch::new("ccdash-migrations-both");
    let path = dir.join("t.db");
    let once = Migration {
        file: "0002-once",
        sql: "CREATE TABLE once (id INTEGER PRIMARY KEY);",
    };
    let first = open(&path);
    first.pragma_update(None, "journal_mode", "WAL").unwrap();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                let conn = open(&path);
                conn.busy_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                run(&conn, &[ONE, once]).unwrap();
            });
        }
    });
    assert_eq!(version(&first).unwrap(), 2);
}

#[test]
fn a_file_that_does_not_run_is_told_by_its_line() {
    let conn = Connection::open_in_memory().unwrap();
    let broken = Migration {
        file: "0002-broken",
        sql: "-- a file\nCREATE TABLE b (x);\n\nCREATE TABLE c (\n    x,\n    CHEESE y z)(;\nSELECT 1;\n",
    };
    run(&conn, &[ONE]).unwrap();
    let e = format!("{:#}", run(&conn, &[ONE, broken]).unwrap_err());
    assert!(e.starts_with("migration 0002-broken: line 6: "), "{e}");
    assert!(!e.contains("SELECT"), "{e}");
}
