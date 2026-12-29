//! The harness (`/harness`): Claude Code's instructions and skills as the
//! hub keeps them (`crate::harness`). A token with `harness:write`
//! proposes: a new entry, a draft, an earlier version as a draft, and
//! takes a draft of its own back. Only one with `harness:publish` decides
//! what the machines are to have: it publishes, rejects and removes. A
//! token held to some workspaces sees and writes the entries of those; an
//! entry for everywhere is the whole hub's, and none of its.
//!
//! Who made or decided something is answered as the token's id; its
//! label only to a caller that may read the devices (`devices:read`).
//! Where an imported version came from is answered only to a caller that
//! sees the project it lay in.
//!
//! Every write goes on to the hub's core (`Hub::harness_changed`), which
//! tells the open panels, and is where a publish is acted on.

use anyhow::Result;
use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use super::{ApiError, App, Caller, Seen, unknown_workspace};
use crate::{
    TS,
    actors::HUBS_TOKEN,
    harness::{
        self, Bounds, Change, Draft, Entry, FileBody, Kind, NewEntry, Origin, Publish, Refused,
        Restore, Scope, View, Written,
        machines::{self, Decided, OnMachine},
    },
    permissions::Permission,
    util::now_ms,
};

/// The most a request with a version's files may weigh: the files may be
/// base64, inside JSON.
pub(super) const MAX_BODY: usize = harness::MAX_VERSION_BYTES * 2 + 65_536;

/// `GET /harness`.
#[derive(Deserialize)]
pub(super) struct ListQuery {
    /// `1`: the removed entries too.
    removed: Option<String>,
}

/// `GET /harness/{id}`.
#[derive(Deserialize)]
pub(super) struct ViewQuery {
    /// The version whose files are answered; without it the published
    /// one, else the newest draft.
    version: Option<u32>,
}

/// What `GET /harness` answers.
#[derive(Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct HarnessList {
    /// By kind, then where they apply, then name.
    entries: Vec<Entry>,
}

/// What `GET /harness/machines` answers.
#[derive(Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct HarnessMachines {
    /// By entry, then machine: how each entry stands on each machine that
    /// said so.
    machines: Vec<OnMachine>,
}

/// A new instruction or skill (`POST /harness`): it starts as a draft.
#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct NewHarnessEntry {
    kind: Kind,
    scope: Scope,
    /// Lower-case letters, digits, `.`, `_` and `-`; what the file or the
    /// skill's directory is called.
    name: String,
    /// An instruction: the one file `<name>.md`. A skill: `SKILL.md`, and
    /// whatever it comes with.
    files: Vec<FileBody>,
    /// One line on what it is for.
    #[serde(default)]
    note: String,
}

/// A change to an entry (`POST /harness/{id}/versions`): all the files
/// of the new version, not only those that differ.
#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct HarnessDraft {
    /// The published version the change was made from; left out when
    /// there was none.
    #[serde(default)]
    base: Option<u32>,
    files: Vec<FileBody>,
    /// One line on what it changes.
    #[serde(default)]
    note: String,
}

/// What a publish may say (`POST /harness/{id}/versions/{version}/publish`);
/// a request without a body says nothing.
#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct HarnessPublish {
    /// The published version this one is to replace, for a draft made
    /// from an earlier one: accepted only while that version is the
    /// published one.
    #[serde(default)]
    over: Option<u32>,
    /// For a draft made before its entry was removed: that the entry is
    /// to be there again.
    #[serde(default)]
    back: bool,
}

/// What a restore may say (`POST /harness/{id}/versions/{version}/restore`);
/// a request without a body says nothing.
#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct HarnessRestore {
    /// The draft's note; without one it says which version it restores.
    #[serde(default)]
    note: Option<String>,
}

/// What a rejection may say (`POST /harness/{id}/versions/{version}/reject`);
/// a request without a body says nothing.
#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct HarnessReject {
    /// Why, or what to do instead: the session whose draft it was reads it
    /// with its next prompt. It is not kept with the version.
    #[serde(default)]
    note: Option<String>,
}

/// The longest note of a rejection, in bytes: with the sentence before it
/// it fits a message as a session is given it (`messages::injection`).
const MAX_REJECT_NOTE: usize = 1_800;

/// The 409 of a publish that would replace another version than its
/// caller knows of; told from the other 409s by its `published`.
#[derive(Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct HarnessStale {
    error: String,
    /// The version published now, to publish `over`; null for none.
    published: Option<u32>,
}

