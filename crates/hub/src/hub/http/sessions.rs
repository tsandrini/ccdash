//! The sessions that run: the snapshot and the stream of updates
//! (`/snapshot`, `/stream`), one session and what is said to it
//! (`/sessions/{id}/…`), the drafts of its composer (`/drafts/{key}`), the
//! open prompts (`/prompts`) and the button of a notification
//! (`/act/{key}/{action}`).

use std::{convert::Infallible, sync::Arc, time::Duration};

use anyhow::Result;
use axum::{
    Extension, Json,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio_stream::{StreamExt, wrappers::BroadcastStream};
use tracing::info;

use super::{
    ApiError, App, Auth, Caller, HOUR_MS, SESSION_MESSAGES, STOP_WAIT, Seen, Told, past_stub,
    scope_of,
};
use crate::{
    TS,
    ask::Answer,
    conversation,
    hub::{core::Cmd, projects as registry},
    list::{ListParams, Page},
    messages,
    model::{Activity, Session, Snapshot, Update},
    permissions::Permission,
    push, store,
    util::now_ms,
};

pub(super) async fn snapshot(
    State(app): State<App>,
    seen: Seen,
) -> Result<Json<Snapshot>, ApiError> {
    let snap = app.hub.snapshot().await?;
    let drafts = snap.drafts.clone();
    let mut snap = seen.snapshot(snap).0;
    seen.drafts(&app, &mut snap, drafts).await;
    Ok(Json(snap))
}

#[derive(Deserialize)]
pub(super) struct ConversationQuery {
    /// Page backwards: only exchanges that started before this timestamp.
    before: Option<i64>,
    limit: Option<usize>,
}

/// The session, its conversation (newest `limit` exchanges, default 10), and
/// whole-session stats on the first page. One only its transcript tells of
/// has no conversation here, and can be resumed.
pub(super) async fn session(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Query(query): Query<ConversationQuery>,
) -> Result<Json<Value>, ApiError> {
    let session = match app.hub.resolve(&id).await? {
        Some(session) => Some(session),
        None => match ended(&app, &id).await? {
            Some(session) => Some(session),
            None => past_stub(&app, &id).await?,
        },
    };
    let session = seen
        .named(&id, session)
        .filter(|session| seen.sees(session))
        .ok_or(ApiError(StatusCode::NOT_FOUND, "no such session".into()))?;
    let store = app.store.clone();
    // NOTE: a private chat's conversation lives in the hub's memory, and goes with it
    let memory = if session.private_chat {
        app.hub.chat(&session.id).await?
    } else {
        None
    };
    let (session_id, started_at) = (session.id.clone(), session.started_at);
    let live = session.activity != Activity::Gone;
    let end = if live {
        now_ms()
    } else {
        session.activity_since
    };
    let limit = query.limit.unwrap_or(10).clamp(1, 50);
    let (conversation, stats, resources, messages) =
        tokio::task::spawn_blocking(move || -> Result<_> {
            let (disk, held);
            let conn: &rusqlite::Connection = match &memory {
                Some(chat) => {
                    held = chat
                        .lock()
                        .map_err(|_| anyhow::anyhow!("a chat's memory"))?;
                    &held
                }
                None => {
                    disk = store.reader()?;
                    &disk
                }
            };
            let conversation = conversation::conversation(conn, &session_id, query.before, limit)?;
            let (stats, resources, messages) = match query.before {
                None => (
                    Some(conversation::stats(
                        conn,
                        &session_id,
                        started_at,
                        end,
                        live,
                    )?),
                    Some(conversation::resources(conn, &session_id, end - HOUR_MS)?),
                    Some(messages::of_session(conn, &session_id, SESSION_MESSAGES)?),
                ),
                Some(_) => (None, None, None),
            };
            Ok((conversation, stats, resources, messages))
        })
        .await
        .map_err(anyhow::Error::from)??;
    Ok(Json(json!({
        "session": session,
        "conversation": conversation,
        "stats": stats,
        "resources": resources,
        "messages": messages,
    })))
}

/// What one subagent of the session was told, did and came back with.
pub(super) async fn session_agent(
    State(app): State<App>,
    seen: Seen,
    Path((id, agent)): Path<(String, String)>,
) -> Result<Json<conversation::AgentRun>, ApiError> {
    let session = match app.hub.resolve(&id).await? {
        Some(session) => Some(session),
        None => ended(&app, &id).await?,
    };
    let session = seen
        .named(&id, session)
        .filter(|session| seen.sees(session))
        .ok_or(ApiError(StatusCode::NOT_FOUND, "no such session".into()))?;
    let store = app.store.clone();
    let memory = if session.private_chat {
        app.hub.chat(&session.id).await?
    } else {
        None
    };
    let run = tokio::task::spawn_blocking(move || -> Result<_> {
        match &memory {
            Some(chat) => {
                let conn = chat
                    .lock()
                    .map_err(|_| anyhow::anyhow!("a chat's memory"))?;
                conversation::agent_run(&conn, &session.id, &agent)
            }
            None => conversation::agent_run(&store.reader()?, &session.id, &agent),
        }
    })
    .await
    .map_err(anyhow::Error::from)??;
    run.map(Json)
        .ok_or(ApiError(StatusCode::NOT_FOUND, "no such subagent".into()))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Rename {
    title: String,
}

/// Renames a session; Claude Code adopts the title at its next prompt.
pub(super) async fn rename(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Json(body): Json<Rename>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let session = app
        .hub
        .rename(&id, &body.title)
        .await?
        .map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, e))?;
    Ok(Json(json!({ "session": session })))
}

