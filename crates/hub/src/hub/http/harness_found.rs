//! What the machines found on disk of the files Claude Code reads
//! (`/harness/found`, `crate::harness::found`): the `CLAUDE.md` files, the
//! rules and the skills that lie there, each content with the machines
//! that have it and how it stands to the hub's own entries; and the
//! import, which makes an entry's draft of a copy.
//!
//! Reading takes `harness:read`. An import takes `harness:write`, as any
//! draft does, and with `publish` also `harness:publish`: without it
//! nothing is made. What is found in a workspace is seen as that
//! workspace's entries are, what is found in a project only by a caller
//! that sees the project; out of sight is not there (404).

use std::collections::BTreeMap;

use anyhow::Result;
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use super::{
    ApiError, App, Caller, Seen,
    harness::{origin, refused, tell},
};
use crate::{
    TS,
    harness::{
        Bounds, Change, Refused, Scope,
        found::{self, FoundItem, FoundView, Import, ImportItem, Imported, MAX_IMPORT},
    },
    permissions::Permission,
    util::now_ms,
};

/// What `GET /harness/found` answers.
#[derive(Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct HarnessFoundList {
    /// By place (the machines' Claude directories, then each workspace's
    /// root before its projects), kind and path.
    found: Vec<FoundItem>,
}

/// An import (`POST /harness/found/import`): a draft of each copy named.
#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct HarnessImport {
    items: Vec<HarnessImportItem>,
    /// Publishes each draft at once, as the same token; takes
    /// `harness:publish` too.
    #[serde(default)]
    publish: bool,
    /// The drafts' note; without one each says where it came from.
    #[serde(default)]
    #[ts(optional)]
    note: Option<String>,
}

/// One copy to import.
#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct HarnessImportItem {
    /// The copy's id (`HarnessFoundCopy.id`).
    found: i64,
    /// The name of the entry to make: needed for a file, which has none
    /// of its own. A copy that belongs to an entry becomes a draft of
    /// that one, and takes no other name.
    #[serde(default)]
    #[ts(optional)]
    name: Option<String>,
    /// Globs to put before the text as its `paths`, for a text without a
    /// frontmatter.
    #[serde(default)]
    #[ts(optional)]
    paths: Option<Vec<String>>,
    /// With `publish`, for a copy whose entry has a published version:
    /// that version, as the copy's standing named it. Another one
    /// published meanwhile is not replaced (409).
    #[serde(default)]
    #[ts(optional)]
    over: Option<u32>,
}

/// What an import answers: one result per item, in the request's order.
#[derive(Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct HarnessImported {
    results: Vec<HarnessImportResult>,
}

/// What came of one item: the entry and the version made, or why not.
#[derive(Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct HarnessImportResult {
    /// The copy's id, as asked.
    found: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    entry: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    version: Option<u32>,
    /// Whether the version is published; false for a draft that waits.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    published: Option<bool>,
    /// Why nothing was made; beside an entry, why its draft was made and
    /// not published.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    refused: Option<HarnessImportRefused>,
}

/// Why an item was refused, as the same request alone would be answered.
#[derive(Serialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct HarnessImportRefused {
    /// 404 for a copy that is not there or out of sight, 422 for what
    /// breaks a rule, 409 for what does not go as things stand.
    status: u16,
    why: String,
    /// Of a publish over another version than the item's `over`: the one
    /// published now.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    published: Option<u32>,
}

impl HarnessImportRefused {
    fn of(refused: Refused) -> Self {
        let status = match &refused {
            Refused::Missing(_) => StatusCode::NOT_FOUND,
            Refused::Invalid(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Refused::Conflict(_) | Refused::Stale { .. } | Refused::Removed { .. } => {
                StatusCode::CONFLICT
            }
        };
        let published = match &refused {
            Refused::Stale { published, .. } => *published,
            _ => None,
        };
        Self {
            status: status.as_u16(),
            why: refused.message().to_owned(),
            published,
        }
    }
}

impl HarnessImportResult {
    fn of(done: Imported) -> Self {
        let made = done.made;
        Self {
            found: done.found,
            entry: made.map(|(entry, ..)| entry),
            version: made.map(|(_, version, _)| version),
            published: made.map(|(.., published)| published),
            refused: done.refused.map(HarnessImportRefused::of),
        }
    }
}

/// What the machines found, as far as the caller sees it
/// ([`HarnessFoundList`]): each item with its copies, the one on most
/// machines first.
pub(super) async fn harness_found_list(
    State(app): State<App>,
    seen: Seen,
) -> Result<Json<HarnessFoundList>, ApiError> {
    let store = app.store.clone();
    let found = tokio::task::spawn_blocking(move || -> Result<_> {
        found::list(&store.reader()?, &seen.sight)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(HarnessFoundList { found }))
}

/// One copy in full ([`FoundView`]): its files as an entry would hold
/// them, and what a version of them would be told. 404 for a copy out of
/// sight, as for one no machine has any more.
pub(super) async fn harness_found_view(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    let store = app.store.clone();
    let view: Result<FoundView, Refused> = tokio::task::spawn_blocking(move || -> Result<_> {
        found::view(&store.reader()?, id, &seen.sight)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(match view {
        Ok(view) => Json(view).into_response(),
        Err(why) => refused(why),
    })
}

/// Makes a draft of each copy named ([`HarnessImported`]), and publishes
/// it at once with `publish`. Every item is decided by itself and
/// answered in its result: one that is refused stops no other. 403, and
/// nothing made, for `publish` without `harness:publish`; 422 for more
/// items than a machine reports.
pub(super) async fn harness_found_import(
    State(app): State<App>,
    seen: Seen,
    Extension(caller): Extension<Caller>,
    Json(body): Json<HarnessImport>,
) -> Result<Response, ApiError> {
    if body.publish && !caller.holds(Permission::HarnessPublish) {
        let required = vec![Permission::HarnessWrite, Permission::HarnessPublish];
        let missing = vec![Permission::HarnessPublish];
        return Ok(caller
            .refused("publish what it imports", required, missing)
            .into_response());
    }
    if body.items.len() > MAX_IMPORT {
        let why = format!("an import takes at most {MAX_IMPORT} items");
        return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, why));
    }
    let item = |item: HarnessImportItem| ImportItem {
        found: item.found,
        name: item.name,
        paths: item.paths,
        over: item.over,
    };
    let import = Import {
        items: body.items.into_iter().map(item).collect(),
        publish: body.publish,
        note: body.note,
        origin: origin(&caller),
    };
    let now = now_ms();
    let done = app
        .store
        .exec(move |conn| found::import(conn, &import, &Bounds::HUB, &seen.sight, now))
        .await??;
    // NOTE: per scope once: whether what its machines are to have changed
    let mut changed: BTreeMap<Scope, bool> = BTreeMap::new();
    for done in &done {
        if let (Some(scope), Some((.., published))) = (&done.scope, done.made) {
            *changed.entry(scope.clone()).or_default() |= published;
        }
    }
    let mut stuck: Vec<_> = done.iter().flat_map(|done| done.stuck.clone()).collect();
    for (scope, machines) in changed {
        let change = Change {
            scope,
            machines,
            decided: None,
            stuck: std::mem::take(&mut stuck),
        };
        tell(&app, change).await;
    }
    let results = done.into_iter().map(HarnessImportResult::of).collect();
    Ok(Json(HarnessImported { results }).into_response())
}
