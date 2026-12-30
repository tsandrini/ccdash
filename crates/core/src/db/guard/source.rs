//! The SQL in a crate's source, and whether the schema takes it. A column
//! that is renamed or dropped shows every statement that names it, with
//! its file and line, before any test of theirs runs.

use std::{fs, path::Path};

use rusqlite::{Batch, Connection, fallible_iterator::FallibleIterator as _};

/// A string in the source that is SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    /// The file, from the crate's `src` on, and the line.
    pub at: String,
    /// The text with every run of white space as one space.
    pub sql: String,
    /// How the string is used.
    pub used: Used,
}

/// How a string of SQL is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Used {
    /// As it stands.
    Whole,
    /// As a constant: it stands, and what uses it may add to it.
    Named,
    /// In `format!`: `{…}` stands for what is put in.
    Filled,
    /// In `concat!`: more follows it.
    Start,
    /// What follows the table's name, as `record::select` takes it.
    Rest,
}

const VERBS: [&str; 6] = [
    "SELECT ", "INSERT ", "UPDATE ", "DELETE ", "WITH ", "REPLACE ",
];

const RESTS: [&str; 3] = ["WHERE ", "ORDER BY ", "LIMIT "];

/// Every string under `src` that starts as a statement does, or as what
/// follows a table's name in one, tests left out: files of tests, and what follows a test module in a file.
pub fn statements(src: &Path) -> Vec<Statement> {
    let mut found = Vec::new();
    let mut dirs = vec![src.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if path.is_dir() {
                dirs.push(path);
            } else if name.ends_with(".rs") && !name.ends_with("tests.rs") {
                let file = path.strip_prefix(src).unwrap_or(&path);
                let file = file.to_string_lossy().replace('\\', "/");
                let text = fs::read_to_string(&path).unwrap();
                found.extend(of(&text).into_iter().map(|(line, sql, used)| Statement {
                    at: format!("{file}:{line}"),
                    sql,
                    used,
                }));
            }
        }
    }
    found.sort_by(|a, b| a.at.cmp(&b.at));
    found
}

/// The statements in the text of one file, each with its line.
fn of(text: &str) -> Vec<(usize, String, Used)> {
    let code = &text[..tests_at(text)];
    strings(code)
        .into_iter()
        .filter_map(|(start, value)| {
            let sql = value.split_whitespace().collect::<Vec<_>>().join(" ");
            let starts = |words: &[&str]| words.iter().any(|word| sql.starts_with(word));
            if !starts(&VERBS) && !starts(&RESTS) {
                return None;
            }
            let before = code[..start].trim_end();
            let used = if starts(&RESTS) {
                Used::Rest
            } else if before.ends_with("format!(") {
                Used::Filled
            } else if before.ends_with("concat!(") {
                Used::Start
            } else if before.ends_with('=') {
                Used::Named
            } else {
                Used::Whole
            };
            let line = code[..start].matches('\n').count() + 1;
            Some((line, sql, used))
        })
        .collect()
}

/// Where the test module at the foot of the file begins, or its end.
fn tests_at(text: &str) -> usize {
    let mut from = 0;
    while let Some(at) = text[from..].find("#[cfg(test)]") {
        let at = from + at;
        let next = text[at + "#[cfg(test)]".len()..].trim_start();
        let line = next.lines().next().unwrap_or_default();
        if line.starts_with("mod ") && line.ends_with('{') {
            return at;
        }
        from = at + 1;
    }
    text.len()
}

