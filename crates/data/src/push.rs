//! Web Push (RFC 8030) from the hub. The panel, installed on a phone or
//! open in a desktop browser, hands its subscription to
//! `/api/v1/push/subscriptions`; every
//! notification is then encrypted for that device (RFC 8291, `aes128gcm`),
//! signed with the hub's VAPID key (RFC 8292) and posted to the push
//! service. The service worker shows it with buttons that answer through
//! `/act/{key}/{action}`; a `close` message takes it down when the prompt
//! ends. Subscriptions the push service reports gone (404, 410) are
//! dropped.
//!
//! A notification is its device's own ([`Device`]): it goes to a
//! subscription only when the token it was registered with still works,
//! holds `push:manage` and the permission that reads what the notice is
//! about, and sees it (the workspaces the token is held to, the private
//! projects its device shows). It carries the buttons the token may press,
//! and their link is made for that one subscription ([`act_key`]): at the
//! click the hub checks the token again ([`Press`]). A subscription says
//! whether its device stands at the desk ([`Subscription::desk`]): the
//! notifier publishes to those and to the others at different times, and
//! a note goes to a device once.

mod send;

use std::{
    collections::{HashMap, HashSet},
    fs::OpenOptions,
    io::Write,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{
    aead, agreement, digest, hkdf, hmac,
    rand::{SecureRandom, SystemRandom},
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;
use tracing::{info, warn};

use crate::{
    TS,
    actors::Actor,
    config,
    db::{
        Id, Json, Metadata,
        record::{first, select},
    },
    fsx::ModeExt,
    notify::{Audience, Category, Note},
    permissions::{Grant, Permission},
    record,
    store::Store,
    tokens::{self, TokenRecord},
    util::{self, now_ms, truncate},
    visibility::{Private, Sight, Viewer},
    workspace::Workspaces,
};

/// One record of the default size: 4096 bytes less the tag and the
/// delimiter; push services take about that much per message.
const MAX_PLAINTEXT: usize = 4079;
const RECORD_SIZE: u32 = 4096;
const JWT_LIFETIME_SECS: i64 = 12 * 3600;
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// The hub's VAPID key pair.
pub struct Keys {
    pair: EcdsaKeyPair,
    rng: SystemRandom,
}

impl Keys {
    /// Loads the PKCS#8 key pair at `path`, generating one readable by the
    /// owner only when there is none yet.
    pub fn load_or_create(path: &Path) -> Result<Self> {
        let rng = SystemRandom::new();
        let der = match std::fs::read(path) {
            Ok(der) => der,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
                    .map_err(|_| anyhow!("generating the VAPID key pair"))?;
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir)?;
                }
                OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(path)
                    .with_context(|| format!("creating {}", path.display()))?
                    .write_all(doc.as_ref())?;
                info!("generated the VAPID key pair at {}", path.display());
                doc.as_ref().to_vec()
            }
            Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
        };
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &der, &rng)
            .map_err(|e| anyhow!("{}: {e}", path.display()))?;
        Ok(Self { pair, rng })
    }

    /// The public key as the panel's `applicationServerKey`: the
    /// uncompressed P-256 point, base64url.
    pub fn public_key(&self) -> String {
        B64.encode(self.pair.public_key().as_ref())
    }

    /// The `Authorization` header for the push service behind `endpoint`:
    /// an ES256 JWT for its origin plus the public key (RFC 8292).
    fn authorization(&self, endpoint: &str, subject: &str, now_secs: i64) -> Result<String> {
        let header = B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = json!({
            "aud": origin(endpoint)?,
            "exp": now_secs + JWT_LIFETIME_SECS,
            "sub": subject,
        });
        let input = format!("{header}.{}", B64.encode(claims.to_string()));
        let signature = self
            .pair
            .sign(&self.rng, input.as_bytes())
            .map_err(|_| anyhow!("signing the VAPID token"))?;
        Ok(format!(
            "vapid t={input}.{}, k={}",
            B64.encode(signature.as_ref()),
            self.public_key()
        ))
    }
}

