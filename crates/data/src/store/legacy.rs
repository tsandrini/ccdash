//! A hub's database from before the migrations were files (`user_version`
//! below 8), brought to where the first of them starts. Its tables came
//! from `CREATE TABLE IF NOT EXISTS`, its later columns from a list, its
//! changes of data from numbered steps in Rust.
//!
//! Closed: a change is a file in `migrations/`. What runs here writes the
//! tables as they were at version 8, so it calls nothing that writes them as
//! they are. This goes once no database below 8 is left, and the tests that
//! start from an older table (`harness`, `push`, `tokens`) with it.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use tracing::info;

use super::schema::BASELINE;
use crate::{
    agent_message,
    db::migrations::{is_empty, version},
    knowledge, task_notification,
};

/// Brings the database to version 8. A new one is left to the baseline.
pub(super) fn upgrade(conn: &Connection) -> Result<()> {
    if version(conn)? >= BASELINE.number() || is_empty(conn)? {
        return Ok(());
    }
    conn.execute_batch(BASELINE.sql)?;
    add_columns(conn)?;
    rewrite(conn)
}

/// Columns the tables were given one by one, in this order.
pub(crate) const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("samples", "model", "TEXT"),
    ("samples", "lines_added", "INTEGER"),
    ("samples", "lines_removed", "INTEGER"),
    ("claims", "issue", "TEXT"),
    ("push_subscriptions", "token_id", "INTEGER"),
    ("sessions", "branch", "TEXT"),
    ("sessions", "launched", "INTEGER"),
    ("sessions", "project", "TEXT"),
    ("sessions", "cwd_key", "TEXT"),
    ("push_subscriptions", "categories", "TEXT"),
    ("sessions", "continues", "TEXT"),
    ("sessions", "model", "TEXT"),
    ("sessions", "effort", "TEXT"),
    ("sessions", "workspace", "TEXT"),
    ("sessions", "place", "TEXT"),
    ("ui_tokens", "show_private", "INTEGER"),
    ("ui_tokens", "reveal_until", "INTEGER"),
    ("ui_tokens", "kind", "TEXT NOT NULL DEFAULT 'device'"),
    ("ui_tokens", "preset", "TEXT DEFAULT 'owner'"),
    ("ui_tokens", "permissions", "TEXT"),
    ("ui_tokens", "workspaces", "TEXT"),
    ("push_subscriptions", "desk", "INTEGER"),
    ("sessions", "model_id", "TEXT"),
    ("sessions", "parent", "TEXT"),
    ("attachments", "source", "TEXT NOT NULL DEFAULT 'panel'"),
    ("attachments", "caption", "TEXT"),
    ("attachments", "metadata", "TEXT NOT NULL DEFAULT '{}'"),
    ("sync_conflicts", "details", "TEXT"),
    ("sync_conflicts", "former_hub", "INTEGER"),
    ("sync_conflicts", "pending", "TEXT"),
    ("sync_conflicts", "error", "TEXT"),
    ("sync_conflicts", "resolved_at", "INTEGER"),
    ("sync_conflicts", "resolution", "TEXT"),
    ("workspace_seen", "excluded", "TEXT"),
    ("workspace_seen", "unsyncable", "TEXT"),
    ("workspace_units", "removed_by", "TEXT"),
    ("workspace_units", "removed_at", "INTEGER"),
    ("harness_versions", "applies", "TEXT"),
    ("harness_versions", "found", "TEXT"),
    ("harness_versions", "merged", "TEXT"),
];

fn add_columns(conn: &Connection) -> Result<()> {
    for (table, column, kind) in ADDED_COLUMNS {
        let exists: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            [table, column],
            |r| r.get(0),
        )?;
        if !exists {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"))?;
        }
    }
    Ok(())
}

