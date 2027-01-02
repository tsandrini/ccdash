//! HTTP API for the web UI and the phone: reads, plus renaming sessions,
//! replying to them and answering their prompts, starting, stopping,
//! forgetting and opening them (`/launches`), and the knowledge layer
//! (`/notes`, `/projects`: list, search, read, write, verify), the
//! devices' tokens (`/tokens`) and how the machines' copies of Claude
//! Code's state stand (`/sync`). Every `/api` route needs
//! `Authorization: Bearer <token>`: the bootstrap token from the
//! configuration, a device's own or a key (see `crate::tokens`), and the
//! permission the route is declared with (`routes`, `super::routes`,
//! `crate::permissions`): 403 names what the token lacks. What in an
//! answer or on the stream belongs to another code than its route's is
//! left out for a token without that code (`Seen::may`). `/act/{key}/…`
//! takes the key of a notification's buttons instead, one device's own for
//! one prompt, and checks that device's token at the click; `/collect`
//! and `/sync/` take a collector's token (see `super::collect`,
//! `crate::sync::hub`).

mod completion;
mod devices;
mod figures;
mod harness;
mod harness_found;
mod launches;
mod machines;
mod notes;
mod past;
mod seen;
mod sessions;
mod shared_settings;
mod state_sync;
mod web_push;
mod workspace_sync;
mod worktrees;

use std::{fs::OpenOptions, io::Write, path::PathBuf, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use axum::{
    Json, Router,
    extract::{ConnectInfo, DefaultBodyLimit, Request, State},
    handler::Handler,
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::broadcast};
use tower_http::{
    CompressionLevel,
    compression::{CompressionLayer, Predicate, predicate::SizeAbove},
};
use tracing::{info, warn};

use super::{
    attachments,
    collect::{self, Tokens},
    core::Hub,
    reports,
    routes::Routes,
    web,
};
use crate::{
    TS,
    actors::Actor,
    catalog::Catalog,
    config::HubConfig,
    fsx::ModeExt,
    list::Refused,
    paths,
    permissions::{Denied, Grant, Permission},
    push::Push,
    store::Store,
    sync, tokens,
    util::{self, now_ms},
    workspace::{
        Workspaces,
        hub::{self as wshub, GitState},
    },
};

pub(crate) use self::completion::*;
pub(crate) use self::devices::*;
use self::figures::*;
pub(crate) use self::harness::*;
pub(crate) use self::harness_found::*;
pub(crate) use self::launches::*;
use self::machines::*;
pub(crate) use self::notes::*;
use self::past::*;
pub(crate) use self::seen::*;
pub(crate) use self::sessions::*;
pub(crate) use self::shared_settings::*;
pub(crate) use self::state_sync::*;
pub(crate) use self::web_push::*;
pub(crate) use self::workspace_sync::*;
use self::worktrees::*;

const DAY_MS: i64 = 86_400_000;
const HOUR_MS: i64 = 3_600_000;
/// Messages shown with a session's conversation.
const SESSION_MESSAGES: usize = 50;
/// Notes in one export.
const MAX_EXPORT: usize = 500;
/// How long a stop waits for the session's host.
const STOP_WAIT: Duration = Duration::from_secs(30);
/// A suspend hands over pending state (up to 12 s) and runs its command
/// (up to 15 s) before the collector answers.
const POWER_WAIT: Duration = Duration::from_secs(40);

#[derive(Clone)]
pub struct App {
    pub(crate) hub: Hub,
    pub(crate) store: Store,
    pub(crate) workspaces: Arc<Workspaces>,
    /// Where phones open the UI.
    pub(crate) public_url: Arc<String>,
    /// Web Push, when it is on.
    push: Option<Arc<Push>>,
    /// The panel's files (see `web`).
    pub web_dir: Arc<PathBuf>,
    /// The reports' files and view links (see `reports`).
    pub(crate) reports: Arc<reports::Reports>,
    /// The files attached to prompts; None when `[attachments] enable` is off.
    pub(crate) attachments: Option<Arc<attachments::Attachments>>,
    /// Ids of tokens revoked since the start, or whose grant, expiry or
    /// view of private projects changed; open streams on them end.
    revoked: broadcast::Sender<i64>,
    /// The workspace repositories, when the workspace sync is on.
    pub(crate) git: Option<GitState>,
    /// Every past session, from the synced transcripts.
    catalog: Catalog,
    /// Tickets for the machines' shells (see `crate::terminal::hub`).
    pub(crate) terminals: Arc<crate::terminal::hub::Terminals>,
}

impl App {
    /// The tokens `ids` see something else than when their open streams
    /// began: those end, and their panels open them again.
    pub(crate) fn sight_changed(&self, ids: &[i64]) {
        for id in ids {
            let _ = self.revoked.send(*id);
        }
    }
}

/// What `auth` checks a bearer against.
#[derive(Clone)]
pub(crate) struct Guard {
    /// The configured token (`http.token_file`): accepted as is.
    bootstrap: Arc<String>,
    /// The devices' tokens, hashed.
    store: Store,
}

/// Who a request came from; on every `/api` request as an extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Auth {
    Bootstrap,
    /// A token of the store by its id: a device's or a key.
    Device(i64),
}

