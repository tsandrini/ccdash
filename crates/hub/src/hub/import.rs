//! `ccdash import`: `db` copies the history of a single-host ccdash
//! database (what the daemon kept before the hub) into the hub's store,
//! rows keeping their `host`; `memory` and `plan` turn markdown files into
//! notes for the hub (sent through the local collector). All of it is
//! safe to rerun.

use std::{collections::HashMap, path::Path};

use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use serde_json::{Value, json};
use tracing::warn;

use crate::{
    hub::backup::rehearse,
    knowledge::{self, LinkKind, NoteKind, Status, Upsert},
    markdown::frontmatter,
    store,
    util::{now_ms, truncate},
};

/// The tables of a session's numbers, with their columns beside `at` and
/// the ids: a row that is there already is skipped.
const NUMBERS: &[(&str, &[&str])] = &[
    (
        "samples",
        &[
            "model",
            "context_pct",
            "cost_usd",
            "lines_added",
            "lines_removed",
        ],
    ),
    ("proc_samples", &["cpu_pct", "mem_bytes", "procs"]),
    (
        "api_requests",
        &[
            "model",
            "source",
            "ok",
            "status",
            "ms",
            "ttft_ms",
            "input_tokens",
            "output_tokens",
            "cache_read_tokens",
            "cache_write_tokens",
            "cost_usd",
        ],
    ),
    (
        "metrics",
        &["kind", "value", "tool", "decision", "source", "language"],
    ),
];

/// The id here of the machine a row of the source names.
const MACHINE: &str = "(SELECT m.id FROM main.machines m JOIN src.machines o ON o.name = m.name
    WHERE o.id = r.machine_id)";

/// Imports `source`, of whatever version, into the hub database at `dest`;
/// returns the rows added per table.
pub fn import(source: &Path, dest: &Path) -> Result<Vec<(String, usize)>> {
    if !source.is_file() {
        bail!("{} is not a file", source.display());
    }
    // NOTE: a copy made by another user is often 0600; SQLite only says "error code 14"
    std::fs::File::open(source)
        .with_context(|| format!("{} is not readable by this user", source.display()))?;
    let mut conn = store::open_writer(dest)?;
    // read from a copy that has this version's tables
    let beside = dest.with_extension(format!("import-{}", std::process::id()));
    std::fs::create_dir(&beside).with_context(|| format!("making {}", beside.display()))?;
    let copy = beside.join("source.db");
    let added = rehearse(source, &copy).and_then(|_| add(&mut conn, &copy));
    if let Err(e) = std::fs::remove_dir_all(&beside) {
        warn!("{}, a copy of the source, stays: {e}", beside.display());
    }
    added
}

/// Adds what `source` has and `conn` lacks; both have this version's
/// tables.
fn add(conn: &mut Connection, source: &Path) -> Result<Vec<(String, usize)>> {
    conn.execute(
        "ATTACH DATABASE ?1 AS src",
        [source.to_string_lossy().as_ref()],
    )
    .with_context(|| format!("attaching {}", source.display()))?;
    let tx = conn.transaction()?;
    let mut added = Vec::new();
    add_machines(&tx)?;
    let sessions = tx.execute(
        "INSERT INTO sessions (uuid, machine_id, cwd, name, title, kind, started_at, ended_at,
                created_at, updated_at)
            SELECT s.uuid, (SELECT m.id FROM main.machines m WHERE m.name = s.host), s.cwd, s.name,
                    s.title, s.kind, s.started_at, s.ended_at, ?1, ?1
                FROM src.sessions_named s WHERE true
            ON CONFLICT (uuid) DO UPDATE SET machine_id = excluded.machine_id, cwd = excluded.cwd,
                    name = excluded.name, title = excluded.title, kind = excluded.kind,
                    started_at = excluded.started_at, ended_at = excluded.ended_at,
                    updated_at = excluded.updated_at
                WHERE started_at IS NULL",
        [now_ms()],
    )?;
    added.push(("sessions".to_owned(), sessions));
    hold_sessions(&tx)?;
    added.push(("events".to_owned(), add_events(&tx)?));
    for (table, columns) in NUMBERS {
        added.push(((*table).to_owned(), add_numbers(&tx, table, columns)?));
    }
    added.push(("limit_readings".to_owned(), add_readings(&tx)?));
    tx.commit()?;
    conn.execute_batch("DETACH DATABASE src")?;
    Ok(added)
}

