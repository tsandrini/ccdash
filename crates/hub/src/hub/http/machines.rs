//! The machines themselves (`/machines/{host}`): suspend, lock, wake,
//! forget.

use anyhow::{Context, Result};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{ApiError, App, POWER_WAIT, Seen};
use crate::{hub::core::Cmd, machine::PowerAction};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(super) struct SuspendBody {
    /// Suspend even while sessions there work or wait on a prompt.
    force: bool,
}

/// Suspends a machine whose collector allows it (`[power] suspend`) and
/// answers with its status once it is on its way to sleep. Refused while
/// sessions work there (409): they are named only to a caller that sees
/// every session, counted to the others.
pub(super) async fn suspend_machine(
    State(app): State<App>,
    seen: Seen,
    Path(host): Path<String>,
    Json(body): Json<SuspendBody>,
) -> Result<Json<Value>, ApiError> {
    let names = seen.sight.is_clear();
    power(app, host, PowerAction::Suspend, body.force, names).await
}

/// Locks the graphical session of a machine whose collector allows it
/// (`[power] lock`).
pub(super) async fn lock_machine(
    State(app): State<App>,
    Path(host): Path<String>,
) -> Result<Json<Value>, ApiError> {
    power(app, host, PowerAction::Lock, false, false).await
}

async fn power(
    app: App,
    host: String,
    action: PowerAction,
    force: bool,
    names: bool,
) -> Result<Json<Value>, ApiError> {
    let (reply, rx) = oneshot::channel();
    app.hub
        .send(Cmd::Power {
            host,
            action,
            force,
            names,
            reply,
        })
        .await?;
    let status = tokio::time::timeout(POWER_WAIT, rx)
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::GATEWAY_TIMEOUT,
                "the machine did not answer".into(),
            )
        })?
        .context("hub stopped")?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "host": status })))
}

/// Sends wake-on-LAN magic packets to an offline machine.
pub(super) async fn wake_machine(
    State(app): State<App>,
    Path(host): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (reply, rx) = oneshot::channel();
    app.hub.send(Cmd::Wake { host, reply }).await?;
    let status = rx
        .await
        .context("hub stopped")?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "host": status })))
}

/// Drops an offline machine from the list the hub keeps; it comes back
/// when its collector connects again.
pub(super) async fn forget_machine(
    State(app): State<App>,
    Path(host): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (reply, rx) = oneshot::channel();
    app.hub.send(Cmd::ForgetHost { host, reply }).await?;
    rx.await
        .context("hub stopped")?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    // NOTE: its directories of the workspaces went with it
    crate::hub::workspaces::Keeper::from(&app).changed().await?;
    Ok(Json(json!({})))
}
