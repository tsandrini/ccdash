//! The devices' tokens and keys (`/tokens`, `/me`): made, changed,
//! renewed, revoked; and what a device shows of the private projects
//! (`/private`).

use std::collections::BTreeSet;

use anyhow::{Context, Result};
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tracing::info;

use super::{ApiError, App, Auth, Caller, CallerKind, DAY_MS, Seen};
use crate::{
    TS,
    permissions::{Denied, Grant, Permission, Preset},
    tokens,
    util::{self, now_ms},
};

// --- devices ----------------------------------------------------------------

/// `PATCH /tokens/{id}`: a token's new label, its new grant (a preset or
/// codes), the workspaces it sees, or several of these.
// NOTE: a field it does not know is refused: a misspelt grant must not pass for a rename
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export_to = "types.ts")]
pub(crate) struct TokenChange {
    #[serde(default)]
    #[ts(optional)]
    label: Option<String>,
    /// The preset it is granted from now on.
    #[serde(default)]
    #[ts(optional, as = "Option<Preset>")]
    preset: Option<String>,
    /// A set of its own instead of a preset.
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<Permission>>")]
    codes: Option<Vec<String>>,
    /// The workspaces it sees from now on, by name; null lifts the limit
    /// (it sees all of them again). Left out, the limit stays as it is.
    #[serde(default)]
    #[ts(optional, as = "Option<Option<Vec<String>>>")]
    workspaces: Said<Vec<String>>,
}

/// A field whose `null` says something else than leaving it out: none
/// when it was not given at all, else what it was given as.
pub(super) struct Said<T>(pub(super) Option<Option<T>>);

impl<T> Default for Said<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Said<T> {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        Option::<T>::deserialize(de).map(|given| Self(Some(given)))
    }
}

/// The limit a request names for a token (`asked`: the workspaces, none
/// for all of them), for a caller that hands out only what it sees
/// itself: the names once each, or the 403 for more than that. One
/// refusal covers a workspace that is none and one out of the caller's
/// sight, and names neither. 422 for an empty list, and for a name the hub
/// does not know from a caller that sees every workspace.
fn limit_of(
    app: &App,
    caller: &Caller,
    asked: Option<Vec<String>>,
) -> Result<Result<Option<Vec<String>>, Denied>, ApiError> {
    let Some(names) = asked else {
        return Ok(match caller.limit() {
            Some(_) => Err(caller.beyond("hand out every workspace")),
            None => Ok(None),
        });
    };
    if names.is_empty() {
        return Err(unprocessable(
            "no workspaces: a limited token sees at least one (null: all of them)",
        ));
    }
    let known = app.workspaces.names();
    match caller.limit() {
        Some(own) => {
            if names
                .iter()
                .any(|name| !own.contains(name) || !known.contains(name))
            {
                return Ok(Err(caller.beyond("hand out a workspace it does not see")));
            }
        }
        None => {
            if let Some(unknown) = names.iter().find(|name| !known.contains(name)) {
                return Err(unprocessable(format!("unknown workspace {unknown:?}")));
            }
        }
    }
    let names: BTreeSet<String> = names.into_iter().collect();
    Ok(Ok(Some(names.into_iter().collect())))
}

/// `POST /tokens/{id}/renew`: a key's new life, counted from now.
#[derive(Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export_to = "types.ts")]
pub(crate) struct Renew {
    /// In days; without it the key works until it is revoked.
    #[serde(default)]
    #[ts(optional)]
    expires_in_days: Option<u32>,
}

fn unprocessable(why: impl Into<String>) -> ApiError {
    ApiError(StatusCode::UNPROCESSABLE_ENTITY, why.into())
}

/// A label as a request gave it; 422 when nothing is left of it.
fn clean_label(raw: &str) -> Result<String, ApiError> {
    tokens::label(raw).ok_or_else(|| unprocessable("the label is empty"))
}

/// The grant a request names: a preset or codes, none when it names
/// neither. 422 with the reason for both at once, a preset or a code
/// that is none, and an empty set.
fn grant_of(preset: Option<&str>, codes: Option<&[String]>) -> Result<Option<Grant>, ApiError> {
    Ok(Some(match (preset, codes) {
        (None, None) => return Ok(None),
        (Some(_), Some(_)) => return Err(unprocessable("a preset or codes, not both")),
        (Some(name), None) => Grant::Preset(Preset::parse(name).ok_or_else(|| {
            let known: Vec<&str> = Preset::ALL.iter().map(|p| p.name()).collect();
            unprocessable(format!("unknown preset {name:?}: {}", known.join(" or ")))
        })?),
        (None, Some([])) => return Err(unprocessable("no codes: a token needs at least one")),
        (None, Some(codes)) => Grant::of(
            codes
                .iter()
                .map(|code| {
                    Permission::parse(code)
                        .ok_or_else(|| unprocessable(format!("unknown permission {code:?}")))
                })
                .collect::<Result<Vec<_>, _>>()?,
        ),
    }))
}

