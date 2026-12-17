//! Tokens for the web UI and API, shown once and kept as a SHA-256 hash.
//! A **device**'s is minted at pairing: its link lives an hour unless a
//! request claims it. A **key** is for a program (`ccd_…`): no link, and
//! it lives until its expiry, if it has one, and can be renewed, also
//! past that expiry while its row is kept (it is listed as ended). Each is
//! granted a preset or a set of permissions of its own
//! (`crate::permissions`), which can be changed, and sees every workspace
//! or only those it is limited to ([`Token::workspaces`]). Revoking a token
//! drops its push subscriptions with it. The configured `token_file` stays the
//! bootstrap token and is never stored here.

use std::collections::BTreeSet;

use anyhow::{Context, Result, anyhow};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    TS,
    permissions::{Grant, Permission, Preset},
};

// NOTE: `kind`, `preset`, `permissions` and `workspaces` are added to older databases by
// `store::ADDED_COLUMNS` with these defaults: a token from before is an owner's device
// that sees every workspace
pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ui_tokens (
    id INTEGER PRIMARY KEY,
    token_hash TEXT NOT NULL UNIQUE,
    label TEXT NOT NULL,
    user_agent TEXT,
    created_at INTEGER NOT NULL,
    last_seen_at INTEGER,
    expires_at INTEGER,
    revoked_at INTEGER,
    show_private INTEGER,
    reveal_until INTEGER,
    kind TEXT NOT NULL DEFAULT 'device',
    preset TEXT DEFAULT 'owner',
    permissions TEXT,
    workspaces TEXT
);
";

/// What a key's secret starts with, so one is told from a device's token
/// where it turns up.
pub const KEY_PREFIX: &str = "ccd_";
/// The longest a key may be asked to live.
pub const MAX_KEY_DAYS: u32 = 3650;

/// How long a pairing link waits to be opened.
pub const PAIRING_MS: i64 = 3_600_000;
/// `last_seen_at` moves at most this often.
pub const SEEN_EVERY_MS: i64 = 60_000;
/// Revoked and expired rows linger this long, then go.
const KEEP_DEAD_MS: i64 = 7 * 86_400_000;
pub const MAX_LABEL: usize = 60;
pub const DEFAULT_LABEL: &str = "New device";

/// How a token came to whoever holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum TokenKind {
    /// Paired by a link that works for an hour.
    Device,
    /// Shown once, for a program to keep.
    Key,
}

impl TokenKind {
    /// The name the store and the API use.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Key => "key",
        }
    }

    /// The kind `name` names.
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Device, Self::Key]
            .into_iter()
            .find(|k| k.name() == name)
    }
}

/// A device's or a key's token as the panel sees it: never the secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Token {
    pub id: i64,
    pub label: String,
    pub user_agent: Option<String>,
    pub created_at: i64,
    pub last_seen_at: Option<i64>,
    /// Past it the token is dead. A device's is set while its pairing
    /// link waits to be opened and lifted by its first request; a key's
    /// is its expiry and stays.
    pub expires_at: Option<i64>,
    pub kind: TokenKind,
    /// The preset it is granted; null for a set of its own.
    pub preset: Option<Preset>,
    /// What it may do now: the preset's permissions, or its own set.
    pub codes: Vec<Permission>,
    /// The workspaces it is limited to, by name; null: it sees all of
    /// them. Nothing of another workspace is in its answers, and neither
    /// is what stands in no workspace; a name the hub does not know shows
    /// nothing.
    pub workspaces: Option<Vec<String>>,
    /// It sees workspaces the one asking does not: their names are left
    /// out of `workspaces`. Only the list of tokens says so.
    pub sees_more: bool,
    /// The token of the request that listed it.
    pub current: bool,
    /// A key past its expiry when it was listed: it works again once it
    /// is renewed, while its row is kept. Only [`list`] says so; a token
    /// in any other answer works.
    pub ended: bool,
    /// The device shows private projects (its own setting).
    pub show_private: bool,
    /// It shows them for now, until then: a reveal (ms).
    pub reveal_until: Option<i64>,
}

impl Token {
    /// Whether the device sees private projects at `now`.
    pub fn shows_private(&self, now: i64) -> bool {
        self.show_private || self.reveal_until.is_some_and(|until| until > now)
    }