impl Auth {
    fn device(self) -> Option<i64> {
        match self {
            Self::Device(id) => Some(id),
            Self::Bootstrap => None,
        }
    }
}

/// What a request was signed in with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub(crate) enum CallerKind {
    /// The hub's configured token.
    Bootstrap,
    /// The token of a device paired by a link.
    Device,
    /// A key.
    Key,
}

/// What the caller is and may do; on every `/api` request as an
/// extension, next to [`Auth`]. The routes' check reads it
/// (`super::routes`).
#[derive(Clone, Debug)]
pub(crate) struct Caller {
    /// Its token as the request found it; none on the bootstrap token.
    token: Option<Arc<tokens::Token>>,
    grant: Grant,
}

impl Caller {
    /// A caller on `token` (none: the bootstrap token) granted `grant`.
    pub(crate) fn new(token: Option<tokens::Token>, grant: Grant) -> Self {
        Self {
            token: token.map(Arc::new),
            grant,
        }
    }

    pub(crate) fn kind(&self) -> CallerKind {
        match self.token.as_deref().map(|t| t.kind) {
            None => CallerKind::Bootstrap,
            Some(tokens::TokenKind::Device) => CallerKind::Device,
            Some(tokens::TokenKind::Key) => CallerKind::Key,
        }
    }

    /// Whether it may do what `permission` names.
    pub(crate) fn holds(&self, permission: Permission) -> bool {
        self.grant.holds(permission)
    }

    /// When its token stops working by itself (ms): a key's expiry.
    fn ends_at(&self) -> Option<i64> {
        self.token
            .as_deref()
            .filter(|t| t.kind == tokens::TokenKind::Key)
            .and_then(|t| t.expires_at)
    }

