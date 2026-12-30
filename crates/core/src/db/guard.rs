//! What the tests hold a database's code to: the schema is written out as
//! it is ([`written`]), a file that landed stays as it landed
//! ([`landed`]), a record says of its table what the schema says
//! ([`record`]), a new table has the standard columns ([`standard`]), the
//! SQL in the source is SQL the schema takes
//! ([`source`]), and every statement of it is run by some test ([`ran`]).
//!
//! `just schema` writes the files anew (`CCDASH_UPDATE_SCHEMA`).

pub mod ran;
pub mod source;

use std::{collections::BTreeMap, fmt::Write as _, fs, path::Path};

use ring::digest::{SHA256, digest};
use rusqlite::Connection;

use super::{Column, Migration, Record};

const WRITTEN: &str = "\
    -- The schema as every migration leaves it. Written by `just schema`, never by hand:\n\
    -- a change is a new file in `migrations/` (docs/database.md).\n";

/// Whether the files are to be written instead of compared.
fn updating() -> bool {
    std::env::var_os("CCDASH_UPDATE_SCHEMA").is_some()
}

/// A CRLF checkout (`core.autocrlf`) holds the same file.
fn lf(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// The schema as SQL: every table and view by name, its indexes and
/// triggers under it, as SQLite keeps them. Run on an empty database it
/// makes the same one. In `\n`, whatever the files it was made from have.
pub fn schema(conn: &Connection) -> rusqlite::Result<String> {
    // NOTE: a full-text index keeps itself in tables of its own (`shadow`), AUTOINCREMENT its
    // numbers in `sqlite_sequence`: SQLite makes both by itself
    let mut stmt = conn.prepare(
        "SELECT sql FROM sqlite_master m
            WHERE sql IS NOT NULL AND name NOT LIKE 'sqlite_%' AND NOT EXISTS (SELECT 1 FROM pragma_table_list t
                WHERE t.name = m.name AND t.type = 'shadow')
            ORDER BY tbl_name, CASE type WHEN 'table' THEN 0 WHEN 'index' THEN 1 ELSE 2 END, name",
    )?;
    let mut out = String::new();
    for sql in stmt.query_map([], |r| r.get::<_, String>(0))? {
        let sql = sql?;
        let own = ["CREATE TABLE", "CREATE VIRTUAL TABLE", "CREATE VIEW"];
        if own.iter().any(|kind| sql.starts_with(kind)) {
            out.push('\n');
        }
        let _ = writeln!(out, "{sql};");
    }
    Ok(lf(&out))
}

/// `file` is the schema of `conn`, which every migration has run on.
///
/// # Panics
///
/// It is not, and says how it is written anew.
pub fn written(conn: &Connection, file: &Path) {
    let now = format!("{WRITTEN}{}", schema(conn).unwrap());
    if updating() {
        fs::write(file, &now).unwrap();
        return;
    }
    let kept = lf(&fs::read_to_string(file).unwrap_or_default());
    assert!(
        kept == now,
        "{} is not what the migrations make: run `just schema` and look at the difference",
        file.display()
    );
}

/// The files of `dir` are the migrations `all`, numbered without a number
/// twice, and none that is in `landed.txt` was changed since: a database
/// that ran it would never see the change.
///
/// # Panics
///
/// They are not; the message names the file and what to do.
pub fn landed(dir: &Path, all: &[Migration]) {
    let mut on_disk: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter_map(|name| name.strip_suffix(".sql").map(str::to_owned))
        .collect();
    on_disk.sort();
    let listed: Vec<&str> = all.iter().map(|m| m.file).collect();
    assert_eq!(
        on_disk,
        listed,
        "the files of {} and the list in the code, which is in their order",
        dir.display()
    );
    for pair in all.windows(2) {
        assert!(
            pair[0].number() < pair[1].number(),
            "{} and {} have the same number: another change landed first, so yours takes the next",
            pair[0].file,
            pair[1].file
        );
    }

    let file = dir.join("landed.txt");
    let text = fs::read_to_string(&file).unwrap_or_default();
    let mut kept: BTreeMap<&str, String> = text
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(name, digest)| (name, digest.to_owned()))
        .collect();
    for migration in all {
        let now = sha256(migration.sql);
        match kept.get(migration.file) {
            Some(then) => assert!(
                *then == now,
                "{} was changed after it landed: a database that ran it stays without the change. \
                Put it back and write a new file. (If it has not landed yet, take its line out of \
                {} and run `just schema`.)",
                migration.file,
                file.display()
            ),
            None if updating() => {
                kept.insert(migration.file, now);
            }
            None => panic!(
                "{} is not in {}: run `just schema`",
                migration.file,
                file.display()
            ),
        }
    }
    if updating() {
        let lines: String = kept.iter().map(|(f, d)| format!("{f} {d}\n")).collect();
        fs::write(&file, lines).unwrap();
    }
}

