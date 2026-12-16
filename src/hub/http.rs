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

use std::{
    collections::{BTreeSet, HashSet},
    convert::Infallible,
    fs::OpenOptions,
    io::Write,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, Path, Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    sync::{broadcast, oneshot},
};
use tokio_stream::{StreamExt, wrappers::BroadcastStream};
use tracing::{info, warn};
use ts_rs::TS;

use super::{
    attachments,
    collect::{self, Tokens},
    core::{Cmd, Dirs, Hub, LaunchIssue, LaunchReq},
    reports,
    routes::Routes,
    web,
};
use crate::{
    actions::{self, EFFORTS, MAX_PROMPT, PERMISSION_MODES},
    analytics::{self, Analytics, LimitTracks},
    ask::Answer,
    catalog::{self, Catalog},
    config::HubConfig,
    conversation,
    fsx::ModeExt,
    history::{self, History},
    knowledge::{
        self, Filter, NoteKind, NoteOp, Status, Upsert,
        export::NoteRef,
        projects::{self, Graph, Projects},
    },
    machine::PowerAction,
    messages,
    model::{Activity, Kind, LaunchTarget, Session, Snapshot, TargetWorkspace, Update},
    paths,
    permissions::{Denied, Grant, Permission, Preset},
    push::{self, Push},
    settings,
    store::{self, Store},
    sync::{self, SyncView},
    tokens,
    util::{self, now_ms},
    visibility::{Private, Sight, Viewer},
    workspace::{
        self as ws, Coverage, HeldAction, HeldView, Preview, Scope, Side, UnitView, WorkspaceStats,
        WorkspaceView, Workspaces,
        hub::{self as wshub, GitState, UnitOp},
    },
    worktrees::{WorktreeAsk, WorktreeReply, changes::Changes},
};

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
    git: Option<GitState>,
    /// Every past session, from the synced transcripts.
    catalog: Catalog,
    /// Tickets for the machines' shells (see `crate::terminal::hub`).
    pub(crate) terminals: Arc<crate::terminal::hub::Terminals>,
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
    fn limit(&self) -> Option<&[String]> {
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
    fn beyond(&self, what: &str) -> Denied {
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
    let api = api.layer(middleware::from_fn_with_state(
        Guard {
            bootstrap: token,
            store: store.clone(),
        },
        auth,
    ));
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
        .merge(crate::terminal::hub::api())
        .merge(super::manage::api())
        .get("/analytics", P::AnalyticsRead, analytics)
        .get("/store", P::AnalyticsRead, kept)
        .get("/limits", P::AnalyticsRead, limits)
        .get("/projects", P::NotesRead, projects_view)
        .get("/graph", P::NotesRead, graph)
        .get("/notes", P::NotesRead, notes)
        // NOTE: a POST for its body: it reads the picked notes into an archive
        .post("/notes/export", P::NotesRead, export_notes)
        .get("/notes/{workspace}/{slug}", P::NotesRead, note)
        .put("/notes/{workspace}/{slug}", P::NotesWrite, put_note)
        .post("/notes/{workspace}/{slug}/op", P::NotesWrite, note_op)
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

/// Whether the device of a request shows private projects; on every
/// `/api` request as an extension, next to [`Auth`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Screen {
    pub shows: bool,
    /// It shows them only until then (ms): a reveal.
    pub until: Option<i64>,
}

/// What the device behind a request does not see: the private projects,
/// unless it shows them, and every workspace its token is not limited to.
/// A handler that hands out sessions, notes, history, units or paths
/// takes one.
pub(crate) struct Seen {
    pub sight: Sight,
    pub private: Private,
    pub shows: bool,
    /// When a reveal ends (ms): what was shown goes out of sight again.
    pub until: Option<i64>,
    /// What the request's token may do: an answer leaves out what belongs
    /// to another code than its route's when the token lacks that code.
    grant: Grant,
}

/// What a stream has sent of the sessions, to follow each update with.
#[derive(Default)]
pub(crate) struct Told {
    /// The sessions sent: a removal is told only of one of these.
    shown: HashSet<String>,
    /// The sessions left out: their drafts are too.
    hidden: HashSet<String>,
}

impl Seen {
    /// Whether a session of `workspace`/`project` is in sight; one in no
    /// workspace is, unless the token is limited to some.
    pub fn session(&self, workspace: Option<&str>, project: Option<&str>) -> bool {
        self.sight.sees_placed(workspace.map(|ws| (ws, project)))
    }

    /// Whether `path` on a machine is in sight, by the workspace and the
    /// project it lies in; one outside every workspace is, unless the
    /// token is limited to some.
    pub fn path(&self, workspaces: &Workspaces, path: &str) -> bool {
        let placed = workspaces.locate(path);
        self.sight
            .sees_placed(placed.as_ref().map(|(ws, p)| (ws.as_str(), p.as_deref())))
    }

    /// Whether a worktree a machine reported is in sight: by the workspace
    /// and project the machine names, and by where its path lies.
    fn worktree(&self, workspaces: &Workspaces, w: &crate::worktrees::Worktree) -> bool {
        self.sight.sees(&w.workspace, w.project.as_deref()) && self.path(workspaces, &w.path)
    }

    /// Refuses a write to a note of a workspace out of sight as if there
    /// were no such note (404): for a token limited to some workspaces,
    /// a workspace the hub does not have answers the same.
    fn note_workspace(&self, workspace: &str) -> Result<(), ApiError> {
        if self.sight.sees_workspace(workspace) {
            Ok(())
        } else {
            Err(ApiError(StatusCode::NOT_FOUND, "no such note".into()))
        }
    }

    /// Whether the token is limited to some workspaces.
    pub fn limited(&self) -> bool {
        self.sight.limited()
    }

    /// The workspaces of `names` in sight, in their order.
    pub fn workspaces(&self, names: Vec<String>) -> Vec<String> {
        names
            .into_iter()
            .filter(|name| self.sight.sees_workspace(name))
            .collect()
    }

    /// Whether the request's token holds `permission`. A route's own code
    /// is checked before its handler; this is for the parts of an answer
    /// that belong to another one (`docs/security.md` §3 lists them).
    pub fn may(&self, permission: Permission) -> bool {
        self.grant.holds(permission)
    }

    fn sees(&self, s: &Session) -> bool {
        self.session(s.workspace.as_deref(), s.project.as_deref())
    }

    /// `snap` without the sessions out of sight and their drafts, without
    /// the workspaces out of sight, and without what belongs to a code
    /// the token lacks (the limits, the drafts); with the sessions sent
    /// and left out, for a stream that follows it. A token limited to some
    /// workspaces is left only the drafts of the sessions the snapshot
    /// shows it ([`Seen::drafts`] adds those of its other sessions).
    fn snapshot(&self, mut snap: Snapshot) -> (Snapshot, Told) {
        let hidden: HashSet<String> = snap
            .sessions
            .iter()
            .filter(|s| !self.sees(s))
            .map(|s| s.id.clone())
            .collect();
        if !hidden.is_empty() {
            snap.sessions.retain(|s| !hidden.contains(&s.id));
            snap.drafts
                .retain(|d| draft_session(&d.key).is_none_or(|id| !hidden.contains(id)));
        }
        if self.limited() {
            snap.workspaces = self.workspaces(snap.workspaces);
            // NOTE: a draft of the start sheet, or of a session not shown, stands in no
            // workspace this token is known to see
            let shown: HashSet<&str> = snap.sessions.iter().map(|s| s.id.as_str()).collect();
            snap.drafts
                .retain(|d| draft_session(&d.key).is_some_and(|id| shown.contains(id)));
        }
        if !self.may(Permission::AnalyticsRead) {
            snap.rate_limits = None;
        }
        if !self.may(Permission::SessionsReply) {
            snap.drafts.clear();
        }
        let shown = snap.sessions.iter().map(|s| s.id.clone()).collect();
        (snap, Told { shown, hidden })
    }

    /// The code an update belongs to when that is not the stream's own
    /// (`sessions:read`): a token without it is not sent the update.
    fn code_of(update: &Update) -> Option<Permission> {
        match update {
            Update::RateLimits { .. } => Some(Permission::AnalyticsRead),
            Update::Notes { .. } => Some(Permission::NotesRead),
            Update::Worktrees { .. } => Some(Permission::WorktreesRead),
            Update::Terminals { .. } => Some(Permission::ShellsRead),
            Update::Settings => Some(Permission::SettingsRead),
            // NOTE: a draft is the composer's: its routes have no other code
            Update::Draft { .. } => Some(Permission::SessionsReply),
            Update::Session { .. }
            | Update::Removed { .. }
            | Update::Hosts { .. }
            | Update::Hub { .. }
            | Update::Launch { .. } => None,
        }
    }

    /// What a stream that has `told` so much sends for `update`: nothing
    /// for what is out of sight or belongs to a code the token lacks, a
    /// removal for a session it showed that just went out of sight. A
    /// draft is the stream's to place first ([`Seen::draft`]) for a token
    /// limited to some workspaces.
    fn update(&self, update: Update, told: &mut Told) -> Option<Update> {
        if Self::code_of(&update).is_some_and(|code| !self.may(code)) {
            return None;
        }
        match update {
            Update::Removed { host, id } => {
                told.hidden.remove(&id);
                // NOTE: a removal names its session: told only of one this stream showed
                told.shown
                    .remove(&id)
                    .then_some(Update::Removed { host, id })
            }
            Update::Notes { workspace } if !self.sight.sees_workspace(&workspace) => None,
            Update::Session { session } if !self.sees(&session) => {
                told.hidden.insert(session.id.clone());
                // NOTE: a session that turned private, or left the workspace, leaves the screen
                told.shown.remove(&session.id).then(|| Update::Removed {
                    host: session.host.clone(),
                    id: session.id.clone(),
                })
            }
            Update::Session { session } => {
                told.hidden.remove(&session.id);
                told.shown.insert(session.id.clone());
                Some(Update::Session { session })
            }
            Update::Draft { draft }
                if draft_session(&draft.key).is_some_and(|id| told.hidden.contains(id)) =>
            {
                None
            }
            Update::Launch { launch }
                if !self
                    .sight
                    .sees(&launch.workspace, launch.project.as_deref()) =>
            {
                None
            }
            other => Some(other),
        }
    }
}

impl Seen {
    /// Whether a unit of the workspace sync (`<bundle>/<repo>`, the
    /// repository a project) is in sight. For a token limited to some
    /// workspaces, by where the machines keep it
    /// ([`Workspaces::locate_unit`]): one no machine places in a
    /// workspace is out of sight.
    fn unit(&self, workspaces: &Workspaces, unit: &str) -> bool {
        if !self.limited() {
            return unit
                .split_once('/')
                .is_none_or(|(ws, repo)| self.sight.sees(ws, repo.split('/').next()));
        }
        workspaces
            .locate_unit(unit)
            .is_some_and(|(ws, project)| self.sight.sees(&ws, project.as_deref()))
    }

    /// Refuses a unit out of sight as if the hub had none of that name.
    fn check_unit(&self, workspaces: &Workspaces, unit: &str) -> Result<(), ApiError> {
        if self.unit(workspaces, unit) {
            Ok(())
        } else {
            Err(ApiError(StatusCode::NOT_FOUND, "no such unit".into()))
        }
    }

    /// Whether a glob of the workspace sync's configuration names only
    /// what is in sight: for a token limited to some workspaces, one whose
    /// first component is a name, of a workspace in sight.
    fn glob(&self, workspaces: &Workspaces, pattern: &str) -> bool {
        if !self.limited() {
            return true;
        }
        let named: Vec<&str> = pattern
            .split('/')
            .take_while(|part| !part.contains(['*', '?']))
            .filter(|part| !part.is_empty())
            .collect();
        !named.is_empty() && self.unit(workspaces, &named.join("/"))
    }

    /// The workspace sync's configuration as this token reads it: for one
    /// limited to some workspaces, without the globs, bundles and units
    /// that name anything else, and without the patterns that hold a path.
    fn config(
        &self,
        workspaces: &Workspaces,
        mut config: ws::WorkspaceConfig,
    ) -> ws::WorkspaceConfig {
        if self.limited() {
            config.include.retain(|g| self.glob(workspaces, g));
            config.exclude.retain(|g| self.glob(workspaces, g));
            config.always_exclude.retain(|p| !p.contains('/'));
            config.sync_ignored.retain(|i| !i.pattern.contains('/'));
            config.bundles.retain(|b, _| self.unit(workspaces, b));
            config.units.retain(|u, _| self.unit(workspaces, u));
        }
        config
    }

    /// What a machine said went wrong with a sync, for a token limited to
    /// some workspaces: that something did, since its words may name a
    /// file or a unit of another workspace.
    fn sync_error(&self, error: Option<String>) -> Option<String> {
        match error {
            Some(_) if self.limited() => Some(
                "an error (its words may name another workspace: read it on a token that sees all)"
                    .into(),
            ),
            other => other,
        }
    }

    /// Whether a label `<workspace>/<project>` is in sight.
    fn label(&self, label: &str) -> bool {
        label
            .split_once('/')
            .is_none_or(|(ws, p)| p.is_empty() || self.sight.sees(ws, Some(p)))
    }

    /// Refuses the draft of a session out of sight, and for a token
    /// limited to some workspaces the start sheet's drafts (`start`,
    /// `issue:<slug>`), which stand in none.
    async fn draft(&self, app: &App, key: &str) -> Result<(), ApiError> {
        match draft_session(key) {
            Some(id) => self.check(app, id).await,
            None if self.limited() => Err(ApiError(StatusCode::NOT_FOUND, "no such draft".into())),
            None => Ok(()),
        }
    }

    /// The drafts of `all` a token limited to some workspaces sees beyond
    /// those [`Seen::snapshot`] left in `snap`: the ones of its sessions
    /// that have ended. Nothing to add for a token that sees every
    /// workspace, or one without the drafts' code.
    async fn drafts(&self, app: &App, snap: &mut Snapshot, all: Vec<crate::model::Draft>) {
        if !self.limited() || !self.may(Permission::SessionsReply) {
            return;
        }
        for draft in all {
            if !snap.drafts.iter().any(|d| d.key == draft.key)
                && self.draft(app, &draft.key).await.is_ok()
            {
                snap.drafts.push(draft);
            }
        }
    }

    /// The ids of the sessions out of sight: stored ones by their place,
    /// and the `live` ones.
    pub(crate) fn hidden_sessions(
        &self,
        conn: &rusqlite::Connection,
        live: &[Session],
    ) -> Result<HashSet<String>> {
        let mut hidden: HashSet<String> = live
            .iter()
            .filter(|s| !self.sees(s))
            .map(|s| s.id.clone())
            .collect();
        if self.sight.is_clear() {
            return Ok(hidden);
        }
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT x.id FROM sessions x WHERE NOT {}",
            crate::visibility::SQL_SESSION_SEEN
        ))?;
        for id in stmt.query_map(
            rusqlite::named_params! { ":sight": self.sight.sql() },
            |r| r.get::<_, String>(0),
        )? {
            hidden.insert(id?);
        }
        Ok(hidden)
    }

    /// Refuses a past session out of sight as if there were none: as
    /// [`Seen::check`], and by where the catalog has it too, which is the
    /// newest directory holding a transcript of that id.
    async fn past(&self, app: &App, id: &str) -> Result<(), ApiError> {
        self.check(app, id).await?;
        match past_stub(app, id).await? {
            Some(s) if !self.sees(&s) => {
                Err(ApiError(StatusCode::NOT_FOUND, "no such session".into()))
            }
            _ => Ok(()),
        }
    }

    /// `found` for the `key` that asked for it. A token limited to some
    /// workspaces names a session by its whole id, or its short one:
    /// whether less of an id finds a session depends on the sessions out
    /// of its sight, and would tell of them.
    pub(crate) fn named(&self, key: &str, found: Option<Session>) -> Option<Session> {
        found.filter(|s| !self.limited() || s.id == key || s.short_id.as_deref() == Some(key))
    }

    /// Refuses a session out of sight as if there were none. For a token
    /// limited to some workspaces, one the hub does not find is refused
    /// the same way: a limit denies what it cannot place.
    pub(crate) async fn check(&self, app: &App, key: &str) -> Result<(), ApiError> {
        let session = match app.hub.resolve(key).await? {
            Some(s) => Some(s),
            None => match ended(app, key).await? {
                Some(s) => Some(s),
                None => past_stub(app, key).await?,
            },
        };
        match self.named(key, session) {
            Some(s) if self.sees(&s) => Ok(()),
            None if !self.limited() => Ok(()),
            _ => Err(ApiError(StatusCode::NOT_FOUND, "no such session".into())),
        }
    }
}