/// When a key asked to live `days` from `now` ends (ms); none: until it
/// is revoked. 422 for a life outside 1 to [`tokens::MAX_KEY_DAYS`] days.
fn key_expiry(days: Option<u32>, now: i64) -> Result<Option<i64>, ApiError> {
    match days {
        None => Ok(None),
        Some(days) if (1..=tokens::MAX_KEY_DAYS).contains(&days) => {
            Ok(Some(now + i64::from(days) * DAY_MS))
        }
        Some(days) => Err(unprocessable(format!(
            "a key lives 1 to {} days, not {days}",
            tokens::MAX_KEY_DAYS
        ))),
    }
}

/// What the caller is and may do (`GET /me`).
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Me {
    kind: CallerKind,
    /// Its token's id and label; null on the hub's configured token.
    id: Option<i64>,
    label: Option<String>,
    /// The preset it is granted; null for a set of its own.
    preset: Option<Preset>,
    /// What it may do now.
    codes: Vec<Permission>,
    /// When a key ends (ms); null for one that does not, and for a device.
    expires_at: Option<i64>,
    /// The workspaces it is limited to, as its token names them; null: it
    /// sees all of them. One the hub no longer has shows nothing.
    workspaces: Option<Vec<String>>,
}

/// What the caller is, may do and sees: any live token may ask.
pub(super) async fn me(Extension(caller): Extension<Caller>) -> Json<Me> {
    let token = caller.token.as_deref();
    Json(Me {
        kind: caller.kind(),
        id: token.map(|t| t.id),
        label: token.map(|t| t.label.clone()),
        preset: caller.grant.preset(),
        codes: caller.grant.codes(),
        expires_at: caller.ends_at(),
        workspaces: caller.limit().map(<[String]>::to_vec),
    })
}

/// The devices and keys with a token, the caller's flagged `current`, a
/// key past its expiry flagged `ended` for as long as its row is kept (it
/// is renewed or revoked from this list); `bootstrap` when the caller is
/// on the configured token instead. Of a token that sees more than the
/// caller, only the workspaces the caller sees itself are named
/// (`sees_more`).
pub(super) async fn devices(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
    Extension(caller): Extension<Caller>,
) -> Result<Json<Value>, ApiError> {
    let store = app.store.clone();
    let now = now_ms();
    let mut list = tokio::task::spawn_blocking(move || tokens::list(&store.reader()?, now))
        .await
        .map_err(anyhow::Error::from)??;
    for token in &mut list {
        token.current = who == Auth::Device(token.id);
        if !caller.sees_all_of(token.workspaces.as_deref()) {
            token.sees_more = true;
            let own = caller.limit().unwrap_or_default();
            if let Some(names) = &mut token.workspaces {
                names.retain(|name| own.contains(name));
            }
        }
    }
    Ok(Json(json!({
        "tokens": list,
        "bootstrap": who == Auth::Bootstrap,
    })))
}

/// Why a device's token takes no expiry of its own.
const NO_EXPIRY: &str =
    "a device's token does not expire, it is revoked: only a key takes an expiry";

/// `POST /tokens`: a new device or a new key, and what it may do.
#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct NewToken {
    label: String,
    /// A device, paired by a link (the default), or a key, shown once.
    #[serde(default)]
    #[ts(optional, as = "Option<tokens::TokenKind>")]
    kind: Option<String>,
    /// The preset it is granted; `owner` when no `codes` are given either.
    #[serde(default)]
    #[ts(optional, as = "Option<Preset>")]
    preset: Option<String>,
    /// A set of its own instead of a preset.
    #[serde(default)]
    #[ts(optional, as = "Option<Vec<Permission>>")]
    codes: Option<Vec<String>>,
    /// A key's life in days; without it the key works until it is revoked.
    #[serde(default)]
    #[ts(optional)]
    expires_in_days: Option<u32>,
    /// The workspaces it sees, by name; null for all of them. Left out,
    /// it sees what the caller sees.
    #[serde(default)]
    #[ts(optional, as = "Option<Option<Vec<String>>>")]
    workspaces: Said<Vec<String>>,
}