/// `scheme://host[:port]` of a push endpoint: `https`, or plain `http` on
/// this machine (a fake push service while testing).
fn origin(url: &str) -> Result<String> {
    let (scheme, rest) = url
        .split_once("://")
        .context("the endpoint has no scheme")?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let loopback =
        host.starts_with("127.0.0.1") || host.starts_with("localhost") || host.starts_with("[::1]");
    if host.is_empty() || !(scheme == "https" || (scheme == "http" && loopback)) {
        bail!("the endpoint is not an https URL");
    }
    Ok(format!("{scheme}://{host}"))
}

/// Encrypts `plaintext` for the subscription's `p256dh` key and `auth`
/// secret (RFC 8291): one `aes128gcm` record, no padding.
pub fn encrypt(
    ua_public: &[u8],
    auth: &[u8],
    plaintext: &[u8],
    rng: &SystemRandom,
) -> Result<Vec<u8>> {
    let mut salt = [0u8; 16];
    rng.fill(&mut salt)?;
    let private = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, rng)?;
    let as_public = private.compute_public_key()?;
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, ua_public);
    let shared = agreement::agree_ephemeral(private, &peer, |s| s.to_vec())
        .map_err(|_| anyhow!("the subscription's key is not a P-256 point"))?;
    encrypt_with(
        &shared,
        &salt,
        as_public.as_ref(),
        ua_public,
        auth,
        plaintext,
    )
}

/// The key schedule and the record, given the ECDH result (the testable
/// half of [`encrypt`]).
fn encrypt_with(
    shared: &[u8],
    salt: &[u8; 16],
    as_public: &[u8],
    ua_public: &[u8],
    auth: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>> {
    if plaintext.len() > MAX_PLAINTEXT {
        bail!("payload too large ({} bytes)", plaintext.len());
    }
    let mut key_info = b"WebPush: info\0".to_vec();
    key_info.extend_from_slice(ua_public);
    key_info.extend_from_slice(as_public);
    let ikm = expand(
        &hkdf::Salt::new(hkdf::HKDF_SHA256, auth).extract(shared),
        &key_info,
        32,
    )?;
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(&ikm);
    let cek = expand(&prk, b"Content-Encoding: aes128gcm\0", 16)?;
    let nonce = expand(&prk, b"Content-Encoding: nonce\0", 12)?;
    let mut record = plaintext.to_vec();
    // NOTE: 0x02 marks the last record (RFC 8188 §2)
    record.push(2);
    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek)?);
    key.seal_in_place_append_tag(
        aead::Nonce::try_assume_unique_for_key(&nonce)?,
        aead::Aad::empty(),
        &mut record,
    )?;
    let mut out = Vec::with_capacity(21 + as_public.len() + record.len());
    out.extend_from_slice(salt);
    out.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    out.push(u8::try_from(as_public.len())?);
    out.extend_from_slice(as_public);
    out.extend_from_slice(&record);
    Ok(out)
}

struct Len(usize);

impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn expand(prk: &hkdf::Prk, info: &[u8], len: usize) -> Result<Vec<u8>> {
    let mut out = vec![0u8; len];
    prk.expand(&[info], Len(len))?.fill(&mut out)?;
    Ok(out)
}

/// Decodes base64 as browsers hand it out: URL-safe or standard alphabet,
/// padded or not.
fn decode(text: &str) -> Result<Vec<u8>> {
    let text: String = text
        .trim()
        .trim_end_matches('=')
        .chars()
        .map(|c| match c {
            '+' => '-',
            '/' => '_',
            c => c,
        })
        .collect();
    Ok(B64.decode(text)?)
}

/// `Topic` header: the push service replaces an undelivered message by a
/// later one with the same topic (32 URL-safe characters at most).
fn topic(seq: &str) -> String {
    let hash = digest::digest(&digest::SHA256, seq.as_bytes());
    B64.encode(hash.as_ref()).chars().take(32).collect()
}