    /// How a refusal and the log call it.
    pub(crate) fn who(&self) -> &'static str {
        match self.kind() {
            CallerKind::Bootstrap => "the hub's token",
            CallerKind::Device => "this device",
            CallerKind::Key => "this key",
        }
    }

    /// Who what it writes is noted as.
    pub(crate) fn actor(&self) -> Actor {
        Actor::Panel(self.token.as_deref().map(|token| token.id))
    }

    /// What its token is called; none on the bootstrap token.
    pub(crate) fn label(&self) -> Option<&str> {
        self.token.as_deref().map(|token| token.label.as_str())
    }

    /// How the log names it: its kind with its token's id and label,
    /// never the secret (`key 7 "dev panel"`).
    pub(crate) fn named(&self) -> String {
        match self.token.as_deref() {
            None => "the hub's token".to_owned(),
            // NOTE: a label is the owner's text: quoted, so it cannot break a log line
            Some(token) => format!("{} {} {:?}", token.kind.name(), token.id, token.label),
        }
    }

    /// The refusal for lacking some of `required`.
    pub(crate) fn denied(&self, what: &str, required: Vec<Permission>) -> Denied {
        let missing = required
            .iter()
            .copied()
            .filter(|p| !self.holds(*p))
            .collect();
        Denied::new(self.who(), what, required, missing)
    }

    /// The refusal of something a handler found the caller may not do
    /// (`what`: "grant that"), for lacking `missing` of `required`; it is
    /// logged as the routes' own refusals are.
    fn refused(&self, what: &str, required: Vec<Permission>, missing: Vec<Permission>) -> Denied {
        let denied = Denied::new(self.who(), what, required, missing);
        info!("api: {} refused: {}", self.named(), denied.message);
        denied
    }

    /// What `grant` holds that the caller does not: empty when the caller
    /// may hand it out, or change and revoke a token that has it.
    fn lacks_of(&self, grant: &Grant) -> Vec<Permission> {
        self.grant.lacks_of(grant)
    }

    /// The workspaces its token is limited to, as the token names them;
    /// none when it sees all of them, as the hub's own token does.
    pub(crate) fn limit(&self) -> Option<&[String]> {
        self.token.as_deref().and_then(|t| t.workspaces.as_deref())
    }

    /// Whether a token limited to `workspaces` (none: it sees all) sees
    /// nothing the caller does not: one the caller may make, change or
    /// revoke as far as the workspaces go.
    fn sees_all_of(&self, workspaces: Option<&[String]>) -> bool {
        match (self.limit(), workspaces) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(own), Some(theirs)) => theirs.iter().all(|name| own.contains(name)),
        }
    }

    /// The refusal of something that reaches past the workspaces the
    /// caller sees (`what`: "hand out a workspace it does not see"): a
    /// 403 in the shape of the others, with no code missing and no
    /// workspace named. It is logged as the routes' own refusals are.
    pub(crate) fn beyond(&self, what: &str) -> Denied {
        let denied = Denied {
            message: format!(
                "{} may not {what}: it sees only some workspaces",
                self.who()
            ),
            required: Vec::new(),
            missing: Vec::new(),
        };
        info!("api: {} refused: {}", self.named(), denied.message);
        denied
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn serve(
    listener: TcpListener,
    hub: Hub,
    store: Store,
    token: Arc<String>,
    workspaces: Workspaces,
    tokens: Tokens,
    public_url: String,
    push: Option<Arc<Push>>,
    web_dir: PathBuf,
    sync: sync::hub::Mirror,
    git: Option<GitState>,
    reports: Arc<reports::Reports>,
    attachments: Option<Arc<attachments::Attachments>>,
    catalog: Catalog,
    terminals: Arc<crate::terminal::hub::Terminals>,
) {
    let (api, _) = routes().finish();
    let api = api
        .layer(middleware::from_fn_with_state(
            Guard {
                bootstrap: token,
                store: store.clone(),
            },
            auth,
        ))
        .layer(compressed());
    let mut app = Router::new()
        .route("/act/{key}/{action}", post(button))
        .route("/reports/-/view/{key}", get(reports::view))
        .merge(reports::upload_routes(tokens.clone(), reports.max_bytes()))
        .merge(attachments::routes(tokens.clone()))
        .merge(crate::terminal::hub::sockets(
            terminals.clone(),
            hub.clone(),
            tokens.clone(),
        ))
        .route(
            "/collect",
            get(collect::collect).with_state((
                hub.clone(),
                tokens.clone(),
                sync.changed.subscribe(),
            )),
        )
        .nest("/sync", sync::hub::routes(sync, tokens.clone()));
    if let Some(git) = git.clone() {
        app = app.nest("/git", wshub::routes(git, tokens));
    }
    let app = app
        .nest("/api/v1", api)
        .fallback(get(web::serve))
        .with_state(App {
            hub,
            store,
            workspaces: Arc::new(workspaces),
            public_url: Arc::new(public_url),
            push,
            web_dir: Arc::new(web_dir),
            revoked: broadcast::channel(16).0,
            git,
            reports,
            attachments,
            catalog,
            terminals,
        });
    if let Err(e) = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
    {
        warn!("http: {e}");
    }
}

/// Compresses the API's JSON for a client that takes gzip: a page of a
/// list is a tenth of its size on a phone's link. Nothing else: the
/// stream must not wait for a block to fill, and files and archives are
/// compressed already.
fn compressed() -> CompressionLayer<impl Predicate> {
    let json = |_, _, headers: &HeaderMap, _: &_| {
        headers
            .get(header::CONTENT_TYPE)
            .is_some_and(|kind| kind.as_bytes().starts_with(b"application/json"))
    };
    CompressionLayer::new()
        // NOTE: the hub may be a Pi: the first level is most of the gain at a third of the time
        .quality(CompressionLevel::Fastest)
        .compress_when(SizeAbove::new(1024).and(json))
}

/// Every route under `/api/v1` with the permission it needs: the one
/// place a route of the API is declared (the shells' and the projects'
/// own are merged in from their modules). What is reached without a token
/// (a view link, a shell's ticket, a notification's button) is outside
/// and is covered by the route here that hands it out.
pub(crate) fn routes() -> Routes {
    use Permission as P;
    Routes::new()
        .get_for_any_token("/me", me)
        .delete_for_any_token("/me", end_self)
        .get("/snapshot", P::SessionsRead, snapshot)
        .get("/stream", P::SessionsRead, stream)
        .get("/here", P::SessionsRead, here)
        .get("/sessions/{id}", P::SessionsRead, session)
        .get(
            "/sessions/{id}/agents/{agent}",
            P::SessionsRead,
            session_agent,
        )
        .post("/sessions/{id}/title", P::SessionsManage, rename)
        .post("/sessions/{id}/project", P::SessionsManage, set_project)
        .post("/sessions/{id}/reply", P::SessionsReply, reply)
        .post("/sessions/{id}/messages", P::SessionsReply, message)
        .post("/sessions/{id}/asks/{ask}", P::SessionsAnswer, answer)
        .post("/sessions/{id}/stop", P::SessionsStop, stop)
        .post("/sessions/{id}/interrupt", P::SessionsStop, interrupt)
        .post("/sessions/{id}/resolved", P::SessionsManage, resolve)
        .delete("/sessions/{id}/resolved", P::SessionsManage, keep_open)
        .post("/sessions/{id}/forget", P::SessionsManage, forget)
        .post("/sessions/{id}/open", P::SessionsManage, open)
        .put("/drafts/{key}", P::SessionsReply, put_draft)
        .delete("/drafts/{key}", P::SessionsReply, delete_draft)
        .post("/drafts/{key}/edit", P::SessionsReply, edit_draft)
        .post("/drafts/{key}/edit/cancel", P::SessionsReply, cancel_edit)
        .post("/launches", P::SessionsLaunch, launch)
        .get("/launches/{id}", P::SessionsRead, launch_of)
        // NOTE: also read to pin a session's project and to make a project
        .get("/launch-targets", P::SessionsRead, launch_targets)
        .get("/skills", P::SessionsRead, skills)
        // NOTE: it names the files of a machine: for who writes a prompt there, not for who reads
        .get("/paths", P::SessionsReply, paths)
        .get("/past", P::SessionsRead, past)
        .get("/past/{id}", P::SessionsRead, past_session)
        .get(
            "/past/{id}/conversation",
            P::SessionsRead,
            past_conversation,
        )
        .get("/prompts", P::SessionsRead, prompts)
        .get("/history", P::SessionsRead, history)
        .delete("/machines/{host}", P::MachinesForget, forget_machine)
        .post(
            "/machines/{host}/suspend",
            P::MachinesPower,
            suspend_machine,
        )
        .post("/machines/{host}/lock", P::MachinesPower, lock_machine)
        .post("/machines/{host}/wake", P::MachinesPower, wake_machine)
        .get("/worktrees", P::WorktreesRead, worktrees)
        .get("/worktrees/changes", P::WorktreesRead, worktree_changes)
        .post("/worktrees/remove", P::WorktreesManage, worktree_remove)
        .post("/worktrees/try", P::WorktreesManage, worktree_try)
        .post("/worktrees/back", P::WorktreesManage, worktree_back)
        .post("/worktrees/show", P::WorktreesManage, worktree_show)
        .merge(crate::terminal::hub::api())
        .merge(super::manage::api())
        .merge(super::workspaces::api())
        .get("/analytics", P::AnalyticsRead, analytics)
        .get("/store", P::AnalyticsRead, kept)
        .get("/limits", P::AnalyticsRead, limits)
        .get("/projects", P::NotesRead, projects_view)
        .get("/progress", P::NotesRead, progress)
        .get("/graph", P::NotesRead, graph)
        .get("/notes", P::NotesRead, notes)
        // NOTE: a POST for its body: it reads the picked notes into an archive
        .post("/notes/export", P::NotesRead, export_notes)
        .get("/notes/{workspace}/{slug}", P::NotesRead, note)
        .put("/notes/{workspace}/{slug}", P::NotesWrite, put_note)
        .post("/notes/{workspace}/{slug}/op", P::NotesWrite, note_op)
        .get("/reports", P::NotesRead, reports_list)
        // NOTE: a POST that changes nothing: it hands out the link a report is read by
        .post(
            "/reports/{workspace}/{slug}/view",
            P::NotesRead,
            reports::mint,
        )
        .get(
            "/reports/{workspace}/{slug}/file",
            P::NotesRead,
            reports::file,
        )
        .get("/attachments", P::AttachmentsRead, attachments::list)
        .post("/attachments", P::AttachmentsWrite, attachments::upload)
        .get("/attachments/{id}", P::AttachmentsRead, attachments::one)
        .patch("/attachments/{id}", P::AttachmentsWrite, attachments::patch)
        .delete(
            "/attachments/{id}",
            P::AttachmentsWrite,
            attachments::remove,
        )
        .post(
            "/attachments/{id}/transcribe",
            P::AttachmentsWrite,
            attachments::transcribe,
        )
        // NOTE: which devices get notifications: read with the devices
        .get("/push", P::DevicesRead, push_info)
        .post("/push/subscriptions", P::PushManage, push_subscribe)
        .delete("/push/subscriptions", P::PushManage, push_unsubscribe)
        .post("/push/test", P::PushManage, push_test)
        .put("/push/prefs", P::PushManage, push_prefs)
        .get("/tokens", P::DevicesRead, devices)
        .post("/tokens", P::DevicesManage, mint)
        .patch("/tokens/{id}", P::DevicesManage, change_token)
        .post("/tokens/{id}/renew", P::DevicesManage, renew)
        .delete("/tokens/{id}", P::DevicesManage, revoke)
        // NOTE: how many projects are out of this device's sight: read with the sessions
        .get("/private", P::SessionsRead, private_view)
        .put("/private", P::PrivateView, private_put)
        .post("/private/reveal", P::PrivateView, private_reveal)
        .delete("/private/reveal", P::PrivateView, private_hide)
        .get("/settings", P::SettingsRead, settings_all)
        .put("/settings/{key}", P::SettingsWrite, setting_put)
        .delete("/settings/{key}", P::SettingsWrite, setting_reset)
        .get("/harness", P::HarnessRead, harness_list)
        .get("/harness/{id}", P::HarnessRead, harness_view)
        .get("/harness/found", P::HarnessRead, harness_found_list)
        .get("/harness/machines", P::HarnessRead, harness_machines)
        .get("/harness/found/{id}", P::HarnessRead, harness_found_view)
        // NOTE: with `publish` it takes `harness:publish` too: asked in the handler
        .post(
            "/harness/found/import",
            P::HarnessWrite,
            harness_found_import,
        )
        // NOTE: a version's files, maybe in base64: more than a body's 2 MiB
        .post(
            "/harness",
            P::HarnessWrite,
            harness_new.layer(DefaultBodyLimit::max(harness::MAX_BODY)),
        )
        .post(
            "/harness/{id}/versions",
            P::HarnessWrite,
            harness_draft.layer(DefaultBodyLimit::max(harness::MAX_BODY)),
        )
        .post(
            "/harness/{id}/versions/{version}/restore",
            P::HarnessWrite,
            harness_restore,
        )
        .post(
            "/harness/{id}/versions/{version}/withdraw",
            P::HarnessWrite,
            harness_withdraw,
        )
        // NOTE: what is published is loaded by every session: a code of its own
        .post(
            "/harness/{id}/versions/{version}/publish",
            P::HarnessPublish,
            harness_publish,
        )
        .post(
            "/harness/{id}/versions/{version}/reject",
            P::HarnessPublish,
            harness_reject,
        )
        .delete("/harness/{id}", P::HarnessPublish, harness_remove)
        .post("/harness/remove", P::HarnessPublish, harness_remove_all)
        .get("/sync", P::SyncRead, sync_view)
        .get("/sync/stats", P::SyncRead, sync_stats)
        .post("/sync/{host}/resync", P::SyncManage, sync_resync)
        .delete("/sync/conflicts/{id}", P::SyncManage, sync_dismiss)
        .post("/sync/conflicts/{id}/resolve", P::SyncManage, sync_resolve)
        .get("/workspace", P::WorkspaceRead, workspace_view)
        .get("/workspace/stats", P::WorkspaceRead, workspace_stats)
        .get("/workspace/coverage", P::WorkspaceRead, workspace_coverage)
        .get(
            "/workspace/history/{*unit}",
            P::WorkspaceRead,
            workspace_history,
        )
        .get(
            "/workspace/conflicts/{id}/blob",
            P::WorkspaceRead,
            workspace_blob,
        )
        // NOTE: a POST for its body: what a configuration would decide, nothing changed
        .post(
            "/workspace/config/preview",
            P::WorkspaceRead,
            workspace_preview,
        )
        .put("/workspace/config", P::WorkspaceManage, workspace_config)
        .post(
            "/workspace/units/{*unit}",
            P::WorkspaceManage,
            workspace_unit,
        )
        .post(
            "/workspace/held/{host}/{*unit}",
            P::WorkspaceManage,
            workspace_held,
        )
        .post(
            "/workspace/conflicts/{id}",
            P::WorkspaceManage,
            workspace_conflict,
        )
        .post(
            "/workspace/{host}/resync",
            P::WorkspaceManage,
            workspace_resync,
        )
}

/// The address a request came from: the peer's, or behind a proxy on this
/// machine (the peer is loopback) what the proxy says: `X-Real-IP`, else
/// the last `X-Forwarded-For` entry (the one the proxy appended; earlier
/// ones a client may have sent itself).
pub(crate) fn client_ip(headers: &HeaderMap, peer: std::net::SocketAddr) -> std::net::IpAddr {
    if !peer.ip().is_loopback() {
        return peer.ip();
    }
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if let Some(ip) = header("x-real-ip").and_then(|v| v.trim().parse().ok()) {
        return ip;
    }
    header("x-forwarded-for")
        .and_then(|v| v.rsplit(',').next())
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(peer.ip())
}

/// The machine this request's device sits on: the connected collector
/// that links from the same address, if one does. The panel opens drafts
/// in an editor there.
async fn here(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let host = app.hub.here(client_ip(&headers, peer)).await?;
    Ok(Json(json!({ "host": host })))
}

/// Reads the configured token file, or the generated one in the state dir
/// (creating it on first use).
pub fn load_token(cfg: &HubConfig) -> Result<String> {
    if let Some(path) = &cfg.http.token_file {
        let path = std::path::PathBuf::from(util::expand_env(&path.to_string_lossy()));
        let token = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let token = token.trim();
        if token.is_empty() {
            bail!("{} is empty", path.display());
        }
        return Ok(token.to_owned());
    }
    let path = paths::state_dir().join("token");
    if let Ok(token) = std::fs::read_to_string(&path)
        && !token.trim().is_empty()
    {
        return Ok(token.trim().to_owned());
    }
    let token = util::random_hex(24)?;
    std::fs::create_dir_all(paths::state_dir())?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("creating {}", path.display()))?
        .write_all(token.as_bytes())?;
    Ok(token)
}