/// Whether a row of the source, `o`, is named in the column `column` of any
/// table there.
fn named_in(column: &str) -> String {
    let mut tables: Vec<&str> = NUMBERS.iter().map(|(table, _)| *table).collect();
    tables.push("events");
    if column == "machine_id" {
        tables.extend(["sessions", "limit_readings"]);
    }
    tables
        .iter()
        .map(|table| format!("EXISTS (SELECT 1 FROM src.{table} r WHERE r.{column} = o.id)"))
        .collect::<Vec<_>>()
        .join(" OR ")
}

/// Holds the machines the source's rows name and nobody here knows.
fn add_machines(conn: &Connection) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT INTO machines (name, created_at, updated_at, removed_at)
                SELECT name, created_at, ?1, ?1 FROM src.machines o
                    WHERE ({}) AND name NOT IN (SELECT name FROM main.machines)",
            named_in("machine_id")
        ),
        [now_ms()],
    )?;
    Ok(())
}

/// Holds the sessions that only an event or a number of the source names.
fn hold_sessions(conn: &Connection) -> Result<()> {
    conn.execute(
        &format!(
            "INSERT INTO sessions (uuid, created_at, updated_at)
                SELECT uuid, ?1, ?1 FROM src.sessions o WHERE {}
                ON CONFLICT (uuid) DO NOTHING",
            named_in("session_id")
        ),
        [now_ms()],
    )?;
    Ok(())
}

/// Adds the rows of `table`, which are told by when they were taken, of
/// which session, and their `columns`.
fn add_numbers(conn: &Connection, table: &str, columns: &[&str]) -> Result<usize> {
    let names = columns.join(", ");
    let theirs: Vec<String> = columns.iter().map(|c| format!("r.{c}")).collect();
    let same: Vec<String> = columns.iter().map(|c| format!("t.{c} IS r.{c}")).collect();
    Ok(conn.execute(
        &format!(
            "INSERT INTO {table} (at, session_id, machine_id, {names})
                SELECT r.at, s.id, {MACHINE}, {}
                    FROM src.{table} r JOIN src.sessions o ON o.id = r.session_id
                        JOIN main.sessions s ON s.uuid = o.uuid
                    WHERE NOT EXISTS (SELECT 1 FROM main.{table} t
                        WHERE t.session_id = s.id AND t.at = r.at AND {})
                    ORDER BY r.id",
            theirs.join(", "),
            same.join(" AND ")
        ),
        [],
    )?)
}

/// Adds the readings of the account's limits.
fn add_readings(conn: &Connection) -> Result<usize> {
    Ok(conn.execute(
        &format!(
            "INSERT INTO limit_readings (at, machine_id, key, used_pct, resets_at)
                SELECT r.at, {MACHINE}, r.key, r.used_pct, r.resets_at FROM src.limit_readings r
                    WHERE NOT EXISTS (SELECT 1 FROM main.limit_readings t
                        WHERE t.at = r.at AND t.key = r.key AND t.used_pct = r.used_pct
                            AND t.resets_at IS r.resets_at)
                    ORDER BY r.id"
        ),
        [],
    )?)
}

/// Adds the events; the texts under the ids their events get here.
fn add_events(conn: &Connection) -> Result<usize> {
    let before: i64 = conn.query_row("SELECT coalesce(max(id), 0) FROM main.events", [], |r| {
        r.get(0)
    })?;
    let added = conn.execute(
        &format!(
            "INSERT INTO events (id, at, session_id, machine_id, kind, agent, tool, ok, ms, state,
                    summary, data)
                SELECT ?1 + r.id, r.at, s.id, {MACHINE}, r.kind, r.agent, r.tool, r.ok, r.ms,
                        r.state, r.summary, r.data
                    FROM src.events r JOIN src.sessions o ON o.id = r.session_id
                        JOIN main.sessions s ON s.uuid = o.uuid
                    WHERE NOT EXISTS (SELECT 1 FROM main.events t
                        WHERE t.session_id = s.id AND t.at = r.at AND t.kind = r.kind
                            AND t.agent IS r.agent AND t.tool IS r.tool AND t.ok IS r.ok
                            AND t.ms IS r.ms AND t.state IS r.state AND t.summary IS r.summary
                            AND t.data = r.data)"
        ),
        [before],
    )?;
    conn.execute(
        "INSERT INTO event_texts (id, at, text, description, command, output)
            SELECT ?1 + t.id, t.at, t.text, t.description, t.command, t.output
                FROM src.event_texts t
                WHERE ?1 + t.id IN (SELECT id FROM main.events WHERE id > ?1)",
        [before],
    )?;
    Ok(added)
}