impl NewToken {
    /// What the token is to be: its kind, its grant and, for a key, when
    /// it ends. 422 with the reason for what is none of these.
    fn parsed(&self, now: i64) -> Result<(tokens::TokenKind, Grant, Option<i64>), ApiError> {
        let kind = match self.kind.as_deref() {
            None => tokens::TokenKind::Device,
            Some(name) => tokens::TokenKind::parse(name)
                .ok_or_else(|| unprocessable(format!("unknown kind {name:?}: device or key")))?,
        };
        let grant =
            grant_of(self.preset.as_deref(), self.codes.as_deref())?.unwrap_or(Grant::OWNER);
        let expires_at = match (kind, self.expires_in_days) {
            (tokens::TokenKind::Device, Some(_)) => return Err(unprocessable(NO_EXPIRY)),
            (_, days) => key_expiry(days, now)?,
        };
        Ok((kind, grant, expires_at))
    }
}

/// Mints a token. For a new device: the address to open (the token in its
/// fragment, shown this once) and its QR code; unopened, it dies in an
/// hour. For a key: the secret, shown this once, and no link. The caller
/// hands out only what it holds itself, and only the workspaces it sees
/// itself: 403 names the codes it lacks, and no workspace.
pub(super) async fn mint(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Json(body): Json<NewToken>,
) -> Result<Response, ApiError> {
    let label = clean_label(&body.label)?;
    let now = now_ms();
    let (kind, grant, expires_at) = body.parsed(now)?;
    let lacks = caller.lacks_of(&grant);
    if !lacks.is_empty() {
        return Ok(caller
            .refused("grant that", grant.codes(), lacks)
            .into_response());
    }
    let workspaces = match body.workspaces.0 {
        None => caller.limit().map(<[String]>::to_vec),
        Some(asked) => match limit_of(&app, &caller, asked)? {
            Ok(limit) => limit,
            Err(denied) => return Ok(denied.into_response()),
        },
    };
    let (token, secret) = app
        .store
        .exec(move |conn| {
            let terms = tokens::Terms {
                grant: &grant,
                workspaces: workspaces.as_deref(),
            };
            match kind {
                tokens::TokenKind::Device => tokens::mint(conn, &label, terms, now),
                tokens::TokenKind::Key => tokens::mint_key(conn, &label, terms, expires_at, now),
            }
        })
        .await??;
    Ok(match kind {
        tokens::TokenKind::Device => {
            let url = util::web_url(&app.public_url, &secret);
            let svg = util::qr_svg(&url)?;
            Json(json!({ "token": token, "url": url, "svg": svg }))
        }
        tokens::TokenKind::Key => Json(json!({ "token": token, "secret": secret })),
    }
    .into_response())
}