/// `POST /sessions/{id}/project`: a project of the session's workspace (a
/// directory under it on some host), or null for the directory's own.
#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct SetProject {
    project: Option<String>,
}

/// Pins a session's project: its notes default there and the project's
/// other sessions are the ones it hears about.
pub(super) async fn set_project(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Json(body): Json<SetProject>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let project = body
        .project
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty());
    if let Some(p) = &project
        && let Some(s) = app.hub.resolve(&id).await?
        && !seen.session(s.workspace.as_deref(), Some(p))
    {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("{p:?} is not a project of this workspace"),
        ));
    }
    let session = app
        .hub
        .set_project(&id, project)
        .await?
        .map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, e))?;
    Ok(Json(json!({ "session": session })))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Reply {
    text: String,
}

/// Sends a message to a session through its ccdash channel.
pub(super) async fn reply(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Json(body): Json<Reply>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let session = app
        .hub
        .reply(&id, &body.text)
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "session": session })))
}

/// Leaves a message for the session's next prompt: context, not a turn.
pub(super) async fn message(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    seen: Seen,
    Path(id): Path<String>,
    Json(body): Json<Reply>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let message = app
        .hub
        .message(&id, &body.text, caller.actor())
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "message": message })))
}

/// Answers one of the session's open prompts; the terminal dialog closes
/// with it. A prompt the hub itself holds (a session asking for a project)
/// takes a token that manages projects and sees the project's name.
pub(super) async fn answer(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Path((id, ask)): Path<(String, String)>,
    Json(answer): Json<Answer>,
) -> Result<Response, ApiError> {
    seen.check(&app, &id).await?;
    if registry::request_of_ask(&ask).is_some() {
        let codes = vec![Permission::SessionsAnswer, Permission::ProjectsManage];
        if !caller.holds(Permission::ProjectsManage) {
            return Ok(caller
                .denied("answer a project request", codes)
                .into_response());
        }
        let known = app.hub.requests().await?.into_iter().any(|r| {
            r.ask == ask && r.session == id && seen.sight.sees(&r.workspace, Some(&r.name))
        });
        if !known {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "that prompt is no longer open".into(),
            ));
        }
        let session = app
            .hub
            .answer_request(&ask, answer, caller.actor())
            .await?
            .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
        return Ok(Json(json!({ "session": session })).into_response());
    }
    let session = app
        .hub
        .answer(&id, &ask, answer)
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "session": session })).into_response())
}

/// A session the live state no longer holds, from its row in the store.
pub(super) async fn ended(app: &App, key: &str) -> Result<Option<Session>, ApiError> {
    let (store, workspaces, key) = (app.store.clone(), app.workspaces.clone(), key.to_owned());
    Ok(tokio::task::spawn_blocking(move || -> Result<_> {
        store::ended_session(&store.reader()?, &key, &workspaces)
    })
    .await
    .map_err(anyhow::Error::from)??)
}