#[cfg(test)]
mod tests {
    use ccdash_data::hub::machines;
    use rusqlite::params;

    use super::*;
    use crate::{events, limit_readings, model::Limit, samples, sessions, telemetry};

    #[test]
    fn imports_once() {
        let dir = std::env::temp_dir().join(format!("ccdash-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (src, dst) = (dir.join("old.db"), dir.join("hub.db"));
        {
            let conn = store::open_writer(&src).unwrap();
            sessions::put(&conn, "s1", "navi", "/w", 10, "");
            sessions::put(&conn, "s2", "win", r"C:\Users\U\w", 10, "");
            for (at, host, session, text) in
                [(11, "navi", "s1", "one"), (12, "far", "unheard", "two")]
            {
                events::put_json(&conn, host, session, at, "prompt", json!({ "text": text }));
            }
            samples::put(&conn, "navi", "s1", 12, "context_pct = 3.5");
            // a machine and a session that only a number names
            conn.execute(
                "INSERT INTO proc_samples (at, session_id, machine_id, cpu_pct, mem_bytes, procs)
                    VALUES (13, ?1, ?2, 1.0, 2, 3)",
                params![
                    sessions::reserve(&conn, "number", 13).unwrap(),
                    machines::reserve(&conn, "lone", 13).unwrap()
                ],
            )
            .unwrap();
            let request = json!({ "output": 7, "cost": 0.5 });
            telemetry::put_json(&conn, "navi", "s1", 14, "api_request", request);
            telemetry::put_json(&conn, "navi", "s1", 15, "commit", json!({ "n": 2 }));
            let limit = Limit {
                used_pct: 40.0,
                resets_at: 0,
            };
            let navi = machines::reserve_any(&conn, "navi", 16).unwrap();
            limit_readings::put(&conn, navi, 16, "Fable", &limit).unwrap();
        }
        // the hub has rows of its own: under the ids of the source's are others here
        {
            let conn = store::open_writer(&dst).unwrap();
            sessions::put(&conn, "own", "flat", "/w", 10, "");
            events::put_json(&conn, "flat", "own", 10, "reply", json!({ "text": "mine" }));
        }
        let first = import(&src, &dst).unwrap();
        assert_eq!(
            first,
            [
                ("sessions".to_owned(), 2),
                ("events".to_owned(), 2),
                ("samples".to_owned(), 1),
                ("proc_samples".to_owned(), 1),
                ("api_requests".to_owned(), 1),
                ("metrics".to_owned(), 1),
                ("limit_readings".to_owned(), 1),
            ]
        );
        let again = import(&src, &dst).unwrap();
        assert!(again.iter().all(|(_, n)| *n == 0), "{again:?}");
        let conn = Connection::open(&dst).unwrap();
        let events: Vec<(String, String, String)> = conn
            .prepare(
                "SELECT s.uuid, m.name, t.text FROM events e JOIN event_texts t ON t.id = e.id
                    JOIN sessions s ON s.id = e.session_id JOIN machines m ON m.id = e.machine_id
                    ORDER BY e.at",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let there = |session: &str, host: &str, text: &str| {
            (session.to_owned(), host.to_owned(), text.to_owned())
        };
        assert_eq!(
            events,
            [
                there("own", "flat", "mine"),
                there("s1", "navi", "one"),
                there("unheard", "far", "two"),
            ]
        );
        let numbers: Vec<(String, String, f64)> = conn
            .prepare(
                "SELECT s.uuid, m.name, n.number FROM (
                        SELECT at, session_id, machine_id, context_pct AS number FROM samples
                        UNION ALL SELECT at, session_id, machine_id, cpu_pct FROM proc_samples
                        UNION ALL SELECT at, session_id, machine_id, cost_usd FROM api_requests
                        UNION ALL SELECT at, session_id, machine_id, value FROM metrics
                        UNION ALL SELECT r.at, s.id, r.machine_id, r.used_pct FROM limit_readings r
                            JOIN sessions s ON s.uuid = 's1'
                    ) n JOIN sessions s ON s.id = n.session_id JOIN machines m ON m.id = n.machine_id
                    ORDER BY n.at",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let of =
            |session: &str, host: &str, number: f64| (session.to_owned(), host.to_owned(), number);
        assert_eq!(
            numbers,
            [
                of("s1", "navi", 3.5),
                of("number", "lone", 1.0),
                of("s1", "navi", 0.5),
                of("s1", "navi", 2.0),
                of("s1", "navi", 40.0),
            ]
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

// --- knowledge: memory files and plans ----------------------------------

/// `ccdash import memory <dir>`: every `<name>.md` of a workspace's
/// `.claude/memory` becomes a memory note keyed by its `name`. The title is
/// the index line's (`MEMORY.md` or `INDEX.md`, `- [Title](file.md) — hook`),
/// the summary the frontmatter `description`, or the index hook when that
/// says more. Subdirectories are walked, each with its own index; a note
/// from one carries `memory_dir` in `extra`. A `<scope>--<topic>` name
/// whose scope is a directory of the workspace gets that project. The
/// workspace is the parent of the `.claude` ancestor, so a subdirectory
/// imports on its own too; `status: archived` in the frontmatter retires the
/// note. Safe to rerun: unchanged files change nothing,
/// and the hub keeps a note it changed after the file.
pub fn memory_dir(dir: &Path) -> Result<Vec<Upsert>> {
    if !dir.is_dir() {
        bail!("{} is not a directory", dir.display());
    }
    let workspace_dir = workspace_of(dir);
    let root = memory_root(dir);
    let mut notes = Vec::new();
    memory_tree(root, dir, workspace_dir, &mut notes)?;
    Ok(notes)
}

const INDEX_FILES: [&str; 2] = ["MEMORY.md", "INDEX.md"];

/// The workspace holding a memory directory: the parent of its `.claude`
/// ancestor, else two levels up.
fn workspace_of(dir: &Path) -> Option<&Path> {
    dir.ancestors()
        .find(|a| a.file_name().is_some_and(|n| n == ".claude"))
        .and_then(Path::parent)
        .or_else(|| dir.parent().and_then(Path::parent))
}

/// The `.claude/memory` directory `dir` lies in (itself when none does),
/// against which a note's `memory_dir` is named.
fn memory_root(dir: &Path) -> &Path {
    dir.ancestors()
        .find(|a| {
            a.file_name().is_some_and(|n| n == "memory")
                && a.parent()
                    .and_then(Path::file_name)
                    .is_some_and(|n| n == ".claude")
        })
        .unwrap_or(dir)
}

/// The notes of one directory, then of its subdirectories (hidden ones
/// skipped).
fn memory_tree(
    root: &Path,
    dir: &Path,
    workspace_dir: Option<&Path>,
    notes: &mut Vec<Upsert>,
) -> Result<()> {
    let mut index = HashMap::new();
    for name in INDEX_FILES {
        if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
            index.extend(index_entries(&text));
        }
    }
    let subdir = dir
        .strip_prefix(root)
        .ok()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy().into_owned());
    let mut entries: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    entries.sort();
    let mut dirs = Vec::new();
    for path in entries {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if path.is_dir() {
            if !name.starts_with('.') {
                dirs.push(path);
            }
            continue;
        }
        if !path.extension().is_some_and(|e| e == "md") || INDEX_FILES.contains(&name.as_str()) {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mtime = std::fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64);
        if let Some(note) = memory_file(
            &text,
            &stem,
            &index,
            workspace_dir,
            mtime,
            subdir.as_deref(),
        ) {
            notes.push(note);
        } else {
            eprintln!("skipping {}: no usable content", path.display());
        }
    }
    for sub in dirs {
        memory_tree(root, &sub, workspace_dir, notes)?;
    }
    Ok(())
}

/// The directory of `workspace_dir` named like `scope`, case-insensitively
/// (`radar-bite` → `radar-BITE`), as the note's project.
fn project_dir(workspace_dir: &Path, scope: &str) -> Option<String> {
    // NOTE: listed, not `join(scope).is_dir()`: a case-insensitive file
    // system (Windows) finds `radar-bite` and the real name is lost
    let names: Vec<String> = std::fs::read_dir(workspace_dir)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let wanted = scope.to_lowercase();
    names
        .iter()
        .find(|name| *name == scope)
        .or_else(|| names.iter().find(|name| name.to_lowercase() == wanted))
        .cloned()
}

/// One `- [Title](file.md) — hook` line of an index.
struct IndexLine {
    title: String,
    /// The recall cue after the dash; empty when the line has none.
    hook: String,
}

/// The index lines of a `MEMORY.md` or `INDEX.md`, by file stem.
fn index_entries(text: &str) -> HashMap<String, IndexLine> {
    let mut lines = HashMap::new();
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix("- [") else {
            continue;
        };
        let Some((title, rest)) = rest.split_once("](") else {
            continue;
        };
        let Some((file, rest)) = rest.split_once(')') else {
            continue;
        };
        let stem = file.trim().trim_end_matches(".md");
        let hook = rest.trim().trim_start_matches(['—', '–', '-']).trim();
        lines.insert(
            stem.to_owned(),
            IndexLine {
                title: title.trim().to_owned(),
                hook: hook.to_owned(),
            },
        );
    }
    lines
}

/// One memory file as a note; None when it has no body.
fn memory_file(
    text: &str,
    stem: &str,
    index: &HashMap<String, IndexLine>,
    workspace_dir: Option<&Path>,
    mtime: Option<i64>,
    memory_dir: Option<&str>,
) -> Option<Upsert> {
    let (front, body) = frontmatter(text);
    let body = body.trim();
    if body.is_empty() {
        return None;
    }
    let name = front
        .get("name")
        .cloned()
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| stem.to_owned());
    let slug = if knowledge::valid_slug(&name) {
        name.clone()
    } else {
        knowledge::slugify(&name)
    };
    let line = index.get(stem).or_else(|| index.get(&name));
    let title = line
        .map(|l| l.title.clone())
        .or_else(|| knowledge::heading(body))
        .unwrap_or_else(|| name.replace("--", ": ").replace(['-', '_'], " "));
    let description = front.get("description").cloned().filter(|d| !d.is_empty());
    // NOTE: the index hook is the curated "when to recall" line; it wins when it says more
    let summary = match line.map(|l| l.hook.as_str()).filter(|h| !h.is_empty()) {
        Some(hook) if description.as_ref().is_none_or(|d| hook.len() > d.len()) => {
            Some(hook.to_owned())
        }
        _ => description,
    };
    let project = name
        .split_once("--")
        .map(|(scope, _)| scope)
        .and_then(|scope| workspace_dir.and_then(|dir| project_dir(dir, scope)));
    let modified = front
        .get("metadata.modified")
        .and_then(|m| crate::util::parse_rfc3339(m))
        .or(mtime);
    let mut extra = serde_json::Map::new();
    extra.insert("source".into(), json!("memory"));
    if let Some(kind) = front.get("metadata.type").or_else(|| front.get("type")) {
        extra.insert("memory_type".into(), json!(kind));
    }
    if let Some(origin) = front.get("metadata.originSessionId") {
        extra.insert("origin_session".into(), json!(origin));
    }
    if let Some(sub) = memory_dir {
        extra.insert("memory_dir".into(), json!(sub));
    }
    // NOTE: `status: archived` round-trips what `ccdash export` writes
    let status = match front.get("status").map(String::as_str) {
        Some("archived") => Status::Archived,
        _ => Status::Active,
    };
    Some(Upsert {
        slug,
        kind: NoteKind::Memory,
        project,
        title,
        summary,
        status,
        extra: Value::Object(extra),
        body: body.to_owned(),
        links: Vec::new(),
        created_at: modified,
        updated_at: modified,
        verified: true,
    })
}

/// `ccdash import plan <file>`: the file becomes a document; unless
/// `doc_only`, every `- [ ]`/`- [x]` item an open or closed issue linked to
/// it (keyed by a hash of its text, so a rerun updates its status) and every
/// `## Log` entry (`- **YYYY-MM-DD (label):** …`) a progress note. The
/// document slug is `slug`, else the file stem, prefixed with its directory
/// when that is not `plans`.
pub fn plan_file(
    path: &Path,
    project: Option<&str>,
    slug: Option<&str>,
    doc_only: bool,
) -> Result<Vec<Upsert>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .context("no file name")?;
    let parent = path
        .parent()
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|p| p != "plans" && !p.is_empty());
    let slug = match (slug, parent) {
        (Some(s), _) if knowledge::valid_slug(s) => s.to_owned(),
        (Some(s), _) => knowledge::slugify(s),
        (None, Some(p)) => format!("{}--{}", knowledge::slugify(&p), knowledge::slugify(&stem)),
        (None, None) => knowledge::slugify(&stem),
    };
    let mtime = std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64);
    Ok(plan_text(&text, &slug, project, mtime, doc_only))
}