// --- subscriptions ----------------------------------------------------------

/// What the browser's `PushSubscription.toJSON()` gives.
#[derive(Debug, Clone, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Subscribe {
    pub endpoint: String,
    pub keys: SubscribeKeys,
    /// The panel's own guess of whether the device stands at a desk (a
    /// browser that is no phone or tablet). It is the answer only until
    /// the device has one: a choice made in the settings is never
    /// overwritten by it.
    #[serde(default)]
    #[ts(optional)]
    pub desk: Option<bool>,
}

#[derive(Debug, Clone, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct SubscribeKeys {
    pub p256dh: String,
    pub auth: String,
}

impl Subscribe {
    /// Checks the endpoint and the key shapes before storing anything.
    pub fn validate(&self) -> Result<()> {
        origin(&self.endpoint)?;
        if self.endpoint.len() > 2048 {
            bail!("the endpoint is too long");
        }
        let p256dh = decode(&self.keys.p256dh).context("p256dh")?;
        if p256dh.len() != 65 || p256dh[0] != 4 {
            bail!("p256dh is not an uncompressed P-256 point");
        }
        if decode(&self.keys.auth).context("auth")?.len() != 16 {
            bail!("auth is not 16 bytes");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Subscription {
    pub id: i64,
    pub endpoint: String,
    #[serde(skip)]
    pub p256dh: String,
    #[serde(skip)]
    pub auth: String,
    pub user_agent: Option<String>,
    pub created_at: i64,
    pub last_success_at: Option<i64>,
    pub last_failure_at: Option<i64>,
    pub last_failure: Option<String>,
    /// The device token that registered it; revoking the token drops it.
    /// Null for devices on the bootstrap token.
    pub token_id: Option<i64>,
    /// The notification kinds the device wants (`Category::name`); None
    /// means every kind.
    pub categories: Option<Vec<String>>,
    /// The device stands at the desk: it is notified after
    /// `notify.desk_delay_secs`, every other after `notify.delay_secs`.
    /// False until the device says otherwise.
    pub desk: bool,
}

impl Subscription {
    /// Whether the device wants notifications of `category`.
    pub fn wants(&self, category: Category) -> bool {
        self.categories
            .as_ref()
            .is_none_or(|list| list.iter().any(|c| c == category.name()))
    }

    /// Whether the device is one of `audience`: at the desk, or not.
    pub fn among(&self, audience: Audience) -> bool {
        self.desk == (audience == Audience::Desk)
    }
}

record! {
    /// A [`Subscription`] as it is kept.
    #[derive(Debug, Clone)]
    pub struct SubscriptionRecord in "push_subscriptions" [id] {
        pub id: Id<SubscriptionRecord>,
        /// None on the hub's configured token. The row goes with its token,
        /// and is never left without one: it would hold everything.
        pub token_id: Option<Id<TokenRecord>>,
        pub endpoint: String,
        pub p256dh: String,
        pub auth: String,
        pub user_agent: Option<String>,
        pub categories: Option<Json<Vec<String>>>,
        /// None until the device said.
        pub desk: Option<bool>,
        pub last_success_at: Option<i64>,
        pub last_failure_at: Option<i64>,
        pub last_failure: Option<String>,
        pub created_at: i64,
        /// When what it wants or how it was reached last changed.
        pub updated_at: i64,
        pub metadata: Metadata,
    }
}

impl From<SubscriptionRecord> for Subscription {
    fn from(row: SubscriptionRecord) -> Self {
        Self {
            id: row.id.get(),
            endpoint: row.endpoint,
            p256dh: row.p256dh,
            auth: row.auth,
            user_agent: row.user_agent,
            created_at: row.created_at,
            last_success_at: row.last_success_at,
            last_failure_at: row.last_failure_at,
            last_failure: row.last_failure,
            token_id: row.token_id.map(Id::get),
            categories: row.categories.map(|kinds| kinds.0),
            desk: row.desk.unwrap_or(false),
        }
    }
}

/// Sets which kinds the device at `endpoint` wants (None: every kind);
/// `false` when the endpoint is unknown.
pub fn set_categories(
    conn: &Connection,
    endpoint: &str,
    categories: Option<&[String]>,
    now: i64,
) -> Result<bool> {
    let json = categories.map(serde_json::to_string).transpose()?;
    Ok(conn.execute(
        "UPDATE push_subscriptions SET categories = ?2, updated_at = ?3 WHERE endpoint = ?1",
        params![endpoint, json, now],
    )? > 0)
}

/// Whether the hub has a subscription at `endpoint`.
pub fn subscribed(conn: &Connection, endpoint: &str) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM push_subscriptions WHERE endpoint = ?1)",
        [endpoint],
        |r| r.get(0),
    )?)
}

