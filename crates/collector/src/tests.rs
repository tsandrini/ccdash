//! The guards of a machine's two databases: their migrations and the SQL
//! that runs on them.

use std::path::Path;

use rusqlite::Connection;

use crate::{
    db::{
        self, Migration,
        guard::{self, ran, source},
    },
    sync, workspace,
};

const DATABASES: [(&str, &[Migration]); 2] = [
    ("sync", sync::collector::MIGRATIONS),
    ("workspace", workspace::collector::MIGRATIONS),
];

fn at(path: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn made(migrations: &[Migration]) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    db::migrations::run(&conn, migrations).unwrap();
    conn
}

#[test]
fn a_migration_that_landed_stays_as_it_is() {
    for (name, migrations) in DATABASES {
        guard::landed(&at("migrations").join(name), migrations);
        guard::written(&made(migrations), &at(&format!("migrations/{name}.sql")));
    }
}

#[test]
fn the_schemas_take_every_statement() {
    let statements = source::statements(&at("src"));
    let mut seen = 0;
    for (name, migrations) in DATABASES {
        let own = statements.iter().filter(|s| s.at.starts_with(name));
        let wrong = source::refused(&made(migrations), own.clone());
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        seen += own.count();
    }
    assert_eq!(seen, statements.len(), "SQL for a third database");
}

/// Run by `scripts/test.sh` once every test has run.
#[test]
#[ignore = "reads what the other tests ran"]
fn every_statement_is_run_by_a_test() {
    ran::all(&source::statements(&at("src")));
}