pub fn plan_text(
    text: &str,
    slug: &str,
    project: Option<&str>,
    mtime: Option<i64>,
    doc_only: bool,
) -> Vec<Upsert> {
    let title = knowledge::heading(text).unwrap_or_else(|| slug.to_owned());
    let mut notes = vec![Upsert {
        slug: slug.to_owned(),
        kind: NoteKind::Doc,
        project: project.map(str::to_owned),
        title: title.clone(),
        summary: None,
        status: Status::Active,
        extra: json!({ "source": if doc_only { "file" } else { "plan" } }),
        body: text.trim_end().to_owned(),
        links: Vec::new(),
        created_at: None,
        updated_at: mtime,
        verified: false,
    }];
    if doc_only {
        return notes;
    }
    let mut section = String::new();
    let mut in_log = false;
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if let Some(h) = line
            .strip_prefix("## ")
            .or_else(|| line.strip_prefix("### "))
        {
            section = h.trim().to_owned();
            in_log = h.trim().eq_ignore_ascii_case("log");
            i += 1;
            continue;
        }
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let is_item = trimmed.starts_with("- ") || trimmed.starts_with("* ");
        if !is_item {
            i += 1;
            continue;
        }
        // The item with its continuation lines (indented deeper).
        let mut item = trimmed[2..].trim().to_owned();
        let mut j = i + 1;
        while j < lines.len() {
            let next = lines[j];
            let next_trim = next.trim_start();
            let next_indent = next.len() - next_trim.len();
            if next_trim.is_empty() || next_indent <= indent || next.starts_with('#') {
                break;
            }
            if next_trim.starts_with("- ") || next_trim.starts_with("* ") {
                if next_indent <= indent + 2 {
                    break;
                }
                item.push('\n');
                item.push_str(&" ".repeat(next_indent - indent - 2));
                item.push_str(next_trim);
            } else {
                item.push(' ');
                item.push_str(next_trim);
            }
            j += 1;
        }
        if in_log {
            if let Some(note) = log_entry(&item, slug, project) {
                notes.push(note);
            }
        } else if let Some(rest) = item.strip_prefix("[ ] ").map(|r| (false, r)).or_else(|| {
            item.strip_prefix("[x] ")
                .or_else(|| item.strip_prefix("[X] "))
                .map(|r| (true, r))
        }) {
            let (checked, body) = rest;
            notes.push(checkbox(
                body, checked, slug, &section, &title, project, mtime,
            ));
        }
        i = j;
    }
    notes
}

