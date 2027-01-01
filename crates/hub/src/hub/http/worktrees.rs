//! The machines' linked worktrees (`/worktrees`): the list, a worktree's
//! changes, and what is asked of its machine (remove, try, back).

use std::time::Duration;

use anyhow::Result;
use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, App, Seen};
use crate::{
    permissions::Permission,
    worktrees::{WorktreeAsk, WorktreeReply, changes::Changes},
};

/// The linked git worktrees every machine last reported, by machine, each
/// with the live sessions seen working in it: those, and the session
/// that had a worktree made, only for a token that reads sessions.
pub(super) async fn worktrees(State(app): State<App>, seen: Seen) -> Result<Json<Value>, ApiError> {
    let mut hosts = app.hub.worktrees().await?;
    let sessions = seen.may(Permission::SessionsRead);
    for host in &mut hosts {
        host.worktrees
            .retain(|w| seen.worktree(&app.workspaces, &host.host, &w.worktree));
        if !sessions {
            for w in &mut host.worktrees {
                w.sessions.clear();
                w.worktree.made_by = None;
            }
        }
    }
    Ok(Json(json!({ "hosts": hosts })))
}

/// How long a machine may take to answer about a worktree: a large diff,
/// or git removing a tree.
const WORKTREE_WAIT: Duration = Duration::from_secs(60);

/// A worktree, as the list names it: its machine and its path there.
#[derive(Deserialize)]
pub(super) struct WorktreeAt {
    host: String,
    path: String,
}

/// The machine's answer about a worktree. 409 with its words when it
/// refuses, 504 when it does not answer; 404 for one out of sight.
async fn worktree_ask(
    app: &App,
    seen: &Seen,
    at: &WorktreeAt,
    what: WorktreeAsk,
) -> Result<WorktreeReply, ApiError> {
    // NOTE: the path of a private project's worktree is no worktree to a device that hides it
    let listed = app.hub.worktrees().await?;
    let hidden = listed
        .iter()
        .filter(|h| h.host == at.host)
        .flat_map(|h| &h.worktrees)
        .find(|w| w.worktree.path == at.path)
        .map_or_else(
            // NOTE: a limit denies what it cannot place
            || seen.limited(),
            |w| !seen.worktree(&app.workspaces, &at.host, &w.worktree),
        );
    if hidden {
        return Err(ApiError(StatusCode::NOT_FOUND, "no such worktree".into()));
    }
    let answer = tokio::time::timeout(
        WORKTREE_WAIT,
        app.hub.worktree_ask(&at.host, &at.path, what),
    )
    .await
    .map_err(|_| {
        ApiError(
            StatusCode::GATEWAY_TIMEOUT,
            format!("{} did not answer in time", at.host),
        )
    })??;
    answer.map_err(|why| ApiError(StatusCode::CONFLICT, why))
}

/// Which reading of a worktree's changes is asked for.
#[derive(Deserialize)]
pub(super) struct ChangesQuery {
    /// False for the files alone, without the diff (default: with it).
    diff: Option<bool>,
    /// Only this file of the changes, by its path in the worktree, with
    /// every line of it in its diff.
    file: Option<String>,
}

/// What a worktree holds that its base checkout lacks, computed on its
/// machine now: the files and one diff, or with `diff=false` the files
/// alone (`diff` is empty then), or with `file` that one alone, its diff
/// with all of its lines. 409 for a file that is not among the changes.
pub(super) async fn worktree_changes(
    State(app): State<App>,
    seen: Seen,
    Query(at): Query<WorktreeAt>,
    Query(query): Query<ChangesQuery>,
) -> Result<Json<Changes>, ApiError> {
    let what = match query.file {
        Some(file) => WorktreeAsk::File { file },
        None if query.diff == Some(false) => WorktreeAsk::Summary,
        None => WorktreeAsk::Changes,
    };
    match worktree_ask(&app, &seen, &at, what).await? {
        WorktreeReply::Changes(changes) => Ok(Json(*changes)),
        WorktreeReply::Done(_) => Err(ApiError(
            StatusCode::BAD_GATEWAY,
            format!("{} answered something else", at.host),
        )),
    }
}

/// What a machine did about a worktree, in its words.
async fn worktree_done(
    app: &App,
    seen: &Seen,
    at: &WorktreeAt,
    what: WorktreeAsk,
) -> Result<Json<Value>, ApiError> {
    match worktree_ask(app, seen, at, what).await? {
        WorktreeReply::Done(done) => Ok(Json(json!({ "message": done }))),
        WorktreeReply::Changes(_) => Err(ApiError(
            StatusCode::BAD_GATEWAY,
            format!("{} answered something else", at.host),
        )),
    }
}

/// Removes a worktree on its machine, when nothing is lost with it: no
/// uncommitted file and no commit its base checkout lacks.
pub(super) async fn worktree_remove(
    State(app): State<App>,
    seen: Seen,
    Json(at): Json<WorktreeAt>,
) -> Result<Json<Value>, ApiError> {
    worktree_done(&app, &seen, &at, WorktreeAsk::Remove).await
}

/// "Try it here": brings a worktree's changes into its repository's base
/// checkout on its machine, as uncommitted changes that follow it. 409
/// with the machine's words when the base checkout has work of its own in
/// the same files, or another worktree is tried there.
pub(super) async fn worktree_try(
    State(app): State<App>,
    seen: Seen,
    Json(at): Json<WorktreeAt>,
) -> Result<Json<Value>, ApiError> {
    worktree_done(&app, &seen, &at, WorktreeAsk::Try).await
}

/// "Put it back": takes a tried worktree's changes out of the base
/// checkout again.
pub(super) async fn worktree_back(
    State(app): State<App>,
    seen: Seen,
    Json(at): Json<WorktreeAt>,
) -> Result<Json<Value>, ApiError> {
    worktree_done(&app, &seen, &at, WorktreeAsk::Back).await
}

/// What of a worktree is shown on its machine.
#[derive(Deserialize)]
pub(super) struct ShowAt {
    #[serde(flatten)]
    at: WorktreeAt,
    /// A file of it, by its path in the worktree (default: its
    /// directory).
    file: Option<String>,
}

/// Opens a worktree's directory in the file manager of its machine, or
/// shows a `file` of it there. 409 with the machine's words when it has
/// no desktop or could not.
pub(super) async fn worktree_show(
    State(app): State<App>,
    seen: Seen,
    Json(ShowAt { at, file }): Json<ShowAt>,
) -> Result<Json<Value>, ApiError> {
    let what = file.map_or(WorktreeAsk::Show, |file| WorktreeAsk::ShowFile { file });
    worktree_done(&app, &seen, &at, what).await
}