/// The 409 of a publish of a draft made before its entry was removed;
/// told from the other 409s by its `removed_at`. The same request with
/// `back` brings the entry back.
#[derive(Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct HarnessRemoved {
    error: String,
    /// When the entry was removed (ms).
    removed_at: i64,
}

/// The entries to remove in one go (`POST /harness/remove`).
#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct HarnessRemoval {
    ids: Vec<i64>,
}

/// What `POST /harness/remove` answers.
#[derive(Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct HarnessRemovedAll {
    /// The ids of the entries it removed: not of one that was removed
    /// already.
    removed: Vec<i64>,
}

/// The caller as what it makes and decides is noted with: its token's id
/// and label.
pub(super) fn origin(caller: &Caller) -> Origin {
    match caller.token.as_deref() {
        None => Origin::panel(None, HUBS_TOKEN),
        Some(token) => Origin::panel(Some(token.id), token.label.as_str()),
    }
}

/// The files of a request: 422 for a content said to be base64 that is
/// none.
fn files(bodies: Vec<FileBody>) -> Result<Vec<harness::File>, ApiError> {
    bodies
        .into_iter()
        .map(FileBody::file)
        .collect::<Result<_, _>>()
        .map_err(|why| ApiError(StatusCode::UNPROCESSABLE_ENTITY, why))
}

/// A refusal of the store as an answer: 404 for what is not there or out
/// of sight, 422 for what breaks a rule, 409 for what does not go as
/// things stand. Two of the 409s say more than their `error`: a stale
/// publish which version is published now ([`HarnessStale`]), a publish
/// on a removed entry when it was removed ([`HarnessRemoved`]).
pub(super) fn refused(refused: Refused) -> Response {
    match refused {
        Refused::Missing(why) => ApiError(StatusCode::NOT_FOUND, why).into_response(),
        Refused::Invalid(why) => ApiError(StatusCode::UNPROCESSABLE_ENTITY, why).into_response(),
        Refused::Conflict(why) => ApiError(StatusCode::CONFLICT, why).into_response(),
        Refused::Stale { published, message } => {
            let error = message;
            (
                StatusCode::CONFLICT,
                Json(HarnessStale { error, published }),
            )
                .into_response()
        }
        Refused::Removed {
            removed_at,
            message,
        } => {
            let error = message;
            (
                StatusCode::CONFLICT,
                Json(HarnessRemoved { error, removed_at }),
            )
                .into_response()
        }
    }
}

/// Tells the hub's core what a write changed. The write is in the store
/// by now: a core that cannot be told is logged, and the write answered
/// as what it is, landed.
pub(super) async fn tell(app: &App, change: Change) {
    if let Err(error) = app.hub.harness_changed(change).await {
        tracing::warn!(%error, "a change to the harness is written and the hub's core was not told");
    }
}

/// Runs a write of the store and tells the hub's core what it changed;
/// `machines` says whether what the machines are to have did, `note` what
/// the owner says with it to the session whose draft it decides. The answer
/// names tokens by their labels only for a caller `seen` to read the
/// devices.
async fn write<F>(
    app: &App,
    seen: Seen,
    machines: bool,
    note: Option<String>,
    run: F,
) -> Result<Response, ApiError>
where
    F: FnOnce(&rusqlite::Connection, &Seen) -> Result<Result<Written, Refused>> + Send + 'static,
{
    let labels = seen.may(Permission::DevicesRead);
    let written = app.store.exec(move |conn| {
        let written = match run(conn, &seen)? {
            Ok(written) => written,
            Err(why) => return Ok(Err(why)),
        };
        let stuck = machines::stuck(conn, &written)?;
        anyhow::Ok(Ok((written.hide_unseen(&seen.sight), stuck)))
    });
    match written.await?? {
        Ok((mut written, stuck)) => {
            let change = Change {
                scope: written.entry.scope.clone(),
                machines,
                decided: Decided::of(&written).map(|decided| Decided { note, ..decided }),
                stuck,
            };
            tell(app, change).await;
            if !labels {
                written.hide_labels();
            }
            Ok(Json(written).into_response())
        }
        Err(why) => Ok(refused(why)),
    }
}

/// How the entries in sight stand on the machines ([`HarnessMachines`]):
/// written, not written because another file has the name, changed since,
/// or failed. A machine that never said anything is left out.
pub(super) async fn harness_machines(
    State(app): State<App>,
    seen: Seen,
) -> Result<Json<HarnessMachines>, ApiError> {
    let machines = app
        .store
        .exec(move |conn| machines::machines(conn, &seen.sight))
        .await??;
    Ok(Json(HarnessMachines { machines }))
}