fn checkbox(
    text: &str,
    checked: bool,
    doc: &str,
    section: &str,
    doc_title: &str,
    project: Option<&str>,
    mtime: Option<i64>,
) -> Upsert {
    let first = text.lines().next().unwrap_or_default().trim();
    let plain = first.replace("**", "");
    let head = truncate(&plain, 100);
    let title = if section.is_empty() {
        head
    } else {
        format!("{}: {head}", truncate(section, 40))
    };
    let mut extra = json!({ "source": "plan", "doc": doc, "checked": checked });
    if !section.is_empty() {
        extra["section"] = json!(section);
    }
    Upsert {
        // NOTE: the same line under two headings is two issues
        slug: format!("{doc}--{}", fnv(&normalize(&format!("{section}\n{text}")))),
        kind: NoteKind::Issue,
        project: project.map(str::to_owned),
        title,
        summary: None,
        status: if checked {
            Status::Archived
        } else {
            Status::Active
        },
        extra,
        body: format!(
            "{text}\n\nFrom [[{doc}]] ({doc_title}{}).",
            if section.is_empty() {
                String::new()
            } else {
                format!(", {section}")
            }
        ),
        links: vec![(doc.to_owned(), LinkKind::Relates)],
        created_at: None,
        updated_at: mtime,
        verified: false,
    }
}