    /// What the token is granted.
    pub fn grant(&self) -> Grant {
        match self.preset {
            Some(preset) => Grant::Preset(preset),
            None => Grant::of(self.codes.iter().copied()),
        }
    }

    /// Whether its pairing link still waits to be opened.
    pub fn unclaimed(&self) -> bool {
        self.kind == TokenKind::Device && self.expires_at.is_some()
    }

    /// Whether it still works at `now`, as far as its expiry goes: a key
    /// before its end, a pairing link within its hour.
    pub fn live(&self, now: i64) -> bool {
        self.expires_at.is_none_or(|at| at > now)
    }
}

/// The longest a reveal lasts.
pub const REVEAL_MAX_MS: i64 = 60 * 60_000;

const COLUMNS: &str = "id, label, user_agent, created_at, last_seen_at, expires_at, show_private, \
    reveal_until, kind, preset, permissions, workspaces";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Token> {
    let grant = stored_grant(
        r.get::<_, Option<String>>(9)?.as_deref(),
        r.get::<_, Option<String>>(10)?.as_deref(),
    );
    Ok(Token {
        id: r.get(0)?,
        label: r.get(1)?,
        user_agent: r.get(2)?,
        created_at: r.get(3)?,
        last_seen_at: r.get(4)?,
        expires_at: r.get(5)?,
        // NOTE: a kind this version does not know is no pairing link: its expiry stays
        kind: TokenKind::parse(&r.get::<_, String>(8)?).unwrap_or(TokenKind::Key),
        preset: grant.preset(),
        codes: grant.codes(),
        workspaces: stored_limit(r.get::<_, Option<String>>(11)?.as_deref()),
        sees_more: false,
        current: false,
        ended: false,
        show_private: r.get::<_, Option<bool>>(6)?.unwrap_or(false),
        reveal_until: r.get(7)?,
    })
}

/// The grant the `preset` and `permissions` columns hold. What this
/// version does not know grants nothing: a preset's name, a code, a row
/// with neither.
fn stored_grant(preset: Option<&str>, permissions: Option<&str>) -> Grant {
    match preset {
        Some(name) => Preset::parse(name).map_or_else(|| Grant::of([]), Grant::Preset),
        None => Grant::of(
            permissions
                .and_then(|json| serde_json::from_str::<Vec<String>>(json).ok())
                .unwrap_or_default()
                .iter()
                .filter_map(|code| Permission::parse(code)),
        ),
    }
}

/// The limit the `workspaces` column holds: none (all of them) when it is
/// empty, the names otherwise. What is no list of names limits the token
/// to nothing.
fn stored_limit(workspaces: Option<&str>) -> Option<Vec<String>> {
    workspaces.map(|json| serde_json::from_str::<Vec<String>>(json).unwrap_or_default())
}

/// The `workspaces` column for a limit: its names once each, in order.
fn limit_column(workspaces: Option<&[String]>) -> Option<String> {
    workspaces.map(|names| {
        let names: BTreeSet<&str> = names.iter().map(String::as_str).collect();
        serde_json::to_string(&names).expect("names are strings")
    })
}

/// What a new token is given: what it may do, and the workspaces it is
/// limited to (none: it sees all of them). A grant alone is a token that
/// sees every workspace.
#[derive(Debug, Clone, Copy)]
pub struct Terms<'a> {
    pub grant: &'a Grant,
    pub workspaces: Option<&'a [String]>,
}

impl<'a> From<&'a Grant> for Terms<'a> {
    fn from(grant: &'a Grant) -> Self {
        Self {
            grant,
            workspaces: None,
        }
    }
}

/// The `preset` and `permissions` columns for `grant`.
fn grant_columns(grant: &Grant) -> (Option<&'static str>, Option<String>) {
    match grant {
        Grant::Preset(preset) => (Some(preset.name()), None),
        Grant::Codes(codes) => {
            let codes: BTreeSet<&str> = codes.iter().map(|p| p.code()).collect();
            (
                None,
                Some(serde_json::to_string(&codes).expect("codes are strings")),
            )
        }
    }
}

/// A label as stored: trimmed, at most `MAX_LABEL` characters; `None`
/// when empty.
pub fn label(raw: &str) -> Option<String> {
    let label: String = raw.trim().chars().take(MAX_LABEL).collect();
    (!label.is_empty()).then_some(label)
}