/// Why a caller does not get at another token.
enum Unreachable {
    /// No token has that id, or it is revoked (or, for a change, expired).
    Missing,
    /// It holds what the caller does not: its codes, and those the
    /// caller lacks.
    Above(Vec<Permission>, Vec<Permission>),
    /// It sees a workspace the caller does not.
    Beyond,
    /// What was asked is not done to a token of its kind.
    Unfit(&'static str),
}

impl Unreachable {
    /// The answer to `caller`, who meant to `what` ("change", "revoke").
    fn answer(self, caller: &Caller, what: &str) -> Response {
        match self {
            Self::Missing => {
                ApiError(StatusCode::NOT_FOUND, "no such device".into()).into_response()
            }
            Self::Above(holds, lacks) => caller
                .refused(&format!("{what} a token that holds more"), holds, lacks)
                .into_response(),
            Self::Beyond => caller
                .beyond(&format!("{what} a token that sees more"))
                .into_response(),
            Self::Unfit(why) => unprocessable(why).into_response(),
        }
    }
}

/// The token `id` for a caller that may change or revoke it: one it could
/// have made itself, so one whose codes are all among its own and that
/// sees no workspace the caller does not.
fn reachable(
    conn: &rusqlite::Connection,
    caller: &Caller,
    id: i64,
) -> Result<Result<tokens::Token, Unreachable>> {
    let Some(token) = tokens::kept(conn, id)? else {
        return Ok(Err(Unreachable::Missing));
    };
    let lacks = caller.lacks_of(&token.grant());
    Ok(if !lacks.is_empty() {
        Err(Unreachable::Above(token.codes, lacks))
    } else if !caller.sees_all_of(token.workspaces.as_deref()) {
        Err(Unreachable::Beyond)
    } else {
        Ok(token)
    })
}

/// Renames a token, gives it another grant, limits it to other workspaces
/// or lifts its limit. The caller changes only a token it could have made
/// itself, gives it only what it holds itself and only the workspaces it
/// sees itself (so only a caller that sees all lifts a limit): 403 names
/// the codes it lacks, and no workspace. When the grant or the limit
/// changed, a stream the token holds open ends, so its panel asks again
/// what it may do and see.
pub(super) async fn change_token(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
    Json(body): Json<TokenChange>,
) -> Result<Response, ApiError> {
    let label = body.label.as_deref().map(clean_label).transpose()?;
    let grant = grant_of(body.preset.as_deref(), body.codes.as_deref())?;
    if label.is_none() && grant.is_none() && body.workspaces.0.is_none() {
        return Err(unprocessable(
            "nothing to change: a label, a preset, codes or workspaces",
        ));
    }
    if let Some(grant) = &grant {
        let lacks = caller.lacks_of(grant);
        if !lacks.is_empty() {
            return Ok(caller
                .refused("grant that", grant.codes(), lacks)
                .into_response());
        }
    }
    let limit = match body.workspaces.0 {
        None => None,
        Some(asked) => match limit_of(&app, &caller, asked)? {
            Ok(limit) => Some(limit),
            Err(denied) => return Ok(denied.into_response()),
        },
    };
    let now = now_ms();
    let regranted = grant.is_some();
    let relimited = limit.is_some();
    let who = caller.clone();
    let changed = app
        .store
        .exec(move |conn| -> Result<Result<tokens::Token, Unreachable>> {
            let tx = conn.transaction()?;
            let mut token = match reachable(&tx, &who, id)? {
                Ok(token) if token.live(now) => token,
                Ok(_) => return Ok(Err(Unreachable::Missing)),
                Err(e) => return Ok(Err(e)),
            };
            if let Some(label) = &label {
                token = tokens::relabel(&tx, id, label, now)?.context("token vanished")?;
            }
            if let Some(grant) = &grant {
                token = tokens::regrant(&tx, id, grant, now)?.context("token vanished")?;
            }
            if let Some(limit) = &limit {
                token = tokens::limit(&tx, id, limit.as_deref(), now)?.context("token vanished")?;
            }
            tx.commit()?;
            Ok(Ok(token))
        })
        .await??;
    Ok(match changed {
        Ok(token) => {
            if regranted {
                let grant = token.preset.map_or_else(
                    || {
                        let codes: Vec<&str> = token.codes.iter().map(|p| p.code()).collect();
                        codes.join(", ")
                    },
                    |preset| preset.name().to_owned(),
                );
                info!(
                    "api: {} gave the {} {} {:?} the grant {grant}",
                    caller.named(),
                    token.kind.name(),
                    token.id,
                    token.label,
                );
            }
            if relimited {
                info!(
                    "api: {} limited the {} {} {:?} to {}",
                    caller.named(),
                    token.kind.name(),
                    token.id,
                    token.label,
                    token
                        .workspaces
                        .as_ref()
                        .map_or_else(|| "every workspace".to_owned(), |names| names.join(", ")),
                );
            }
            if regranted || relimited {
                let _ = app.revoked.send(id);
            }
            Json(json!({ "token": token })).into_response()
        }
        Err(e) => e.answer(&caller, "change"),
    })
}

/// Gives a key a new expiry, counted from now (1 to 3650 days), or none.
/// One past its expiry works again while the hub still keeps it (a week);
/// a device's token is not renewed (422). The caller renews only a key it
/// could have made itself. A stream the key holds open ends, so it comes
/// back with its new end.
pub(super) async fn renew(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
    Json(body): Json<Renew>,
) -> Result<Response, ApiError> {
    let now = now_ms();
    let expires_at = key_expiry(body.expires_in_days, now)?;
    let who = caller.clone();
    let renewed = app
        .store
        .exec(move |conn| -> Result<Result<tokens::Token, Unreachable>> {
            match reachable(conn, &who, id)? {
                Ok(token) if token.kind == tokens::TokenKind::Device => {
                    Ok(Err(Unreachable::Unfit(NO_EXPIRY)))
                }
                Ok(_) => Ok(tokens::renew(conn, id, expires_at, now)?.ok_or(Unreachable::Missing)),
                Err(e) => Ok(Err(e)),
            }
        })
        .await??;
    Ok(match renewed {
        Ok(token) => {
            let _ = app.revoked.send(id);
            Json(json!({ "token": token })).into_response()
        }
        Err(e) => e.answer(&caller, "renew"),
    })
}

/// Revokes a device's token or a key and drops its push subscriptions; a
/// stream it holds open ends. The caller revokes only a token it could
/// have made itself: 403 names what it lacks.
pub(super) async fn revoke(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    let now = now_ms();
    let who = caller.clone();
    let revoked = app
        .store
        .exec(move |conn| -> Result<Result<usize, Unreachable>> {
            match reachable(conn, &who, id)? {
                Ok(_) => Ok(tokens::revoke(conn, id, now)?.ok_or(Unreachable::Missing)),
                Err(e) => Ok(Err(e)),
            }
        })
        .await??;
    Ok(match revoked {
        Ok(subscriptions) => {
            let _ = app.revoked.send(id);
            Json(json!({ "revoked": true, "subscriptions": subscriptions })).into_response()
        }
        Err(e) => e.answer(&caller, "revoke"),
    })
}

/// Ends the caller's own token, as a revoke does: any live token may,
/// whatever it holds ("Sign out"). The hub's configured token is no row
/// to revoke (409).
pub(super) async fn end_self(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
) -> Result<Json<Value>, ApiError> {
    let id = who.device().ok_or(ApiError(
        StatusCode::CONFLICT,
        "the hub's configured token is not ended here: it is the one in `http.token_file`".into(),
    ))?;
    let now = now_ms();
    let subscriptions = app
        .store
        .exec(move |conn| tokens::revoke(conn, id, now))
        .await??
        .ok_or(ApiError(StatusCode::NOT_FOUND, "no such device".into()))?;
    let _ = app.revoked.send(id);
    Ok(Json(
        json!({ "revoked": true, "subscriptions": subscriptions }),
    ))
}

/// What this device sees of private projects.
#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct PrivateView {
    /// The device shows private projects (its setting).
    show: bool,
    /// It shows them until then (ms): a reveal.
    reveal_until: Option<i64>,
    /// How many projects are private; the names only while shown.
    count: usize,
    projects: Vec<PrivateProject>,
    /// The bootstrap token: no device to set any of this for.
    shared_token: bool,
}

