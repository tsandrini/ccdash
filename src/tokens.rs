//! Tokens for the web UI and API, shown once and kept as a SHA-256 hash.
//! A **device**'s is minted at pairing: its link lives an hour unless a
//! request claims it. A **key** is for a program (`ccd_…`): no link, and
//! it lives until its expiry, if it has one, and can be renewed, also
//! past that expiry while its row is kept (it is listed as ended). Each is
//! granted a preset or a set of permissions of its own
//! (`crate::permissions`), which can be changed. Revoking a token drops
//! its push subscriptions with it. The configured `token_file` stays the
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
use ts_rs::TS;

use crate::permissions::{Grant, Permission, Preset};

// NOTE: `kind`, `preset` and `permissions` are added to older databases by
// `store::ADDED_COLUMNS` with these defaults: a token from before is an owner's device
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
    permissions TEXT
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
    reveal_until, kind, preset, permissions";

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
    grant: &Grant,
    expires_at: Option<i64>,
    now: i64,
) -> Result<Token> {
    let (preset, permissions) = grant_columns(grant);
    conn.execute(
        "INSERT INTO ui_tokens (token_hash, label, created_at, expires_at, kind, preset, permissions)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            hash(secret),
            label,
            now,
            expires_at,
            kind.name(),
            preset,
            permissions
        ],
    )?;
    get(conn, conn.last_insert_rowid())?.context("token vanished")
}

/// Mints a token for a new device: the row and the secret, which only
/// this call ever returns. The link is dead in `PAIRING_MS` unless a
/// request claims it.
pub fn mint(conn: &Connection, label: &str, grant: &Grant, now: i64) -> Result<(Token, String)> {
    let secret = random()?;
    let token = insert(
        conn,
        TokenKind::Device,
        &secret,
        label,
        grant,
        Some(now + PAIRING_MS),
        now,
    )?;
    Ok((token, secret))
}

