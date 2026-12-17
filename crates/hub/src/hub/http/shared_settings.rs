//! The shared settings (`/settings`): read at a scope, set, reset.

use anyhow::Result;
use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::Value;

use super::{ApiError, App, Auth, Caller, Seen};
use crate::{TS, settings, util::now_ms};

/// The scope a settings request is about: neither name is everywhere.
#[derive(Deserialize)]
pub(super) struct SettingsAt {
    workspace: Option<String>,
    project: Option<String>,
}

impl SettingsAt {
    /// 404 for a private project out of the device's sight.
    fn seen_by(&self, seen: &Seen) -> Result<(), ApiError> {
        match &self.workspace {
            Some(ws) if !seen.sight.sees(ws, self.project.as_deref()) => {
                Err(ApiError(StatusCode::NOT_FOUND, "no such project".into()))
            }
            _ => Ok(()),
        }
    }

    /// The scope the request names: 400 for names that are none, 404 for
    /// a workspace the hub does not have. A project is a directory's name
    /// in the workspace; whether a machine has it now is not asked.
    fn scope(&self, app: &App) -> Result<settings::Scope, ApiError> {
        let scope = settings::Scope::of(self.workspace.as_deref(), self.project.as_deref())
            .map_err(|why| ApiError(StatusCode::BAD_REQUEST, why))?;
        match &self.workspace {
            Some(name) if !app.workspaces.names().contains(name) => Err(ApiError(
                StatusCode::NOT_FOUND,
                format!("unknown workspace {name:?}"),
            )),
            _ => Ok(scope),
        }
    }
}

/// A shared setting's new value, and where it is set (everywhere, when
/// neither a workspace nor a project is named).
#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct SettingBody {
    #[ts(type = "unknown")]
    value: Value,
    #[serde(default)]
    workspace: Option<String>,
    #[serde(default)]
    project: Option<String>,
}

/// What a refused write answers: 404 for a setting that is none, 400 with
/// what the value should have been.
fn setting_refused(refused: settings::Refused) -> ApiError {
    match refused {
        settings::Refused::Unknown(why) => ApiError(StatusCode::NOT_FOUND, why),
        settings::Refused::Invalid(why) => ApiError(StatusCode::BAD_REQUEST, why),
    }
}

/// Every shared setting's value in effect at a scope, with where each is
/// set. The definitions themselves are the panel's own
/// (`web/src/lib/api/settings.json`).
pub(super) async fn settings_all(
    State(app): State<App>,
    seen: Seen,
    Query(at): Query<SettingsAt>,
) -> Result<Json<settings::Settings>, ApiError> {
    at.seen_by(&seen)?;
    let scope = at.scope(&app)?;
    let mut all = app
        .store
        .exec(move |conn| settings::all(conn, &scope))
        .await??;
    // NOTE: a place with its own value names its project: not one out of sight
    for places in all.lower.values_mut() {
        places.retain(|p| seen.sight.sees(&p.workspace, p.project.as_deref()));
    }
    all.lower.retain(|_, places| !places.is_empty());
    if seen.limited() {
        // NOTE: a value that lists workspaces is read without those out of sight
        for def in settings::definitions().filter(|d| d.workspaces) {
            if let Some(names) = all
                .values
                .get_mut(def.key)
                .and_then(|held| held.value.as_array_mut())
            {
                names.retain(|name| name.as_str().is_some_and(|n| seen.sight.sees_workspace(n)));
            }
        }
    }
    Ok(Json(all))
}

/// Refuses a token limited to some workspaces the write of a setting whose
/// value lists workspaces: it reads that list without the others', and
/// would write it back without them.
fn whole_list(caller: &Caller, key: &str) -> Option<Response> {
    let lists = settings::definition(key).is_some_and(|def| def.workspaces);
    (lists && caller.limit().is_some()).then(|| {
        caller
            .beyond("change a setting that lists workspaces")
            .into_response()
    })
}

/// Sets one shared setting; every open panel is told. 400 with the reason
/// for a value the setting does not take.
pub(super) async fn setting_put(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
    Extension(caller): Extension<Caller>,
    seen: Seen,
    Path(key): Path<String>,
    Json(body): Json<SettingBody>,
) -> Result<Response, ApiError> {
    let at = SettingsAt {
        workspace: body.workspace,
        project: body.project,
    };
    at.seen_by(&seen)?;
    if let Some(refused) = whole_list(&caller, &key) {
        return Ok(refused);
    }
    let scope = at.scope(&app)?;
    let now = now_ms();
    let held = app
        .store
        .exec(move |conn| settings::set(conn, &key, &scope, body.value, who.device(), now))
        .await??
        .map_err(setting_refused)?;
    app.hub.settings_changed().await?;
    Ok(Json(held).into_response())
}

/// Takes a shared setting's value at a scope away: the next one up, or
/// the default, is in effect again and is what is answered.
pub(super) async fn setting_reset(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    seen: Seen,
    Path(key): Path<String>,
    Query(at): Query<SettingsAt>,
) -> Result<Response, ApiError> {
    at.seen_by(&seen)?;
    if let Some(refused) = whole_list(&caller, &key) {
        return Ok(refused);
    }
    let scope = at.scope(&app)?;
    let held = app
        .store
        .exec(move |conn| settings::unset(conn, &key, &scope))
        .await??
        .map_err(setting_refused)?;
    app.hub.settings_changed().await?;
    Ok(Json(held).into_response())
}