/// What of Claude Code's state on the hub (the state sync) a token sees:
/// a file by the session it belongs to, or by the project directory it is
/// filed under (`projects/<dir>/…`).
struct StateSight {
    /// Sessions out of sight.
    hidden: HashSet<String>,
    /// For a token limited to some workspaces: the stored sessions in its
    /// sight, and the project directories that hold sessions in its sight
    /// and none out of it. Such a token sees nothing it cannot place so.
    placed: Option<(HashSet<String>, HashSet<String>)>,
}

impl StateSight {
    /// Whether the file at `path` (below `~/.claude`), of `session` when
    /// it belongs to one, is in sight.
    fn sees(&self, path: &str, session: Option<&str>) -> bool {
        if session.is_some_and(|s| self.hidden.contains(s)) {
            return false;
        }
        let Some((sessions, dirs)) = &self.placed else {
            return true;
        };
        let dir = path
            .strip_prefix("projects/")
            .and_then(|rest| rest.split('/').next());
        session.is_some_and(|s| sessions.contains(s)) || dir.is_some_and(|d| dirs.contains(d))
    }
}

impl Seen {
    /// What this token sees of Claude Code's state on the hub; `live` are
    /// the sessions running now.
    fn state(&self, conn: &rusqlite::Connection, live: &[Session]) -> Result<StateSight> {
        let hidden = self.hidden_sessions(conn, live)?;
        if !self.limited() {
            return Ok(StateSight {
                hidden,
                placed: None,
            });
        }
        let mut stmt = conn.prepare_cached(&format!(
            "SELECT x.id, x.cwd, {} FROM sessions x",
            crate::visibility::SQL_SESSION_SEEN
        ))?;
        let rows = stmt.query_map(
            rusqlite::named_params! { ":sight": self.sight.sql() },
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, bool>(2)?,
                ))
            },
        )?;
        let (mut sessions, mut dirs, mut others) = (HashSet::new(), HashSet::new(), HashSet::new());
        for row in rows {
            let (id, cwd, seen) = row?;
            let dir = sync::hub::dir_name(&cwd);
            if seen && !hidden.contains(&id) {
                sessions.insert(id);
                dirs.insert(dir);
            } else {
                others.insert(dir);
            }
        }
        // NOTE: two directories may share a name there: one out of sight hides both
        dirs.retain(|dir| !others.contains(dir));
        Ok(StateSight {
            hidden,
            placed: Some((sessions, dirs)),
        })
    }
}

/// The session a draft's key names (`session:<id>`, `resume:<id>`).
fn draft_session(key: &str) -> Option<&str> {
    key.strip_prefix("session:")
        .or_else(|| key.strip_prefix("resume:"))
}

impl axum::extract::FromRequestParts<App> for Seen {
    type Rejection = StatusCode;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        app: &App,
    ) -> Result<Self, Self::Rejection> {
        let screen = parts
            .extensions
            .get::<Screen>()
            .copied()
            .unwrap_or_default();
        let private = app.hub.private();
        // NOTE: the token check puts the caller on every request: without one, nothing is
        // held and nothing seen
        let caller = parts.extensions.get::<Caller>();
        let grant = caller.map_or_else(|| Grant::of([]), |caller| caller.grant.clone());
        let viewer = match caller {
            None => Viewer::Screen {
                shows: screen.shows,
                only: Some(BTreeSet::new()),
            },
            Some(caller) => Viewer::token(screen.shows, caller.limit(), &app.workspaces.names()),
        };
        Ok(Self {
            sight: viewer.sight(&private),
            private,
            shows: screen.shows,
            until: screen.until,
            grant,
        })
    }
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

async fn snapshot(State(app): State<App>, seen: Seen) -> Result<Json<Snapshot>, ApiError> {
    let snap = app.hub.snapshot().await?;
    let drafts = snap.drafts.clone();
    let mut snap = seen.snapshot(snap).0;
    seen.drafts(&app, &mut snap, drafts).await;
    Ok(Json(snap))
}

#[derive(Deserialize)]
struct ConversationQuery {
    /// Page backwards: only exchanges that started before this timestamp.
    before: Option<i64>,
    limit: Option<usize>,
}

/// The session, its conversation (newest `limit` exchanges, default 10), and
/// whole-session stats on the first page.
async fn session(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Query(query): Query<ConversationQuery>,
) -> Result<Json<Value>, ApiError> {
    let session = match app.hub.resolve(&id).await? {
        Some(session) => Some(session),
        None => ended(&app, &id).await?,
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

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct Rename {
    title: String,
}

/// Renames a session; Claude Code adopts the title at its next prompt.
async fn rename(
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
async fn set_project(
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
async fn reply(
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
async fn message(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Json(body): Json<Reply>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let message = app
        .hub
        .message(&id, &body.text)
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "message": message })))
}

/// Answers one of the session's open prompts; the terminal dialog closes
/// with it.
async fn answer(
    State(app): State<App>,
    seen: Seen,
    Path((id, ask)): Path<(String, String)>,
    Json(answer): Json<Answer>,
) -> Result<Json<Value>, ApiError> {
    seen.check(&app, &id).await?;
    let session = app
        .hub
        .answer(&id, &ask, answer)
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "session": session })))
}