fn sha256(text: &str) -> String {
    let mut out = String::new();
    for byte in digest(&SHA256, lf(text).as_bytes()).as_ref() {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// What the record `T` says of its table that the schema does not: a
/// column it lacks or has not, another type, emptiness, key, or table an
/// id is of, or no `CHECK` of the same words. Empty when they agree.
pub fn record<T: Record>(conn: &Connection) -> Vec<String> {
    let table = T::TABLE;
    let kept: BTreeMap<String, (String, bool, bool)> = conn
        .prepare("SELECT name, type, \"notnull\", pk FROM pragma_table_info(?1)")
        .unwrap()
        .query_map([table], |r| {
            let key = r.get::<_, i64>(3)? > 0;
            // NOTE: a primary key is never empty here, though SQLite lets a text one be
            Ok((r.get(0)?, (r.get(1)?, !r.get::<_, bool>(2)? && !key, key)))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let refers: BTreeMap<String, String> = conn
        .prepare("SELECT \"from\", \"table\" FROM pragma_foreign_key_list(?1)")
        .unwrap()
        .query_map([table], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();

    let mut wrong = Vec::new();
    if kept.is_empty() {
        return vec![format!("{table}: no such table")];
    }
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = ?1",
            [table],
            |r| r.get(0),
        )
        .unwrap();
    // NOTE: a long list is broken into lines
    let sql = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    for Column {
        name,
        kind,
        nullable,
        table: of,
        words,
    } in T::COLUMNS
    {
        let Some((kept_kind, kept_nullable, key)) = kept.get(*name) else {
            wrong.push(format!("{table}.{name}: no such column"));
            continue;
        };
        if kept_kind != kind {
            wrong.push(format!(
                "{table}.{name}: {kind} in the record, {kept_kind} in the table"
            ));
        }
        if kept_nullable != nullable {
            let (record, column) = if *nullable {
                ("may be empty in the record", "never in the table")
            } else {
                ("is never empty in the record", "may be in the table")
            };
            wrong.push(format!("{table}.{name}: {record}, {column}"));
        }
        match (of, refers.get(*name)) {
            (Some(of), None) if *of == table && *key => {}
            (Some(of), Some(to)) if of == to => {}
            (None, None) => {}
            (of, to) => wrong.push(format!(
                "{table}.{name}: an id of {} in the record, of {} in the table's foreign keys",
                of.unwrap_or("nothing"),
                to.map_or("nothing", String::as_str)
            )),
        }
        let mut words = words.to_vec();
        words.sort_unstable();
        match checked(&sql, name) {
            _ if words.is_empty() => {}
            Some(checked) if checked == words => {}
            checked => wrong.push(format!(
                "{table}.{name}: one of {words:?} in the record, {} in the table's CHECK",
                checked.map_or("nothing".into(), |checked| format!("of {checked:?}"))
            )),
        }
    }
    for name in kept.keys() {
        if !T::COLUMNS.iter().any(|c| c.name == name) {
            wrong.push(format!("{table}.{name}: not in the record"));
        }
    }
    let mut key: Vec<&str> = kept
        .iter()
        .filter(|(_, (_, _, key))| *key)
        .map(|(name, _)| name.as_str())
        .collect();
    let mut said = T::KEY.to_vec();
    key.sort_unstable();
    said.sort_unstable();
    if key != said {
        wrong.push(format!(
            "{table}: the key is {said:?} in the record, {key:?} in the table"
        ));
    }
    wrong
}

/// The words the `CHECK (<column> IN (…))` of a table's `sql` lets in,
/// sorted; none when it has no such one.
fn checked<'a>(sql: &'a str, column: &str) -> Option<Vec<&'a str>> {
    let (_, rest) = sql.split_once(&format!("CHECK ({column} IN ("))?;
    let (list, _) = rest.split_once(')')?;
    let mut words: Vec<&str> = list.split('\'').skip(1).step_by(2).collect();
    words.sort_unstable();
    Some(words)
}

/// What the table lacks of what every new one has (docs/database.md §4):
/// it is `STRICT`, its key is `id`, and it says when: `created_at` and
/// `updated_at` for a thing that is made and edited, `at` for one that
/// happened. A column that refers to another table is called after it
/// (`…_id`), but for a key that is the other's as well. Empty when it has
/// them.
pub fn standard(conn: &Connection, table: &str) -> Vec<&'static str> {
    let has = |sql: &str| -> bool { conn.query_row(sql, [table], |r| r.get(0)).unwrap() };
    let column = |name: &str| {
        has(&format!(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = '{name}')"
        ))
    };
    let mut lacks = Vec::new();
    if !has("SELECT coalesce(max(strict), 0) FROM pragma_table_list WHERE name = ?1") {
        lacks.push("STRICT");
    }
    if !has(
        "SELECT coalesce(group_concat(name), '') = 'id' FROM pragma_table_info(?1) WHERE pk > 0",
    ) {
        lacks.push("id as its key");
    }
    if !column("at") {
        for name in ["created_at", "updated_at"] {
            if !column(name) {
                lacks.push(name);
            }
        }
    }
    if has(r#"SELECT EXISTS (SELECT 1 FROM pragma_foreign_key_list(?1)
            WHERE "from" <> 'id' AND "from" NOT LIKE '%\_id' ESCAPE '\')"#)
    {
        lacks.push("_id at the end of a reference's name");
    }
    lacks
}

/// The tables of `conn`, without SQLite's own and a full-text index's.
pub fn tables(conn: &Connection) -> Vec<String> {
    conn.prepare(
        "SELECT name FROM pragma_table_list
            WHERE schema = 'main' AND type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
    )
    .unwrap()
    .query_map([], |r| r.get(0))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

#[cfg(test)]
mod tests;
