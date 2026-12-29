//! Which of the source's SQL the tests run. With `CCDASH_SQL_LOG` every
//! connection writes what it runs into that directory, a file per process;
//! `just test` without a filter sets it, and when all tests have passed
//! each crate looks up its own statements there ([`all`]).

use std::{
    collections::HashSet,
    fs::{self, File},
    io::Write as _,
    path::PathBuf,
    sync::{Mutex, OnceLock},
};

use rusqlite::{
    Connection,
    trace::{TraceEvent, TraceEventCodes},
};

use super::source::{Statement, Used};

const END: &str = "\u{1}\n";

fn dir() -> Option<PathBuf> {
    std::env::var_os("CCDASH_SQL_LOG").map(PathBuf::from)
}

/// Writes down what `conn` runs from here on, each statement once.
pub(crate) fn watch(conn: &Connection) {
    if dir().is_some() {
        conn.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(note));
    }
}

fn note(event: TraceEvent<'_>) {
    static LOG: OnceLock<Mutex<(HashSet<String>, File)>> = OnceLock::new();
    let TraceEvent::Stmt(stmt, _) = event else {
        return;
    };
    let log = LOG.get_or_init(|| {
        let file = dir().unwrap().join(format!("{}.sql", std::process::id()));
        Mutex::new((HashSet::new(), File::create(file).unwrap()))
    });
    let mut log = log.lock().unwrap();
    let sql = stmt.sql();
    if !log.0.contains(&*sql) {
        // NOTE: one write, so a process that is killed leaves no half of a statement
        let _ = log.1.write_all(format!("{sql}{END}").as_bytes());
        log.0.insert(sql.into_owned());
    }
}

/// Every one of `statements` was run by some test. Nothing is said when the
/// tests were not asked to write down what they run.
///
/// # Panics
///
/// Some were not: the message lists them.
pub fn all(statements: &[Statement]) {
    let missing = missing(statements).unwrap_or_default();
    assert!(
        missing.is_empty(),
        "no test runs these {} statements; write one for each:\n{}",
        missing.len(),
        missing.join("\n")
    );
}

/// Those of `statements` that no test ran, a line each. None when the
/// tests were not asked to write down what they run.
fn missing(statements: &[Statement]) -> Option<Vec<String>> {
    let mut ran: Vec<String> = Vec::new();
    for entry in fs::read_dir(dir()?).unwrap() {
        let text = fs::read(entry.unwrap().path()).unwrap();
        ran.extend(String::from_utf8_lossy(&text).split(END).map(normal));
    }
    ran.sort_unstable();
    ran.dedup();
    let missing = statements
        .iter()
        .filter(|s| !each(s).all(|part| ran.iter().any(|sql| is(sql, part, s.used))))
        .map(|s| {
            let start: String = s.sql.chars().take(100).collect();
            format!("{}: {start}", s.at)
        })
        .collect();
    Some(missing)
}

fn normal(sql: &str) -> String {
    let words: Vec<&str> = sql.split_whitespace().collect();
    words.join(" ").trim_end_matches([';', ' ']).to_owned()
}

/// The statements of one string, which SQLite runs one by one.
fn each(statement: &Statement) -> impl Iterator<Item = &str> {
    statement
        .sql
        .split(';')
        .map(str::trim)
        .filter(|part| !part.is_empty())
}

/// Whether `ran` is the source's `sql`, with anything where it has `{…}`.
fn is(ran: &str, sql: &str, used: Used) -> bool {
    if used == Used::Whole {
        return ran == sql;
    }
    let parts = if matches!(used, Used::Filled | Used::Rest) {
        holes(sql)
    } else {
        vec![sql.to_owned()]
    };
    let mut rest = ran;
    for (n, part) in parts.iter().enumerate() {
        match rest.find(part.as_str()) {
            Some(0) => rest = &rest[part.len()..],
            Some(at) if n > 0 || used == Used::Rest => rest = &rest[at + part.len()..],
            _ => return false,
        }
    }
    matches!(used, Used::Start | Used::Named | Used::Rest)
        || rest.is_empty()
        || parts.last().is_some_and(String::is_empty)
}

/// The text between the `{…}` of a format string, `{{` and `}}` read as
/// the braces they stand for.
fn holes(sql: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = sql.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' if chars.peek() == Some(&c) => {
                chars.next();
                parts.last_mut().unwrap().push(c);
            }
            '{' => {
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                }
                parts.push(String::new());
            }
            c => parts.last_mut().unwrap().push(c),
        }
    }
    parts
}

#[cfg(test)]
mod tests;