/// The instructions and skills in sight, each with its published version
/// and the drafts that wait on it. Of the removed ones only those a draft
/// waits on; with `?removed=1` all of them.
pub(super) async fn harness_list(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<ListQuery>,
) -> Result<Json<HarnessList>, ApiError> {
    let removed = matches!(query.removed.as_deref(), Some("1" | "true"));
    let labels = seen.may(Permission::DevicesRead);
    let store = app.store.clone();
    let mut entries = tokio::task::spawn_blocking(move || -> Result<_> {
        let mut entries = harness::list(&store.reader()?, removed, &seen.sight)?;
        entries
            .iter_mut()
            .for_each(|entry| entry.hide_unseen(&seen.sight));
        Ok(entries)
    })
    .await
    .map_err(anyhow::Error::from)??;
    if !labels {
        entries.iter_mut().for_each(Entry::hide_labels);
    }
    Ok(Json(HarnessList { entries }))
}

/// One entry in full ([`View`]): its versions, its log, and the files of
/// `?version=N`, or of the published one. 404 for an entry out of sight,
/// as for one that is not there.
pub(super) async fn harness_view(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<i64>,
    Query(query): Query<ViewQuery>,
) -> Result<Response, ApiError> {
    let labels = seen.may(Permission::DevicesRead);
    let store = app.store.clone();
    let view: Result<View, Refused> = tokio::task::spawn_blocking(move || -> Result<_> {
        let view = harness::view(&store.reader()?, id, query.version, &seen.sight)?;
        Ok(view.map(|view| view.hide_unseen(&seen.sight)))
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(match view {
        Ok(mut view) => {
            if !labels {
                view.hide_labels();
            }
            Json(view).into_response()
        }
        Err(why) => refused(why),
    })
}

/// Makes an entry with its first draft ([`Written`]); where one of that
/// kind, scope and name was removed, the draft goes on with its history.
/// A token held to some workspaces makes none for everywhere (403); a
/// workspace out of its sight is answered as one the hub does not have
/// (400). 409 when there is such an entry, or when more waits than the
/// hub keeps ([`Bounds`]); 422 for a name or files that break a rule.
pub(super) async fn harness_new(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Json(body): Json<NewHarnessEntry>,
) -> Result<Response, ApiError> {
    match &body.scope {
        Scope::Everywhere if seen.limited() => {
            return Ok(caller
                .beyond("make an instruction or a skill for every workspace")
                .into_response());
        }
        Scope::Workspace { workspace }
            if !seen.sight.sees_workspace(workspace)
                || !app.workspaces.names().contains(workspace) =>
        {
            return Err(unknown_workspace(workspace));
        }
        _ => {}
    }
    let new = NewEntry {
        kind: body.kind,
        scope: body.scope,
        name: body.name,
        files: files(body.files)?,
        note: body.note,
        origin: origin(&caller),
    };
    let now = now_ms();
    write(&app, seen, false, None, move |conn, seen| {
        harness::create(conn, &new, &Bounds::HUB, &seen.sight, now)
    })
    .await
}

/// Adds a draft to an entry ([`Written`]). 422 for files that break a
/// rule, or a `base` that was never published; 409 when more waits than
/// the hub keeps ([`Bounds`]).
pub(super) async fn harness_draft(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
    Json(body): Json<HarnessDraft>,
) -> Result<Response, ApiError> {
    let draft = Draft {
        base: body.base,
        files: files(body.files)?,
        note: body.note,
        origin: origin(&caller),
    };
    let now = now_ms();
    write(&app, seen, false, None, move |conn, seen| {
        harness::draft(conn, id, &draft, &Bounds::HUB, &seen.sight, now)
    })
    .await
}

/// Makes a draft with the files of an earlier version ([`Written`]), on
/// the version published now: a draft like any other, to be read against
/// what is published. Its note says which version it restores, unless
/// the body has one. 409 when more waits than the hub keeps ([`Bounds`]).
pub(super) async fn harness_restore(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Path((id, version)): Path<(i64, u32)>,
    body: Option<Json<HarnessRestore>>,
) -> Result<Response, ApiError> {
    let from = Restore {
        version,
        note: body.and_then(|Json(body)| body.note),
        origin: origin(&caller),
    };
    let now = now_ms();
    write(&app, seen, false, None, move |conn, seen| {
        harness::restore(conn, id, &from, &Bounds::HUB, &seen.sight, now)
    })
    .await
}

/// Takes a draft back ([`Written`]): only the token that made it does.
/// 409 for a version that is no draft, and for another's draft (who may
/// publish rejects that).
pub(super) async fn harness_withdraw(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Path((id, version)): Path<(i64, u32)>,
) -> Result<Response, ApiError> {
    let by = origin(&caller);
    let now = now_ms();
    write(&app, seen, false, None, move |conn, seen| {
        harness::withdraw(conn, id, version, &by, &seen.sight, now)
    })
    .await
}

/// Publishes a draft ([`Written`]): from now on it is what the machines
/// are to have. 409 for a version that is no draft; for a draft made
/// from another version than the published one ([`HarnessStale`] names
/// the published one, and the same request with `over` set to it
/// replaces that); and for a draft made before its entry was removed
/// ([`HarnessRemoved`]; the same request with `back` brings the entry
/// back).
pub(super) async fn harness_publish(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Path((id, version)): Path<(i64, u32)>,
    body: Option<Json<HarnessPublish>>,
) -> Result<Response, ApiError> {
    let how = body.map_or_else(Publish::default, |Json(body)| Publish {
        over: body.over,
        back: body.back,
    });
    let by = origin(&caller);
    let now = now_ms();
    write(&app, seen, true, None, move |conn, seen| {
        harness::publish(conn, id, version, how, &by, &seen.sight, now)
    })
    .await
}

/// Rejects a draft ([`Written`]), with what a session that made it is told;
/// 409 for a version that is no draft, 422 for a note that is too long.
pub(super) async fn harness_reject(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Path((id, version)): Path<(i64, u32)>,
    body: Option<Json<HarnessReject>>,
) -> Result<Response, ApiError> {
    let note = body.and_then(|Json(body)| body.note);
    let note = note
        .map(|note| note.trim().to_owned())
        .filter(|n| !n.is_empty());
    if note
        .as_ref()
        .is_some_and(|note| note.len() > MAX_REJECT_NOTE)
    {
        let why = format!("a note is at most {MAX_REJECT_NOTE} bytes: shorten it");
        return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, why));
    }
    let by = origin(&caller);
    let now = now_ms();
    // NOTE: a machine whose change is turned down writes the published version back
    write(&app, seen, true, note, move |conn, seen| {
        harness::reject(conn, id, version, &by, &seen.sight, now)
    })
    .await
}