/// Rewrites of stored data, each run once: `user_version` counts the done.
fn rewrite(conn: &Connection) -> Result<()> {
    let done: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    if done < 1 {
        let tx = conn.unchecked_transaction()?;
        // Task notifications came in as prompts before they had a kind.
        tx.execute(
            "UPDATE events SET kind = ?1 WHERE kind = 'prompt'
                AND ltrim(json_extract(data, '$.text'), char(9, 10, 13, 32)) LIKE '<task-notification>%'",
            [task_notification::KIND],
        )?;
        tx.pragma_update(None, "user_version", 1)?;
        tx.commit()?;
    }
    if done < 2 {
        let tx = conn.unchecked_transaction()?;
        // Subagents' messages came in as prompts too.
        tx.execute(
            "UPDATE events SET kind = ?1 WHERE kind = 'prompt'
                AND ltrim(json_extract(data, '$.text'), char(9, 10, 13, 32)) LIKE '<agent-message from=%'",
            [agent_message::KIND],
        )?;
        name_agent_messages(&tx)?;
        // And Claude's text kept a notification that arrived while it wrote.
        let glued: Vec<(i64, String)> = tx
            .prepare(
                "SELECT rowid, data FROM events WHERE kind IN ('message', 'reply')
                    AND data LIKE '%</task-notification>%'",
            )?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (rowid, data) in glued {
            let Ok(mut data) = serde_json::from_str::<Value>(&data) else {
                continue;
            };
            let text = data["text"].as_str().unwrap_or_default();
            let own = task_notification::strip_trailing(text);
            if own.len() < text.len() {
                data["text"] = own.into();
                tx.execute(
                    "UPDATE events SET data = ?1 WHERE rowid = ?2",
                    params![data.to_string(), rowid],
                )?;
            }
        }
        tx.pragma_update(None, "user_version", 2)?;
        tx.commit()?;
    }
    if done < 4 {
        let tx = conn.unchecked_transaction()?;
        // Keys once lowered ASCII letters only; all are filled in again below.
        tx.execute(
            "UPDATE sessions SET cwd_key = NULL WHERE cwd_key IS NOT NULL",
            [],
        )?;
        tx.pragma_update(None, "user_version", 4)?;
        tx.commit()?;
    }
    if done < 5 {
        let tx = conn.unchecked_transaction()?;
        // The numbers of every event, apart from its texts.
        tx.execute("DELETE FROM event_facts", [])?;
        let copied = fill_facts(&tx)?;
        if copied > 0 {
            info!("store: the numbers of {copied} events copied apart from their texts");
        }
        tx.pragma_update(None, "user_version", 5)?;
        tx.commit()?;
    }
    if done < 6 {
        let tx = conn.unchecked_transaction()?;
        // A project was whatever notes named; now it is a row.
        let (listed, removed) = list_projects(&tx, crate::util::now_ms())?;
        if listed + removed > 0 {
            info!(
                "store: {listed} projects listed from their notes and settings, {removed} more kept as removed"
            );
        }
        tx.pragma_update(None, "user_version", 6)?;
        tx.commit()?;
    }
    if done < 7 {
        let tx = conn.unchecked_transaction()?;
        // A session kept the machine it started on, wherever it went since.
        let moved = tx.execute(
            "UPDATE sessions SET host = last.host FROM (
                SELECT session, host, max(ts) FROM event_facts
                    WHERE kind NOT IN ('activity', 'end') GROUP BY session) AS last
                WHERE last.session = sessions.id AND last.host <> sessions.host",
            [],
        )?;
        if moved > 0 {
            info!("store: {moved} sessions put on the machine they went on on");
        }
        tx.pragma_update(None, "user_version", 7)?;
        tx.commit()?;
    }
    if done < 8 {
        let tx = conn.unchecked_transaction()?;
        // Workspaces were named in the hub's configuration; now they are rows, and the hub
        // makes them of it once (`hub::workspaces::migrate`). A new database has nothing to move.
        let used: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM ui_tokens) OR EXISTS (SELECT 1 FROM hosts)
                OR EXISTS (SELECT 1 FROM sessions) OR EXISTS (SELECT 1 FROM notes)",
            [],
            |r| r.get(0),
        )?;
        if used {
            tx.execute(
                "INSERT INTO workspaces_owed (since) VALUES (?1)",
                [crate::util::now_ms()],
            )?;
        }
        tx.pragma_update(None, "user_version", 8)?;
        tx.commit()?;
    }
    Ok(())
}