#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct PrivateProject {
    workspace: String,
    project: String,
}

pub(super) async fn private_view(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
    seen: Seen,
) -> Result<Json<PrivateView>, ApiError> {
    let token = match who.device() {
        Some(id) => {
            let store = app.store.clone();
            tokio::task::spawn_blocking(move || tokens::get(&store.reader()?, id))
                .await
                .map_err(anyhow::Error::from)??
        }
        None => None,
    };
    // NOTE: the count too is only of the workspaces in sight
    let mut pairs = seen.private.pairs();
    pairs.retain(|(workspace, _)| seen.sight.sees_workspace(workspace));
    Ok(Json(PrivateView {
        show: token.as_ref().is_some_and(|t| t.show_private),
        reveal_until: token
            .and_then(|t| t.reveal_until)
            .filter(|until| *until > now_ms()),
        count: pairs.len(),
        projects: if seen.shows {
            pairs
                .into_iter()
                .map(|(workspace, project)| PrivateProject { workspace, project })
                .collect()
        } else {
            Vec::new()
        },
        shared_token: who.device().is_none(),
    }))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct PrivateShow {
    show: bool,
}

/// Whether this device shows private projects; its open streams end, so
/// they come back with what it sees now.
pub(super) async fn private_put(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
    Json(body): Json<PrivateShow>,
) -> Result<Json<Value>, ApiError> {
    let id = own_device(who)?;
    app.store
        .exec(move |conn| tokens::set_show_private(conn, id, body.show, now_ms()))
        .await??;
    let _ = app.revoked.send(id);
    Ok(Json(json!({ "show": body.show })))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct Reveal {
    /// For how long; at most an hour.
    minutes: u32,
}

/// Shows private projects on this device for a while.
pub(super) async fn private_reveal(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
    Json(body): Json<Reveal>,
) -> Result<Json<Value>, ApiError> {
    let id = own_device(who)?;
    let span = (i64::from(body.minutes) * 60_000).clamp(60_000, tokens::REVEAL_MAX_MS);
    let now = now_ms();
    let until = now + span;
    app.store
        .exec(move |conn| tokens::reveal(conn, id, Some(until), now))
        .await??;
    let _ = app.revoked.send(id);
    Ok(Json(json!({ "reveal_until": until })))
}

/// Ends this device's reveal.
pub(super) async fn private_hide(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
) -> Result<Json<Value>, ApiError> {
    let id = own_device(who)?;
    let ended = app
        .store
        .exec(move |conn| tokens::reveal(conn, id, None, now_ms()))
        .await??;
    if ended {
        let _ = app.revoked.send(id);
    }
    Ok(Json(json!({ "reveal_until": null })))
}

/// The device a request came from; the shared token has none.
fn own_device(who: Auth) -> Result<i64, ApiError> {
    who.device().ok_or(ApiError(
        StatusCode::CONFLICT,
        "the shared token is no device of its own: pair this browser to set this".into(),
    ))
}