/// Sets whether the device at `endpoint` stands at the desk; `false` when
/// the endpoint is unknown.
pub fn set_desk(conn: &Connection, endpoint: &str, desk: bool, now: i64) -> Result<bool> {
    Ok(conn.execute(
        "UPDATE push_subscriptions SET desk = ?2, updated_at = ?3 WHERE endpoint = ?1",
        params![endpoint, desk, now],
    )? > 0)
}

/// Sets what the device at `endpoint` chose for itself: its kinds
/// (`categories`; none inside: every kind) and whether it stands at the
/// desk. What is left out stays as it is. `false`, and nothing set, when
/// the endpoint is unknown.
pub fn set_prefs(
    conn: &Connection,
    endpoint: &str,
    categories: Option<Option<&[String]>>,
    desk: Option<bool>,
    now: i64,
) -> Result<bool> {
    if !subscribed(conn, endpoint)? {
        return Ok(false);
    }
    if let Some(kinds) = categories {
        set_categories(conn, endpoint, kinds, now)?;
    }
    if let Some(desk) = desk {
        set_desk(conn, endpoint, desk, now)?;
    }
    Ok(true)
}

pub fn subscriptions(conn: &Connection) -> Result<Vec<Subscription>> {
    let rows = select::<SubscriptionRecord>(conn, "ORDER BY id", [])?;
    Ok(rows.into_iter().map(Subscription::from).collect())
}

// --- devices ----------------------------------------------------------------

/// What the device behind a subscription may be told and may answer: what
/// the token it was registered with holds and sees. A subscription made on
/// the hub's configured token has no token of its own: it holds
/// everything, sees every workspace and never shows private projects.
#[derive(Debug, Clone)]
pub struct Device {
    /// What its token may do.
    pub grant: Grant,
    /// What its token sees: the workspaces it is held to, and the private
    /// projects unless its device shows them.
    sight: Sight,
    /// Its device shows private projects (its setting, or a reveal that is on).
    shows: bool,
    /// How the log names it (`key 7 "phone"`): never a secret.
    pub named: String,
    /// Who an answer from it is noted as.
    pub by: Actor,
}

/// How much of a note a device is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    /// All of it, with the buttons its token may press.
    Full,
    /// That a private session waits or is done, and no more
    /// ([`crate::notify::Content::private`]).
    Plain,
    Nothing,
}

impl Device {
    /// The device of `token` (none: the hub's configured token) at `now`,
    /// on a hub that has the workspaces `known` and the private projects
    /// `private`. Its sight is the one a request of that token gets
    /// ([`Viewer::token`]).
    fn of(token: Option<&tokens::Token>, known: &[String], private: &Private, now: i64) -> Self {
        let shows = token.is_some_and(|t| t.shows_private(now));
        let limit = token.and_then(|t| t.workspaces.as_deref());
        Self {
            grant: token.map_or(Grant::OWNER, tokens::Token::grant),
            sight: Viewer::token(shows, limit, known).sight(private),
            shows,
            named: token.map_or_else(
                || "the hub's token".to_owned(),
                // NOTE: a label is the owner's text: quoted, so it cannot break a log line
                |t| format!("{} {} {:?}", t.kind.name(), t.id, t.label),
            ),
            by: Actor::Panel(token.map(|t| t.id)),
        }
    }