/// The rows for what was a project before projects were rows (step 6): what
/// the board listed (live notes, or an issue closed within the last days),
/// and every project with settings of its own. A project with nothing but
/// retired notes becomes a tombstone, so it can be restored. Returns how
/// many are listed and how many are tombstones.
fn list_projects(conn: &Connection, now: i64) -> Result<(usize, usize)> {
    let listed = conn.execute(
        "INSERT OR IGNORE INTO projects (workspace, name, added_at, added_by, origin)
            SELECT DISTINCT workspace, project, ?1, 'migration', 'migration' FROM notes
            WHERE project IS NOT NULL AND project != '' AND (
                status IN ('active', 'stale')
                OR (kind = 'issue' AND status = 'archived' AND COALESCE(
                    json_extract(extra, '$.closed_at'),
                    CASE WHEN version = 1 AND updated_by = 'import' THEN 0 ELSE updated_at END
                ) >= ?2))",
        params![now, now - knowledge::projects::DONE_MS],
    )?;
    let scoped = conn.execute(
        "INSERT OR IGNORE INTO projects (workspace, name, added_at, added_by, origin)
            SELECT DISTINCT substr(scope_id, 1, instr(scope_id, '/') - 1),
                    substr(scope_id, instr(scope_id, '/') + 1), ?1, 'migration', 'migration'
                FROM settings WHERE scope = 'project' AND instr(scope_id, '/') > 0",
        [now],
    )?;
    let tombstones = conn.execute(
        "INSERT OR IGNORE INTO projects (workspace, name, added_at, added_by, origin, removed_at)
            SELECT workspace, project, ?1, 'migration', 'migration', max(updated_at) FROM notes
            WHERE project IS NOT NULL AND project != '' GROUP BY workspace, project",
        [now],
    )?;
    Ok((listed + scoped, tombstones))
}

/// An event's payload without the keys that hold long text (a prompt's
/// and a reply's words, a tool's output and command line), as SQL over
/// the column `$data`: what `event_facts` keeps. What counts (kinds,
/// tools, durations, outcomes) stays.
macro_rules! slim {
    ($data:literal) => {
        concat!(
            "CASE WHEN json_valid(",
            $data,
            ") THEN json_remove(",
            $data,
            ", '$.text', '$.output', '$.command', '$.description', '$.message', ",
            "'$.error', '$.reason') ELSE '{}' END"
        )
    };
}

/// Copies into `event_facts` every event: the history from before the
/// table existed.
fn fill_facts(conn: &Connection) -> Result<usize> {
    let copied = conn.execute(
        concat!(
            "INSERT INTO event_facts (ts, host, session, kind, data, event)
                SELECT ts, host, session, kind, ",
            slim!("data"),
            ", rowid FROM events ORDER BY rowid"
        ),
        [],
    )?;
    Ok(copied)
}

/// Names the subagent messages recorded before the hub named them on
/// arrival: by a task notification carrying the sender's id, else (a
/// report) by the one subagent stop recorded within 50 ms after it.
fn name_agent_messages(tx: &rusqlite::Transaction) -> Result<()> {
    let unnamed: Vec<(i64, i64, String, String)> = tx
        .prepare(
            "SELECT rowid, ts, session, data FROM events
                WHERE kind = 'agent_message' AND json_extract(data, '$.name') IS NULL",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (rowid, ts, session, data) in unnamed {
        let Ok(mut data) = serde_json::from_str::<Value>(&data) else {
            continue;
        };
        let text = data["text"].as_str().unwrap_or_default();
        let Some(message) = agent_message::parse(text, None, None) else {
            continue;
        };
        let noted: Option<String> = tx
            .query_row(
                "SELECT json_extract(data, '$.text') FROM events
                    WHERE session = ?1 AND kind = 'task_notification'
                        AND instr(data, '<task-id>' || ?2 || '</task-id>') > 0 LIMIT 1",
                params![session, message.from],
                |r| r.get(0),
            )
            .optional()?;
        let mut found = noted
            .as_deref()
            .and_then(task_notification::parse)
            .filter(|n| n.source == "agent")
            .and_then(|n| n.name)
            .map(|name| (name, None));
        if found.is_none() && message.hand_back {
            let stops: Vec<(Option<String>, Option<String>)> = tx
                .prepare_cached(
                    "SELECT json_extract(data, '$.description'), json_extract(data, '$.agent_type')
                        FROM events WHERE session = ?1 AND kind = 'subagent'
                            AND ts BETWEEN ?2 AND ?2 + 50",
                )?
                .query_map(params![session, ts], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            if let [(Some(name), agent_type)] = stops.as_slice() {
                found = Some((name.clone(), agent_type.clone()));
            }
        }
        if let Some((name, agent_type)) = found {
            data["name"] = name.into();
            if agent_type.is_some() {
                data["agent_type"] = agent_type.into();
            }
            tx.execute(
                "UPDATE events SET data = ?1 WHERE rowid = ?2",
                params![data.to_string(), rowid],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