// --- drafts -----------------------------------------------------------------

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct DraftBody {
    text: String,
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct EditBody {
    /// The connected machine whose editor opens the draft.
    host: String,
    /// The panel's text at that moment, as the editor gets it.
    text: String,
}

fn draft_error(e: String) -> ApiError {
    let code = if e.contains("is not a draft key") || e.contains("at most") {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::CONFLICT
    };
    ApiError(code, e)
}

/// Keeps a draft on the hub (an empty text drops it); it reaches every
/// panel through the stream.
pub(super) async fn put_draft(
    State(app): State<App>,
    seen: Seen,
    Path(key): Path<String>,
    Json(body): Json<DraftBody>,
) -> Result<Json<Value>, ApiError> {
    seen.draft(&app, &key).await?;
    let draft = app
        .hub
        .draft(&key, &body.text)
        .await?
        .map_err(draft_error)?;
    Ok(Json(json!({ "draft": draft })))
}

pub(super) async fn delete_draft(
    State(app): State<App>,
    seen: Seen,
    Path(key): Path<String>,
) -> Result<Json<Value>, ApiError> {
    seen.draft(&app, &key).await?;
    let draft = app.hub.draft(&key, "").await?.map_err(draft_error)?;
    Ok(Json(json!({ "draft": draft })))
}

/// Opens the draft in an editor on `host` (its `[edit] command`); the draft
/// shows as editing until the editor closes, then carries its text.
pub(super) async fn edit_draft(
    State(app): State<App>,
    seen: Seen,
    Path(key): Path<String>,
    Json(body): Json<EditBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    seen.draft(&app, &key).await?;
    let draft = app
        .hub
        .edit_draft(&key, &body.host, &body.text)
        .await?
        .map_err(draft_error)?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "draft": draft }))))
}

/// Closes the editor open on the draft; the text stays as it was.
pub(super) async fn cancel_edit(
    State(app): State<App>,
    seen: Seen,
    Path(key): Path<String>,
) -> Result<Json<Value>, ApiError> {
    seen.draft(&app, &key).await?;
    let draft = app.hub.cancel_edit(&key).await?.map_err(draft_error)?;
    Ok(Json(json!({ "draft": draft })))
}

/// Stops a running session: `claude stop` for a background one, SIGTERM
/// for an interactive one; answers once its host has.
pub(super) async fn stop(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let result = tokio::time::timeout(
        STOP_WAIT,
        app.hub.session_cmd(|reply| Cmd::Stop { key: id, reply }),
    )
    .await
    .map_err(|_| {
        ApiError(
            StatusCode::GATEWAY_TIMEOUT,
            "the host did not answer".into(),
        )
    })??;
    let session = result.map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "session": session })))
}

/// Interrupts the session's turn: an open prompt is denied with a stop at
/// once, otherwise Claude stops at its next tool call.
pub(super) async fn interrupt(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let session = app
        .hub
        .session_cmd(|reply| Cmd::Interrupt { key: id, reply })
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "session": session })))
}

/// Marks a session resolved: Claude gets the wrap-up prompt through its
/// channel, and the hub closes the session when that turn ends.
pub(super) async fn resolve(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let session = app
        .hub
        .session_cmd(|reply| Cmd::MarkResolved { key: id, reply })
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "session": session })))
}

/// Takes a session's resolved mark back: it stays open after its wrap-up.
pub(super) async fn keep_open(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let session = app
        .hub
        .session_cmd(|reply| Cmd::KeepOpen { key: id, reply })
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "session": session })))
}

/// Marks a session gone on the hub (a ghost, or one on an offline host); a
/// later report from its host brings it back.
pub(super) async fn forget(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let session = app
        .hub
        .session_cmd(|reply| Cmd::Forget { key: id, reply })
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "session": session })))
}

/// Focuses the session's window on its host, or attaches a background
/// session there in a new terminal.
pub(super) async fn open(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let session = app
        .hub
        .session_cmd(|reply| Cmd::Open { key: id, reply })
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "session": session })))
}

#[derive(Deserialize)]
pub(super) struct PromptsQuery {
    /// One session (id, short id or prefix); else every session in scope.
    session: Option<String>,
    /// Comma-separated workspace names; every workspace when empty.
    workspace: Option<String>,
}