    /// Whether a session of `workspace`/`project` is in the device's
    /// sight: as a request of its token would see it (one in no workspace
    /// only when the token sees all of them).
    pub fn sees(&self, workspace: Option<&str>, project: Option<&str>) -> bool {
        self.sight.sees_placed(workspace.map(|ws| (ws, project)))
    }

    /// How much of `note` the device is sent: nothing without
    /// `push:manage` or the permission that reads what the note is about,
    /// and nothing of a workspace its token is not held to, or of what
    /// stands in none for a token held to some.
    fn told(&self, note: &Note) -> Told {
        let reads = note.content.category.reads();
        if !self.grant.holds(Permission::PushManage) || !self.grant.holds(reads) {
            return Told::Nothing;
        }
        let within = match &note.place {
            Some((workspace, _)) => self.sight.sees_workspace(workspace),
            None => !self.sight.limited(),
        };
        if !within {
            Told::Nothing
        } else if note.private && !self.shows {
            Told::Plain
        } else {
            Told::Full
        }
    }
}

/// The device of `sub` at `now`; none when its token is revoked or past
/// its expiry: nothing goes to it, and no button of it is taken.
fn device_of(
    conn: &Connection,
    sub: &Subscription,
    known: &[String],
    private: &Private,
    now: i64,
) -> Result<Option<Device>> {
    Ok(match sub.token_id {
        None => Some(Device::of(None, known, private, now)),
        Some(id) => tokens::kept(conn, id)?
            .filter(|token| token.live(now))
            .map(|token| Device::of(Some(&token), known, private, now)),
    })
}

/// The subscriptions a message may go to at `now`, each with its device:
/// not those of a token that is revoked or past its expiry.
fn devices(
    conn: &Connection,
    known: &[String],
    private: &Private,
    now: i64,
) -> Result<Vec<(Subscription, Device)>> {
    let mut out = Vec::new();
    for sub in subscriptions(conn)? {
        if let Some(device) = device_of(conn, &sub, known, private, now)? {
            out.push((sub, device));
        }
    }
    Ok(out)
}

// --- buttons ----------------------------------------------------------------

/// Hex characters of a button key's proof: 16 bytes of the HMAC.
const MAC_LEN: usize = 32;