/// The string literals of Rust code: where each starts, and its value.
fn strings(code: &str) -> Vec<(usize, String)> {
    let bytes = code.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let rest = &code[at..];
        if rest.starts_with("//") {
            at += rest.find('\n').unwrap_or(rest.len());
        } else if rest.starts_with("/*") {
            at += rest.find("*/").map_or(rest.len(), |end| end + 2);
        } else if let Some((value, len)) = raw(rest).filter(|_| !is_word(bytes, at)) {
            out.push((at, value));
            at += len;
        } else if bytes[at] == b'"' {
            let (value, len) = quoted(rest);
            out.push((at, value));
            at += len;
        } else if bytes[at] == b'\'' {
            at += character(rest);
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

/// Whether the byte before `at` belongs to a name, which then goes on here.
fn is_word(bytes: &[u8], at: usize) -> bool {
    at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_')
}

/// A raw string at the start of `rest`: its value and length.
fn raw(rest: &str) -> Option<(String, usize)> {
    let hashes = rest.strip_prefix('r')?;
    let n = hashes.bytes().take_while(|b| *b == b'#').count();
    let body = hashes[n..].strip_prefix('"')?;
    let end = body.find(&format!("\"{}", "#".repeat(n)))?;
    Some((body[..end].to_owned(), 1 + n + 1 + end + 1 + n))
}

/// The string `rest` starts with: its value and length. Of the escapes only
/// what SQL is written with is read.
fn quoted(rest: &str) -> (String, usize) {
    let mut value = String::new();
    let mut chars = rest.char_indices().skip(1).peekable();
    while let Some((at, c)) = chars.next() {
        match c {
            '"' => return (value, at + 1),
            '\\' => match chars.next() {
                Some((_, '\n')) => while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {},
                Some((_, 'n')) => value.push('\n'),
                Some((_, c)) => value.push(c),
                None => break,
            },
            c => value.push(c),
        }
    }
    (value, rest.len())
}

/// The length of the character literal, or of the `'` of a lifetime.
fn character(rest: &str) -> usize {
    let mut chars = rest.char_indices().skip(1);
    match (chars.next(), chars.next()) {
        (Some((_, '\\')), Some(_)) => chars
            .find(|(_, c)| *c == '\'')
            .map_or(rest.len(), |(at, _)| at + 1),
        (Some(_), Some((at, '\''))) => at + 1,
        _ => 1,
    }
}

/// What the schema of `conn` does not take of the statements that stand
/// whole in the source, a line each with SQLite's reason. Nothing is run.
pub fn refused<'a>(
    conn: &Connection,
    statements: impl IntoIterator<Item = &'a Statement>,
) -> Vec<String> {
    let mut wrong = Vec::new();
    let whole = [Used::Whole, Used::Named];
    for statement in statements.into_iter().filter(|s| whole.contains(&s.used)) {
        let mut batch = Batch::new(conn, &statement.sql);
        loop {
            match batch.next() {
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(e) => {
                    wrong.push(format!("{}: {e}", statement.at));
                    break;
                }
            }
        }
    }
    wrong
}

/// The statements in which SQLite would run a full-text search (FTS5) once
/// for every row it is asked about, by where they stand: `… MATCH ?1 AND
/// rowid IN (…)`, or a join that starts at the other table. A `+` before
/// the row's id (`+rowid IN (…)`) makes it one search.
pub fn repeated_searches<'a>(
    conn: &Connection,
    statements: impl IntoIterator<Item = &'a Statement>,
) -> Vec<String> {
    let whole = [Used::Whole, Used::Named];
    statements
        .into_iter()
        .filter(|s| whole.contains(&s.used) && s.sql.contains(" MATCH "))
        .filter(|statement| {
            let mut plan = conn
                .prepare(&format!("EXPLAIN QUERY PLAN {}", statement.sql))
                .unwrap();
            let mut rows = plan.raw_query();
            let mut repeated = false;
            while let Some(row) = rows.next().unwrap() {
                let step: String = row.get("detail").unwrap();
                // NOTE: what FTS5 is given, as `0:=M1`: `M` the search, `=` one row's id
                repeated |= step
                    .split_once(" VIRTUAL TABLE INDEX ")
                    .is_some_and(|(_, given)| given.contains('=') && given.contains('M'));
            }
            repeated
        })
        .map(|statement| statement.at.clone())
        .collect()
}

/// The statements that change a row and leave its `updated_at` as it was,
/// each as the table and where it stands: an `UPDATE`, or the `DO UPDATE`
/// of an `INSERT`, of a table of `conn` that has the column. One whose
/// table or changes are put in by `format!` is not seen.
pub fn untouched<'a>(
    conn: &Connection,
    statements: impl IntoIterator<Item = &'a Statement>,
) -> Vec<(String, String)> {
    let mut dated = conn
        .prepare("SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = 'updated_at')")
        .unwrap();
    statements
        .into_iter()
        .filter_map(|statement| {
            let (table, set) = changed(&statement.sql)?;
            let forgotten = !set.contains("updated_at =")
                && !set.starts_with('{')
                && dated.query_row([table], |r| r.get(0)).unwrap();
            forgotten.then(|| (table.to_owned(), statement.at.clone()))
        })
        .collect()
}

/// The table a statement changes rows of, and what it sets in them.
fn changed(sql: &str) -> Option<(&str, &str)> {
    let (table, set) = if let Some(rest) = sql.strip_prefix("UPDATE ") {
        rest.split_once(" SET ")?
    } else {
        let (into, set) = sql.split_once(" DO UPDATE SET ")?;
        (into.split_once("INTO ")?.1, set)
    };
    let end = set.find(" WHERE ").unwrap_or(set.len());
    Some((table.split([' ', '(']).next()?, &set[..end]))
}