/// The prompts, newest first and each text once, for the composer's
/// history: `session=` narrows to one session, `workspace=` to workspaces,
/// `q=` to the prompts holding every word.
pub(super) async fn prompts(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<PromptsQuery>,
    Query(params): Query<ListParams>,
) -> Result<Json<Page<conversation::Prompt>>, ApiError> {
    let list = params.check(&conversation::PROMPTS)?;
    let names = query.workspace.as_deref().filter(|w| !w.is_empty());
    let of = scope_of(&app.workspaces, &seen, names)?;
    let of = of.map(|of| crate::workspace::workspaces_param(&of));
    let session = match query.session.filter(|s| !s.is_empty()) {
        None => None,
        Some(key) => {
            let live = seen.named(&key, app.hub.resolve(&key).await?);
            Some(live.map_or(key, |s| s.id))
        }
    };
    let store = app.store.clone();
    let page = tokio::task::spawn_blocking(move || {
        conversation::prompts(
            &store.reader()?,
            session.as_deref(),
            of.as_deref(),
            &list,
            &seen.sight,
        )
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(page))
}

/// What `/act` answers a button it does not take, whatever the reason: the
/// key is none, the prompt is closed, the device's token is revoked, has
/// ended, lacks the button's permission or no longer sees the session.
const BUTTON_GONE: &str = "this button no longer works";

/// A notification button, sent by the panel's service worker: the key in
/// the link is that device's own for that prompt (`push::act_key`), valid
/// until the prompt closes. The token behind the device is checked now:
/// it must still work, hold the button's permission and see the session.
/// Anything else is 410, the same for every reason; the reason is in the
/// log, with the token's id and label.
pub(super) async fn button(
    State(app): State<App>,
    Path((key, action)): Path<(String, String)>,
) -> Result<&'static str, ApiError> {
    let gone = || ApiError(StatusCode::GONE, BUTTON_GONE.into());
    let (store, known, private) = (app.store.clone(), app.workspaces.names(), app.hub.private());
    let now = now_ms();
    let press = tokio::task::spawn_blocking(move || {
        push::Press::read(&store.reader()?, &key, &action, &known, &private, now)
    })
    .await
    .map_err(anyhow::Error::from)??;
    let Some(press) = press else {
        info!("act: a button was refused: its key names no device that gets notifications");
        return Err(gone());
    };
    let (who, subscription, action) = (
        press.device.named.clone(),
        press.subscription(),
        press.action.clone(),
    );
    match app.hub.button(press).await? {
        Ok(()) => Ok("done"),
        Err(why) => {
            info!("act: {action:?} from subscription {subscription} ({who}) was refused: {why}");
            Err(gone())
        }
    }
}

pub(super) async fn stream(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
    Extension(caller): Extension<Caller>,
    seen: Seen,
) -> impl IntoResponse {
    let updates = BroadcastStream::new(app.hub.subscribe());
    let (first, mut told) = match app.hub.snapshot().await {
        Ok(snap) => {
            let drafts = snap.drafts.clone();
            let (mut snap, told) = seen.snapshot(snap);
            seen.drafts(&app, &mut snap, drafts).await;
            (
                Event::default().event("snapshot").json_data(snap).ok(),
                told,
            )
        }
        Err(_) => (None, Told::default()),
    };
    // NOTE: a reveal's end, or a key's: whichever comes first ends the stream
    let ends = seen.until.into_iter().chain(caller.ends_at()).min();
    let seen = Arc::new(seen);
    let placing = (seen.clone(), app.clone());
    // NOTE: a limited token's draft is placed by its session first, which asks the hub
    let updates = futures_util::StreamExt::then(updates, move |update| {
        let (seen, app) = placing.clone();
        async move {
            if let Ok(Update::Draft { draft }) = &update
                && seen.limited()
                && seen.draft(&app, &draft.key).await.is_err()
            {
                return None;
            }
            Some(update)
        }
    });
    let updates = updates.filter_map(move |update| match update? {
        Ok(update) => seen
            .update(update, &mut told)
            .and_then(|u| Event::default().event("update").json_data(u).ok()),
        Err(_) => Some(Event::default().event("lagged").data("")),
    });
    let events = tokio_stream::iter(first)
        .chain(updates)
        .map(Ok::<_, Infallible>);
    let mut revoked = app.revoked.subscribe();
    let mut private = app.hub.private_changes();
    // NOTE: what the device sees changed: it reconnects and reads a snapshot again
    let signed_out = async move {
        let device = async {
            if let Auth::Device(id) = who {
                while let Ok(revoked) = revoked.recv().await.or_else(|e| match e {
                    broadcast::error::RecvError::Lagged(_) => Ok(-1),
                    broadcast::error::RecvError::Closed => Err(()),
                }) {
                    if revoked == id {
                        return;
                    }
                }
            }
            std::future::pending::<()>().await;
        };
        let ended = async {
            match ends {
                Some(until) => {
                    let left = u64::try_from(until - now_ms()).unwrap_or(0);
                    tokio::time::sleep(Duration::from_millis(left)).await;
                }
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            () = device => {}
            Ok(()) = private.changed() => {}
            () = ended => {}
        }
    };
    // NOTE: Sse says `no-cache`, which leaves it in the HTTP cache: see `store.svelte.ts`
    (
        [(header::CACHE_CONTROL, "no-store")],
        Sse::new(futures_util::StreamExt::take_until(events, signed_out))
            .keep_alive(KeepAlive::new().interval(Duration::from_secs(20))),
    )
}