/// The proof in a button's key: an HMAC-SHA256 of the subscription (its id
/// and its endpoint, which no other subscription ever has) under the
/// prompt's own secret, cut to 16 bytes.
fn act_mac(secret: &str, id: i64, endpoint: &str) -> String {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let tag = hmac::sign(&key, format!("{id}\n{endpoint}").as_bytes());
    tag.as_ref()[..MAC_LEN / 2]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The key in the links of one prompt's buttons on one device
/// (`/act/{key}/{action}`): `<subscription>.<proof>`. It is that
/// subscription's alone, cannot be made without the prompt's secret
/// (`secret`, which never leaves the hub), and dies with the prompt.
///
/// # Examples
///
/// ```ignore
/// let key = act_key("0f3a…", &subscription); // "12.5b1c…" (32 hex characters)
/// ```
pub fn act_key(secret: &str, sub: &Subscription) -> String {
    format!("{}.{}", sub.id, act_mac(secret, sub.id, &sub.endpoint))
}

/// A notification button pressed: what `/act/{key}/{action}` was asked
/// with, and the device whose key it is as it stands now.
#[derive(Debug)]
pub struct Press {
    sub: i64,
    endpoint: String,
    mac: String,
    /// `allow`, `deny`, `always`, `o<n>`.
    pub action: String,
    /// The device behind the subscription the key names.
    pub device: Device,
}

impl Press {
    /// The subscription a button's key names and the key's proof. None for
    /// what is no such key: a link from before a device had its own (the
    /// prompt's one secret, which is taken no more), anything made up.
    pub fn parse(key: &str) -> Option<(i64, &str)> {
        let (id, mac) = key.split_once('.')?;
        let digits = !id.is_empty() && id.len() <= 18 && id.bytes().all(|b| b.is_ascii_digit());
        let hex = mac.len() == MAC_LEN && mac.bytes().all(|b| b.is_ascii_hexdigit());
        (digits && hex)
            .then(|| id.parse().ok())
            .flatten()
            .map(|id| (id, mac))
    }

    /// The press of `action` with `key`, at `now`: the subscription the
    /// key names, with its device. None when the key is none
    /// ([`Press::parse`]), no subscription has that id, or its token is
    /// revoked or past its expiry. Whether the key is a prompt's is the
    /// hub's to check ([`Press::fits`]).
    pub fn read(
        conn: &Connection,
        key: &str,
        action: &str,
        known: &[String],
        private: &Private,
        now: i64,
    ) -> Result<Option<Self>> {
        let Some((id, mac)) = Self::parse(key) else {
            return Ok(None);
        };
        let Some(sub) = first::<SubscriptionRecord>(conn, "WHERE id = ?1", [id])? else {
            return Ok(None);
        };
        let sub = Subscription::from(sub);
        Ok(
            device_of(conn, &sub, known, private, now)?.map(|device| Self {
                sub: sub.id,
                endpoint: sub.endpoint,
                mac: mac.to_owned(),
                action: action.to_owned(),
                device,
            }),
        )
    }

    /// Whether the key was made for this subscription from `secret`, a
    /// prompt's own. Compared in constant time.
    pub fn fits(&self, secret: &str) -> bool {
        let made = act_mac(secret, self.sub, &self.endpoint);
        util::constant_time_eq(made.as_bytes(), self.mac.as_bytes())
    }

    /// The subscription's id, for the log.
    pub fn subscription(&self) -> i64 {
        self.sub
    }
}

/// Adds the subscription, or refreshes the keys (and the device token) of
/// a known endpoint. Whether the device stands at the desk is taken from
/// `sub` only while the hub has no answer: for a new subscription, and for
/// one from before there was the question.
pub fn subscribe(
    conn: &Connection,
    sub: &Subscribe,
    user_agent: Option<&str>,
    token_id: Option<i64>,
    now: i64,
) -> Result<Subscription> {
    conn.execute(
        "INSERT INTO push_subscriptions
                (endpoint, p256dh, auth, user_agent, created_at, updated_at, token_id, desk)
            VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7)
            ON CONFLICT (endpoint) DO UPDATE SET p256dh = excluded.p256dh, auth = excluded.auth,
                user_agent = excluded.user_agent, token_id = excluded.token_id,
                desk = COALESCE(push_subscriptions.desk, excluded.desk),
                updated_at = excluded.updated_at, last_failure_at = NULL, last_failure = NULL",
        params![
            sub.endpoint,
            sub.keys.p256dh,
            sub.keys.auth,
            user_agent,
            now,
            token_id,
            sub.desk
        ],
    )?;
    first::<SubscriptionRecord>(conn, "WHERE endpoint = ?1", [&sub.endpoint])?
        .map(Subscription::from)
        .context("subscription vanished")
}

/// Removes the subscription; `false` when there was none.
pub fn unsubscribe(conn: &Connection, endpoint: &str) -> Result<bool> {
    Ok(conn.execute(
        "DELETE FROM push_subscriptions WHERE endpoint = ?1",
        [endpoint],
    )? > 0)
}