/// `**YYYY-MM-DD (label):** text` or `**YYYY-MM-DD:** text`.
fn log_entry(item: &str, doc: &str, project: Option<&str>) -> Option<Upsert> {
    let rest = item.strip_prefix("**")?;
    let (head, text) = rest.split_once(":**")?;
    let (date, label) = match head.split_once(" (") {
        Some((d, l)) => (d.trim(), Some(l.trim_end_matches(')').trim())),
        None => (head.trim(), None),
    };
    if date.len() != 10 || !date.as_bytes()[4] == b'-' {
        return None;
    }
    let at = crate::util::parse_rfc3339(&format!("{date}T12:00:00Z"))?;
    let text = text.trim();
    let title = match label {
        Some(l) if !l.is_empty() => format!("{date} {l}"),
        _ => format!(
            "{date} {}",
            truncate(text.lines().next().unwrap_or_default(), 60)
        ),
    };
    Some(Upsert {
        slug: format!("{doc}--log-{date}-{}", &fnv(&normalize(text))[..6]),
        kind: NoteKind::Progress,
        project: project.map(str::to_owned),
        title,
        summary: None,
        status: Status::Active,
        extra: json!({ "source": "plan", "doc": doc }),
        body: format!("{text}\n\nFrom the log of [[{doc}]]."),
        links: vec![(doc.to_owned(), LinkKind::Relates)],
        created_at: Some(at),
        updated_at: Some(at),
        verified: false,
    })
}

