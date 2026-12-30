//! Prompts being written in the panel, kept on the hub: a draft survives a
//! reload, a closed tab and a change of device, and it is what an editor
//! on a workstation edits (`Edit in nvim`). One draft per key: the
//! composer of a session (`session:<id>`), the start sheet (`start`,
//! `issue:<slug>`, `resume:<id>`).

use anyhow::{Result, bail};
use rusqlite::{Connection, params};

use crate::{
    actions::MAX_PROMPT,
    db::{Id, Metadata, record::select},
    model::Draft,
    record,
};

record! {
    /// A prompt being written.
    #[derive(Debug, Clone)]
    pub struct DraftRecord in "drafts" [id] {
        pub id: Id<DraftRecord>,
        pub key: String,
        pub text: String,
        pub created_at: i64,
        pub updated_at: i64,
        pub metadata: Metadata,
    }
}

/// Characters of a draft: what a prompt may be.
pub const MAX_TEXT: usize = MAX_PROMPT;
/// A draft nobody touched for this long is dropped.
const KEEP_MS: i64 = 90 * 24 * 3_600_000;
const MAX_KEY: usize = 128;

/// `start`, or `<kind>:<id>` with a kind the panel has.
pub fn valid_key(key: &str) -> bool {
    if key == "start" {
        return true;
    }
    if key.len() > MAX_KEY {
        return false;
    }
    let Some((kind, id)) = key.split_once(':') else {
        return false;
    };
    matches!(kind, "session" | "issue" | "resume")
        && !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Refuses a key or a text the store does not take.
pub fn check(key: &str, text: &str) -> Result<(), String> {
    if !valid_key(key) {
        return Err(format!("{key:?} is not a draft key"));
    }
    if text.chars().count() > MAX_TEXT {
        return Err(format!("drafts are at most {MAX_TEXT} characters"));
    }
    Ok(())
}

/// Writes the draft and drops the ones nobody touched for `KEEP_MS`.
pub fn put(conn: &Connection, key: &str, text: &str, now: i64) -> Result<()> {
    if let Err(e) = check(key, text) {
        bail!("{e}");
    }
    conn.execute(
        "INSERT INTO drafts (key, text, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)
            ON CONFLICT (key) DO UPDATE SET text = excluded.text, updated_at = excluded.updated_at",
        params![key, text, now],
    )?;
    conn.execute(
        "DELETE FROM drafts WHERE updated_at < ?1",
        [now.saturating_sub(KEEP_MS)],
    )?;
    Ok(())
}

pub fn remove(conn: &Connection, key: &str) -> Result<()> {
    conn.execute("DELETE FROM drafts WHERE key = ?1", [key])?;
    Ok(())
}

/// Every kept draft, oldest first.
pub fn all(conn: &Connection) -> Result<Vec<Draft>> {
    let drafts = select::<DraftRecord>(conn, "ORDER BY updated_at", [])?;
    Ok(drafts
        .into_iter()
        .map(|d| Draft {
            key: d.key,
            text: d.text,
            updated_at: d.updated_at,
            editing: None,
            notice: None,
        })
        .collect())
}

#[cfg(test)]
mod tests;