fn settle(conn: &Connection, id: i64, outcome: &Outcome, now: i64) -> Result<()> {
    match outcome {
        Outcome::Sent => conn.execute(
            "UPDATE push_subscriptions SET last_success_at = ?2, last_failure_at = NULL,
                last_failure = NULL, updated_at = ?2 WHERE id = ?1",
            params![id, now],
        )?,
        Outcome::Dropped { .. } => {
            conn.execute("DELETE FROM push_subscriptions WHERE id = ?1", [id])?
        }
        Outcome::Failed { error } => conn.execute(
            "UPDATE push_subscriptions SET last_failure_at = ?2, last_failure = ?3, updated_at = ?2
                WHERE id = ?1",
            params![id, now, error],
        )?,
    };
    Ok(())
}

// --- sending ----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "PushOutcome")]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    Sent,
    /// The push service no longer knows the subscription; it was deleted.
    Dropped {
        status: u16,
    },
    Failed {
        error: String,
    },
}

/// A message as it was handed to the push service's stand-in (tests).
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone)]
pub struct Sent {
    /// The subscription's endpoint: which device.
    pub endpoint: String,
    /// The payload before it is encrypted for the device.
    pub payload: Value,
}

/// Keeps every message instead of posting it (tests): what each device
/// would have been sent.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, Default)]
pub struct Recorder(Arc<Mutex<Vec<Sent>>>);

#[cfg(any(test, feature = "testing"))]
impl Recorder {
    /// Every message so far, in the order they were sent.
    pub fn sent(&self) -> Vec<Sent> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Sends messages to the stored subscriptions, each as its device may be
/// told.
pub struct Push {
    keys: Keys,
    store: Store,
    subject: String,
    ttl_secs: u64,
    /// The private projects as the hub's settings say them, and the
    /// workspaces the hub has: what a device's token sees is worked out
    /// from both at every message.
    private: watch::Receiver<Private>,
    workspaces: Workspaces,
    /// The subscriptions each shown note went to (their endpoints), by
    /// the note's `seq`: its `close` goes to those and to no other.
    shown: Mutex<HashMap<String, HashSet<String>>>,
    /// Set in tests: messages are kept there and nothing is posted.
    #[cfg(any(test, feature = "testing"))]
    recorder: Option<Recorder>,
}

impl Push {
    /// The sender. `private` follows the hub's private projects
    /// (`Hub::private_changes`), `workspaces` is the hub's table.
    pub fn new(
        keys: Keys,
        store: Store,
        cfg: &config::Push,
        public_url: &str,
        private: watch::Receiver<Private>,
        workspaces: Workspaces,
    ) -> Arc<Self> {
        Arc::new(Self {
            keys,
            store,
            subject: cfg.subject.clone().unwrap_or_else(|| public_url.to_owned()),
            ttl_secs: cfg.ttl_secs,
            private,
            workspaces,
            shown: Mutex::default(),
            #[cfg(any(test, feature = "testing"))]
            recorder: None,
        })
    }

    /// A sender that posts nothing and keeps every message in the
    /// recorder it comes with: what each device would have been sent.
    #[cfg(any(test, feature = "testing"))]
    pub fn recording(
        dir: &Path,
        store: Store,
        private: watch::Receiver<Private>,
        workspaces: Workspaces,
    ) -> (Arc<Self>, Recorder) {
        let recorder = Recorder::default();
        let push = Self {
            keys: Keys::load_or_create(&dir.join("vapid.p8")).expect("a VAPID key pair"),
            store,
            subject: "mailto:test@example.org".into(),
            ttl_secs: 60,
            private,
            workspaces,
            shown: Mutex::default(),
            recorder: Some(recorder.clone()),
        };
        (Arc::new(push), recorder)
    }

    pub fn public_key(&self) -> String {
        self.keys.public_key()
    }

    /// The subscriptions the note `seq` went to so far (their endpoints).
    fn told(&self, seq: &str) -> HashSet<String> {
        let shown = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
        shown.get(seq).cloned().unwrap_or_default()
    }

