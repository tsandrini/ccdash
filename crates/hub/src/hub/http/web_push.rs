//! Web Push (`/push`): a device's subscription, its preferences, a test
//! notification.

use std::sync::Arc;

use anyhow::Result;
use axum::{
    Extension, Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, App, Auth, user_agent};
use crate::{
    TS,
    push::{self, Push},
    util::now_ms,
};

// --- web push ---------------------------------------------------------------

impl App {
    fn push(&self) -> Result<&Arc<Push>, ApiError> {
        self.push.as_ref().ok_or(ApiError(
            StatusCode::CONFLICT,
            "web push is off in the hub's configuration".into(),
        ))
    }
}

/// Whether push is on, the key the browser subscribes with, and the
/// devices subscribed so far.
pub(super) async fn push_info(State(app): State<App>) -> Result<Json<Value>, ApiError> {
    let store = app.store.clone();
    let subscriptions = tokio::task::spawn_blocking(move || push::subscriptions(&store.reader()?))
        .await
        .map_err(anyhow::Error::from)??;
    Ok(Json(json!({
        "enabled": app.push.is_some(),
        "key": app.push.as_ref().map(|p| p.public_key()),
        "subscriptions": subscriptions,
    })))
}

/// Stores the browser's `PushSubscription` (idempotent per endpoint),
/// tied to the device's token so revoking the token drops it.
pub(super) async fn push_subscribe(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
    headers: HeaderMap,
    Json(body): Json<push::Subscribe>,
) -> Result<Json<Value>, ApiError> {
    app.push()?;
    body.validate()
        .map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")))?;
    let user_agent = user_agent(&headers);
    let now = now_ms();
    let subscription = app
        .store
        .exec(move |conn| push::subscribe(conn, &body, user_agent.as_deref(), who.device(), now))
        .await??;
    Ok(Json(json!({ "subscription": subscription })))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Unsubscribe {
    endpoint: String,
}

pub(super) async fn push_unsubscribe(
    State(app): State<App>,
    Json(body): Json<Unsubscribe>,
) -> Result<Json<Value>, ApiError> {
    let removed = app
        .store
        .exec(move |conn| push::unsubscribe(conn, &body.endpoint))
        .await??;
    Ok(Json(json!({ "removed": removed })))
}

/// Sends a plain message to every subscribed device, right away.
pub(super) async fn push_test(State(app): State<App>) -> Result<Json<Value>, ApiError> {
    let push = app.push()?;
    let results = push
        .send_all(&push::test_payload(&app.public_url), false, "test")
        .await?;
    push::log_failures(&results);
    let results: Vec<Value> = results
        .into_iter()
        .map(|(sub, outcome)| {
            let mut v = serde_json::to_value(outcome).unwrap_or_default();
            v["id"] = sub.id.into();
            v["endpoint"] = sub.endpoint.into();
            v["user_agent"] = sub.user_agent.into();
            v
        })
        .collect();
    Ok(Json(json!({ "results": results })))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct PushPrefs {
    endpoint: String,
    /// The kinds the device wants (`Category` names); null means every kind.
    categories: Option<Vec<String>>,
}

/// Sets which kinds of notification a subscribed device gets.
pub(super) async fn push_prefs(
    State(app): State<App>,
    Json(body): Json<PushPrefs>,
) -> Result<Json<Value>, ApiError> {
    app.push()?;
    if let Some(list) = &body.categories
        && let Some(bad) = list
            .iter()
            .find(|c| crate::notify::Category::parse(c).is_none())
    {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("unknown notification kind {bad:?}"),
        ));
    }
    let found = app
        .store
        .exec(move |conn| push::set_categories(conn, &body.endpoint, body.categories.as_deref()))
        .await??;
    if !found {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "the hub does not know this device's subscription; turn push off and on".into(),
        ));
    }
    Ok(Json(json!({ "ok": true })))
}