/// The bootstrap token in constant time, else a device's or a key by its
/// hash; what the token may do goes with the request.
async fn auth(State(guard): State<Guard>, mut request: Request, next: Next) -> Response {
    let given = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_owned);
    let Some(given) = given else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    // NOTE: the bootstrap token is no device: it never shows private projects
    let (who, screen, caller) =
        if util::constant_time_eq(given.as_bytes(), guard.bootstrap.as_bytes()) {
            (
                Auth::Bootstrap,
                Screen::default(),
                Caller::new(None, Grant::OWNER),
            )
        } else {
            match guard.device(&given, user_agent(request.headers())).await {
                Ok(Some(token)) => {
                    let now = now_ms();
                    let screen = Screen {
                        shows: token.shows_private(now),
                        until: token
                            .reveal_until
                            .filter(|until| !token.show_private && *until > now),
                    };
                    let grant = token.grant();
                    (
                        Auth::Device(token.id),
                        screen,
                        Caller::new(Some(token), grant),
                    )
                }
                Ok(None) => return StatusCode::UNAUTHORIZED.into_response(),
                Err(e) => {
                    warn!("auth: {e:#}");
                    return StatusCode::INTERNAL_SERVER_ERROR.into_response();
                }
            }
        };
    request.extensions_mut().insert(who);
    request.extensions_mut().insert(screen);
    request.extensions_mut().insert(caller);
    next.run(request).await
}