    fn send(&self, sub: &Subscription, plaintext: &[u8], urgent: bool, topic: &str) -> Outcome {
        #[cfg(any(test, feature = "testing"))]
        if let Some(recorder) = &self.recorder {
            let sent = Sent {
                endpoint: sub.endpoint.clone(),
                payload: serde_json::from_slice(plaintext).unwrap_or_default(),
            };
            recorder
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(sent);
            return Outcome::Sent;
        }
        match self.post(sub, plaintext, urgent, topic) {
            Ok((status, _)) if (200..300).contains(&status) => Outcome::Sent,
            Ok((status @ (404 | 410), _)) => Outcome::Dropped { status },
            Ok((status, text)) => Outcome::Failed {
                error: format!("status {status}: {text}"),
            },
            Err(e) => Outcome::Failed {
                error: format!("{e:#}"),
            },
        }
    }

    fn post(
        &self,
        sub: &Subscription,
        plaintext: &[u8],
        urgent: bool,
        topic: &str,
    ) -> Result<(u16, String)> {
        let ua_public = decode(&sub.p256dh)?;
        let auth = decode(&sub.auth)?;
        let body = encrypt(&ua_public, &auth, plaintext, &self.keys.rng)?;
        let authorization =
            self.keys
                .authorization(&sub.endpoint, &self.subject, now_ms() / 1000)?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .build()
            .into();
        let response = agent
            .post(&sub.endpoint)
            .header("Authorization", &authorization)
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("TTL", &self.ttl_secs.to_string())
            .header("Urgency", if urgent { "high" } else { "normal" })
            .header("Topic", topic)
            .send(body)?;
        let status = response.status().as_u16();
        let text = response.into_body().read_to_string().unwrap_or_default();
        Ok((status, truncate(text.trim(), 200)))
    }
}

/// Summarizes the outcomes as the notifier's result: an error names the
/// devices that failed, so it is logged once per distinct failure.
fn summarize(results: &[(Subscription, Outcome)]) -> Result<()> {
    let failed: Vec<String> = results
        .iter()
        .filter_map(|(sub, outcome)| match outcome {
            Outcome::Failed { error } => Some(format!(
                "{} ({}): {error}",
                sub.id,
                sub.user_agent.as_deref().unwrap_or("unknown device")
            )),
            _ => None,
        })
        .collect();
    if failed.is_empty() {
        Ok(())
    } else {
        Err(anyhow!("{}", failed.join("; ")))
    }
}

/// What `device` is sent of `note` through `sub`: the service worker's
/// `show` message, or nothing. A private project's note is told in full
/// only to a device that shows private projects; the buttons are those the
/// device's token may press, and their key is this subscription's own.
fn shaped(note: &Note, sub: &Subscription, device: &Device) -> Result<Option<Value>> {
    let content = match device.told(note) {
        Told::Nothing => return Ok(None),
        // NOTE: a device that does not show private projects learns only that one waits
        Told::Plain => note.content.private(panel_origin(&note.content.url)),
        Told::Full => note.content.granted(&device.grant),
    };
    let mut payload = serde_json::to_value(&content)?;
    payload["type"] = "show".into();
    payload["tag"] = note.seq.clone().into();
    payload["at"] = note.opened_at.into();
    if let Some(secret) = &content.secret {
        payload["key"] = act_key(secret, sub).into();
    }
    Ok(Some(payload))
}

/// `scheme://host` of a link into the panel.
fn panel_origin(url: &str) -> &str {
    let after = url.find("://").map_or(0, |i| i + 3);
    url[after..]
        .find('/')
        .map_or(url, |slash| &url[..after + slash])
}

/// A plain message for the panel's "Send a test" button.
pub fn test_payload(url: &str) -> Value {
    json!({
        "type": "show",
        "tag": "test",
        "title": "ccdash",
        "body": "Push notifications reach this device.",
        "url": url,
        "urgent": false,
        "buttons": [],
        "more": false,
    })
}

/// Logs a failure of a one-off send.
pub fn log_failures(results: &[(Subscription, Outcome)]) {
    if let Err(e) = summarize(results) {
        warn!("push: {e:#}");
    }
}

#[cfg(test)]
mod tests;