/// A session the live state no longer holds, from its row in the store.
async fn ended(app: &App, key: &str) -> Result<Option<Session>, ApiError> {
    let (store, workspaces, key) = (app.store.clone(), app.workspaces.clone(), key.to_owned());
    Ok(tokio::task::spawn_blocking(move || -> Result<_> {
        store::ended_session(&store.reader()?, &key, &workspaces)
    })
    .await
    .map_err(anyhow::Error::from)??)
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct LaunchBody {
    /// A connected host.
    host: String,
    workspace: String,
    /// A project of the workspace (as `/projects` lists them) the session
    /// is placed under; none leaves it workspace-wide. The directory is the
    /// workspace's either way.
    #[serde(default)]
    #[ts(optional)]
    project: Option<String>,
    prompt: String,
    /// A model alias or name; the host's default when absent.
    #[serde(default)]
    #[ts(optional)]
    model: Option<String>,
    /// `plan` or `acceptEdits`; the host's default when absent or `default`.
    #[serde(default)]
    #[ts(optional)]
    permission_mode: Option<String>,
    /// `low`, `medium`, `high`, `xhigh` or `max`; the session's own when
    /// absent.
    #[serde(default)]
    #[ts(optional)]
    effort: Option<String>,
    /// An ended session to continue (on its host, in its directory).
    #[serde(default)]
    #[ts(optional)]
    resume: Option<String>,
    /// `resume` may still be running: a background session is stopped
    /// first, then continued (as a copy, when anything about it changes).
    #[serde(default)]
    #[ts(optional)]
    restart: Option<bool>,
    /// An open issue of the workspace the session is started for: it
    /// claims it as soon as it reports, so the board shows it working.
    #[serde(default)]
    #[ts(optional)]
    issue: Option<String>,
    /// A private chat: kept in the hub's memory only, deleted from its
    /// machine when it ends. Never with `resume` or `issue`.
    #[serde(default)]
    #[ts(optional)]
    private: Option<bool>,
}

/// Starts a background session at the workspace's directory under a known
/// project, or continues an ended one (with `restart`, a running background
/// one, stopped first); `202 { launch }`, followed by
/// `launch` updates on the stream. The directory is the workspace's (the
/// harness and direnv live there), never the client's; the project is the
/// session's label.
async fn launch(
    State(app): State<App>,
    seen: Seen,
    Json(body): Json<LaunchBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let refuse = |message: String| ApiError(StatusCode::UNPROCESSABLE_ENTITY, message);
    if !seen.sight.sees(&body.workspace, body.project.as_deref()) {
        return Err(refuse(format!(
            "{:?} is not a project of {}",
            body.project.as_deref().unwrap_or_default(),
            body.workspace
        )));
    }
    let prompt = body.prompt.trim().to_owned();
    if prompt.is_empty() {
        return Err(refuse("the prompt is empty".into()));
    }
    if prompt.chars().count() > MAX_PROMPT {
        return Err(refuse(format!(
            "prompts are at most {MAX_PROMPT} characters"
        )));
    }
    let model = body.model.filter(|m| !m.trim().is_empty());
    if let Some(m) = &model
        && !actions::valid_model(m)
    {
        return Err(refuse(format!("unknown model {m:?}")));
    }
    let permission_mode = body
        .permission_mode
        .filter(|m| !m.is_empty() && m != "default");
    if let Some(m) = &permission_mode
        && !PERMISSION_MODES.contains(&m.as_str())
    {
        return Err(refuse(format!("permission mode {m:?} is not offered")));
    }
    let effort = body.effort.filter(|e| !e.is_empty());
    if let Some(e) = &effort
        && !EFFORTS.contains(&e.as_str())
    {
        return Err(refuse(format!("effort {e:?} is not offered")));
    }
    if !app.workspaces.names().contains(&body.workspace) {
        return Err(refuse(format!("unknown workspace {:?}", body.workspace)));
    }
    // NOTE: the machine's own directory of the workspace; its collector looks again
    let ws_dir = app
        .workspaces
        .dir_on(&body.host, &body.workspace)
        .or_else(|| app.workspaces.dir(&body.workspace))
        .ok_or_else(|| {
            refuse(format!(
                "{} has no directory of the workspace {:?}",
                body.host, body.workspace
            ))
        })?;
    // The running session to stop before it is continued.
    let mut restart = None;
    let (cwd, resume) = match &body.resume {
        Some(key) => {
            // NOTE: before anything is said of it: a session out of sight is none
            seen.check(&app, key).await?;
            let live = app.hub.resolve(key).await?;
            if let Some(s) = live.as_ref().filter(|s| s.activity != Activity::Gone) {
                if body.restart != Some(true) {
                    return Err(ApiError(
                        StatusCode::CONFLICT,
                        "the session is still running".into(),
                    ));
                }
                if s.kind != Kind::Background {
                    return Err(refuse(
                        "only a background session restarts from here: change it in its terminal"
                            .into(),
                    ));
                }
                if s.host != body.host {
                    return Err(refuse(format!(
                        "the session runs on {}: it restarts there",
                        s.host
                    )));
                }
                restart = Some(s.id.clone());
            }
            let s = match live {
                Some(s) => s,
                None => match ended(&app, key).await? {
                    Some(s) => s,
                    None => past_stub(&app, key)
                        .await?
                        .ok_or(ApiError(StatusCode::NOT_FOUND, "no such session".into()))?,
                },
            };
            if s.workspace.is_none() {
                return Err(refuse(format!(
                    "the session ran outside every workspace ({}): resume it in a terminal there",
                    s.cwd
                )));
            }
            if s.host != body.host && !continues_elsewhere(&app, &s.id, &body.host).await? {
                if !app
                    .hub
                    .sync_hosts()
                    .await?
                    .iter()
                    .any(|h| h.host == body.host && h.connected)
                {
                    return Err(ApiError(
                        StatusCode::CONFLICT,
                        format!("{} is not connected", body.host),
                    ));
                }
                return Err(refuse(format!(
                    "the session ran on {}, and {} does not get its transcript through the hub",
                    s.host, body.host
                )));
            }
            if (s.workspace.as_ref(), &s.project) != (Some(&body.workspace), &body.project) {
                return Err(refuse("the session ran in another project".into()));
            }
            // NOTE: where the session ran, as the machine it continues on has it
            let cwd = app.workspaces.on(&body.host, &s.cwd).unwrap_or(s.cwd);
            (cwd, Some(s.id))
        }
        None => {
            let targets = targets_of(&app, &seen.sight).await?;
            let host = targets
                .iter()
                .find(|t| t.host == body.host)
                .ok_or_else(|| {
                    ApiError(
                        StatusCode::CONFLICT,
                        format!("{} is not connected", body.host),
                    )
                })?;
            let ws = host
                .workspaces
                .iter()
                .find(|w| w.name == body.workspace)
                .ok_or_else(|| refuse(format!("{} has no directory {ws_dir}", body.host)))?;
            // NOTE: always the workspace root; the project is metadata, applied when the session reports
            match &body.project {
                Some(project) if !ws.projects.contains(project) => {
                    return Err(refuse(format!(
                        "{project:?} is not a known project of {} on {}",
                        body.workspace, body.host
                    )));
                }
                _ => (ws_dir, None),
            }
        }
    };
    let issue = match &body.issue {
        Some(slug) => Some(open_issue(&app, &body.workspace, slug).await?),
        None => None,
    };
    let private = body.private == Some(true);
    if private && (resume.is_some() || issue.is_some()) {
        return Err(refuse(
            "a private chat starts afresh: it continues no session and works on no issue".into(),
        ));
    }
    // NOTE: last, so a refused request leaves the session running
    if let Some(id) = restart {
        tokio::time::timeout(
            STOP_WAIT,
            app.hub.session_cmd(|reply| Cmd::Stop { key: id, reply }),
        )
        .await
        .map_err(|_| {
            ApiError(
                StatusCode::GATEWAY_TIMEOUT,
                "the host did not answer the stop: the session was not restarted".into(),
            )
        })??
        .map_err(|e| {
            ApiError(
                StatusCode::CONFLICT,
                format!("the session was not stopped, so nothing changed: {e}"),
            )
        })?;
    }
    let launch = app
        .hub
        .launch(LaunchReq {
            host: body.host,
            workspace: body.workspace,
            project: body.project,
            cwd,
            prompt,
            model,
            permission_mode,
            effort,
            resume,
            issue,
            private,
        })
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok((StatusCode::ACCEPTED, Json(json!({ "launch": launch }))))
}

/// A session only the catalog knows (its transcript is on the hub, the
/// store never saw it run), as an ended session to continue.
async fn past_stub(app: &App, id: &str) -> Result<Option<Session>, ApiError> {
    let (catalog, workspaces, id) = (app.catalog.clone(), app.workspaces.clone(), id.to_owned());
    let found = tokio::task::spawn_blocking(move || -> Result<_> {
        catalog::find(&catalog.reader()?, &workspaces, &Default::default(), &id)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(found.map(|p| {
        let mut s = Session::stub(&p.host, &p.id, &p.cwd);
        s.workspace = p.workspace;
        s.project = p.project;
        s.title = p.title;
        s.activity = Activity::Gone;
        s.activity_since = p.last_at;
        s.started_at = p.first_at;
        s.last_event_at = p.last_at;
        s
    }))
}

/// Ids of the sessions running now.
async fn open_ids(app: &App) -> Result<std::collections::HashSet<String>, ApiError> {
    Ok(app
        .hub
        .snapshot()
        .await?
        .sessions
        .into_iter()
        .filter(|s| s.activity != Activity::Gone)
        .map(|s| s.id)
        .collect())
}

#[derive(Deserialize)]
struct PastQuery {
    /// Words to find in prompts, replies and titles.
    q: Option<String>,
    /// Machines, comma-separated: sessions any of them wrote to.
    host: Option<String>,
    /// The scope's workspaces, comma-separated.
    workspace: Option<String>,
    /// A facet key: `workspace/project`, `workspace/`, `-` (outside).
    project: Option<String>,
    /// Sessions active since then (ms).
    since: Option<i64>,
    sort: Option<catalog::Sort>,
    offset: Option<usize>,
    limit: Option<usize>,
}

fn list_param(raw: Option<&str>) -> Vec<String> {
    raw.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Every past session, filtered, counted, searched and sorted (`PastPage`).
async fn past(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<PastQuery>,
) -> Result<Json<catalog::Page>, ApiError> {
    let workspaces = list_param(query.workspace.as_deref());
    if let Some(unknown) = workspaces
        .iter()
        .find(|w| app.workspaces.dir(w).is_none() || !seen.sight.sees_workspace(w))
    {
        return Err(unknown_workspace(unknown));
    }
    let q = catalog::Query {
        text: query.q.filter(|q| !q.trim().is_empty()),
        hosts: list_param(query.host.as_deref()),
        workspaces,
        project: query.project.filter(|p| !p.is_empty()),
        since: query.since,
        sort: query.sort.unwrap_or_default(),
        offset: query.offset.unwrap_or(0),
        limit: query.limit.unwrap_or(50),
    };
    let open = open_ids(&app).await?;
    let (catalog, workspaces) = (app.catalog.clone(), app.workspaces.clone());
    let mut page = tokio::task::spawn_blocking(move || -> Result<_> {
        catalog::list(
            &catalog.reader()?,
            &workspaces,
            &open,
            &q,
            &seen.sight,
            now_ms(),
        )
    })
    .await
    .map_err(anyhow::Error::from)??;
    page.pending = app.catalog.progress.pending();
    page.ready = app.catalog.progress.ready();
    Ok(Json(page))
}

#[derive(Deserialize)]
struct PastSessionQuery {
    /// The list's search, to show where it matched.
    q: Option<String>,
}

/// One past session's overview (`PastDetail`).
async fn past_session(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Query(query): Query<PastSessionQuery>,
) -> Result<Json<catalog::PastDetail>, ApiError> {
    seen.past(&app, &id).await?;
    let open = open_ids(&app).await?;
    let (catalog, workspaces) = (app.catalog.clone(), app.workspaces.clone());
    tokio::task::spawn_blocking(move || -> Result<_> {
        catalog::detail(
            &catalog.reader()?,
            &workspaces,
            &open,
            &id,
            query.q.as_deref(),
        )
    })
    .await
    .map_err(anyhow::Error::from)??
    .map(Json)
    .ok_or(ApiError(StatusCode::NOT_FOUND, "no such session".into()))
}

#[derive(Deserialize)]
struct PastConversationQuery {
    offset: Option<i64>,
    /// A text's id: the page starts a few texts before it.
    around: Option<i64>,
    limit: Option<i64>,
}

/// A page of a past session's prompts and Claude's text (`PastConversation`).
async fn past_conversation(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Query(query): Query<PastConversationQuery>,
) -> Result<Json<catalog::Conversation>, ApiError> {
    seen.past(&app, &id).await?;
    let catalog = app.catalog.clone();
    tokio::task::spawn_blocking(move || -> Result<_> {
        catalog::conversation(
            &catalog.reader()?,
            &id,
            query.offset,
            query.around,
            query.limit.unwrap_or(60),
        )
    })
    .await
    .map_err(anyhow::Error::from)??
    .map(Json)
    .ok_or(ApiError(StatusCode::NOT_FOUND, "no such session".into()))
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
async fn put_draft(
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

async fn delete_draft(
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
async fn edit_draft(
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
async fn cancel_edit(
    State(app): State<App>,
    seen: Seen,
    Path(key): Path<String>,
) -> Result<Json<Value>, ApiError> {
    seen.draft(&app, &key).await?;
    let draft = app.hub.cancel_edit(&key).await?.map_err(draft_error)?;
    Ok(Json(json!({ "draft": draft })))
}

/// The linked git worktrees every machine last reported, by machine, each
/// with the live sessions seen working in it: those, and the session
/// that had a worktree made, only for a token that reads sessions.
async fn worktrees(State(app): State<App>, seen: Seen) -> Result<Json<Value>, ApiError> {
    let mut hosts = app.hub.worktrees().await?;
    let sessions = seen.may(Permission::SessionsRead);
    for host in &mut hosts {
        host.worktrees
            .retain(|w| seen.worktree(&app.workspaces, &w.worktree));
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
struct WorktreeAt {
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
            |w| !seen.worktree(&app.workspaces, &w.worktree),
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
struct ChangesQuery {
    /// False for the files alone, without the diff (default: with it).
    diff: Option<bool>,
}

/// What a worktree holds that its base checkout lacks, computed on its
/// machine now: the files and one diff, or with `diff=false` the files
/// alone (`diff` is empty then).
async fn worktree_changes(
    State(app): State<App>,
    seen: Seen,
    Query(at): Query<WorktreeAt>,
    Query(query): Query<ChangesQuery>,
) -> Result<Json<Changes>, ApiError> {
    let what = if query.diff == Some(false) {
        WorktreeAsk::Summary
    } else {
        WorktreeAsk::Changes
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
async fn worktree_remove(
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
async fn worktree_try(
    State(app): State<App>,
    seen: Seen,
    Json(at): Json<WorktreeAt>,
) -> Result<Json<Value>, ApiError> {
    worktree_done(&app, &seen, &at, WorktreeAsk::Try).await
}

/// "Put it back": takes a tried worktree's changes out of the base
/// checkout again.
async fn worktree_back(
    State(app): State<App>,
    seen: Seen,
    Json(at): Json<WorktreeAt>,
) -> Result<Json<Value>, ApiError> {
    worktree_done(&app, &seen, &at, WorktreeAsk::Back).await
}

/// Where sessions can start: connected hosts, the workspaces whose
/// directory they have, and the projects with notes and a directory there.
async fn launch_targets(State(app): State<App>, seen: Seen) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "hosts": targets_of(&app, &seen.sight).await? }),
    ))
}

#[derive(Deserialize)]
struct SkillsQuery {
    host: String,
    /// The session's workspace; without one only the host's own skills.
    workspace: Option<String>,
}

/// What `/` offers in a composer writing to a session on `host` in
/// `workspace`: the host's user and plugin skills plus that workspace's,
/// when it is in the caller's sight.
async fn skills(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<SkillsQuery>,
) -> Result<Json<Value>, ApiError> {
    let all = app.hub.host_skills(&query.host).await?;
    let workspace = query.workspace.as_deref().filter(|w| !w.is_empty());
    let mut skills = skills_for(all, workspace);
    skills.retain(|s| {
        s.scope != crate::model::SkillScope::Workspace
            || seen
                .sight
                .sees_placed(s.workspace.as_deref().map(|ws| (ws, None)))
    });
    Ok(Json(json!({ "skills": skills })))
}

/// The host's skills for one workspace: other workspaces' drop, the rest
/// stays, sorted by command.
fn skills_for(all: Vec<crate::model::Skill>, workspace: Option<&str>) -> Vec<crate::model::Skill> {
    let mut skills: Vec<_> = all
        .into_iter()
        .filter(|s| match s.scope {
            crate::model::SkillScope::Workspace => s.workspace.as_deref() == workspace,
            crate::model::SkillScope::User | crate::model::SkillScope::Plugin => true,
        })
        .collect();
    skills.sort();
    skills
}

async fn targets_of(app: &App, sight: &Sight) -> Result<Vec<LaunchTarget>, ApiError> {
    let hosts = app.hub.host_dirs().await?;
    let mut names = app.workspaces.names();
    names.retain(|name| sight.sees_workspace(name));
    let (store, sight) = (app.store.clone(), sight.clone());
    let projects = tokio::task::spawn_blocking(move || -> Result<Vec<(String, Vec<String>)>> {
        let conn = store.reader()?;
        let now = now_ms();
        names
            .into_iter()
            .map(|ws| Ok((ws.clone(), projects::names(&conn, &ws, &sight, now)?)))
            .collect()
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(launch_targets_from(hosts, &projects, &app.workspaces))
}

/// Each host's workspaces (in the configured order) with the projects
/// that have notes and a directory on that host.
fn launch_targets_from(
    hosts: Vec<(String, Dirs)>,
    projects: &[(String, Vec<String>)],
    workspaces: &Workspaces,
) -> Vec<LaunchTarget> {
    hosts
        .into_iter()
        .map(|(host, dirs)| LaunchTarget {
            workspaces: projects
                .iter()
                .filter_map(|(ws, names)| {
                    let here = dirs.get(ws)?;
                    Some(TargetWorkspace {
                        name: ws.clone(),
                        projects: names.iter().filter(|p| here.contains(p)).cloned().collect(),
                        dir: workspaces.known_dir(&host, ws),
                    })
                })
                .collect(),
            host,
        })
        .collect()
}

/// A launch while the hub keeps it (15 minutes); none out of sight.
async fn launch_of(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let launch = app
        .hub
        .launch_of(&id)
        .await?
        .filter(|l| seen.sight.sees(&l.workspace, l.project.as_deref()))
        .ok_or(ApiError(StatusCode::NOT_FOUND, "no such launch".into()))?;
    Ok(Json(json!({ "launch": launch })))
}

/// Stops a running session: `claude stop` for a background one, SIGTERM
/// for an interactive one; answers once its host has.
async fn stop(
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
async fn interrupt(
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
async fn resolve(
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
async fn keep_open(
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
async fn forget(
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

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SuspendBody {
    /// Suspend even while sessions there work or wait on a prompt.
    force: bool,
}

/// Suspends a machine whose collector allows it (`[power] suspend`) and
/// answers with its status once it is on its way to sleep. Refused while
/// sessions work there (409): they are named only to a caller that sees
/// every session, counted to the others.
async fn suspend_machine(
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
async fn lock_machine(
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
async fn wake_machine(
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
async fn forget_machine(
    State(app): State<App>,
    Path(host): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let (reply, rx) = oneshot::channel();
    app.hub.send(Cmd::ForgetHost { host, reply }).await?;
    rx.await
        .context("hub stopped")?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({})))
}

/// Focuses the session's window on its host, or attaches a background
/// session there in a new terminal.
async fn open(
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
struct PromptsQuery {
    /// One session (id, short id or prefix); else every session in scope.
    session: Option<String>,
    /// Comma-separated workspace names; every workspace when empty.
    workspace: Option<String>,
    /// Words the prompt must all hold.
    q: Option<String>,
    limit: Option<usize>,
}

/// Recent prompts, newest first and de-duplicated, for the composer's
/// history: `session=` narrows to one session, `workspace=` to workspaces,
/// `q=` to the prompts holding every word.
async fn prompts(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<PromptsQuery>,
) -> Result<Json<Value>, ApiError> {
    let names = query.workspace.as_deref().filter(|w| !w.is_empty());
    let (dirs, except) = scope_dirs(&app.workspaces, &seen, names)?;
    let dirs = dirs.map(|dirs| crate::workspace::dirs_param(&dirs, &except));
    let session = match query.session.filter(|s| !s.is_empty()) {
        None => None,
        Some(key) => {
            let live = seen.named(&key, app.hub.resolve(&key).await?);
            Some(live.map_or(key, |s| s.id))
        }
    };
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let store = app.store.clone();
    let words = query.q.filter(|q| !q.trim().is_empty());
    let prompts = tokio::task::spawn_blocking(move || {
        conversation::prompts(
            &store.reader()?,
            session.as_deref(),
            dirs.as_deref(),
            words.as_deref(),
            &seen.sight,
            limit,
        )
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(json!({ "prompts": prompts })))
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
async fn button(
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
struct Said<T>(Option<Option<T>>);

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
async fn me(Extension(caller): Extension<Caller>) -> Json<Me> {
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
async fn devices(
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
async fn mint(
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

/// The scope a settings request is about: neither name is everywhere.
#[derive(Deserialize)]
struct SettingsAt {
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
async fn settings_all(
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
async fn setting_put(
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
async fn setting_reset(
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
async fn change_token(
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
async fn renew(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Path(id): Path<i64>,
    Json(body): Json<Renew>,
) -> Result<Response, ApiError> {
    let expires_at = key_expiry(body.expires_in_days, now_ms())?;
    let who = caller.clone();
    let renewed = app
        .store
        .exec(move |conn| -> Result<Result<tokens::Token, Unreachable>> {
            match reachable(conn, &who, id)? {
                Ok(token) if token.kind == tokens::TokenKind::Device => {
                    Ok(Err(Unreachable::Unfit(NO_EXPIRY)))
                }
                Ok(_) => Ok(tokens::renew(conn, id, expires_at)?.ok_or(Unreachable::Missing)),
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
async fn revoke(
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
async fn end_self(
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

async fn private_view(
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
async fn private_put(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
    Json(body): Json<PrivateShow>,
) -> Result<Json<Value>, ApiError> {
    let id = own_device(who)?;
    app.store
        .exec(move |conn| tokens::set_show_private(conn, id, body.show))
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
async fn private_reveal(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
    Json(body): Json<Reveal>,
) -> Result<Json<Value>, ApiError> {
    let id = own_device(who)?;
    let span = (i64::from(body.minutes) * 60_000).clamp(60_000, tokens::REVEAL_MAX_MS);
    let until = now_ms() + span;
    app.store
        .exec(move |conn| tokens::reveal(conn, id, Some(until)))
        .await??;
    let _ = app.revoked.send(id);
    Ok(Json(json!({ "reveal_until": until })))
}

/// Ends this device's reveal.
async fn private_hide(
    State(app): State<App>,
    Extension(who): Extension<Auth>,
) -> Result<Json<Value>, ApiError> {
    let id = own_device(who)?;
    let ended = app
        .store
        .exec(move |conn| tokens::reveal(conn, id, None))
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

/// The open issue a launch names; anything else is refused before the
/// session starts, which would cost a run.
async fn open_issue(app: &App, workspace: &str, slug: &str) -> Result<LaunchIssue, ApiError> {
    let store = app.store.clone();
    let (ws, wanted) = (workspace.to_owned(), slug.to_owned());
    let note = tokio::task::spawn_blocking(move || knowledge::get(&store.reader()?, &ws, &wanted))
        .await
        .map_err(anyhow::Error::from)??
        .filter(|n| n.kind == NoteKind::Issue)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no issue {slug}")))?;
    if !matches!(note.status, Status::Active | Status::Stale) {
        return Err(ApiError(
            StatusCode::CONFLICT,
            format!("{slug} is already closed"),
        ));
    }
    Ok(LaunchIssue {
        slug: note.slug,
        title: note.title,
    })
}

/// The longest span History draws: its lanes are one per session.
const HISTORY_SPAN_MS: i64 = 31 * DAY_MS;
/// The longest span Analytics sums up: a leap year and a day.
const ANALYTICS_SPAN_MS: i64 = 367 * DAY_MS;

/// Time range and workspace of a history or analytics request.
#[derive(Deserialize)]
struct RangeQuery {
    since: Option<i64>,
    /// Defaults to now; never later.
    until: Option<i64>,
    /// Comma-separated workspace names from the snapshot's list.
    workspace: Option<String>,
    /// One host name from the snapshot's list.
    host: Option<String>,
    /// Viewer's offset from UTC in minutes (east positive), for day buckets.
    tz: Option<i64>,
}

impl RangeQuery {
    /// Any span of the past, `longest_ms` long at most and a minute at
    /// least: when it ends is kept, its start gives way.
    fn scope(
        &self,
        workspaces: &Workspaces,
        seen: &Seen,
        default_ms: i64,
        longest_ms: i64,
    ) -> Result<Scope, ApiError> {
        let now = now_ms();
        let until = self.until.unwrap_or(now).clamp(60_000, now);
        let since = self
            .since
            .unwrap_or(until - default_ms)
            .clamp((until - longest_ms).max(0), until - 60_000);
        let (dirs, except) = scope_dirs(workspaces, seen, self.workspace.as_deref())?;
        Ok(Scope {
            since,
            until,
            now,
            dirs,
            except,
            host: self.host.clone().filter(|h| !h.is_empty()),
        })
    }
}

/// The directories a request's scope covers and those it leaves out below
/// them (`Scope::dirs`, `Scope::except`): those of the comma-separated
/// workspace `names`, or everything without them. For a token limited to
/// some workspaces, everything is the directories of those, and the
/// directories of the others are left out wherever they lie.
fn scope_dirs(
    workspaces: &Workspaces,
    seen: &Seen,
    names: Option<&str>,
) -> Result<(Option<Vec<String>>, Vec<String>), ApiError> {
    let of = |names: Vec<String>| -> Vec<String> {
        names
            .iter()
            .flat_map(|name| workspaces.dirs(name))
            .collect()
    };
    let dirs = match names {
        Some(names) => Some(workspace_dirs(workspaces, seen, names)?),
        None if seen.limited() => Some(of(seen.workspaces(workspaces.names()))),
        None => None,
    };
    let except = if seen.limited() {
        let mut out = workspaces.names();
        out.retain(|name| !seen.sight.sees_workspace(name));
        of(out)
    } else {
        Vec::new()
    };
    Ok((dirs, except))
}

/// Every directory of the comma-separated workspace `names`: a workspace
/// may list one per machine. 400 for one the hub does not have, and the
/// same for one out of the caller's sight.
fn workspace_dirs(
    workspaces: &Workspaces,
    seen: &Seen,
    names: &str,
) -> Result<Vec<String>, ApiError> {
    let mut dirs = Vec::new();
    for name in names.split(',') {
        let of = workspaces.dirs(name);
        if of.is_empty() || !seen.sight.sees_workspace(name) {
            return Err(unknown_workspace(name));
        }
        dirs.extend(of);
    }
    Ok(dirs)
}

/// What a request naming a workspace the hub does not have is told (400),
/// and one naming a workspace out of its token's sight just the same.
fn unknown_workspace(name: &str) -> ApiError {
    ApiError(
        StatusCode::BAD_REQUEST,
        format!("unknown workspace {name:?}"),
    )
}

/// Starts `scope` where the history does, at the start of that day for a
/// viewer `tz_min` east of UTC: a span reaching back past it would be
/// mostly empty. One wholly before the history is left as asked.
fn from_the_start(conn: &rusqlite::Connection, scope: &mut Scope, tz_min: i64) -> Result<()> {
    if let Some(oldest) = crate::store::oldest(conn)? {
        let offset = tz_min * 60_000;
        let day = (oldest + offset).div_euclid(DAY_MS) * DAY_MS - offset;
        if scope.since < day && day < scope.until - 60_000 {
            scope.since = day;
        }
    }
    Ok(())
}

async fn history(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<RangeQuery>,
) -> Result<Json<History>, ApiError> {
    let mut scope = query.scope(&app.workspaces, &seen, DAY_MS, HISTORY_SPAN_MS)?;
    let tz = query.tz.unwrap_or(0).clamp(-14 * 60, 14 * 60);
    let live = app.hub.snapshot().await?.sessions;
    let store = app.store.clone();
    let history = tokio::task::spawn_blocking(move || -> Result<History> {
        let conn = store.reader()?;
        from_the_start(&conn, &mut scope, tz)?;
        let mut history = history::history(&conn, &scope, &live)?;
        history.hide(&seen.hidden_sessions(&conn, &live)?);
        Ok(history)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(history))
}

#[derive(Deserialize)]
struct KeptQuery {
    /// Read every table's size anew; it reads the whole database.
    #[serde(default)]
    measure: bool,
}

/// What the history holds, since when, and what it costs.
async fn kept(
    State(app): State<App>,
    Query(query): Query<KeptQuery>,
) -> Result<Json<crate::store::Kept>, ApiError> {
    let store = app.store.clone();
    let kept = tokio::task::spawn_blocking(move || store.kept(query.measure))
        .await
        .map_err(anyhow::Error::from)??;
    Ok(Json(kept))
}

async fn analytics(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<RangeQuery>,
) -> Result<Json<Analytics>, ApiError> {
    let mut scope = query.scope(&app.workspaces, &seen, 7 * DAY_MS, ANALYTICS_SPAN_MS)?;
    let tz = query.tz.unwrap_or(0).clamp(-14 * 60, 14 * 60);
    let snapshot = app.hub.snapshot().await?;
    let (store, workspaces) = (app.store.clone(), app.workspaces.clone());
    let analytics = tokio::task::spawn_blocking(move || {
        let conn = store.reader()?;
        from_the_start(&conn, &mut scope, tz)?;
        let mut analytics = analytics::analytics(
            &conn,
            &scope,
            tz,
            &snapshot.sessions,
            snapshot.rate_limits.as_ref(),
            &workspaces,
        )?;
        let hidden = seen.hidden_sessions(&conn, &snapshot.sessions)?;
        analytics.hide(&hidden, &seen.sight, &workspaces);
        if !seen.may(Permission::SessionsRead) {
            analytics.leave_out_sessions();
        }
        if !seen.may(Permission::WorktreesRead) {
            analytics.leave_out_worktrees();
        }
        Ok::<_, anyhow::Error>(analytics)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(analytics))
}

/// Each limit's current window, for the Now page's tiles.
async fn limits(State(app): State<App>) -> Result<Json<LimitTracks>, ApiError> {
    let snapshot = app.hub.snapshot().await?;
    let Some(live) = snapshot.rate_limits else {
        return Ok(Json(LimitTracks::default()));
    };
    let store = app.store.clone();
    let now = snapshot.now;
    let tracks =
        tokio::task::spawn_blocking(move || analytics::limit_tracks(&store.reader()?, &live, now))
            .await
            .map_err(anyhow::Error::from)??;
    Ok(Json(tracks))
}

async fn stream(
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

// --- knowledge --------------------------------------------------------------

#[derive(Deserialize)]
struct NotesQuery {
    /// Comma-separated workspace names; every workspace when empty.
    workspace: Option<String>,
    /// Free text; without it the newest notes are listed.
    q: Option<String>,
    kind: Option<String>,
    project: Option<String>,
    /// Comma-separated statuses; default active and stale.
    status: Option<String>,
    limit: Option<usize>,
}

impl NotesQuery {
    /// The workspaces asked about: those named, or every one in sight. 400
    /// for one the hub does not have, and the same for one out of sight.
    fn workspaces(&self, all: &Workspaces, seen: &Seen) -> Result<Vec<String>, ApiError> {
        match self.workspace.as_deref().filter(|w| !w.is_empty()) {
            None => Ok(seen.workspaces(all.names())),
            Some(names) => names
                .split(',')
                .map(|name| {
                    all.dir(name)
                        .filter(|_| seen.sight.sees_workspace(name))
                        .map(|_| name.to_owned())
                        .ok_or_else(|| unknown_workspace(name))
                })
                .collect(),
        }
    }
}

/// What the Projects pages show: every workspace's live notes grouped by
/// project, the issues with their derived state (from the live sessions'
/// claims and the recent writes), plus the notes the lifecycle pass
/// flagged. Which session works on an issue or logged an entry is said
/// only to a token that reads sessions.
async fn projects_view(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<NotesQuery>,
) -> Result<Json<Projects>, ApiError> {
    let names = query.workspaces(&app.workspaces, &seen)?;
    let (snapshot, _) = seen.snapshot(app.hub.snapshot().await?);
    let sessions = snapshot.sessions;
    let store = app.store.clone();
    let now = now_ms();
    let workspaces = tokio::task::spawn_blocking(move || -> Result<_> {
        let conn = store.reader()?;
        let mut workspaces = names
            .iter()
            .map(|ws| projects::build(&conn, ws, &sessions, &seen.sight, now))
            .collect::<Result<Vec<_>>>()?;
        if !seen.may(Permission::SessionsRead) {
            workspaces
                .iter_mut()
                .for_each(projects::WorkspaceProjects::leave_out_sessions);
        }
        Ok(workspaces)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(Projects { workspaces }))
}

#[derive(Deserialize)]
struct GraphQuery {
    workspace: String,
    /// Comma-separated statuses; default active and stale.
    status: Option<String>,
}

/// The notes of one workspace and the links between them.
async fn graph(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<GraphQuery>,
) -> Result<Json<Graph>, ApiError> {
    app.workspaces
        .dir(&query.workspace)
        .filter(|_| seen.sight.sees_workspace(&query.workspace))
        .ok_or_else(|| unknown_workspace(&query.workspace))?;
    let statuses = parse_statuses(query.status.as_deref())?;
    let store = app.store.clone();
    let graph = tokio::task::spawn_blocking(move || {
        projects::graph(&store.reader()?, &query.workspace, &statuses, &seen.sight)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(graph))
}

/// `active,stale`; the default without a list.
fn parse_statuses(list: Option<&str>) -> Result<Vec<Status>, ApiError> {
    match list.filter(|s| !s.is_empty()) {
        None => Ok(vec![Status::Active, Status::Stale]),
        Some(list) => list
            .split(',')
            .map(|s| {
                Status::parse(s).ok_or(ApiError(
                    StatusCode::BAD_REQUEST,
                    format!("unknown status {s:?}"),
                ))
            })
            .collect(),
    }
}

/// Search or list notes across the given workspaces.
async fn notes(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<NotesQuery>,
) -> Result<Json<Value>, ApiError> {
    let names = query.workspaces(&app.workspaces, &seen)?;
    let kinds: Vec<NoteKind> = match query.kind.as_deref().filter(|k| !k.is_empty()) {
        None => Vec::new(),
        Some(k) => vec![NoteKind::parse(k).ok_or(ApiError(
            StatusCode::BAD_REQUEST,
            format!("unknown kind {k:?}"),
        ))?],
    };
    let statuses = parse_statuses(query.status.as_deref())?;
    let limit = query.limit.unwrap_or(30).clamp(1, 200);
    let store = app.store.clone();
    let hits = tokio::task::spawn_blocking(move || -> Result<Vec<knowledge::Hit>> {
        let conn = store.reader()?;
        if let Some(text) = query.q.as_deref().filter(|q| !q.trim().is_empty()) {
            return knowledge::search_all(
                &conn,
                &names,
                &statuses,
                &knowledge::Query {
                    text: Some(text.to_owned()),
                    kinds,
                    project: query.project.clone(),
                    limit: Some(limit),
                    slug: None,
                },
                &seen.sight,
            );
        }
        let mut hits = Vec::new();
        for ws in &names {
            hits.extend(
                knowledge::list(
                    &conn,
                    ws,
                    &Filter {
                        kinds: &kinds,
                        statuses: &statuses,
                        project: query.project.as_deref(),
                        limit,
                        sight: &seen.sight,
                    },
                )?
                .into_iter()
                .map(|card| knowledge::Hit {
                    snippet: card.excerpt.clone(),
                    card,
                }),
            );
        }
        hits.sort_by_key(|a| std::cmp::Reverse(a.card.updated_at));
        hits.truncate(limit);
        Ok(hits)
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(json!({ "hits": hits })))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct ExportBody {
    notes: Vec<NoteRef>,
}

/// The picked notes as a `.zip` to hand to a colleague.
async fn export_notes(
    State(app): State<App>,
    seen: Seen,
    Json(body): Json<ExportBody>,
) -> Result<Response, ApiError> {
    if body.notes.is_empty() {
        return Err(ApiError(StatusCode::BAD_REQUEST, "pick some notes".into()));
    }
    if body.notes.len() > MAX_EXPORT {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("at most {MAX_EXPORT} notes at a time"),
        ));
    }
    let store = app.store.clone();
    let reports_dir = app.reports.dir().to_path_buf();
    let zip = tokio::task::spawn_blocking(move || {
        knowledge::export::archive(
            &store.reader()?,
            &body.notes,
            &seen.sight,
            Some(&reports_dir),
        )
    })
    .await
    .map_err(anyhow::Error::from)??
    .ok_or(ApiError(
        StatusCode::NOT_FOUND,
        "one of the notes no longer exists".into(),
    ))?;
    let headers = [
        (header::CONTENT_TYPE, "application/zip"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"ccdash-notes.zip\"",
        ),
    ];
    Ok((headers, zip).into_response())
}

/// One note with its rendered body, links and backlinks.
async fn note(
    State(app): State<App>,
    seen: Seen,
    Path((workspace, slug)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    let store = app.store.clone();
    let view = tokio::task::spawn_blocking(move || {
        knowledge::view(&store.reader()?, &workspace, &slug, &seen.sight)
    })
    .await
    .map_err(anyhow::Error::from)??
    .ok_or(ApiError(StatusCode::NOT_FOUND, "no such note".into()))?;
    let html = knowledge::render_body(&view.note.body);
    let mut value = serde_json::to_value(&view).map_err(anyhow::Error::from)?;
    value["html"] = json!(html);
    Ok(Json(value))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub(crate) struct PutNote {
    kind: NoteKind,
    title: String,
    body: String,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    status: Option<Status>,
    #[serde(default)]
    #[ts(type = "Record<string, unknown> | null")]
    extra: Option<Value>,
    /// The version the edit is based on; refused when the note moved on.
    #[serde(default)]
    base_version: Option<u32>,
}

/// Creates or replaces a note from the panel's editor.
async fn put_note(
    State(app): State<App>,
    seen: Seen,
    Path((workspace, slug)): Path<(String, String)>,
    Json(body): Json<PutNote>,
) -> Result<Json<Value>, ApiError> {
    seen.note_workspace(&workspace)?;
    app.workspaces
        .dir(&workspace)
        .ok_or_else(|| unknown_workspace(&workspace))?;
    let now = now_ms();
    let (ws, s) = (workspace.clone(), slug.clone());
    let result = app
        .store
        .exec(move |conn| -> Result<Result<knowledge::Note, ApiError>> {
            let old = knowledge::get(conn, &ws, &s)?;
            // NOTE: a note out of sight, or one moved out of it, is no note at all
            let project = body.project.as_deref().filter(|p| !p.is_empty());
            if old
                .as_ref()
                .is_some_and(|o| !seen.sight.sees(&ws, o.project.as_deref()))
                || !seen.sight.sees(&ws, project)
            {
                return Ok(Err(ApiError(StatusCode::NOT_FOUND, "no such note".into())));
            }
            if let (Some(old), Some(base)) = (&old, body.base_version)
                && old.version != base
            {
                return Ok(Err(ApiError(
                    StatusCode::CONFLICT,
                    format!(
                        "someone changed this note (version {}, you edited {base}); reload and retry",
                        old.version
                    ),
                )));
            }
            let up = Upsert {
                slug: s.clone(),
                kind: body.kind,
                project: body.project.filter(|p| !p.is_empty()),
                title: body.title,
                summary: body.summary.filter(|p| !p.trim().is_empty()),
                status: body
                    .status
                    .or_else(|| old.as_ref().map(|o| o.status))
                    .unwrap_or(Status::Active),
                extra: body
                    .extra
                    .or_else(|| old.as_ref().map(|o| o.extra.clone()))
                    .unwrap_or_else(|| json!({})),
                body: body.body,
                links: Vec::new(),
                created_at: None,
                updated_at: None,
                verified: false,
            };
            knowledge::upsert(conn, &ws, &up, Some("panel"), now)?;
            Ok(Ok(knowledge::get(conn, &ws, &s)?.context("note vanished")?))
        })
        .await??;
    let note = result?;
    app.hub.notes_changed(vec![note.clone()]).await?;
    Ok(Json(json!({ "note": note })))
}

/// Runs a tool operation (verify, issue_update, …) from the panel on the
/// note; `slug` in the path wins over one in the body.
async fn note_op(
    State(app): State<App>,
    seen: Seen,
    Path((workspace, slug)): Path<(String, String)>,
    Json(mut op): Json<NoteOp>,
) -> Result<Json<Value>, ApiError> {
    seen.note_workspace(&workspace)?;
    app.workspaces
        .dir(&workspace)
        .ok_or_else(|| unknown_workspace(&workspace))?;
    match &mut op {
        NoteOp::Verify { slug: s }
        | NoteOp::IssueUpdate { slug: s, .. }
        | NoteOp::DocWrite { slug: s, .. } => *s = slug.clone(),
        NoteOp::Remember { slug: s, .. } => *s = Some(slug.clone()),
        NoteOp::IssueAdd { .. } | NoteOp::Progress { .. } => {}
    }
    let now = now_ms();
    let ws = workspace.clone();
    let result = app
        .store
        .exec(
            move |conn| -> Result<(knowledge::Written, Vec<knowledge::Note>)> {
                let w = knowledge::apply(conn, &ws, None, Some("panel"), &op, &seen.sight, now)?;
                let mut notes = Vec::new();
                for s in [
                    Some(w.slug.clone()),
                    match &op {
                        NoteOp::Remember { supersedes, .. } => supersedes.clone(),
                        _ => None,
                    },
                ]
                .into_iter()
                .flatten()
                {
                    if let Some(n) = knowledge::get(conn, &ws, &s)? {
                        notes.push(n);
                    }
                }
                Ok((w, notes))
            },
        )
        .await?
        .map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, format!("{e:#}")))?;
    let (written, notes) = result;
    app.hub.notes_changed(notes).await?;
    Ok(Json(json!({ "written": written })))
}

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
async fn push_info(State(app): State<App>) -> Result<Json<Value>, ApiError> {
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
async fn push_subscribe(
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

async fn push_unsubscribe(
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
async fn push_test(State(app): State<App>) -> Result<Json<Value>, ApiError> {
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
async fn push_prefs(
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

/// Whether `host` can continue `session` that ran elsewhere: it syncs
/// and the hub holds the transcript (the collector pulls it first).
async fn continues_elsewhere(app: &App, session: &str, host: &str) -> Result<bool> {
    let syncs = app
        .hub
        .sync_hosts()
        .await?
        .iter()
        .any(|h| h.host == host && h.connected && h.status.is_some());
    if !syncs {
        return Ok(false);
    }
    let (store, session) = (app.store.clone(), session.to_owned());
    tokio::task::spawn_blocking(move || sync::hub::holds_transcript(&store.reader()?, &session))
        .await
        .context("transcript lookup")?
}

/// The machines' copies of Claude Code's state and the open conflicts.
async fn sync_view(State(app): State<App>, seen: Seen) -> Result<Json<SyncView>, ApiError> {
    let hosts = app.hub.sync_hosts().await?;
    let store = app.store.clone();
    let ((files, bytes), conflicts) = tokio::task::spawn_blocking(move || -> Result<_> {
        let conn = store.reader()?;
        Ok((sync::hub::totals(&conn)?, sync::hub::conflicts(&conn)?))
    })
    .await
    .context("sync view")??;
    let live = app.hub.snapshot().await?.sessions;
    let store = app.store.clone();
    let seen = Arc::new(seen);
    let reading = seen.clone();
    let state = tokio::task::spawn_blocking(move || reading.state(&store.reader()?, &live))
        .await
        .context("sync view")??;
    let conflicts: Vec<_> = conflicts
        .into_iter()
        .filter(|c| state.sees(&c.path, c.session.as_deref()))
        .collect();
    let mut hosts = hosts;
    for host in &mut hosts {
        if let Some(status) = &mut host.status {
            status.error = seen.sync_error(status.error.take());
        }
    }
    Ok(Json(SyncView {
        hosts,
        files,
        bytes,
        conflicts,
    }))
}

async fn sync_resync(
    State(app): State<App>,
    Path(host): Path<String>,
) -> Result<Json<Value>, ApiError> {
    app.hub
        .sync_resync(&host)
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct Resolve {
    keep: sync::Keep,
}

/// Sends the owner's choice to the machine holding the copy; the conflict
/// shows the resolution as pending until that machine answers.
async fn sync_resolve(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<i64>,
    Json(body): Json<Resolve>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    seen_state_conflict(&app, seen, id).await?;
    let conflict = app
        .store
        .exec(move |conn| sync::hub::request(conn, id, body.keep))
        .await??
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    let sent = app
        .hub
        .send_to(
            &conflict.host,
            crate::protocol::ToCollector::SyncResolve {
                id,
                path: conflict.path.clone(),
                copy: conflict.copy.clone(),
                keep: body.keep,
            },
        )
        .await?;
    if let Err(e) = sent {
        let error = e.clone();
        let host = conflict.host.clone();
        app.store
            .exec(move |conn| sync::hub::resolved(conn, &host, id, Some(&error), None, now_ms()))
            .await??;
        return Err(ApiError(StatusCode::CONFLICT, e));
    }
    Ok((StatusCode::ACCEPTED, Json(json!({ "ok": true }))))
}

/// Refuses the state sync's open conflict `id` as if there were none (404)
/// when its file is out of sight, or there is none.
async fn seen_state_conflict(app: &App, seen: Seen, id: i64) -> Result<(), ApiError> {
    let live = app.hub.snapshot().await?.sessions;
    let store = app.store.clone();
    let found = tokio::task::spawn_blocking(move || -> Result<bool> {
        let conn = store.reader()?;
        let state = seen.state(&conn, &live)?;
        Ok(sync::hub::conflicts(&conn)?
            .iter()
            .any(|c| c.id == id && state.sees(&c.path, c.session.as_deref())))
    })
    .await
    .context("sync conflict")??;
    if found {
        Ok(())
    } else {
        Err(ApiError(
            StatusCode::NOT_FOUND,
            format!("no open conflict {id}"),
        ))
    }
}

/// Sizes and growth of Claude Code's state on the hub. The totals (all of
/// it, by kind of file, per day, the prompt history) are the hub's store
/// sizes; the projects and the sessions listed are those in sight.
async fn sync_stats(State(app): State<App>, seen: Seen) -> Result<Json<sync::SyncStats>, ApiError> {
    let (store, workspaces) = (app.store.clone(), app.workspaces.clone());
    let stats = tokio::task::spawn_blocking(move || -> Result<_> {
        let conn = store.reader()?;
        let cwds: Vec<String> = conn
            .prepare("SELECT DISTINCT cwd FROM sessions")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let labels: std::collections::HashMap<String, String> = cwds
            .iter()
            .filter_map(|cwd| {
                let (ws, project) = workspaces.locate(cwd)?;
                let label = project.map_or_else(|| ws.clone(), |p| format!("{ws}/{p}"));
                Some((format!("projects/{}", sync::hub::dir_name(cwd)), label))
            })
            .collect();
        let roots: Vec<(String, String)> = workspaces
            .entries()
            .into_iter()
            .map(|w| (sync::hub::dir_name(&w.dir), w.name))
            .collect();
        let mut stats = sync::hub::stats(&conn, &labels, &roots)?;
        let state = seen.state(&conn, &[])?;
        stats
            .projects
            .retain(|g| seen.label(&g.label) && state.sees(&format!("{}/", g.key), None));
        stats.sessions.retain(|s| state.sees("", Some(&s.session)));
        Ok(stats)
    })
    .await
    .context("sync stats")??;
    Ok(Json(stats))
}

async fn sync_dismiss(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    seen_state_conflict(&app, seen, id).await?;
    let found = app
        .store
        .exec(move |conn| sync::hub::dismiss(conn, id, now_ms()))
        .await??;
    if !found {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            format!("no open conflict {id}"),
        ));
    }
    Ok(Json(json!({ "ok": true })))
}

// ---- the workspace sync ----

impl App {
    pub(crate) fn git(&self) -> Result<&GitState, ApiError> {
        self.git.as_ref().ok_or_else(|| {
            ApiError(
                StatusCode::NOT_FOUND,
                "nothing is synced through this hub (workspace.enable, worktrees.sync)".into(),
            )
        })
    }
}

/// The Workspace page: hosts, units × hosts, new directories, conflicts,
/// held snapshots, the configuration.
async fn workspace_view(
    State(app): State<App>,
    seen: Seen,
) -> Result<Json<WorkspaceView>, ApiError> {
    let git = app.git()?.clone();
    let Some(state) = app.hub.workspace_state().await? else {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "the workspace sync is off".into(),
        ));
    };
    let store = app.store.clone();
    let seen = Arc::new(seen);
    let (within, workspaces) = (seen.clone(), app.workspaces.clone());
    let (rows, refs, conflicts, new_dirs, bytes, known_hosts, growth) =
        tokio::task::spawn_blocking(move || -> Result<_> {
            let conn = store.reader()?;
            let in_sight = |unit: &str| !within.limited() || within.unit(&workspaces, unit);
            // NOTE: a limited token's sizes are of its units only
            let bytes = git
                .repos
                .sizes()
                .iter()
                .filter(|r| in_sight(&r.unit))
                .map(|r| r.bytes)
                .sum::<u64>();
            Ok((
                wshub::units(&conn)?,
                wshub::refs(&conn)?,
                wshub::conflicts(&conn)?,
                wshub::new_dirs(&conn, &state.config)?,
                bytes,
                wshub::hosts(&conn)?,
                wshub::growth(&conn, 30, &in_sight)?,
            ))
        })
        .await
        .context("workspace view")??;
    let Some(mut state) = app.hub.workspace_state().await? else {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "the workspace sync is off".into(),
        ));
    };
    // NOTE: a host that pushed before the hub restarted has no report yet
    for host in known_hosts {
        if !state.hosts.iter().any(|h| h.host == host) {
            state.hosts.push(ws::WorkspaceHost {
                host,
                connected: false,
                rtt_ms: None,
                status: None,
            });
        }
    }
    state.hosts.sort_by(|a, b| a.host.cmp(&b.host));
    for host in &mut state.hosts {
        if let Some(status) = &mut host.status {
            status.error = seen.sync_error(status.error.take());
        }
    }
    let mut held = Vec::new();
    let mut units: Vec<UnitView> = rows
        .into_iter()
        .filter(|u| u.state == "included")
        .map(|u| {
            let hosts: std::collections::BTreeMap<String, ws::UnitStatus> = state
                .reports
                .iter()
                .filter_map(|(h, units)| units.get(&u.unit).map(|s| (h.clone(), s.clone())))
                .collect();
            for (h, s) in &hosts {
                if let Some(hd) = &s.held {
                    held.push(HeldView {
                        unit: u.unit.clone(),
                        host: h.clone(),
                        held: hd.clone(),
                    });
                }
            }
            UnitView {
                paused: state.config.units.get(&u.unit).is_some_and(|o| o.paused),
                refs: refs.get(&u.unit).cloned().unwrap_or_default(),
                hosts,
                unit: u.unit,
                workspace: u.workspace,
                kind: u.kind,
                state: u.state,
                size: u.size,
                version: u.version,
                at: u.at,
            }
        })
        .collect();
    units.sort_by(|a, b| a.unit.cmp(&b.unit));
    // NOTE: a unit is a project's repository: out of sight with the project
    let workspaces = &app.workspaces;
    units.retain(|u| seen.unit(workspaces, &u.unit));
    held.retain(|h| seen.unit(workspaces, &h.unit));
    let new_dirs: Vec<ws::NewDir> = new_dirs
        .into_iter()
        .filter(|d| seen.unit(workspaces, &d.unit))
        .collect();
    let conflicts: Vec<_> = conflicts
        .into_iter()
        .filter(|c| seen.unit(workspaces, &c.unit))
        .collect();
    let mut removed = state.removed;
    removed.retain(|u, _| seen.unit(workspaces, u));
    Ok(Json(WorkspaceView {
        enabled: true,
        hosts: state.hosts,
        units,
        new_dirs,
        removed,
        conflicts,
        held,
        config: seen.config(workspaces, state.config),
        config_version: state.version,
        bytes,
        growth,
    }))
}

#[derive(Deserialize)]
struct StatsQuery {
    /// Milliseconds; the last 30 days when missing.
    #[serde(default)]
    since: Option<i64>,
    /// Milliseconds; now when missing.
    #[serde(default)]
    until: Option<i64>,
}

/// Traffic, cost and growth of the workspace sync over a span (the last
/// 30 days by default, a year at most). Transfers, pushes, conflicts and
/// repositories are those of the units in sight; for a token limited to
/// some workspaces the repositories' size in all is theirs too.
async fn workspace_stats(
    State(app): State<App>,
    seen: Seen,
    Query(query): Query<StatsQuery>,
) -> Result<Json<WorkspaceStats>, ApiError> {
    let git = app.git()?.clone();
    let store = app.store.clone();
    let now = now_ms();
    let until = query.until.unwrap_or(now);
    let since = query.since.unwrap_or(until - 30 * 86_400_000);
    if since >= until {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "since must be before until".into(),
        ));
    }
    let workspaces = app.workspaces.clone();
    let stats = tokio::task::spawn_blocking(move || -> Result<_> {
        // NOTE: traffic and cost stay the machines' own: they are counted with no unit
        let in_sight = |unit: &str| seen.unit(&workspaces, unit);
        let mut repos = git.repos.sizes();
        if seen.limited() {
            repos.retain(|r| in_sight(&r.unit));
        }
        wshub::stats(&store.reader()?, since, until, repos, now, &in_sight)
    })
    .await
    .context("workspace stats")??;
    Ok(Json(stats))
}

/// What travels and what stays home, per machine and per directory: of
/// the units in sight, the totals too.
async fn workspace_coverage(
    State(app): State<App>,
    seen: Seen,
) -> Result<Json<Coverage>, ApiError> {
    let git = app.git()?.clone();
    let Some(state) = app.hub.workspace_state().await? else {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "the workspace sync is off".into(),
        ));
    };
    let (store, workspaces) = (app.store.clone(), app.workspaces.clone());
    let coverage = tokio::task::spawn_blocking(move || -> Result<_> {
        let in_sight = |unit: &str| seen.unit(&workspaces, unit);
        let hub_bytes = git
            .repos
            .sizes()
            .iter()
            .filter(|r| !seen.limited() || in_sight(&r.unit))
            .map(|r| r.bytes)
            .sum();
        wshub::coverage(
            &store.reader()?,
            &state.config,
            &state.reports,
            hub_bytes,
            &in_sight,
        )
    })
    .await
    .context("workspace coverage")??;
    Ok(Json(coverage))
}

/// What a proposed configuration would decide for every directory the hub
/// knows: the panel shows it while the owner edits.
async fn workspace_preview(
    State(app): State<App>,
    seen: Seen,
    Json(body): Json<WorkspaceConfigBody>,
) -> Result<Json<Preview>, ApiError> {
    app.git()?;
    let (store, workspaces) = (app.store.clone(), app.workspaces.clone());
    let preview = tokio::task::spawn_blocking(move || -> Result<_> {
        // NOTE: a glob is counted over the units in sight: no count tells of another
        wshub::preview(&store.reader()?, &body.config, &|unit| {
            seen.unit(&workspaces, unit)
        })
    })
    .await
    .context("workspace preview")??;
    Ok(Json(preview))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceConfigBody {
    config: ws::WorkspaceConfig,
}

/// Replaces the configuration; collectors get the new setup at once. It
/// is the hub's as a whole and a token limited to some workspaces reads
/// only its part of it: such a token does not replace it (403).
async fn workspace_config(
    State(app): State<App>,
    Extension(caller): Extension<Caller>,
    Json(body): Json<WorkspaceConfigBody>,
) -> Result<Response, ApiError> {
    app.git()?;
    if caller.limit().is_some() {
        return Ok(caller
            .beyond("replace the workspace sync's configuration, which is every workspace's")
            .into_response());
    }
    if body.config.depth == 0 || body.config.depth > 6 {
        return Err(ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "depth must be 1 to 6".into(),
        ));
    }
    let version = app
        .store
        .exec(move |conn| wshub::save_config(conn, &body.config, now_ms()))
        .await??;
    app.hub.send(Cmd::WorkspaceSetupChanged).await?;
    Ok(Json(json!({ "version": version })).into_response())
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceUnitBody {
    /// `include`, `exclude`, `ignore`, `pause`, `resume`, `adopt`, `override`.
    op: String,
    /// For `adopt`: the host holding the copy.
    #[serde(default)]
    host: Option<String>,
    /// For `override`: the unit's overrides, whole (the defaults remove it).
    #[serde(default)]
    value: Option<ws::UnitOverride>,
}

/// Include, exclude, ignore, pause or resume a unit, set its overrides,
/// or make a host adopt its copy.
async fn workspace_unit(
    State(app): State<App>,
    seen: Seen,
    Path(unit): Path<String>,
    Json(body): Json<WorkspaceUnitBody>,
) -> Result<Json<Value>, ApiError> {
    app.git()?;
    if !ws::valid_unit(&unit) {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("bad unit {unit:?}"),
        ));
    }
    seen.check_unit(&app.workspaces, &unit)?;
    if body.op == "adopt" {
        let host = body.host.clone().ok_or_else(|| {
            ApiError(
                StatusCode::UNPROCESSABLE_ENTITY,
                "adopt needs a host".into(),
            )
        })?;
        app.hub
            .send_to(
                &host,
                crate::protocol::ToCollector::WorkspaceAdopt { unit: Some(unit) },
            )
            .await?
            .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
        return Ok(Json(json!({ "ok": true })));
    }
    let op = UnitOp {
        op: body.op,
        value: body.value,
    };
    let unit2 = unit.clone();
    let changed = app
        .store
        .exec(move |conn| wshub::unit_op(conn, &unit2, &op, now_ms()))
        .await??
        .map_err(|e| ApiError(StatusCode::UNPROCESSABLE_ENTITY, e))?;
    if changed {
        app.hub.send(Cmd::WorkspaceSetupChanged).await?;
    }
    Ok(Json(json!({ "ok": true })))
}

/// The last snapshots of a unit across hosts.
async fn workspace_history(
    State(app): State<App>,
    seen: Seen,
    Path(unit): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let git = app.git()?.clone();
    if !ws::valid_unit(&unit) {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("bad unit {unit:?}"),
        ));
    }
    seen.check_unit(&app.workspaces, &unit)?;
    let entries = tokio::task::spawn_blocking(move || git.repos.history(&unit))
        .await
        .context("history")??;
    Ok(Json(json!({ "history": entries })))
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceHeldBody {
    action: HeldAction,
    /// The held commit the panel showed; the host acts only on that one.
    #[serde(default)]
    commit: Option<String>,
}

/// Applies or drops a held snapshot on its host.
async fn workspace_held(
    State(app): State<App>,
    seen: Seen,
    Path((host, unit)): Path<(String, String)>,
    Json(body): Json<WorkspaceHeldBody>,
) -> Result<Json<Value>, ApiError> {
    app.git()?;
    if !ws::valid_unit(&unit) {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("bad unit {unit:?}"),
        ));
    }
    seen.check_unit(&app.workspaces, &unit)?;
    let answer = app
        .hub
        .workspace_held(&host, &unit, body.action, body.commit)
        .await?;
    // NOTE: the collector answers at once (it queues the action between
    // passes); no answer in five seconds is a stalled collector
    match tokio::time::timeout(Duration::from_secs(5), answer).await {
        Ok(Ok(Ok(()))) => Ok(Json(json!({ "ok": true }))),
        Ok(Ok(Err(e))) => Err(ApiError(StatusCode::CONFLICT, e)),
        Ok(Err(_)) => Err(ApiError(
            StatusCode::CONFLICT,
            "the hub dropped the request".into(),
        )),
        Err(_) => Err(ApiError(
            StatusCode::GATEWAY_TIMEOUT,
            format!("{host} has not answered; it may be stalled: check its collector"),
        )),
    }
}

#[derive(Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceConflictBody {
    /// `mine`, `theirs` or `dismiss`.
    action: String,
}

/// Resolves a conflict on its host (one side wins) or dismisses it.
async fn workspace_conflict(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<i64>,
    Json(body): Json<WorkspaceConflictBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    app.git()?;
    seen_conflict(&app, &seen, id).await?;
    let side = match body.action.as_str() {
        "mine" => Side::Mine,
        "theirs" => Side::Theirs,
        "dismiss" => {
            let found = app
                .store
                .exec(move |conn| wshub::dismiss_conflict(conn, id, now_ms()))
                .await??;
            if !found {
                return Err(ApiError(
                    StatusCode::NOT_FOUND,
                    format!("no open conflict {id}"),
                ));
            }
            return Ok((StatusCode::OK, Json(json!({ "ok": true }))));
        }
        other => {
            return Err(ApiError(
                StatusCode::UNPROCESSABLE_ENTITY,
                format!("unknown action {other:?}"),
            ));
        }
    };
    let conflict = app
        .store
        .exec(move |conn| wshub::request_conflict(conn, id, side))
        .await??
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    let blob = match side {
        Side::Mine => conflict.ours.clone(),
        Side::Theirs => conflict.theirs.clone(),
    };
    let sent = app
        .hub
        .send_to(
            &conflict.host,
            crate::protocol::ToCollector::WorkspaceResolve {
                id,
                unit: conflict.unit.clone(),
                path: conflict.path.clone(),
                blob,
            },
        )
        .await?;
    if let Err(e) = sent {
        let (error, host) = (e.clone(), conflict.host.clone());
        app.store
            .exec(move |conn| wshub::conflict_resolved(conn, &host, id, Some(&error), now_ms()))
            .await??;
        return Err(ApiError(StatusCode::CONFLICT, e));
    }
    Ok((StatusCode::ACCEPTED, Json(json!({ "ok": true }))))
}

#[derive(Deserialize)]
struct BlobQuery {
    side: Side,
}

/// One side of a conflict, as the hub's repository has it.
/// The open conflict `id` of the workspace sync; 404 for none, and the
/// same for one of a unit out of sight.
async fn seen_conflict(app: &App, seen: &Seen, id: i64) -> Result<ws::WorkspaceConflict, ApiError> {
    let store = app.store.clone();
    tokio::task::spawn_blocking(move || wshub::conflict(&store.reader()?, id))
        .await
        .context("conflict")??
        .filter(|c| seen.unit(&app.workspaces, &c.unit))
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no open conflict {id}")))
}

async fn workspace_blob(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<i64>,
    Query(q): Query<BlobQuery>,
) -> Result<Response, ApiError> {
    let git = app.git()?.clone();
    let conflict = seen_conflict(&app, &seen, id).await?;
    let oid = match q.side {
        Side::Mine => conflict.ours,
        Side::Theirs => conflict.theirs,
    };
    if oid.is_empty() {
        return Err(ApiError(
            StatusCode::NOT_FOUND,
            "that side has no file".into(),
        ));
    }
    let unit = conflict.unit;
    let data = tokio::task::spawn_blocking(move || git.repos.blob(&unit, &oid))
        .await
        .context("blob")?
        .map_err(|e| ApiError(StatusCode::NOT_FOUND, format!("{e:#}")))?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], data).into_response())
}

#[derive(Deserialize, TS, Default)]
#[ts(export_to = "types.ts")]
#[serde(deny_unknown_fields, default)]
pub(crate) struct WorkspaceResyncBody {
    unit: Option<String>,
}

/// Asks a host to fetch and snapshot everything (or one unit) again.
async fn workspace_resync(
    State(app): State<App>,
    seen: Seen,
    Path(host): Path<String>,
    Json(body): Json<WorkspaceResyncBody>,
) -> Result<Json<Value>, ApiError> {
    app.git()?;
    if let Some(unit) = &body.unit {
        seen.check_unit(&app.workspaces, unit)?;
    }
    app.hub
        .send_to(
            &host,
            crate::protocol::ToCollector::WorkspaceResync { unit: body.unit },
        )
        .await?
        .map_err(|e| ApiError(StatusCode::CONFLICT, e))?;
    Ok(Json(json!({ "ok": true })))
}

pub(crate) struct ApiError(pub(crate) StatusCode, pub(crate) String);

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}"))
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
mod tests {
    use super::*;

    /// `GET /who` on a router behind `auth`: the status and who it saw.
    async fn who(addr: std::net::SocketAddr, bearer: Option<String>) -> (u16, String) {
        tokio::task::spawn_blocking(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into();
            let mut req = agent.get(format!("http://{addr}/who"));
            if let Some(bearer) = bearer {
                req = req.header("Authorization", &format!("Bearer {bearer}"));
            }
            let res = req.call().unwrap();
            let status = res.status().as_u16();
            (status, res.into_body().read_to_string().unwrap_or_default())
        })
        .await
        .unwrap()
    }

    #[test]
    fn targets_are_noted_projects_with_a_directory_on_the_host() {
        let hosts = vec![
            (
                "navi".to_owned(),
                Dirs::from([
                    (
                        "tsandrini".to_owned(),
                        vec!["ccdash".into(), "femtimer".into()],
                    ),
                    ("meteopress".to_owned(), Vec::new()),
                ]),
            ),
            ("flat".to_owned(), Dirs::new()),
        ];
        let projects = vec![
            ("meteopress".to_owned(), vec!["radar".to_owned()]),
            (
                "tsandrini".to_owned(),
                vec!["ccdash".to_owned(), "tsandrini".to_owned()],
            ),
            ("PesekMudra".to_owned(), vec!["site".to_owned()]),
        ];
        let workspaces = Workspaces::configured(&["meteopress".into(), "/pb/tsandrini".into()]);
        workspaces.place(
            "navi",
            crate::workspace::Place {
                home: None,
                root: Some("/home/n/PB".into()),
            },
        );
        let targets = launch_targets_from(hosts, &projects, &workspaces);
        assert_eq!(
            targets[0],
            LaunchTarget {
                host: "navi".into(),
                workspaces: vec![
                    TargetWorkspace {
                        name: "meteopress".into(),
                        projects: Vec::new(),
                        dir: Some("/home/n/PB/meteopress".into()),
                    },
                    TargetWorkspace {
                        name: "tsandrini".into(),
                        projects: vec!["ccdash".into()],
                        dir: Some("/pb/tsandrini".into()),
                    },
                ],
            }
        );
        assert!(targets[1].workspaces.is_empty());
    }

    #[tokio::test]
    async fn bearers_are_the_bootstrap_token_or_a_live_device() {
        let dir = std::env::temp_dir().join(format!("ccdash-auth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
        let guard = Guard {
            bootstrap: Arc::new("boot".into()),
            store: store.clone(),
        };
        let app = Router::new()
            .route(
                "/who",
                get(|Extension(who): Extension<Auth>| async move { format!("{who:?}") }),
            )
            .layer(middleware::from_fn_with_state(guard, auth));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let (device, secret) = store
            .exec(|conn| tokens::mint(conn, "Phone", &Grant::OWNER, now_ms()))
            .await
            .unwrap()
            .unwrap();

        assert_eq!(who(addr, None).await.0, 401);
        assert_eq!(who(addr, Some("nope".into())).await.0, 401);
        assert_eq!(
            who(addr, Some("boot".into())).await,
            (200, "Bootstrap".into())
        );
        assert_eq!(
            who(addr, Some(secret.clone())).await,
            (200, format!("Device({})", device.id))
        );
        // the first use claimed the pairing link
        let mut claimed = None;
        for _ in 0..100 {
            let token = tokens::get(&store.reader().unwrap(), device.id)
                .unwrap()
                .unwrap();
            if token.expires_at.is_none() {
                claimed = Some(token);
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let claimed = claimed.expect("claimed");
        assert!(claimed.last_seen_at.is_some());
        assert!(claimed.user_agent.is_some());

        // revoked: out at the next request, the bootstrap token unaffected
        let id = device.id;
        store
            .exec(move |conn| tokens::revoke(conn, id, now_ms()))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(who(addr, Some(secret)).await.0, 401);
        assert_eq!(who(addr, Some("boot".into())).await.0, 200);

        // an unopened link dies after its hour
        let (late, secret) = store
            .exec(|conn| {
                tokens::mint(
                    conn,
                    "Lost",
                    &Grant::OWNER,
                    now_ms() - tokens::PAIRING_MS - 1,
                )
            })
            .await
            .unwrap()
            .unwrap();
        assert!(late.expires_at.is_some());
        assert_eq!(who(addr, Some(secret)).await.0, 401);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod permission_tests {
    use std::collections::{BTreeMap, BTreeSet};

    use axum::http::Method;

    use super::{super::routes::call, *};
    use crate::{tokens::TokenKind, visibility::Private};

    /// A hub with nothing in it, served on loopback behind the bootstrap
    /// token `boot`: its address, its store and its directory.
    async fn hub(name: &str) -> (std::net::SocketAddr, Store, PathBuf) {
        let (addr, store, dir, _) = hub_with(name).await;
        (addr, store, dir)
    }

    /// The same, and the hub itself, for a test that reports to it as a
    /// machine would; this one keeps attachments.
    async fn hub_with(name: &str) -> (std::net::SocketAddr, Store, PathBuf, Hub) {
        let dir = std::env::temp_dir().join(format!("ccdash-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::open(&dir.join("t.db"), Default::default()).unwrap();
        let workspaces = Workspaces::configured(&[]);
        let hub = Hub::spawn(
            "hub".into(),
            "http://hub".into(),
            workspaces.clone(),
            store.clone(),
            None,
            0,
            None,
            BTreeMap::new(),
            false,
        );
        let sync = sync::hub::Mirror::open(store.clone(), &dir.join("sync"), hub.clone()).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let files = attachments::Attachments::open(&dir.join("attachments"), Default::default());
        tokio::spawn(serve(
            listener,
            hub.clone(),
            store.clone(),
            Arc::new("boot".into()),
            workspaces,
            Tokens::new(BTreeMap::new()),
            "http://hub".into(),
            None,
            dir.join("web"),
            sync,
            None,
            Arc::new(reports::Reports::open(&dir.join("reports"), 1).unwrap()),
            Some(Arc::new(files.unwrap())),
            Catalog::open(&dir.join("catalog.db"), &dir.join("t.db")).unwrap(),
            crate::terminal::hub::Terminals::new().unwrap(),
        ));
        (addr, store, dir, hub)
    }

    /// A key of `grant`, as the store mints it: its secret.
    async fn key(store: &Store, grant: Grant) -> String {
        store
            .exec(move |conn| tokens::mint_key(conn, "test", &grant, None, now_ms()))
            .await
            .unwrap()
            .unwrap()
            .1
    }

    /// A registered path with something in the place of each parameter.
    fn filled(path: &str) -> String {
        let segments: Vec<&str> = path
            .split('/')
            .map(|segment| match segment {
                "{id}" => "0",
                s if s.starts_with("{*") => "a/b",
                s if s.starts_with('{') => "x",
                s => s,
            })
            .collect();
        format!("/api/v1{}", segments.join("/"))
    }

    #[test]
    fn every_route_names_its_code_and_every_code_has_a_route() {
        let (_, table) = routes().finish();
        let mut seen = BTreeSet::new();
        for route in &table {
            assert!(
                seen.insert((route.method.as_str(), route.path)),
                "{} {} twice",
                route.method,
                route.path
            );
        }
        // only what the caller itself is, and ending its own token, needs no code
        let open: Vec<_> = table
            .iter()
            .filter(|r| r.needs.is_none())
            .map(|r| (r.method.as_str(), r.path))
            .collect();
        assert_eq!(open, [("GET", "/me"), ("DELETE", "/me")]);
        let used: BTreeSet<Permission> = table.iter().filter_map(|r| r.needs).collect();
        for permission in Permission::ALL {
            assert!(used.contains(permission), "no route needs {permission}");
        }
        // what a reading code opens changes nothing: a GET, or one of the
        // three that take their question as a body
        let reading: BTreeSet<&str> = table
            .iter()
            .filter(|r| r.method != Method::GET && r.needs.is_some_and(Permission::reads))
            .map(|r| r.path)
            .collect();
        assert_eq!(
            reading,
            BTreeSet::from([
                "/notes/export",
                "/reports/{workspace}/{slug}/view",
                "/workspace/config/preview",
            ])
        );
    }

    #[tokio::test]
    async fn the_whole_table_is_refused_or_passed_by_the_token_s_codes() {
        let (addr, store, dir) = hub("table").await;
        let reader = key(&store, Grant::Preset(Preset::ReadOnly)).await;
        let owner = key(&store, Grant::OWNER).await;
        let (_, table) = routes().finish();
        assert!(table.len() > 90, "{} routes", table.len());
        let (mut refused, mut passed) = (0, 0);
        for route in &table {
            let path = filled(route.path);
            let what = format!("{} {path}", route.method);
            assert_eq!(
                call(addr, &route.method, &path, None, None).await.0,
                401,
                "{what} without a token"
            );
            // NOTE: `DELETE /me` would end the keys this walk goes on with: it has a test of its own
            if route.needs.is_none() && route.method != Method::GET {
                continue;
            }
            let (status, body) = call(addr, &route.method, &path, Some(&reader), None).await;
            match route.needs.filter(|p| !Preset::ReadOnly.holds(*p)) {
                Some(lacking) => {
                    // NOTE: only the check answers in this shape: the handler was not reached
                    assert_eq!(status, 403, "{what} with a read-only key");
                    assert_eq!(
                        body,
                        json!({
                            "message": format!("this key may not do that: missing {lacking}"),
                            "required": [lacking],
                            "missing": [lacking],
                        }),
                        "{what}"
                    );
                    refused += 1;
                }
                None => {
                    assert!(
                        status != 401 && status != 403,
                        "{what} with a read-only key: {status}"
                    );
                    passed += 1;
                }
            }
            for bearer in [owner.as_str(), "boot"] {
                let status = call(addr, &route.method, &path, Some(bearer), None).await.0;
                assert!(
                    status != 401 && status != 403,
                    "{what} with an owner's token: {status}"
                );
            }
        }
        // both kinds were met: the table is not all of one
        assert!(
            refused > 30 && passed > 30,
            "{refused} refused, {passed} passed"
        );
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_token_says_what_it_is_and_grants_only_what_it_holds() {
        let (addr, store, dir) = hub("grants").await;
        let post = |bearer: &str, body: Value| {
            let bearer = bearer.to_owned();
            async move {
                call(
                    addr,
                    &Method::POST,
                    "/api/v1/tokens",
                    Some(&bearer),
                    Some(body),
                )
                .await
            }
        };
        let me = |bearer: &str| {
            let bearer = bearer.to_owned();
            async move {
                call(addr, &Method::GET, "/api/v1/me", Some(&bearer), None)
                    .await
                    .1
            }
        };

        // the bootstrap token is an owner; so is a device paired as before
        let boot = me("boot").await;
        assert_eq!(
            (&boot["kind"], &boot["preset"], &boot["id"]),
            (&json!("bootstrap"), &json!("owner"), &Value::Null)
        );
        assert_eq!(
            boot["codes"].as_array().unwrap().len(),
            Permission::ALL.len()
        );
        let (status, paired) = post("boot", json!({ "label": "Phone" })).await;
        assert_eq!(status, 200);
        assert_eq!(
            (&paired["token"]["kind"], &paired["token"]["preset"]),
            (&json!("device"), &json!("owner"))
        );
        assert!(paired["url"].as_str().unwrap().contains("#token="));
        assert!(paired.get("secret").is_none());

        // a key: its secret once, no link, and afterwards only what it is
        let (status, minted) = post(
            "boot",
            json!({ "label": "dev panel", "kind": "key", "preset": "read-only", "expires_in_days": 30 }),
        )
        .await;
        assert_eq!(status, 200);
        let secret = minted["secret"].as_str().unwrap().to_owned();
        assert!(secret.starts_with(tokens::KEY_PREFIX));
        assert!(minted.get("url").is_none() && minted.get("svg").is_none());
        let expires = minted["token"]["expires_at"].as_i64().unwrap();
        assert!((expires - now_ms() - 30 * DAY_MS).abs() < 60_000);
        let mine = me(&secret).await;
        assert_eq!(
            (&mine["kind"], &mine["preset"], &mine["label"]),
            (&json!("key"), &json!("read-only"), &json!("dev panel"))
        );
        assert_eq!(mine["expires_at"], expires);
        assert_eq!(mine["codes"], json!(Preset::ReadOnly.codes()));
        let (status, listed) =
            call(addr, &Method::GET, "/api/v1/tokens", Some(&secret), None).await;
        assert_eq!(status, 200);
        assert!(!listed.to_string().contains(&secret));
        let row = listed["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["label"] == "dev panel")
            .unwrap();
        assert_eq!(
            (&row["kind"], &row["preset"], &row["current"]),
            (&json!("key"), &json!("read-only"), &json!(true))
        );
        assert_eq!(row["codes"], mine["codes"]);
        // the key still has its expiry after it was used
        let id = row["id"].as_i64().unwrap();
        let kept = tokens::get(&store.reader().unwrap(), id).unwrap().unwrap();
        assert_eq!(
            (kept.kind, kept.expires_at),
            (TokenKind::Key, Some(expires))
        );

        // a read-only key makes no tokens at all
        let (status, body) = post(&secret, json!({ "label": "More" })).await;
        assert_eq!(status, 403);
        assert_eq!(body["missing"], json!(["devices:manage"]));

        // a set of its own hands out what is in it, and no more
        let (status, minted) = post(
            "boot",
            json!({ "label": "Tablet", "kind": "key", "codes": ["devices:manage", "sessions:read"] }),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(minted["token"]["preset"], Value::Null);
        assert_eq!(
            minted["token"]["codes"],
            json!(["sessions:read", "devices:manage"])
        );
        let limited = minted["secret"].as_str().unwrap().to_owned();
        let (status, _) = post(
            &limited,
            json!({ "label": "Reader", "kind": "key", "codes": ["sessions:read"] }),
        )
        .await;
        assert_eq!(status, 200);
        let (status, body) = post(
            &limited,
            json!({ "label": "Writer", "kind": "key", "codes": ["sessions:read", "sessions:reply"] }),
        )
        .await;
        assert_eq!(status, 403);
        assert_eq!(
            body,
            json!({
                "message": "this key may not grant that: missing sessions:reply",
                "required": ["sessions:read", "sessions:reply"],
                "missing": ["sessions:reply"],
            })
        );
        // a preset only with every one of its codes; the default is the owner's
        for body in [
            json!({ "label": "Reads", "preset": "read-only" }),
            json!({ "label": "All", "preset": "owner" }),
            json!({ "label": "All" }),
        ] {
            let (status, refused) = post(&limited, body.clone()).await;
            assert_eq!(status, 403, "{body}");
            assert!(!refused["missing"].as_array().unwrap().is_empty());
        }
        let count = || {
            tokens::list(&store.reader().unwrap(), now_ms())
                .unwrap()
                .len()
        };
        assert_eq!(count(), 4);

        // what is no kind, preset, code or life is refused with the reason
        for (body, why) in [
            (json!({ "label": "x", "preset": "root" }), "unknown preset"),
            (
                json!({ "label": "x", "codes": ["sessions:fly"] }),
                "unknown permission",
            ),
            (json!({ "label": "x", "codes": [] }), "at least one"),
            (
                json!({ "label": "x", "preset": "owner", "codes": ["sessions:read"] }),
                "not both",
            ),
            (json!({ "label": "x", "kind": "robot" }), "unknown kind"),
            (json!({ "label": "x", "expires_in_days": 7 }), "only a key"),
            (
                json!({ "label": "x", "kind": "key", "expires_in_days": 0 }),
                "1 to",
            ),
            (json!({ "label": " ", "kind": "key" }), "label is empty"),
        ] {
            let (status, answer) = post("boot", body.clone()).await;
            assert_eq!(status, 422, "{body}");
            assert!(
                answer["error"].as_str().unwrap().contains(why),
                "{body}: {answer}"
            );
        }
        // NOTE: a misspelt field must not fall back to an owner's token
        let (status, _) = post("boot", json!({ "label": "x", "permissions": [] })).await;
        assert_eq!(status, 422);
        assert_eq!(count(), 4);
        // nor does a change pass with a field that is none: nothing is renamed, nothing granted
        let path = format!("/api/v1/tokens/{}", mine["id"]);
        for body in [
            json!({ "label": "y", "permissions": ["sessions:stop"] }),
            json!({ "label": "y", "preset": "root" }),
            json!({ "label": "y", "preset": "owner", "codes": ["sessions:read"] }),
            json!({ "label": "y", "codes": [] }),
            json!({ "label": " ", "preset": "owner" }),
            json!({}),
        ] {
            let (status, _) = call(
                addr,
                &Method::PATCH,
                &path,
                Some("boot"),
                Some(body.clone()),
            )
            .await;
            assert_eq!(status, 422, "{body}");
        }
        let mine = me(&secret).await;
        assert_eq!(
            (&mine["label"], &mine["preset"]),
            (&json!("dev panel"), &json!("read-only"))
        );
        let renamed = json!({ "label": "y" });
        let (status, _) = call(addr, &Method::PATCH, &path, Some("boot"), Some(renamed)).await;
        assert_eq!((status, &me(&secret).await["label"]), (200, &json!("y")));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `method path` under `/api/v1/tokens` as `bearer`, with `body`.
    async fn tokens_call(
        addr: std::net::SocketAddr,
        method: Method,
        path: &str,
        bearer: &str,
        body: Option<Value>,
    ) -> (u16, Value) {
        let path = format!("/api/v1/tokens{path}");
        call(addr, &method, &path, Some(bearer), body).await
    }

    /// A key of `codes` made through the API by the hub's own token: its
    /// id and its secret.
    async fn key_of(addr: std::net::SocketAddr, label: &str, grant: Value) -> (i64, String) {
        let mut body = json!({ "label": label, "kind": "key" });
        body.as_object_mut()
            .unwrap()
            .extend(grant.as_object().unwrap().clone());
        let (status, minted) = tokens_call(addr, Method::POST, "", "boot", Some(body)).await;
        assert_eq!(status, 200, "{label}: {minted}");
        (
            minted["token"]["id"].as_i64().unwrap(),
            minted["secret"].as_str().unwrap().to_owned(),
        )
    }

    #[tokio::test]
    async fn a_token_changes_and_revokes_only_what_it_could_have_made() {
        let (addr, store, dir) = hub("reach").await;
        let me = |bearer: &str| {
            let bearer = bearer.to_owned();
            async move {
                call(addr, &Method::GET, "/api/v1/me", Some(&bearer), None)
                    .await
                    .1
            }
        };
        let codes = json!({ "codes": ["devices:manage", "sessions:read"] });
        let (limited_id, limited) = key_of(addr, "Limited", codes).await;
        let (reader_id, reader) =
            key_of(addr, "Reader", json!({ "codes": ["sessions:read"] })).await;
        let (owner_id, owner) = key_of(addr, "Owner", json!({ "preset": "owner" })).await;
        let (stopper_id, _) = key_of(addr, "Stopper", json!({ "codes": ["sessions:stop"] })).await;
        let at = |id: i64| format!("/{id}");

        // it raises neither its own grant nor another's above what it holds
        for (id, grant) in [
            (limited_id, json!({ "preset": "owner" })),
            (limited_id, json!({ "preset": "read-only" })),
            (
                limited_id,
                json!({ "codes": ["devices:manage", "sessions:read", "sessions:reply"] }),
            ),
            (
                reader_id,
                json!({ "codes": ["sessions:read", "sessions:stop"] }),
            ),
            (reader_id, json!({ "preset": "owner" })),
        ] {
            let (status, body) =
                tokens_call(addr, Method::PATCH, &at(id), &limited, Some(grant.clone())).await;
            assert_eq!(status, 403, "{id} {grant}: {body}");
            assert!(
                body["message"]
                    .as_str()
                    .unwrap()
                    .starts_with("this key may not grant that: missing "),
                "{body}"
            );
            assert!(!body["missing"].as_array().unwrap().is_empty());
        }
        let (status, body) = tokens_call(
            addr,
            Method::PATCH,
            &at(reader_id),
            &limited,
            Some(json!({ "codes": ["sessions:read", "sessions:stop"] })),
        )
        .await;
        assert_eq!((status, &body["missing"]), (403, &json!(["sessions:stop"])));
        assert_eq!(
            me(&limited).await["codes"],
            json!(["sessions:read", "devices:manage"])
        );
        assert_eq!(me(&reader).await["codes"], json!(["sessions:read"]));

        // a token that holds more is neither renamed, regranted, renewed nor revoked
        for id in [owner_id, stopper_id] {
            for (method, path, body) in [
                (Method::PATCH, at(id), Some(json!({ "label": "Mine now" }))),
                (
                    Method::PATCH,
                    at(id),
                    Some(json!({ "codes": ["sessions:read"] })),
                ),
                (Method::POST, format!("/{id}/renew"), Some(json!({}))),
                (Method::DELETE, at(id), None),
            ] {
                let (status, refused) =
                    tokens_call(addr, method.clone(), &path, &limited, body).await;
                assert_eq!(status, 403, "{method} {path}: {refused}");
                assert!(
                    refused["message"]
                        .as_str()
                        .unwrap()
                        .contains("a token that holds more: missing "),
                    "{refused}"
                );
            }
        }
        let (status, refused) =
            tokens_call(addr, Method::DELETE, &at(stopper_id), &limited, None).await;
        assert_eq!(
            (status, refused),
            (
                403,
                json!({
                    "message": "this key may not revoke a token that holds more: missing sessions:stop",
                    "required": ["sessions:stop"],
                    "missing": ["sessions:stop"],
                })
            )
        );
        let mine = me(&owner).await;
        assert_eq!(
            (&mine["label"], &mine["preset"]),
            (&json!("Owner"), &json!("owner"))
        );

        // what it could have made, it renames, regrants, renews and revokes
        let (status, changed) = tokens_call(
            addr,
            Method::PATCH,
            &at(reader_id),
            &limited,
            Some(json!({ "label": "Looker", "codes": ["sessions:read"] })),
        )
        .await;
        assert_eq!(status, 200, "{changed}");
        assert_eq!(
            (&changed["token"]["label"], &changed["token"]["codes"]),
            (&json!("Looker"), &json!(["sessions:read"]))
        );
        let (status, renewed) = tokens_call(
            addr,
            Method::POST,
            &format!("/{reader_id}/renew"),
            &limited,
            Some(json!({ "expires_in_days": 7 })),
        )
        .await;
        assert_eq!(status, 200, "{renewed}");
        let expires = renewed["token"]["expires_at"].as_i64().unwrap();
        assert!((expires - now_ms() - 7 * DAY_MS).abs() < 60_000);
        assert_eq!(me(&reader).await["expires_at"], expires);
        // the owner gives more; the token says so at its next request
        let (status, _) = tokens_call(
            addr,
            Method::PATCH,
            &at(reader_id),
            "boot",
            Some(json!({ "preset": "read-only" })),
        )
        .await;
        assert_eq!(status, 200);
        let mine = me(&reader).await;
        assert_eq!(
            (&mine["preset"], &mine["codes"]),
            (&json!("read-only"), &json!(Preset::ReadOnly.codes()))
        );
        // now it holds more than the limited key: out of its reach
        let (status, _) = tokens_call(addr, Method::DELETE, &at(reader_id), &limited, None).await;
        assert_eq!(status, 403);

        // a token lowers its own grant, and then has what it kept
        let (status, _) = tokens_call(
            addr,
            Method::PATCH,
            &at(limited_id),
            &limited,
            Some(json!({ "codes": ["devices:manage"] })),
        )
        .await;
        assert_eq!(status, 200);
        assert_eq!(me(&limited).await["codes"], json!(["devices:manage"]));
        let (status, _) = call(addr, &Method::GET, "/api/v1/snapshot", Some(&limited), None).await;
        assert_eq!(status, 403);
        let (status, _) = tokens_call(
            addr,
            Method::PATCH,
            &at(limited_id),
            &limited,
            Some(json!({ "codes": ["devices:manage", "sessions:read"] })),
        )
        .await;
        assert_eq!(status, 403);

        // a key lives 1 to 3650 days or until revoked; a device's token is not renewed
        let renew = |id: i64, body: Value| async move {
            tokens_call(
                addr,
                Method::POST,
                &format!("/{id}/renew"),
                "boot",
                Some(body),
            )
            .await
        };
        for days in [0, 3651, 99999] {
            let (status, refused) = renew(owner_id, json!({ "expires_in_days": days })).await;
            assert_eq!(status, 422, "{days}");
            assert!(
                refused["error"]
                    .as_str()
                    .unwrap()
                    .contains("1 to 3650 days"),
                "{refused}"
            );
        }
        let (status, _) = renew(owner_id, json!({ "days": 7 })).await;
        assert_eq!(status, 422);
        assert_eq!(me(&owner).await["expires_at"], Value::Null);
        let (status, renewed) = renew(owner_id, json!({ "expires_in_days": 3650 })).await;
        assert_eq!(status, 200);
        assert!(renewed["token"]["expires_at"].as_i64().unwrap() > now_ms() + 3649 * DAY_MS);
        let (status, renewed) = renew(owner_id, json!({})).await;
        assert_eq!(
            (status, &renewed["token"]["expires_at"]),
            (200, &Value::Null)
        );
        let (status, paired) = tokens_call(
            addr,
            Method::POST,
            "",
            "boot",
            Some(json!({ "label": "Phone" })),
        )
        .await;
        assert_eq!(status, 200);
        let phone = paired["token"]["id"].as_i64().unwrap();
        let (status, refused) = renew(phone, json!({ "expires_in_days": 7 })).await;
        assert_eq!(status, 422);
        assert!(refused["error"].as_str().unwrap().contains("only a key"));
        assert_eq!(paired["token"]["expires_at"], {
            let kept = tokens::get(&store.reader().unwrap(), phone)
                .unwrap()
                .unwrap();
            json!(kept.expires_at)
        });

        // an expired key is renewed, and not otherwise changed; a revoked one is gone
        let (expired_id, expired) = key_of(addr, "Ran out", json!({ "preset": "read-only" })).await;
        let expire = || async {
            store
                .exec(move |conn| tokens::renew(conn, expired_id, Some(now_ms() - 1)))
                .await
                .unwrap()
                .unwrap();
        };
        // what the list says of a token: none when it is not listed
        let ended = |id: i64| async move {
            let (status, list) = tokens_call(addr, Method::GET, "", "boot", None).await;
            assert_eq!(status, 200);
            let tokens = list["tokens"].as_array().unwrap();
            let token = tokens.iter().find(|t| t["id"] == id)?;
            Some(token["ended"].as_bool().unwrap())
        };
        assert_eq!(ended(expired_id).await, Some(false));
        expire().await;
        let get_me = |bearer: String| async move {
            call(addr, &Method::GET, "/api/v1/me", Some(&bearer), None)
                .await
                .0
        };
        assert_eq!(get_me(expired.clone()).await, 401);
        // the list keeps it, marked as ended; a link past its hour is not listed
        assert_eq!(ended(expired_id).await, Some(true));
        assert_eq!(ended(owner_id).await, Some(false));
        let dead = store
            .exec(|conn| {
                let made = now_ms() - tokens::PAIRING_MS - 1;
                tokens::mint(conn, "Never opened", &Grant::OWNER, made)
            })
            .await
            .unwrap()
            .unwrap()
            .0;
        assert_eq!(ended(dead.id).await, None);
        assert_eq!(ended(phone).await, Some(false));
        let (status, _) = tokens_call(
            addr,
            Method::PATCH,
            &at(expired_id),
            "boot",
            Some(json!({ "label": "x" })),
        )
        .await;
        assert_eq!(status, 404);
        let (status, renewed) = renew(expired_id, json!({ "expires_in_days": 1 })).await;
        assert_eq!((status, &renewed["token"]["ended"]), (200, &json!(false)));
        assert_eq!(get_me(expired.clone()).await, 200);
        assert_eq!(ended(expired_id).await, Some(false));
        // ended once more, it is revoked from the list as any other
        expire().await;
        assert_eq!(ended(expired_id).await, Some(true));
        let (status, _) = tokens_call(addr, Method::DELETE, &at(expired_id), "boot", None).await;
        assert_eq!(status, 200);
        assert_eq!(ended(expired_id).await, None);
        assert_eq!(get_me(expired).await, 401);
        for (method, path, body) in [
            (Method::PATCH, at(expired_id), Some(json!({ "label": "x" }))),
            (
                Method::POST,
                format!("/{expired_id}/renew"),
                Some(json!({})),
            ),
            (Method::DELETE, at(expired_id), None),
            (Method::DELETE, at(9999), None),
        ] {
            let (status, _) = tokens_call(addr, method.clone(), &path, "boot", body).await;
            assert_eq!(status, 404, "{method} {path}");
        }
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn any_live_token_ends_itself_and_no_other() {
        let (addr, store, dir) = hub("end").await;
        let status = |method: Method, path: &'static str, bearer: String| async move {
            call(addr, &method, path, Some(&bearer), None).await.0
        };
        // a token that may do next to nothing still signs itself out
        let (_, stopper) = key_of(addr, "Stopper", json!({ "codes": ["sessions:stop"] })).await;
        let (reader_id, reader) = key_of(addr, "Reader", json!({ "preset": "read-only" })).await;
        let (_, other) = key_of(addr, "Other", json!({ "preset": "read-only" })).await;
        store
            .exec(move |conn| {
                let sub = push::Subscribe {
                    endpoint: "https://p/reader".into(),
                    keys: push::SubscribeKeys {
                        p256dh: "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4".into(),
                        auth: "BTBZMqHH6r4Tts7J_aSIgg".into(),
                    },
                };
                push::subscribe(conn, &sub, None, Some(reader_id), now_ms())
            })
            .await
            .unwrap()
            .unwrap();
        for secret in [&stopper, &reader] {
            assert_eq!(status(Method::GET, "/api/v1/me", secret.clone()).await, 200);
        }
        let (code, ended) = call(addr, &Method::DELETE, "/api/v1/me", Some(&reader), None).await;
        assert_eq!(
            (code, ended),
            (200, json!({ "revoked": true, "subscriptions": 1 }))
        );
        assert_eq!(
            status(Method::DELETE, "/api/v1/me", stopper.clone()).await,
            200
        );
        for secret in [&stopper, &reader] {
            assert_eq!(status(Method::GET, "/api/v1/me", secret.clone()).await, 401);
            assert_eq!(
                status(Method::DELETE, "/api/v1/me", secret.clone()).await,
                401
            );
        }
        // no one else went, and the hub's own token is not ended this way
        assert_eq!(status(Method::GET, "/api/v1/me", other).await, 200);
        assert_eq!(
            status(Method::DELETE, "/api/v1/me", "boot".into()).await,
            409
        );
        assert_eq!(status(Method::GET, "/api/v1/me", "boot".into()).await, 200);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn the_lists_name_a_session_only_to_a_token_that_reads_sessions() {
        let (addr, store, dir, hub) = hub_with("lists").await;
        hub.send(Cmd::Worktrees {
            host: "desk".into(),
            worktrees: vec![crate::worktrees::Worktree {
                workspace: "w".into(),
                project: Some("app".into()),
                name: "fix".into(),
                path: "/w/app/.claude/worktrees/fix".into(),
                branch: Some("fix".into()),
                head: "0123abcd".into(),
                base: Some("main".into()),
                ahead: Some(1),
                behind: Some(0),
                changed: 1,
                untracked: 0,
                size: None,
                changed_at: 7,
                missing: false,
                locked: false,
                made_by: Some("s1".into()),
                made_at: Some(5),
                tried: false,
            }],
        })
        .await
        .unwrap();
        hub.send(Cmd::Terminals {
            host: "desk".into(),
            shells: vec![crate::terminal::Shell {
                id: "abcdef012345".into(),
                cwd: "/w/app".into(),
                command: "fish".into(),
                title: None,
                session: Some("s1".into()),
                created_at: 5,
                attached: false,
            }],
        })
        .await
        .unwrap();
        let id = "0123456789abcdef01234567";
        store
            .exec(move |conn| {
                crate::attachments::insert(
                    conn,
                    &crate::attachments::Attachment {
                        id: id.into(),
                        name: "shot.png".into(),
                        kind: crate::attachments::Kind::Image,
                        mime: "image/png".into(),
                        bytes: 3,
                        sha256: "00".into(),
                        session: Some("s1".into()),
                        workspace: Some("w".into()),
                        created_at: now_ms(),
                        fetched_at: None,
                        pinned: false,
                        expires_at: None,
                        url: None,
                    },
                )
            })
            .await
            .unwrap()
            .unwrap();

        let lists = |codes: Value| async move {
            let (_, key) = key_of(addr, "Lists", json!({ "codes": codes })).await;
            let get = |path: String| {
                let key = key.clone();
                async move {
                    let (status, body) = call(addr, &Method::GET, &path, Some(&key), None).await;
                    assert_eq!(status, 200, "{path}: {body}");
                    body
                }
            };
            let worktrees = get("/api/v1/worktrees".into()).await;
            let shells = get("/api/v1/terminals".into()).await;
            let files = get("/api/v1/attachments".into()).await;
            let file = get(format!("/api/v1/attachments/{id}")).await;
            let pinned = call(
                addr,
                &Method::PATCH,
                &format!("/api/v1/attachments/{id}"),
                Some(&key),
                Some(json!({ "pinned": true })),
            )
            .await;
            assert_eq!(pinned.0, 200);
            // the rest of each row is there either way
            assert_eq!(worktrees["hosts"][0]["worktrees"][0]["name"], "fix");
            assert_eq!(shells["hosts"][0]["shells"][0]["command"], "fish");
            assert!(file["attachment"]["url"].is_string());
            [
                worktrees["hosts"][0]["worktrees"][0]["made_by"].clone(),
                shells["hosts"][0]["shells"][0]["session"].clone(),
                files["attachments"][0]["session"].clone(),
                file["attachment"]["session"].clone(),
                pinned.1["attachment"]["session"].clone(),
            ]
        };
        let own = [
            "worktrees:read",
            "shells:read",
            "attachments:read",
            "attachments:write",
        ];
        assert_eq!(lists(json!(own)).await, [(); 5].map(|()| Value::Null));
        let with_sessions: Vec<&str> = own.into_iter().chain(["sessions:read"]).collect();
        assert_eq!(
            lists(json!(with_sessions)).await,
            [(); 5].map(|()| json!("s1"))
        );
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A viewer that sees every project and holds `codes`.
    fn viewer(codes: &[Permission]) -> Seen {
        Seen {
            sight: Sight::everything(),
            private: Private::default(),
            shows: false,
            until: None,
            grant: Grant::of(codes.iter().copied()),
        }
    }

    /// `update` is sent to a token that reads sessions only when it also
    /// holds `code`.
    fn needs(update: Update, code: Permission) {
        use Permission::SessionsRead;
        let mut hidden = Told::default();
        let kind = serde_json::to_value(&update).unwrap()["type"].clone();
        let alone = viewer(&[SessionsRead]);
        assert!(
            alone.update(update.clone(), &mut hidden).is_none(),
            "{kind} without {code}"
        );
        // no other reading code stands in for it
        let others: Vec<Permission> = Preset::ReadOnly
            .codes()
            .into_iter()
            .filter(|p| *p != code)
            .collect();
        assert!(
            viewer(&others)
                .update(update.clone(), &mut hidden)
                .is_none(),
            "{kind} with every reading code but {code}"
        );
        let sent = viewer(&[SessionsRead, code]).update(update, &mut hidden);
        assert_eq!(
            sent.map(|u| serde_json::to_value(&u).unwrap()["type"].clone()),
            Some(kind)
        );
    }

    /// One test per kind of update that belongs to another code than the
    /// stream's own.
    macro_rules! an_update_needs_its_code {
        ($($name:ident: $update:expr => $code:ident;)*) => {
            $(
                #[test]
                fn $name() {
                    needs($update, Permission::$code);
                }
            )*
        };
    }

    an_update_needs_its_code! {
        notes_reach_only_a_token_that_reads_notes:
            Update::Notes { workspace: "acme".into() } => NotesRead;
        worktrees_reach_only_a_token_that_reads_worktrees:
            Update::Worktrees { host: "desk".into() } => WorktreesRead;
        shells_reach_only_a_token_that_reads_shells:
            Update::Terminals { host: "desk".into() } => ShellsRead;
        settings_reach_only_a_token_that_reads_settings:
            Update::Settings => SettingsRead;
        limits_reach_only_a_token_that_reads_analytics:
            Update::RateLimits { rate_limits: Default::default() } => AnalyticsRead;
    }

    fn draft(key: &str) -> crate::model::Draft {
        crate::model::Draft {
            key: key.into(),
            text: "half a prompt".into(),
            updated_at: 1,
            editing: None,
            notice: None,
        }
    }

    #[test]
    fn drafts_reach_only_a_token_that_may_reply() {
        use Permission::{SessionsRead, SessionsReply};
        let mut hidden = Told::default();
        let update = || Update::Draft {
            draft: draft("start"),
        };
        for reader in [viewer(&[SessionsRead]), viewer(&Preset::ReadOnly.codes())] {
            assert!(reader.update(update(), &mut hidden).is_none());
        }
        assert!(
            viewer(&[SessionsRead, SessionsReply])
                .update(update(), &mut hidden)
                .is_some()
        );
    }

    #[test]
    fn what_the_stream_is_for_reaches_a_token_that_reads_sessions_alone() {
        let alone = viewer(&[Permission::SessionsRead]);
        // a removal is told of a session the stream showed
        let mut hidden = Told {
            shown: HashSet::from(["s1".to_owned()]),
            hidden: HashSet::new(),
        };
        let launch = crate::model::Launch {
            id: "l1".into(),
            host: "desk".into(),
            workspace: "acme".into(),
            project: None,
            resume: None,
            at: 1,
            state: crate::model::LaunchState::Pending,
        };
        for update in [
            Update::Removed {
                host: "desk".into(),
                id: "s1".into(),
            },
            Update::Hosts { hosts: Vec::new() },
            Update::Launch { launch },
        ] {
            let kind = serde_json::to_value(&update).unwrap()["type"].clone();
            assert!(alone.update(update, &mut hidden).is_some(), "{kind}");
        }
    }

    #[test]
    fn a_snapshot_leaves_out_what_belongs_to_a_code_the_token_lacks() {
        use Permission::{AnalyticsRead, SessionsRead, SessionsReply};
        let snapshot = || Snapshot {
            host: "hub".into(),
            now: 1,
            workspaces: vec!["acme".into()],
            hosts: Vec::new(),
            sessions: Vec::new(),
            rate_limits: Some(Default::default()),
            hub: None,
            drafts: vec![draft("start"), draft("session:s1")],
        };
        let (alone, _) = viewer(&[SessionsRead]).snapshot(snapshot());
        assert_eq!((alone.rate_limits, alone.drafts.len()), (None, 0));
        assert_eq!(alone.workspaces, ["acme"]);
        let (reads, _) = viewer(&Preset::ReadOnly.codes()).snapshot(snapshot());
        assert!(reads.rate_limits.is_some() && reads.drafts.is_empty());
        let (writes, _) = viewer(&[SessionsRead, SessionsReply]).snapshot(snapshot());
        assert!(writes.rate_limits.is_none() && writes.drafts.len() == 2);
        let (both, _) = viewer(&[SessionsRead, SessionsReply, AnalyticsRead]).snapshot(snapshot());
        assert!(both.rate_limits.is_some() && both.drafts.len() == 2);
    }

    /// What `bearer`'s stream sends until it ends or `wait` is over: the
    /// events as (name, data), and whether the hub ended it.
    async fn stream_of(
        addr: std::net::SocketAddr,
        bearer: &str,
        wait: Duration,
    ) -> (Vec<(String, Value)>, bool) {
        use std::io::Read;

        let (url, bearer) = (format!("http://{addr}/api/v1/stream"), bearer.to_owned());
        tokio::task::spawn_blocking(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_global(Some(wait))
                .build()
                .into();
            let response = agent
                .get(url)
                .header("Authorization", format!("Bearer {bearer}"))
                .call()
                .unwrap();
            assert_eq!(response.status().as_u16(), 200);
            let mut reader = response.into_body().into_reader();
            let (mut text, mut piece) = (Vec::new(), [0u8; 4096]);
            // NOTE: a read that runs into the timeout is the stream still open
            let ended = loop {
                match reader.read(&mut piece) {
                    Ok(0) => break true,
                    Ok(n) => text.extend_from_slice(&piece[..n]),
                    Err(_) => break false,
                }
            };
            let events = String::from_utf8_lossy(&text)
                .split("\n\n")
                .filter_map(|event| {
                    let line = |name: &str| {
                        event
                            .lines()
                            .find_map(|l| l.strip_prefix(name))
                            .map(str::trim)
                    };
                    Some((
                        line("event:")?.to_owned(),
                        serde_json::from_str(line("data:")?).unwrap_or_default(),
                    ))
                })
                .collect();
            (events, ended)
        })
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn a_stream_carries_only_what_its_token_s_codes_cover() {
        let (addr, store, dir) = hub("stream").await;
        let (_, alone) = key_of(addr, "Alone", json!({ "codes": ["sessions:read"] })).await;
        let (_, reads) = key_of(addr, "Reads", json!({ "preset": "read-only" })).await;
        let put = |path: &'static str, body: Value| async move {
            let (status, answer) = call(addr, &Method::PUT, path, Some("boot"), Some(body)).await;
            assert_eq!(status, 200, "{path}: {answer}");
        };
        put("/api/v1/drafts/start", json!({ "text": "before" })).await;

        let wait = Duration::from_millis(1500);
        let streams = [alone.as_str(), reads.as_str(), "boot"].map(|bearer| {
            let bearer = bearer.to_owned();
            tokio::spawn(async move { stream_of(addr, &bearer, wait).await })
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        put("/api/v1/settings/composer.vim", json!({ "value": "on" })).await;
        put("/api/v1/drafts/start", json!({ "text": "after" })).await;

        let mut seen = Vec::new();
        for stream in streams {
            let (events, ended) = stream.await.unwrap();
            assert!(!ended, "a stream ended by itself");
            let (first, snapshot) = &events[0];
            assert_eq!(first, "snapshot");
            let kinds: Vec<String> = events[1..]
                .iter()
                .filter(|(name, _)| name == "update")
                .map(|(_, update)| update["type"].as_str().unwrap().to_owned())
                .collect();
            seen.push((snapshot["drafts"].as_array().unwrap().len(), kinds));
        }
        let has = |kinds: &[String], kind: &str| kinds.iter().any(|k| k == kind);
        // sessions:read alone: neither the draft there was, nor either update
        let (drafts, kinds) = &seen[0];
        assert_eq!(*drafts, 0);
        assert!(!has(kinds, "settings") && !has(kinds, "draft"), "{kinds:?}");
        // every reading code: the settings' word, still no draft
        let (drafts, kinds) = &seen[1];
        assert_eq!(*drafts, 0);
        assert!(has(kinds, "settings") && !has(kinds, "draft"), "{kinds:?}");
        // an owner: all of it, as before
        let (drafts, kinds) = &seen[2];
        assert_eq!(*drafts, 1);
        assert!(has(kinds, "settings") && has(kinds, "draft"), "{kinds:?}");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_stream_ends_when_its_token_s_grant_or_life_changes() {
        let (addr, store, dir) = hub("regrant").await;
        let wait = Duration::from_secs(20);
        let open = |bearer: &str| {
            let bearer = bearer.to_owned();
            tokio::spawn(async move {
                let started = std::time::Instant::now();
                let (events, ended) = stream_of(addr, &bearer, wait).await;
                (events.len(), ended, started.elapsed())
            })
        };
        let (regranted_id, regranted) =
            key_of(addr, "Regranted", json!({ "preset": "read-only" })).await;
        let (renamed_id, renamed) = key_of(addr, "Renamed", json!({ "preset": "read-only" })).await;
        let (renewed_id, renewed) = key_of(addr, "Renewed", json!({ "preset": "read-only" })).await;
        let (_, ending) = key_of(addr, "Ending", json!({ "preset": "read-only" })).await;
        let streams = [&regranted, &renewed, &ending].map(|bearer| open(bearer));
        let kept = tokio::spawn({
            let renamed = renamed.clone();
            async move {
                stream_of(addr, &renamed, Duration::from_millis(2500))
                    .await
                    .1
            }
        });
        tokio::time::sleep(Duration::from_millis(500)).await;

        let (status, _) = tokens_call(
            addr,
            Method::PATCH,
            &format!("/{regranted_id}"),
            "boot",
            Some(json!({ "codes": ["sessions:read"] })),
        )
        .await;
        assert_eq!(status, 200);
        let (status, _) = tokens_call(
            addr,
            Method::PATCH,
            &format!("/{renamed_id}"),
            "boot",
            Some(json!({ "label": "Another name" })),
        )
        .await;
        assert_eq!(status, 200);
        let (status, _) = tokens_call(
            addr,
            Method::POST,
            &format!("/{renewed_id}/renew"),
            "boot",
            Some(json!({ "expires_in_days": 1 })),
        )
        .await;
        assert_eq!(status, 200);
        let (status, _) = call(addr, &Method::DELETE, "/api/v1/me", Some(&ending), None).await;
        assert_eq!(status, 200);

        for (stream, what) in streams.into_iter().zip(["regranted", "renewed", "ended"]) {
            let (events, ended, took) = stream.await.unwrap();
            assert!(events >= 1, "{what}: no snapshot");
            assert!(ended && took < Duration::from_secs(10), "{what}: {took:?}");
        }
        // a new name is no reason to end a stream
        assert!(!kept.await.unwrap());
        // the regranted key comes back with what it holds now
        let (events, _) = stream_of(addr, &regranted, Duration::from_millis(300)).await;
        assert_eq!(events[0].0, "snapshot");
        let (status, _) = call(addr, &Method::GET, "/api/v1/tokens", Some(&regranted), None).await;
        assert_eq!(status, 403);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod leak_tests;

#[cfg(test)]
mod skills_tests {
    use super::skills_for;
    use crate::model::{Skill, SkillScope};

    fn skill(command: &str, scope: SkillScope, workspace: Option<&str>) -> Skill {
        Skill {
            command: command.into(),
            description: String::new(),
            scope,
            workspace: workspace.map(str::to_owned),
        }
    }

    #[test]
    fn a_composer_sees_its_workspace_s_skills_only() {
        let all = vec![
            skill("sys-operativa", SkillScope::Workspace, Some("meteopress")),
            skill("retro", SkillScope::User, None),
            skill("ccdash:wrap-up", SkillScope::Plugin, None),
            skill("nixvim", SkillScope::Workspace, Some("tsandrini")),
        ];
        let names = |ws: Option<&str>| -> Vec<String> {
            skills_for(all.clone(), ws)
                .into_iter()
                .map(|s| s.command)
                .collect()
        };
        assert_eq!(
            names(Some("meteopress")),
            ["ccdash:wrap-up", "retro", "sys-operativa"]
        );
        assert_eq!(names(None), ["ccdash:wrap-up", "retro"]);
    }
}