/// Mints a key: the row and the secret (`ccd_…`), which only this call
/// ever returns. It works at once and until `expires_at` (ms), or until
/// it is revoked when there is none.
pub fn mint_key(
    conn: &Connection,
    label: &str,
    grant: &Grant,
    expires_at: Option<i64>,
    now: i64,
) -> Result<(Token, String)> {
    let secret = format!("{KEY_PREFIX}{}", random()?);
    let token = insert(conn, TokenKind::Key, &secret, label, grant, expires_at, now)?;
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
mod tests {
    use super::*;
    use crate::push;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute_batch(push::SCHEMA).unwrap();
        conn
    }

    #[test]
    fn labels_are_trimmed_and_bounded() {
        assert_eq!(label("  Phone "), Some("Phone".into()));
        assert_eq!(label(" \n"), None);
        assert_eq!(label(&"x".repeat(100)).unwrap().chars().count(), MAX_LABEL);
    }

    #[test]
    fn tokens_are_minted_claimed_expired_and_revoked() {
        let conn = db();
        let (token, secret) = mint(&conn, "Phone", &Grant::OWNER, 1_000).unwrap();
        assert_eq!(secret.len(), 43);
        assert_eq!(
            (token.kind, token.preset, token.grant()),
            (TokenKind::Device, Some(Preset::Owner), Grant::OWNER)
        );
        assert_eq!(token.expires_at, Some(1_000 + PAIRING_MS));
        assert!(
            !conn
                .query_row("SELECT token_hash FROM ui_tokens", [], |r| r
                    .get::<_, String>(0))
                .unwrap()
                .contains(&secret)
        );
        assert_eq!(lookup(&conn, "wrong", 2_000).unwrap(), None);
        assert_eq!(lookup(&conn, &secret, 2_000).unwrap().unwrap().id, token.id);
        // an unclaimed link dies after the hour
        assert_eq!(lookup(&conn, &secret, 1_000 + PAIRING_MS).unwrap(), None);
        assert!(list(&conn, 1_000 + PAIRING_MS).unwrap().is_empty());
        // a claimed one lives on
        touch(&conn, token.id, Some("Firefox"), 2_000).unwrap();
        let seen = lookup(&conn, &secret, 1_000 + 2 * PAIRING_MS)
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                seen.expires_at,
                seen.last_seen_at,
                seen.user_agent.as_deref()
            ),
            (None, Some(2_000), Some("Firefox"))
        );
        let renamed = relabel(&conn, token.id, "Pixel", 3_000).unwrap().unwrap();
        assert_eq!(renamed.label, "Pixel");
        assert_eq!(relabel(&conn, 99, "x", 3_000).unwrap(), None);

        // revoking drops the device's push subscriptions, no one else's
        push::subscribe(&conn, &sub("https://p/1"), None, Some(token.id), 3_000).unwrap();
        push::subscribe(&conn, &sub("https://p/2"), None, None, 3_000).unwrap();
        assert_eq!(revoke(&conn, token.id, 4_000).unwrap(), Some(1));
        assert_eq!(revoke(&conn, token.id, 4_000).unwrap(), None);
        assert_eq!(lookup(&conn, &secret, 4_000).unwrap(), None);
        assert!(list(&conn, 4_000).unwrap().is_empty());
        let left = push::subscriptions(&conn).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].endpoint, "https://p/2");

        // the revoked row and a dead link go after a week
        mint(&conn, "Never opened", &Grant::OWNER, 5_000).unwrap();
        let (kept, secret) = mint(&conn, "Kept", &Grant::OWNER, 5_000).unwrap();
        touch(&conn, kept.id, None, 5_500).unwrap();
        prune(&conn, 5_000 + PAIRING_MS).unwrap();
        assert_eq!(count(&conn), 3);
        prune(&conn, 5_001 + PAIRING_MS + KEEP_DEAD_MS).unwrap();
        assert_eq!(count(&conn), 1);
        assert!(lookup(&conn, &secret, 6_000).unwrap().is_some());
    }

    fn count(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM ui_tokens", [], |r| r.get(0))
            .unwrap()
    }

    fn sub(endpoint: &str) -> push::Subscribe {
        push::Subscribe {
            endpoint: endpoint.into(),
            keys: push::SubscribeKeys {
                p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
                auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
            },
        }
    }

    #[test]
    fn a_key_is_shown_once_kept_as_a_hash_and_lives_until_its_expiry() {
        let conn = db();
        let grant = Grant::Preset(Preset::ReadOnly);
        let (key, secret) = mint_key(&conn, "dev panel", &grant, Some(10_000), 1_000).unwrap();
        assert!(secret.starts_with(KEY_PREFIX) && secret.len() == KEY_PREFIX.len() + 43);
        assert_eq!(
            (key.kind, key.preset, key.expires_at),
            (TokenKind::Key, Some(Preset::ReadOnly), Some(10_000))
        );
        assert_eq!(key.codes, Preset::ReadOnly.codes());
        assert!(!key.unclaimed());
        // only the hash is kept: nothing in the row holds the secret or its random part
        let random = secret.strip_prefix(KEY_PREFIX).unwrap();
        let kept: String = conn
            .query_row(
                "SELECT group_concat(quote(token_hash) || quote(label) || quote(preset)
                    || quote(permissions) || quote(user_agent), ' ') FROM ui_tokens",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(kept.contains(&hash(&secret)));
        assert!(!kept.contains(&secret) && !kept.contains(random));
        assert_eq!(lookup(&conn, random, 2_000).unwrap(), None);

        // a use does not lift a key's expiry, as it lifts a pairing link's
        assert_eq!(lookup(&conn, &secret, 2_000).unwrap().unwrap().id, key.id);
        touch(&conn, key.id, Some("node"), 2_000).unwrap();
        let used = lookup(&conn, &secret, 9_999).unwrap().unwrap();
        assert_eq!(
            (used.expires_at, used.last_seen_at),
            (Some(10_000), Some(2_000))
        );
        assert_eq!(list(&conn, 9_999).unwrap().len(), 1);
        assert_eq!(lookup(&conn, &secret, 10_000).unwrap(), None);
        // it no longer works, and is still listed: as ended
        assert!(list(&conn, 10_000).unwrap()[0].ended);

        // expired, its push subscriptions go at the next pass; the row a week later
        push::subscribe(&conn, &sub("https://p/key"), None, Some(key.id), 3_000).unwrap();
        prune(&conn, 9_999).unwrap();
        assert_eq!(push::subscriptions(&conn).unwrap().len(), 1);
        prune(&conn, 10_000).unwrap();
        assert!(push::subscriptions(&conn).unwrap().is_empty());
        assert_eq!(count(&conn), 1);
        prune(&conn, 10_001 + KEEP_DEAD_MS).unwrap();
        assert_eq!(count(&conn), 0);

        // without an expiry it lives until it is revoked
        let (forever, secret) = mint_key(&conn, "ci", &Grant::OWNER, None, 1_000).unwrap();
        assert_eq!(forever.expires_at, None);
        touch(&conn, forever.id, None, 2_000).unwrap();
        assert!(lookup(&conn, &secret, i64::MAX).unwrap().is_some());
        assert_eq!(revoke(&conn, forever.id, 3_000).unwrap(), Some(0));
        assert_eq!(lookup(&conn, &secret, 3_000).unwrap(), None);
    }

    #[test]
    fn the_list_keeps_an_ended_key_and_drops_a_dead_link() {
        let conn = db();
        let reads = Grant::Preset(Preset::ReadOnly);
        let (key, secret) = mint_key(&conn, "ci", &reads, Some(10_000), 1_000).unwrap();
        let (forever, _) = mint_key(&conn, "cron", &reads, None, 1_000).unwrap();
        let (link, _) = mint(&conn, "Phone", &Grant::OWNER, 1_000).unwrap();
        let (paired, _) = mint(&conn, "Tablet", &Grant::OWNER, 1_000).unwrap();
        touch(&conn, paired.id, None, 2_000).unwrap();
        let listed = |now: i64| -> Vec<(i64, bool)> {
            list(&conn, now)
                .unwrap()
                .iter()
                .map(|t| (t.id, t.ended))
                .collect()
        };

        // before its end the key works, and the link waits to be opened
        let all = [key.id, forever.id, link.id, paired.id];
        assert_eq!(listed(9_999), all.map(|id| (id, false)));
        // at its end the key stays, marked; nothing else is
        assert_eq!(
            listed(10_000),
            [
                (key.id, true),
                (forever.id, false),
                (link.id, false),
                (paired.id, false)
            ]
        );
        assert_eq!(lookup(&conn, &secret, 10_000).unwrap(), None);
        // only the list marks it: the row itself is the key as it was made
        assert!(!kept(&conn, key.id).unwrap().unwrap().ended);
        // a link past its hour is not listed, though its row is kept as long
        let later = 1_000 + PAIRING_MS;
        assert_eq!(
            listed(later),
            [(key.id, true), (forever.id, false), (paired.id, false)]
        );
        assert!(kept(&conn, link.id).unwrap().is_some());

        // renewed, it is listed as working again
        renew(&conn, key.id, Some(later + 5_000)).unwrap().unwrap();
        assert_eq!(listed(later)[0], (key.id, false));
        assert_eq!(listed(later + 5_000)[0], (key.id, true));
        // an ended key is revoked as any other, and then gone from the list
        assert_eq!(revoke(&conn, key.id, later + 6_000).unwrap(), Some(0));
        assert_eq!(
            listed(later + 6_000),
            [(forever.id, false), (paired.id, false)]
        );

        // listed until its row goes, a week after its end
        let (old, _) = mint_key(&conn, "old", &reads, Some(20_000), 1_000).unwrap();
        prune(&conn, 20_000 + KEEP_DEAD_MS).unwrap();
        assert!(listed(20_000 + KEEP_DEAD_MS).contains(&(old.id, true)));
        prune(&conn, 20_001 + KEEP_DEAD_MS).unwrap();
        assert!(!listed(20_001 + KEEP_DEAD_MS).iter().any(|t| t.0 == old.id));
    }

    #[test]
    fn a_grant_is_kept_as_a_preset_or_as_its_own_codes() {
        use Permission::{NotesRead, SessionsRead, SessionsStop};
        let conn = db();
        let own = Grant::of([SessionsStop, SessionsRead, NotesRead]);
        let (token, _) = mint(&conn, "Tablet", &own, 1_000).unwrap();
        assert_eq!(token.preset, None);
        assert_eq!(token.codes, [SessionsRead, SessionsStop, NotesRead]);
        assert_eq!(token.grant(), own);
        let (preset, permissions): (Option<String>, Option<String>) = conn
            .query_row(
                "SELECT preset, permissions FROM ui_tokens WHERE id = ?1",
                [token.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(preset, None);
        assert_eq!(
            permissions.as_deref(),
            Some(r#"["notes:read","sessions:read","sessions:stop"]"#)
        );

        // what this version does not know grants nothing
        let nothing = Grant::of([]);
        assert_eq!(stored_grant(Some("observer"), None), nothing);
        assert_eq!(stored_grant(None, None), nothing);
        assert_eq!(stored_grant(None, Some("not json")), nothing);
        assert_eq!(
            stored_grant(None, Some(r#"["sessions:read","sessions:fly"]"#)),
            Grant::of([SessionsRead])
        );
        assert_eq!(
            stored_grant(Some("read-only"), Some(r#"["sessions:stop"]"#)),
            Grant::Preset(Preset::ReadOnly)
        );
    }

    #[test]
    fn a_grant_is_changed_and_a_key_renewed() {
        let conn = db();
        let reads = Grant::Preset(Preset::ReadOnly);
        let (key, secret) = mint_key(&conn, "ci", &reads, Some(10_000), 1_000).unwrap();

        // another grant holds from the next lookup on, a preset or a set of its own
        let own = Grant::of([Permission::SessionsRead]);
        let changed = regrant(&conn, key.id, &own, 2_000).unwrap().unwrap();
        assert_eq!((changed.preset, changed.grant()), (None, own.clone()));
        assert_eq!(lookup(&conn, &secret, 2_000).unwrap().unwrap().grant(), own);
        let back = regrant(&conn, key.id, &Grant::OWNER, 2_000)
            .unwrap()
            .unwrap();
        assert_eq!(back.preset, Some(Preset::Owner));
        let permissions: Option<String> = conn
            .query_row("SELECT permissions FROM ui_tokens", [], |r| r.get(0))
            .unwrap();
        assert_eq!(permissions, None);
        // neither a key past its expiry nor a token that is none
        assert_eq!(regrant(&conn, key.id, &own, 10_000).unwrap(), None);
        assert_eq!(regrant(&conn, 99, &own, 2_000).unwrap(), None);

        // renewed: an expired key works again, with a new expiry or none
        assert_eq!(lookup(&conn, &secret, 10_000).unwrap(), None);
        assert!(!kept(&conn, key.id).unwrap().unwrap().live(10_000));
        let renewed = renew(&conn, key.id, Some(20_000)).unwrap().unwrap();
        assert_eq!(renewed.expires_at, Some(20_000));
        assert!(renewed.live(10_000));
        assert!(lookup(&conn, &secret, 10_000).unwrap().is_some());
        let forever = renew(&conn, key.id, None).unwrap().unwrap();
        assert_eq!(forever.expires_at, None);

        // a device's expiry is its pairing hour: not renewed
        let (device, _) = mint(&conn, "Phone", &Grant::OWNER, 1_000).unwrap();
        assert_eq!(renew(&conn, device.id, Some(20_000)).unwrap(), None);
        assert_eq!(
            get(&conn, device.id).unwrap().unwrap().expires_at,
            Some(1_000 + PAIRING_MS)
        );
        // a revoked key stays revoked
        revoke(&conn, key.id, 3_000).unwrap();
        assert_eq!(renew(&conn, key.id, Some(20_000)).unwrap(), None);
        assert_eq!(kept(&conn, key.id).unwrap(), None);
        assert_eq!(lookup(&conn, &secret, 3_000).unwrap(), None);
    }

    #[test]
    fn tokens_from_before_there_were_permissions_are_an_owner_s_devices() {
        let dir = std::env::temp_dir().join(format!("ccdash-tokens-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.db");
        {
            // the table as it was, with a paired device and a link not yet opened
            let old = Connection::open(&path).unwrap();
            old.execute_batch(
                "CREATE TABLE ui_tokens (
                    id INTEGER PRIMARY KEY,
                    token_hash TEXT NOT NULL UNIQUE,
                    label TEXT NOT NULL,
                    user_agent TEXT,
                    created_at INTEGER NOT NULL,
                    last_seen_at INTEGER,
                    expires_at INTEGER,
                    revoked_at INTEGER,
                    show_private INTEGER,
                    reveal_until INTEGER
                );",
            )
            .unwrap();
            old.execute(
                "INSERT INTO ui_tokens (token_hash, label, created_at, last_seen_at, show_private)
                    VALUES (?1, 'Phone', 1000, 2000, 1)",
                [hash("paired")],
            )
            .unwrap();
            old.execute(
                "INSERT INTO ui_tokens (token_hash, label, created_at, expires_at)
                    VALUES (?1, 'Tablet', 1000, ?2)",
                params![hash("waiting"), 1_000 + PAIRING_MS],
            )
            .unwrap();
        }
        let conn = crate::store::open_writer(&path).unwrap();
        for secret in ["paired", "waiting"] {
            let token = lookup(&conn, secret, 2_000).unwrap().unwrap();
            assert_eq!(
                (token.kind, token.preset, token.grant()),
                (TokenKind::Device, Some(Preset::Owner), Grant::OWNER),
                "{secret}"
            );
            assert_eq!(token.codes, Permission::ALL);
        }
        assert!(
            lookup(&conn, "paired", 2_000)
                .unwrap()
                .unwrap()
                .show_private
        );
        // the link is still a pairing link: its first use claims it
        let waiting = lookup(&conn, "waiting", 2_000).unwrap().unwrap();
        assert!(waiting.unclaimed());
        touch(&conn, waiting.id, None, 2_000).unwrap();
        assert_eq!(get(&conn, waiting.id).unwrap().unwrap().expires_at, None);
        // a row an older hub writes into the newer table is an owner's device too
        conn.execute(
            "INSERT INTO ui_tokens (token_hash, label, created_at) VALUES (?1, 'Old hub', 3000)",
            [hash("rolled-back")],
        )
        .unwrap();
        let rolled = lookup(&conn, "rolled-back", 4_000).unwrap().unwrap();
        assert_eq!(
            (rolled.kind, rolled.grant()),
            (TokenKind::Device, Grant::OWNER)
        );
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