/// Removes an entry and answers it ([`Entry`]): its history stays, and
/// no machine is to have it. 409 when it is removed already.
pub(super) async fn harness_remove(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    let by = origin(&caller);
    let labels = seen.may(Permission::DevicesRead);
    let now = now_ms();
    let removed = app
        .store
        .exec(move |conn| {
            let removed = harness::remove(conn, id, &by, &seen.sight, now);
            removed.map(|removed| {
                removed.map(|mut entry| {
                    entry.hide_unseen(&seen.sight);
                    entry
                })
            })
        })
        .await??;
    match removed {
        Ok(mut entry) => {
            let scope = entry.scope.clone();
            // NOTE: a machine had it only if a version was published
            let machines = entry.published.is_some();
            let change = Change {
                scope,
                machines,
                decided: None,
                stuck: Vec::new(),
            };
            tell(&app, change).await;
            if !labels {
                entry.hide_labels();
            }
            Ok(Json(entry).into_response())
        }
        Err(why) => Ok(refused(why)),
    }
}

/// Removes several entries ([`HarnessRemovedAll`]), all of them or none:
/// 404 when one of them is not there or out of sight. One that is removed
/// already is passed over.
pub(super) async fn harness_remove_all(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Json(body): Json<HarnessRemoval>,
) -> Result<Response, ApiError> {
    let by = origin(&caller);
    let now = now_ms();
    let removed = app
        .store
        .exec(move |conn| harness::remove_all(conn, &body.ids, &by, &seen.sight, now))
        .await??;
    let entries = match removed {
        Ok(entries) => entries,
        Err(why) => return Ok(refused(why)),
    };
    let mut scopes: Vec<Scope> = Vec::new();
    for entry in &entries {
        if !scopes.contains(&entry.scope) {
            scopes.push(entry.scope.clone());
        }
    }
    // NOTE: the machines are told once, with the last scope: they hear of all entries at a time
    let had = entries.iter().any(|entry| entry.published.is_some());
    let last = scopes.len();
    for (at, scope) in scopes.into_iter().enumerate() {
        let change = Change {
            scope,
            machines: had && at + 1 == last,
            decided: None,
            stuck: Vec::new(),
        };
        tell(&app, change).await;
    }
    let removed = entries.into_iter().map(|entry| entry.id).collect();
    Ok(Json(HarnessRemovedAll { removed }).into_response())
}