impl Guard {
    /// The token behind `secret`, if it is a live one; a device's first
    /// use claims it and the seen stamp moves at most once a minute,
    /// written before the request runs so what it reads is current.
    async fn device(
        &self,
        secret: &str,
        user_agent: Option<String>,
    ) -> Result<Option<tokens::Token>> {
        let store = self.store.clone();
        let secret = secret.to_owned();
        let now = now_ms();
        let found =
            tokio::task::spawn_blocking(move || tokens::lookup(&store.reader()?, &secret, now))
                .await??;
        let Some(token) = found else {
            return Ok(None);
        };
        let stale = token.unclaimed()
            || token.user_agent != user_agent
            || token
                .last_seen_at
                .is_none_or(|seen| now - seen >= tokens::SEEN_EVERY_MS);
        if stale {
            let id = token.id;
            self.store
                .exec(move |conn| tokens::touch(conn, id, user_agent.as_deref(), now))
                .await??;
        }
        Ok(Some(token))
    }
}

fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|ua| util::truncate(ua, 200))
}

/// What a request naming a workspace the hub does not have is told (400),
/// and one naming a workspace out of its token's sight just the same.
fn unknown_workspace(name: &str) -> ApiError {
    ApiError(
        StatusCode::BAD_REQUEST,
        format!("unknown workspace {name:?}"),
    )
}

pub(crate) struct ApiError(pub(crate) StatusCode, pub(crate) String);

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
    }
}

impl From<Refused> for ApiError {
    fn from(e: Refused) -> Self {
        Self(StatusCode::BAD_REQUEST, e.0)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.0.is_server_error() {
            warn!("api {}: {}", self.0, self.1);
        }
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod listener;

#[cfg(test)]
pub(super) mod permission_tests;

#[cfg(test)]
mod leak_tests;

#[cfg(test)]
mod list_tests;

#[cfg(test)]
mod media_tests;

#[cfg(test)]
mod skills_tests;
