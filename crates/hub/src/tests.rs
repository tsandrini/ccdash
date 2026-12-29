//! The guards of this crate's SQL, which runs on the hub's database: its
//! schema and records are the data layer's (`store::schema`).

use std::path::Path;

use crate::{
    db::guard::{ran, source},
    fsx::Scratch,
    store,
};

fn statements() -> Vec<source::Statement> {
    source::statements(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"))
}

#[test]
fn the_schema_takes_every_statement() {
    // `ccdash import` reads another hub's database beside its own
    let dir = Scratch::new("ccdash-schema-import");
    let other = dir.join("other.db");
    store::open_writer(&other).unwrap();
    let conn = store::memory();
    conn.execute("ATTACH DATABASE ?1 AS src", [other.to_string_lossy()])
        .unwrap();
    let wrong = source::refused(&conn, &statements());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_change_to_a_row_says_when() {
    let wrong = source::untouched(&store::memory(), &statements());
    assert!(wrong.is_empty(), "leave their updated_at: {wrong:?}");
}

/// Run by `scripts/test.sh` once every test has run.
#[test]
#[ignore = "reads what the other tests ran"]
fn every_statement_is_run_by_a_test() {
    ran::all(&statements());
}