/// Hex SHA-256 of a secret, what the table holds.
pub fn hash(secret: &str) -> String {
    digest::digest(&digest::SHA256, secret.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 32 random bytes as text, what a secret is made of.
fn random() -> Result<String> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow!("no randomness for a token"))?;
    Ok(B64.encode(bytes))
}

fn insert(
    conn: &Connection,
    kind: TokenKind,
    secret: &str,
    label: &str,
    terms: Terms<'_>,
    expires_at: Option<i64>,
    now: i64,
) -> Result<Token> {
    let (preset, permissions) = grant_columns(terms.grant);
    conn.execute(
        "INSERT INTO ui_tokens
            (token_hash, label, created_at, expires_at, kind, preset, permissions, workspaces)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            hash(secret),
            label,
            now,
            expires_at,
            kind.name(),
            preset,
            permissions,
            limit_column(terms.workspaces)
        ],
    )?;
    get(conn, conn.last_insert_rowid())?.context("token vanished")
}

/// Mints a token for a new device: the row and the secret, which only
/// this call ever returns. The link is dead in `PAIRING_MS` unless a
/// request claims it. `terms` is a grant (the device then sees every
/// workspace) or [`Terms`].
pub fn mint<'a>(
    conn: &Connection,
    label: &str,
    terms: impl Into<Terms<'a>>,
    now: i64,
) -> Result<(Token, String)> {
    let secret = random()?;
    let token = insert(
        conn,
        TokenKind::Device,
        &secret,
        label,
        terms.into(),
        Some(now + PAIRING_MS),
        now,
    )?;
    Ok((token, secret))
}

/// Mints a key: the row and the secret (`ccd_…`), which only this call
/// ever returns. It works at once and until `expires_at` (ms), or until
/// it is revoked when there is none. `terms` is a grant (the key then sees
/// every workspace) or [`Terms`].
pub fn mint_key<'a>(
    conn: &Connection,
    label: &str,
    terms: impl Into<Terms<'a>>,
    expires_at: Option<i64>,
    now: i64,
) -> Result<(Token, String)> {
    let secret = format!("{KEY_PREFIX}{}", random()?);
    let token = insert(
        conn,
        TokenKind::Key,
        &secret,
        label,
        terms.into(),
        expires_at,
        now,
    )?;
    Ok((token, secret))
}

pub fn get(conn: &Connection, id: i64) -> Result<Option<Token>> {
    Ok(conn
        .prepare_cached(&format!("SELECT {COLUMNS} FROM ui_tokens WHERE id = ?1"))?
        .query_row([id], row)
        .optional()?)
}

/// The token with that id unless it is revoked: a live one, or one past
/// its expiry whose row is still kept ([`Token::live`] tells them apart).
pub fn kept(conn: &Connection, id: i64) -> Result<Option<Token>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM ui_tokens WHERE id = ?1 AND revoked_at IS NULL"
        ))?
        .query_row([id], row)
        .optional()?)
}

/// The live token behind `secret`: not revoked, and neither an unclaimed
/// link past its hour nor a key past its expiry.
pub fn lookup(conn: &Connection, secret: &str, now: i64) -> Result<Option<Token>> {
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM ui_tokens WHERE token_hash = ?1 AND revoked_at IS NULL
                AND (expires_at IS NULL OR expires_at > ?2)"
        ))?
        .query_row(params![hash(secret), now], row)
        .optional()?)
}

/// Sets whether the device shows private projects; a reveal ends with it.
/// Returns whether the device exists.
pub fn set_show_private(conn: &Connection, id: i64, show: bool) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE ui_tokens SET show_private = ?2, reveal_until = NULL
            WHERE id = ?1 AND revoked_at IS NULL",
        params![id, show],
    )? > 0)
}

/// Shows private projects on the device until `until` (ms), or ends a
/// reveal (`None`). Returns whether the device exists.
pub fn reveal(conn: &Connection, id: i64, until: Option<i64>) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE ui_tokens SET reveal_until = ?2 WHERE id = ?1 AND revoked_at IS NULL",
        params![id, until],
    )? > 0)
}

/// Records a use: a device's pairing expiry clears (a key's expiry
/// stays), the seen stamp and the user agent move.
pub fn touch(conn: &Connection, id: i64, user_agent: Option<&str>, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE ui_tokens SET last_seen_at = ?2, user_agent = ?3,
                expires_at = CASE WHEN kind = 'device' THEN NULL ELSE expires_at END
            WHERE id = ?1 AND revoked_at IS NULL",
        params![id, now, user_agent],
    )?;
    Ok(())
}

