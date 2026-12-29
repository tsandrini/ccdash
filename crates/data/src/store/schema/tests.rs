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
        workspaces::{DirRecord, OwedRecord, TraceRecord, WorkspaceRecord},
    },
    messages::MessageRecord,
    store,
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
    of::<TraceRecord>(),
    of::<WorkspaceRecord>(),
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
    "settings",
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
    "worktree_log",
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
