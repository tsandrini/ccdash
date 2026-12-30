use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;
use crate::fsx::Scratch;

/// What `run` panics with; empty when it does not.
fn says(run: impl FnOnce()) -> String {
    let Err(panic) = catch_unwind(AssertUnwindSafe(run)) else {
        return String::new();
    };
    panic
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_else(|| "a panic without a text".into())
}

#[test]
fn a_file_that_landed_and_was_edited_is_found() {
    let dir = Scratch::new("ccdash-guard-landed");
    let one = Migration {
        file: "0001-baseline",
        sql: "CREATE TABLE a (b);",
    };
    let two = Migration {
        file: "0002-more",
        sql: "CREATE TABLE c (d);",
    };
    for m in [one, two] {
        fs::write(dir.join(format!("{}.sql", m.file)), m.sql).unwrap();
    }
    fs::write(
        dir.join("landed.txt"),
        format!("{} {}\n", one.file, sha256(one.sql)),
    )
    .unwrap();
    assert!(says(|| landed(&dir, &[one, two])).contains("0002-more is not in"));
    assert!(says(|| landed(&dir, &[one])).contains("0002-more"));
    let line = format!("{} {}\n", two.file, sha256(two.sql));
    let both = fs::read_to_string(dir.join("landed.txt")).unwrap() + &line;
    fs::write(dir.join("landed.txt"), both).unwrap();
    assert_eq!(says(|| landed(&dir, &[one, two])), "");

    let edited = Migration {
        sql: "CREATE TABLE a (b, e);",
        ..one
    };
    assert!(says(|| landed(&dir, &[edited, two])).contains("0001-baseline was changed after"));

    fs::write(dir.join("0002-other.sql"), "").unwrap();
    let other = Migration {
        file: "0002-other",
        sql: "",
    };
    assert!(says(|| landed(&dir, &[one, two, other])).contains("have the same number"));
}

#[test]
fn a_checkout_with_crlf_line_ends_holds_the_same_files() {
    let dir = Scratch::new("ccdash-guard-crlf");
    let unix = Migration {
        file: "0001-baseline",
        sql: "CREATE TABLE a (\n    b\n);\n",
    };
    let windows = Migration {
        sql: "CREATE TABLE a (\r\n    b\r\n);\r\n",
        ..unix
    };
    fs::write(dir.join("0001-baseline.sql"), windows.sql).unwrap();
    let line = format!("{} {}\r\n", unix.file, sha256(unix.sql));
    fs::write(dir.join("landed.txt"), line).unwrap();
    assert_eq!(says(|| landed(&dir, &[windows])), "");

    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(windows.sql).unwrap();
    let file = dir.join("schema.sql");
    assert!(says(|| written(&conn, &file)).contains("just schema"));
    let text = format!("{WRITTEN}\nCREATE TABLE a (\n    b\n);\n").replace('\n', "\r\n");
    fs::write(&file, text).unwrap();
    assert_eq!(says(|| written(&conn, &file)), "");
}