/// The tokens in the order they were added: paired devices, links still
/// waiting to be opened, and keys. A key past its expiry is listed for as
/// long as its row is kept ([`prune`]), marked [`Token::ended`]: what
/// [`renew`] and [`revoke`] still take. A link past its hour is not: it
/// only goes.
pub fn list(conn: &Connection, now: i64) -> Result<Vec<Token>> {
    // NOTE: as `touch` tells them apart: whatever is no device keeps an expiry
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM ui_tokens WHERE revoked_at IS NULL
            AND (expires_at IS NULL OR expires_at > ?1 OR kind <> 'device') ORDER BY id"
    ))?;
    let mut rows: Vec<Token> = stmt
        .query_map([now], row)?
        .collect::<rusqlite::Result<_>>()?;
    for token in &mut rows {
        token.ended = !token.live(now);
    }
    Ok(rows)
}

/// `None` when no live token has that id.
pub fn relabel(conn: &Connection, id: i64, label: &str, now: i64) -> Result<Option<Token>> {
    let changed = conn.execute(
        "UPDATE ui_tokens SET label = ?2 WHERE id = ?1 AND revoked_at IS NULL
            AND (expires_at IS NULL OR expires_at > ?3)",
        params![id, label, now],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    get(conn, id)
}

/// Gives the token another grant: what it may do from its next request
/// on. `None` when no live token has that id.
pub fn regrant(conn: &Connection, id: i64, grant: &Grant, now: i64) -> Result<Option<Token>> {
    let (preset, permissions) = grant_columns(grant);
    let changed = conn.execute(
        "UPDATE ui_tokens SET preset = ?2, permissions = ?3 WHERE id = ?1 AND revoked_at IS NULL
            AND (expires_at IS NULL OR expires_at > ?4)",
        params![id, preset, permissions, now],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    get(conn, id)
}

/// Limits the token to `workspaces`, or lifts its limit (`None`): what it
/// sees from its next request on. `None` when no live token has that id.
pub fn limit(
    conn: &Connection,
    id: i64,
    workspaces: Option<&[String]>,
    now: i64,
) -> Result<Option<Token>> {
    let changed = conn.execute(
        "UPDATE ui_tokens SET workspaces = ?2 WHERE id = ?1 AND revoked_at IS NULL
            AND (expires_at IS NULL OR expires_at > ?3)",
        params![id, limit_column(workspaces), now],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    get(conn, id)
}

/// Gives a key a new expiry (ms), or none: it then lives until it is
/// revoked. A key past its expiry works again while its row is kept (a
/// week); a revoked one stays revoked. `None` when no such key has that
/// id: a device's token is not renewed.
pub fn renew(conn: &Connection, id: i64, expires_at: Option<i64>) -> Result<Option<Token>> {
    // NOTE: as `touch` tells them apart: whatever is no device keeps an expiry
    let changed = conn.execute(
        "UPDATE ui_tokens SET expires_at = ?2
            WHERE id = ?1 AND revoked_at IS NULL AND kind <> 'device'",
        params![id, expires_at],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    get(conn, id)
}

/// Revokes the token and drops the device's push subscriptions; how many
/// went, or `None` when no live token has that id.
pub fn revoke(conn: &Connection, id: i64, now: i64) -> Result<Option<usize>> {
    let changed = conn.execute(
        "UPDATE ui_tokens SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
        params![id, now],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    let dropped = conn.execute("DELETE FROM push_subscriptions WHERE token_id = ?1", [id])?;
    Ok(Some(dropped))
}

/// Drops revoked tokens, dead pairing links and expired keys after a
/// week; an expired key's push subscriptions go at once, as a revoked
/// one's do.
pub fn prune(conn: &Connection, now: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM push_subscriptions WHERE token_id IN
            (SELECT id FROM ui_tokens WHERE expires_at IS NOT NULL AND expires_at <= ?1)",
        [now],
    )?;
    conn.execute(
        "DELETE FROM ui_tokens WHERE revoked_at < ?1
            OR (expires_at IS NOT NULL AND expires_at < ?1)",
        [now - KEEP_DEAD_MS],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