fn normalize(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace("[x]", "[ ]")
}

/// 32-bit FNV-1a, hex: a stable short key for an item's text.
fn fnv(text: &str) -> String {
    let mut h: u32 = 0x811c_9dc5;
    for b in text.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("{h:08x}")
}

#[cfg(test)]
mod knowledge_tests {
    use super::*;

    #[test]
    fn memory_files_become_notes() {
        let text = "---\nname: ccdash--project\ndescription: ccdash — the dashboard\nmetadata:\n  node_type: memory\n  type: project\n  modified: 2026-10-10T23:38:34.851Z\n---\n\n`ccdash/` is a dashboard. See [[workspace--new-repo-scaffold]].\n";
        let (front, body) = frontmatter(text);
        assert_eq!(front["name"], "ccdash--project");
        assert_eq!(front["metadata.type"], "project");
        assert!(body.starts_with("`ccdash/`"));
        let dir = std::env::temp_dir().join(format!("ccdash-memimport-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mem = dir.join(".claude/memory");
        std::fs::create_dir_all(&mem).unwrap();
        std::fs::create_dir_all(dir.join("ccdash")).unwrap();
        std::fs::create_dir_all(dir.join("radar-BITE")).unwrap();
        std::fs::write(mem.join("ccdash--project.md"), text).unwrap();
        std::fs::write(
            mem.join("radar-bite--x.md"),
            "---\nname: radar-bite--x\n---\nbody\n",
        )
        .unwrap();
        std::fs::write(mem.join("loose.md"), "no frontmatter, just text\n").unwrap();
        std::fs::write(mem.join("empty.md"), "---\nname: empty\n---\n").unwrap();
        std::fs::write(
            mem.join("MEMORY.md"),
            "# Index\n\n- [ccdash](ccdash--project.md) — the hook\n",
        )
        .unwrap();
        // a store of its own in a subdirectory, indexed by INDEX.md
        let so = mem.join("sys-operativa");
        std::fs::create_dir_all(so.join(".cache")).unwrap();
        std::fs::write(
            so.join("INDEX.md"),
            "# SO\n\n## Entries\n\n- [uzb2 disks](uzb2--disks.md) — NVMe dies recurrently; reboot revives; death tell = ext4 -5 spam\n- [BITE y](radar-bite--y.md) - short\n",
        )
        .unwrap();
        std::fs::write(
            so.join("uzb2--disks.md"),
            "---\nname: uzb2--disks\ndescription: uzb2 disk failure\nmetadata:\n  type: project\n---\n\nSO-106.\n",
        )
        .unwrap();
        std::fs::write(
            so.join("radar-bite--y.md"),
            "---\nname: radar-bite--y\ndescription: a description longer than the hook\n---\nbody\n",
        )
        .unwrap();
        std::fs::write(so.join(".cache/z.md"), "---\nname: z\n---\nhidden\n").unwrap();
        std::fs::write(
            so.join("old--gone.md"),
            "---\nname: old--gone\nstatus: archived\n---\nsuperseded by uzb2--disks\n",
        )
        .unwrap();
        let notes = memory_dir(&mem).unwrap();
        assert_eq!(notes.len(), 6);
        let gone = notes.iter().find(|n| n.slug == "old--gone").unwrap();
        assert_eq!(gone.status, Status::Archived);
        assert!(
            notes
                .iter()
                .filter(|n| n.slug != "old--gone")
                .all(|n| n.status == Status::Active)
        );
        let bite = notes.iter().find(|n| n.slug == "radar-bite--x").unwrap();
        assert_eq!(bite.project.as_deref(), Some("radar-BITE"));
        let n = notes.iter().find(|n| n.slug == "ccdash--project").unwrap();
        assert_eq!(n.title, "ccdash");
        assert_eq!(n.project.as_deref(), Some("ccdash"));
        assert_eq!(n.summary.as_deref(), Some("ccdash — the dashboard"));
        assert_eq!(n.extra["memory_type"], "project");
        assert!(n.extra.get("memory_dir").is_none());
        assert_eq!(n.created_at, Some(1_791_675_514_851));
        assert!(n.verified);
        let loose = notes.iter().find(|n| n.slug == "loose").unwrap();
        assert_eq!(loose.title, "loose");
        assert!(loose.project.is_none());
        let uzb2 = notes.iter().find(|n| n.slug == "uzb2--disks").unwrap();
        assert_eq!(uzb2.title, "uzb2 disks");
        assert_eq!(
            uzb2.summary.as_deref(),
            Some("NVMe dies recurrently; reboot revives; death tell = ext4 -5 spam"),
            "the longer index hook is the summary"
        );
        assert_eq!(uzb2.extra["memory_dir"], "sys-operativa");
        assert!(uzb2.project.is_none());
        let y = notes.iter().find(|n| n.slug == "radar-bite--y").unwrap();
        assert_eq!(y.title, "BITE y");
        assert_eq!(
            y.summary.as_deref(),
            Some("a description longer than the hook")
        );
        assert_eq!(y.project.as_deref(), Some("radar-BITE"));
        // the subdirectory on its own: same workspace, same memory_dir
        let alone = memory_dir(&so).unwrap();
        assert_eq!(alone.len(), 3);
        let y = alone.iter().find(|n| n.slug == "radar-bite--y").unwrap();
        assert_eq!(y.project.as_deref(), Some("radar-BITE"));
        assert_eq!(y.extra["memory_dir"], "sys-operativa");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn index_lines_carry_title_and_hook() {
        let lines = index_entries(
            "- [A](a.md) — the hook\n- [B](b.md) - dash hook\n- [C](c.md)\n- plain\n",
        );
        assert_eq!(
            (lines["a"].title.as_str(), lines["a"].hook.as_str()),
            ("A", "the hook")
        );
        assert_eq!(lines["b"].hook, "dash hook");
        assert_eq!(
            (lines["c"].title.as_str(), lines["c"].hook.as_str()),
            ("C", "")
        );
        assert_eq!(lines.len(), 3);
    }

    #[test]
    fn plans_split_into_doc_issues_and_progress() {
        let text = "# ccdash: live dashboard\n\nIntro.\n\n## Milestones\n\n### M1: collector\n\n- [x] crate modules: model, ingest\n      and more\n- [ ] **STOP → owner:** commit + push\n- plain bullet\n\n## Log\n\n- **2026-10-18 (M3.8 live):** deployed; watch answers\n  verified.\n- **2026-10-11:** brainstorm and M0.\n- not an entry\n";
        let notes = plan_text(text, "ccdash", Some("ccdash"), Some(5), false);
        assert_eq!(notes[0].kind, NoteKind::Doc);
        assert_eq!(notes[0].title, "ccdash: live dashboard");
        assert_eq!(notes[0].extra["source"], "plan");
        let only = plan_text(text, "ccdash", Some("ccdash"), Some(5), true);
        assert_eq!(only.len(), 1, "--doc: the document alone");
        assert_eq!(only[0].extra["source"], "file");
        let issues: Vec<&Upsert> = notes.iter().filter(|n| n.kind == NoteKind::Issue).collect();
        assert_eq!(issues.len(), 2);
        assert_eq!(issues[0].status, Status::Archived);
        assert_eq!(
            issues[0].title,
            "M1: collector: crate modules: model, ingest and more"
        );
        assert!(
            issues[0]
                .body
                .contains("From [[ccdash]] (ccdash: live dashboard, M1: collector).")
        );
        assert_eq!(issues[1].status, Status::Active);
        assert_eq!(
            issues[1].title,
            "M1: collector: STOP → owner: commit + push"
        );
        assert!(issues[1].slug.starts_with("ccdash--"));
        let again = plan_text(
            &text.replace("- [ ] **STOP", "- [x] **STOP"),
            "ccdash",
            Some("ccdash"),
            Some(6),
            false,
        );
        let closed = again
            .iter()
            .filter(|n| n.kind == NoteKind::Issue)
            .nth(1)
            .unwrap();
        assert_eq!(
            (closed.slug.as_str(), closed.status),
            (issues[1].slug.as_str(), Status::Archived),
            "same key, new status"
        );
        let progress: Vec<&Upsert> = notes
            .iter()
            .filter(|n| n.kind == NoteKind::Progress)
            .collect();
        assert_eq!(progress.len(), 2);
        assert_eq!(progress[0].title, "2026-10-18 M3.8 live");
        assert!(
            progress[0]
                .body
                .starts_with("deployed; watch answers verified.")
        );
        assert_eq!(progress[0].created_at, Some(1_792_324_800_000));
        assert_eq!(progress[1].title, "2026-10-11 brainstorm and M0.");
        assert!(progress[1].slug.starts_with("ccdash--log-2026-10-11-"));
        assert!(
            notes.iter().all(|n| n.kind == NoteKind::Doc
                || n.links == [("ccdash".to_owned(), LinkKind::Relates)])
        );
    }
}