#[test]
fn the_sql_in_a_source_is_found_with_how_it_is_used() {
    let dir = Scratch::new("ccdash-guard-source");
    let code = r##"
        // "SELECT in a comment"
        fn f<'a>(q: char) -> &'a str {
            if q == '"' { return "no SQL"; }
            run("SELECT a, \"b\"
                FROM t WHERE c = '}'");
            run(&format!("UPDATE t SET {names} WHERE a = '{{}}'"));
            run(concat!("INSERT INTO t ", more!(), " VALUES (1)"));
            run(r#"DELETE FROM t WHERE a = "x""#);
            "SELECT is only a word here?"
        }
        const ROW: &str = "SELECT a FROM t";
        fn g() { select::<T>(conn, "WHERE a = ?1", [1]); }
        GATE
        mod tests {
            const T: &str = "SELECT nothing FROM nowhere";
        }
    "##
    // NOTE: not as it stands: the guard of where tests stand would take it for one
    .replace("GATE", "#[cfg(test)]");
    fs::write(dir.join("a.rs"), &code).unwrap();
    fs::write(dir.join("some_tests.rs"), &code).unwrap();
    let found = source::statements(&dir);
    let at = |n: usize| (found[n].at.as_str(), found[n].sql.as_str(), found[n].used);
    assert_eq!(found.len(), 7, "{found:#?}");
    use source::Used::{Filled, Named, Rest, Start, Whole};
    let mut all: Vec<_> = (0..7).map(at).collect();
    all.sort_by_key(|(at, ..)| at.trim_start_matches("a.rs:").parse::<usize>().unwrap());
    assert_eq!(
        all,
        [
            ("a.rs:5", "SELECT a, \"b\" FROM t WHERE c = '}'", Whole),
            ("a.rs:7", "UPDATE t SET {names} WHERE a = '{{}}'", Filled),
            ("a.rs:8", "INSERT INTO t", Start),
            ("a.rs:9", "DELETE FROM t WHERE a = \"x\"", Whole),
            ("a.rs:10", "SELECT is only a word here?", Whole),
            ("a.rs:12", "SELECT a FROM t", Named),
            ("a.rs:13", "WHERE a = ?1", Rest),
        ]
    );
}

#[test]
fn sql_the_schema_does_not_take_is_named_with_its_line() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE t (a, b)").unwrap();
    let whole = |sql: &str| source::Statement {
        at: format!("x.rs:{}", sql.len()),
        sql: sql.into(),
        used: source::Used::Whole,
    };
    let wrong = source::refused(
        &conn,
        &[
            whole("SELECT a FROM t WHERE b = ?1"),
            whole("SELECT c FROM t"),
            whole("DELETE FROM t; UPDATE u SET a = 1"),
        ],
    );
    assert_eq!(wrong.len(), 2, "{wrong:?}");
    assert!(wrong[0].contains("x.rs:15") && wrong[0].contains("no such column: c"));
    assert!(wrong[1].contains("no such table: u"));
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM t", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "nothing was run");
}

#[test]
fn a_search_that_runs_for_every_row_is_found() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE VIRTUAL TABLE f USING fts5 (body); CREATE TABLE t (id INTEGER PRIMARY KEY, a);",
    )
    .unwrap();
    let repeated = |sql: &str| {
        let statement = source::Statement {
            at: "x.rs:1".into(),
            sql: sql.into(),
            used: source::Used::Whole,
        };
        !source::repeated_searches(&conn, [&statement]).is_empty()
    };
    let ids = "rowid IN (SELECT value FROM json_each(?2))";
    assert!(repeated(&format!(
        "SELECT rowid FROM f WHERE f MATCH ?1 AND {ids}"
    )));
    assert!(!repeated(&format!(
        "SELECT rowid FROM f WHERE f MATCH ?1 AND +{ids}"
    )));
    assert!(repeated(
        "SELECT a FROM t CROSS JOIN f ON f.rowid = t.id WHERE f MATCH ?1"
    ));
    assert!(!repeated(
        "SELECT a FROM f JOIN t ON t.id = f.rowid WHERE f MATCH ?1 ORDER BY bm25(f)"
    ));
}

#[test]
fn a_table_without_the_standard_columns_says_what_it_lacks() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE made (id INTEGER PRIMARY KEY, created_at INTEGER, updated_at INTEGER) STRICT;
        CREATE TABLE happened (id TEXT PRIMARY KEY NOT NULL, at INTEGER) STRICT;
        CREATE TABLE loose (name TEXT PRIMARY KEY, created_at INTEGER);
        CREATE TABLE pair (id INTEGER, other INTEGER, at INTEGER, PRIMARY KEY (id, other)) STRICT;
        CREATE TABLE more (id INTEGER PRIMARY KEY REFERENCES made (id), made_id INTEGER REFERENCES made (id),
            at INTEGER) STRICT;
        CREATE TABLE named (id INTEGER PRIMARY KEY, made INTEGER REFERENCES made (id), at INTEGER) STRICT;",
    )
    .unwrap();
    let lacks = |table: &str| standard(&conn, table);
    assert!(lacks("made").is_empty() && lacks("happened").is_empty());
    assert_eq!(lacks("loose"), ["STRICT", "id as its key", "updated_at"]);
    assert_eq!(lacks("pair"), ["id as its key"]);
    assert!(lacks("more").is_empty());
    assert_eq!(lacks("named"), ["_id at the end of a reference's name"]);
}

#[test]
fn a_change_that_leaves_the_time_of_its_row_is_found() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE a (b, updated_at); CREATE TABLE plain (b);")
        .unwrap();
    let untouched = |sql: &str| {
        let statement = source::Statement {
            at: "x.rs:1".into(),
            sql: sql.into(),
            used: source::Used::Whole,
        };
        !source::untouched(&conn, [&statement]).is_empty()
    };
    assert!(untouched("UPDATE a SET b = 1 WHERE updated_at = 2"));
    assert!(untouched(
        "INSERT INTO a (b, updated_at) VALUES (1, 2) ON CONFLICT (b) DO UPDATE SET b = excluded.b"
    ));
    assert!(!untouched("UPDATE a SET b = 1, updated_at = 2"));
    assert!(!untouched(
        "INSERT INTO a(b, updated_at) VALUES (1, 2) ON CONFLICT (b) DO UPDATE SET updated_at = 3"
    ));
    assert!(!untouched("INSERT INTO a (b) VALUES (1)"));
    assert!(!untouched("UPDATE plain SET b = 1"));
    // what `format!` puts in is not known here
    assert!(!untouched("UPDATE a SET {set} WHERE b = 1"));
    assert!(!untouched("UPDATE {table} SET b = 1"));
}
