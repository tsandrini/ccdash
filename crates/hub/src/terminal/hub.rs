//! The hub's end of a terminal: it brings a browser and a machine's shell
//! together and then only carries frames.
//!
//! A browser cannot put its token on a WebSocket, so the panel first asks
//! the API (with its token) for a **ticket**: a short-lived, signed, single
//! use note of which shell, on which machine, at which size. It then opens
//! `/terminals/-/ws?ticket=…`; the hub redeems the ticket before it
//! accepts, asks the machine over its link to bring the shell up, and
//! waits for that machine's collector to dial `/collect/terminal/<id>`
//! with its own token. The two sockets are spliced: every frame goes to
//! the other side as it is, each send awaited before the next read, so a
//! slow browser slows its own reader and nothing queues up here.
//!
//! Several browsers may be on one shell, each with a pair of sockets of
//! its own: the machine names the one it dials for by its *seat*
//! (`?seat=`, the ticket's nonce). Who of them sizes the shell is between
//! them and the machine.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Result, anyhow};
use axum::{
    Json, Router,
    extract::{
        Extension, Path, Query, State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use futures_util::{SinkExt, StreamExt};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tracing::{debug, info};

use super::{Control, Ended, MOST_IDLE_MINS, Seat, Shell, TerminalAsk, clamp, close, valid_id};
use crate::{
    TS,
    hub::{
        collect::Tokens,
        core::Hub,
        http::{ApiError, App, Auth, Caller, Seen},
        routes::Routes,
    },
    permissions::Permission,
    util::{self, now_ms},
};

/// A ticket is good for this long: the time to open one socket.
const TICKET_MS: i64 = 30_000;
/// How long a browser waits for the machine to bring the shell up.
const BRING_UP: Duration = Duration::from_secs(15);
/// How long ending or naming a shell may take on its machine.
const ANSWER: Duration = Duration::from_secs(10);

/// The shells a machine last reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HostShells {
    pub host: String,
    pub shells: Vec<Shell>,
}

/// What a ticket is for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Ticket {
    id: String,
    host: String,
    /// A new shell's directory; none attaches a kept one.
    cwd: Option<String>,
    title: Option<String>,
    session: Option<String>,
    /// A new shell's own idle timeout.
    timeout_mins: Option<u32>,
    cols: u16,
    rows: u16,
    /// The shell is used in this browser from the start.
    take: bool,
    expires: i64,
    /// Makes it single use, and is the browser's seat on the shell.
    nonce: String,
    /// Who asked, for the log.
    who: String,
    /// What the other browsers on the shell see this one called.
    name: String,
}

/// A browser waiting for a machine's socket.
struct Waiting {
    shell: String,
    host: String,
    arrive: oneshot::Sender<WebSocket>,
}

/// Tickets and the meeting point of the two sockets.
pub struct Terminals {
    key: hmac::Key,
    /// Nonces of redeemed tickets, until they would have expired.
    spent: Mutex<HashMap<String, i64>>,
    /// By the browser's seat.
    waiting: Mutex<HashMap<String, Waiting>>,
}

impl Terminals {
    /// Draws the tickets' key: tickets do not outlive the hub's process.
    pub fn new() -> Result<Arc<Self>> {
        let mut seed = [0u8; 32];
        SystemRandom::new()
            .fill(&mut seed)
            .map_err(|_| anyhow!("no randomness for the terminal tickets"))?;
        Ok(Arc::new(Self {
            key: hmac::Key::new(hmac::HMAC_SHA256, &seed),
            spent: Mutex::new(HashMap::new()),
            waiting: Mutex::new(HashMap::new()),
        }))
    }

    fn mint(&self, ticket: &Ticket) -> String {
        let payload = serde_json::to_vec(ticket).expect("tickets serialize");
        let tag = hmac::sign(&self.key, &payload);
        format!("{}.{}", B64.encode(payload), B64.encode(tag.as_ref()))
    }

    /// The ticket `text` is, when it is ours, in time and not yet used;
    /// using it up.
    fn redeem(&self, text: &str, now: i64) -> Option<Ticket> {
        let (payload, tag) = text.split_once('.')?;
        let payload = B64.decode(payload).ok()?;
        let tag = B64.decode(tag).ok()?;
        hmac::verify(&self.key, &payload, &tag).ok()?;
        let ticket: Ticket = serde_json::from_slice(&payload).ok()?;
        if ticket.expires < now {
            return None;
        }
        let mut spent = self.spent.lock().expect("spent");
        spent.retain(|_, expires| *expires >= now);
        if spent.insert(ticket.nonce.clone(), ticket.expires).is_some() {
            return None;
        }
        Some(ticket)
    }

    /// Waits for `host`'s socket for the browser on `seat` of the shell `id`.
    fn expect(&self, id: &str, host: &str, seat: &str) -> oneshot::Receiver<WebSocket> {
        let (arrive, arrived) = oneshot::channel();
        self.waiting.lock().expect("waiting").insert(
            seat.to_owned(),
            Waiting {
                shell: id.to_owned(),
                host: host.to_owned(),
                arrive,
            },
        );
        arrived
    }

    /// The browser `host` means by a socket for the shell `id` and, from
    /// protocol 45 on, one `seat`; an older machine has one browser on a
    /// shell, so any that waits for it is meant.
    fn meant(&self, id: &str, host: &str, seat: Option<&str>) -> Option<Waiting> {
        let mut waiting = self.waiting.lock().expect("waiting");
        let seat = waiting
            .iter()
            .find(|(own, w)| {
                w.shell == id && w.host == host && seat.is_none_or(|seat| seat == own.as_str())
            })
            .map(|(own, _)| own.clone())?;
        waiting.remove(&seat)
    }

    /// Hands a machine's socket to the browser waiting for it; the socket
    /// comes back when none does.
    fn arrive(
        &self,
        id: &str,
        host: &str,
        seat: Option<&str>,
        socket: WebSocket,
    ) -> Option<WebSocket> {
        match self.meant(id, host, seat) {
            Some(w) => w.arrive.send(socket).err(),
            None => Some(socket),
        }
    }

    fn forget(&self, seat: &str) {
        self.waiting.lock().expect("waiting").remove(seat);
    }
}

fn frame(control: &Control) -> Message {
    Message::Text(
        serde_json::to_string(control)
            .expect("control frames serialize")
            .into(),
    )
}

/// Says why and closes: a browser that could not be given its shell.
async fn refuse(mut socket: WebSocket, code: u16, why: String) {
    let _ = socket
        .send(frame(&Control::Closed {
            reason: Ended::Error,
            error: Some(why.clone()),
        }))
        .await;
    let _ = socket
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: util::truncate(&why, 120).into(),
        })))
        .await;
}

/// Carries frames both ways until either side goes, then closes both.
/// Returns the bytes that went to the machine and to the browser.
async fn splice(browser: WebSocket, machine: WebSocket) -> (u64, u64) {
    let (mut to_browser, mut from_browser) = browser.split();
    let (mut to_machine, mut from_machine) = machine.split();
    let (mut up, mut down) = (0u64, 0u64);
    let size = |message: &Message| match message {
        Message::Binary(bytes) => bytes.len() as u64,
        _ => 0,
    };
    loop {
        tokio::select! {
            message = from_browser.next() => match message {
                Some(Ok(message @ (Message::Binary(_) | Message::Text(_)))) => {
                    up += size(&message);
                    if to_machine.send(message).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            message = from_machine.next() => match message {
                Some(Ok(message @ (Message::Binary(_) | Message::Text(_)))) => {
                    down += size(&message);
                    // NOTE: awaited before the machine is read again: backpressure reaches the shell
                    if to_browser.send(message).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
        }
    }
    let _ = to_machine.close().await;
    let _ = to_browser.close().await;
    (up, down)
}

#[derive(Deserialize)]
struct WithTicket {
    ticket: String,
}

/// `GET /terminals/-/ws?ticket=…`: a browser's socket to a shell.
async fn browser(
    State((terminals, hub)): State<(Arc<Terminals>, Hub)>,
    Query(q): Query<WithTicket>,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(ticket) = terminals.redeem(&q.ticket, now_ms()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    ws.on_upgrade(move |socket| serve(terminals, hub, ticket, socket))
}

async fn serve(terminals: Arc<Terminals>, hub: Hub, ticket: Ticket, socket: WebSocket) {
    let Ticket {
        id,
        host,
        nonce: key,
        ..
    } = ticket.clone();
    let arrived = terminals.expect(&id, &host, &key);
    let seat = Seat {
        key: key.clone(),
        name: ticket.name,
    };
    let what = match ticket.cwd {
        Some(cwd) => TerminalAsk::Open {
            cwd,
            cols: ticket.cols,
            rows: ticket.rows,
            title: ticket.title,
            session: ticket.session,
            timeout_mins: ticket.timeout_mins,
            seat,
        },
        None => TerminalAsk::Attach {
            cols: ticket.cols,
            rows: ticket.rows,
            take: ticket.take,
            seat,
        },
    };
    let answer = match hub.terminal_ask(&host, &id, what).await {
        Ok(answer) => answer,
        Err(e) => {
            terminals.forget(&key);
            return refuse(socket, close::FAILED, format!("{e:#}")).await;
        }
    };
    let failed = tokio::select! {
        machine = arrived => match machine {
            Ok(machine) => {
                info!("terminal {id}: {} on it, on {host}", ticket.who);
                let (up, down) = splice(socket, machine).await;
                info!("terminal {id}: {} off it ({up} bytes in, {down} out)", ticket.who);
                return;
            }
            Err(_) => "the hub gave the wait up".to_owned(),
        },
        answer = answer => match answer {
            Ok(Err(why)) => why,
            // NOTE: no failure and no socket: the machine dropped the ask
            Ok(Ok(())) | Err(_) => format!("{host} did not bring the shell up"),
        },
        () = tokio::time::sleep(BRING_UP) => format!("{host} did not answer in time"),
    };
    terminals.forget(&key);
    debug!("terminal {id}: {failed}");
    let code = if failed.contains("has ended") {
        close::GONE
    } else {
        close::FAILED
    };
    refuse(socket, code, failed).await;
}

#[derive(Deserialize)]
struct ForSeat {
    /// None from a collector below protocol 45.
    #[serde(default)]
    seat: Option<String>,
}

/// `GET /collect/terminal/{id}?seat=…`: a machine's socket for a shell a
/// browser waits for, opened with the machine's token.
async fn machine(
    State((terminals, tokens)): State<(Arc<Terminals>, Tokens)>,
    Path(id): Path<String>,
    Query(q): Query<ForSeat>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let Some(host) = given.and_then(|t| tokens.host_of(t)) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    ws.on_upgrade(move |socket| async move {
        if let Some(mut socket) = terminals.arrive(&id, &host, q.seat.as_deref(), socket) {
            debug!("terminal {id}: {host} dialled, but no browser waits for it");
            let _ = socket
                .send(Message::Close(Some(CloseFrame {
                    code: close::GONE,
                    reason: "no browser waits for this shell".into(),
                })))
                .await;
        }
    })
}

/// The two socket routes, outside the API's token check: one is opened
/// with a ticket, the other with a machine's token.
pub fn sockets<S: Clone + Send + Sync + 'static>(
    terminals: Arc<Terminals>,
    hub: Hub,
    tokens: Tokens,
) -> Router<S> {
    Router::new()
        .route(
            "/terminals/-/ws",
            get(browser).with_state((terminals.clone(), hub)),
        )
        .route(
            "/collect/terminal/{id}",
            get(machine).with_state((terminals, tokens)),
        )
}

fn who(auth: Auth) -> String {
    match auth {
        Auth::Bootstrap => "the bootstrap token".to_owned(),
        Auth::Device(id) => format!("device {id}"),
    }
}

/// `GET /terminals`: every machine's shells as last reported; none in a
/// private project the device does not show, and for a token limited to
/// some workspaces none outside them (one in no workspace included). The
/// session a shell was opened from is named only to a token that reads
/// sessions, and to a limited one only while that session is in its sight.
async fn list(State(app): State<App>, seen: Seen) -> Result<Json<Value>, ApiError> {
    let mut hosts = app.hub.terminals().await?;
    let sessions = seen.may(Permission::SessionsRead);
    let shown: Option<std::collections::HashSet<String>> = if sessions && seen.limited() {
        let live = app.hub.snapshot().await?.sessions;
        Some(
            live.into_iter()
                .filter(|s| seen.session(s.workspace.as_deref(), s.project.as_deref()))
                .map(|s| s.id)
                .collect(),
        )
    } else {
        None
    };
    for host in &mut hosts {
        host.shells
            .retain(|shell| seen.path(&app.workspaces, &host.host, &shell.cwd));
        for shell in &mut host.shells {
            if !sessions
                || shown
                    .as_ref()
                    .is_some_and(|ids| shell.session.as_ref().is_some_and(|s| !ids.contains(s)))
            {
                shell.session = None;
            }
        }
    }
    Ok(Json(json!({ "hosts": hosts })))
}

/// Refuses the shell `id` on `host` as if there were none when it runs out
/// of the caller's sight; for a token limited to some workspaces also
/// when the machine has not reported it: a limit denies what it cannot
/// place.
async fn in_sight(app: &App, seen: &Seen, host: &str, id: &str) -> Result<(), ApiError> {
    let hosts = app.hub.terminals().await?;
    let shell = hosts
        .iter()
        .filter(|h| h.host == host)
        .flat_map(|h| &h.shells)
        .find(|shell| shell.id == id);
    let hidden = match shell {
        Some(shell) => !seen.path(&app.workspaces, host, &shell.cwd),
        None => seen.limited(),
    };
    if hidden {
        return Err(ApiError(StatusCode::NOT_FOUND, "no such shell".into()));
    }
    Ok(())
}

#[derive(Deserialize)]
struct Open {
    host: String,
    cwd: String,
    cols: u16,
    rows: u16,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    session: Option<String>,
    /// Its own idle timeout: 0 is never, none as the shared setting says.
    #[serde(default)]
    timeout_mins: Option<u32>,
}

/// Refuses an idle timeout longer than a shell may be given.
fn in_bounds(mins: Option<u32>) -> Result<(), ApiError> {
    if mins.is_some_and(|mins| mins > MOST_IDLE_MINS) {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "a shell is kept idle for a year at most, or for good (0)".into(),
        ));
    }
    Ok(())
}

/// A ticket for the shell `id` on `host`, to open it in `cwd` or, with
/// none, to attach it.
fn ticket(
    auth: Auth,
    caller: &Caller,
    id: String,
    host: String,
    size: (u16, u16),
) -> Result<Ticket, ApiError> {
    let (cols, rows) = clamp(size.0, size.1);
    Ok(Ticket {
        id,
        host,
        cwd: None,
        title: None,
        session: None,
        timeout_mins: None,
        cols,
        rows,
        take: true,
        expires: now_ms() + TICKET_MS,
        nonce: util::random_hex(12).map_err(|e| anyhow!("{e}"))?,
        who: who(auth),
        name: caller.label().unwrap_or("the hub's token").to_owned(),
    })
}

/// `POST /terminals`: a ticket for a new shell on `host` in `cwd`; 404
/// for a directory out of the caller's sight. What is typed there runs as
/// the machine's user, whatever the token sees (`docs/security.md`).
async fn open(
    State(app): State<App>,
    Extension(auth): Extension<Auth>,
    Extension(caller): Extension<Caller>,
    seen: Seen,
    Json(body): Json<Open>,
) -> Result<Json<Value>, ApiError> {
    in_bounds(body.timeout_mins)?;
    if !seen.path(&app.workspaces, &body.host, &body.cwd) {
        return Err(ApiError(StatusCode::NOT_FOUND, "no such directory".into()));
    }
    app.hub.terminal_host(&body.host).await?.map_err(conflict)?;
    let id = util::random_hex(6).map_err(|e| anyhow!("{e}"))?;
    let ticket = Ticket {
        cwd: Some(body.cwd),
        title: body
            .title
            .map(|t| util::truncate(t.trim(), 80))
            .filter(|t| !t.is_empty()),
        session: body.session,
        timeout_mins: body.timeout_mins,
        ..ticket(auth, &caller, id.clone(), body.host, (body.cols, body.rows))?
    };
    Ok(Json(
        json!({ "id": id, "ticket": app.terminals.mint(&ticket) }),
    ))
}

#[derive(Deserialize)]
struct Attach {
    host: String,
    cols: u16,
    rows: u16,
    /// The shell is used there from the start, and gets this size; not
    /// so for a browser that only got its connection back.
    #[serde(default = "yes")]
    take: bool,
}

fn yes() -> bool {
    true
}

fn conflict(why: String) -> ApiError {
    ApiError(StatusCode::CONFLICT, why)
}

fn known(id: &str) -> Result<(), ApiError> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(ApiError(StatusCode::NOT_FOUND, "no such shell".into()))
    }
}

/// `POST /terminals/{id}/ticket`: a ticket to attach the kept shell `id`.
async fn attach(
    State(app): State<App>,
    Extension(auth): Extension<Auth>,
    Extension(caller): Extension<Caller>,
    seen: Seen,
    Path(id): Path<String>,
    Json(body): Json<Attach>,
) -> Result<Json<Value>, ApiError> {
    known(&id)?;
    in_sight(&app, &seen, &body.host, &id).await?;
    app.hub.terminal_host(&body.host).await?.map_err(conflict)?;
    let ticket = Ticket {
        take: body.take,
        ..ticket(auth, &caller, id, body.host, (body.cols, body.rows))?
    };
    Ok(Json(json!({ "ticket": app.terminals.mint(&ticket) })))
}

/// Asks the machine and waits for its answer.
async fn ask(app: &App, host: &str, id: &str, what: TerminalAsk) -> Result<(), ApiError> {
    let answer = app.hub.terminal_ask(host, id, what).await?;
    match tokio::time::timeout(ANSWER, answer).await {
        Ok(Ok(Ok(()))) => Ok(()),
        Ok(Ok(Err(why))) => Err(conflict(why)),
        Ok(Err(_)) => Err(conflict(format!("{host} dropped the question"))),
        Err(_) => Err(ApiError(
            StatusCode::GATEWAY_TIMEOUT,
            format!("{host} did not answer in time"),
        )),
    }
}

#[derive(Deserialize)]
struct OnHost {
    host: String,
}

/// `DELETE /terminals/{id}?host=…`: ends the shell with what runs in it.
async fn kill(
    State(app): State<App>,
    Extension(auth): Extension<Auth>,
    seen: Seen,
    Path(id): Path<String>,
    Query(at): Query<OnHost>,
) -> Result<Json<Value>, ApiError> {
    known(&id)?;
    in_sight(&app, &seen, &at.host, &id).await?;
    ask(&app, &at.host, &id, TerminalAsk::Kill).await?;
    info!("terminal {id}: ended on {} by {}", at.host, who(auth));
    Ok(Json(json!({ "ended": id })))
}

#[derive(Deserialize)]
struct Rename {
    host: String,
    title: String,
}

/// `POST /terminals/{id}/title`: names the shell.
async fn rename(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Json(body): Json<Rename>,
) -> Result<Json<Value>, ApiError> {
    known(&id)?;
    in_sight(&app, &seen, &body.host, &id).await?;
    let title = util::truncate(body.title.trim(), 80);
    ask(&app, &body.host, &id, TerminalAsk::Rename { title }).await?;
    Ok(Json(json!({ "renamed": id })))
}

#[derive(Deserialize)]
struct Timeout {
    host: String,
    /// 0 is never; none is as the shared setting says.
    #[serde(default)]
    mins: Option<u32>,
}

/// `POST /terminals/{id}/timeout`: after how many idle minutes the shell
/// is ended.
async fn timeout(
    State(app): State<App>,
    seen: Seen,
    Path(id): Path<String>,
    Json(body): Json<Timeout>,
) -> Result<Json<Value>, ApiError> {
    known(&id)?;
    in_sight(&app, &seen, &body.host, &id).await?;
    in_bounds(body.mins)?;
    let what = TerminalAsk::Timeout { mins: body.mins };
    ask(&app, &body.host, &id, what).await?;
    Ok(Json(json!({ "timeout_mins": body.mins })))
}

/// The API's routes, behind its token check. A ticket is handed out to
/// who may use the shells, and is all its socket asks for.
pub(crate) fn api() -> Routes {
    Routes::new()
        .get("/terminals", Permission::ShellsRead, list)
        .post("/terminals", Permission::ShellsUse, open)
        .delete("/terminals/{id}", Permission::ShellsUse, kill)
        .post("/terminals/{id}/ticket", Permission::ShellsUse, attach)
        .post("/terminals/{id}/title", Permission::ShellsUse, rename)
        .post("/terminals/{id}/timeout", Permission::ShellsUse, timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(nonce: &str, expires: i64) -> Ticket {
        Ticket {
            id: "abcdef012345".into(),
            host: "navi".into(),
            cwd: Some("/work".into()),
            title: None,
            session: None,
            timeout_mins: None,
            cols: 80,
            rows: 24,
            take: true,
            expires,
            nonce: nonce.into(),
            who: "device 1".into(),
            name: "desk".into(),
        }
    }

    #[test]
    fn a_ticket_is_good_once_in_time_and_only_when_signed_here() {
        let terminals = Terminals::new().unwrap();
        let text = terminals.mint(&made("n1", 1_000));
        assert_eq!(terminals.redeem(&text, 500), Some(made("n1", 1_000)));
        // spent
        assert_eq!(terminals.redeem(&text, 600), None);
        // late
        let late = terminals.mint(&made("n2", 1_000));
        assert_eq!(terminals.redeem(&late, 1_001), None);
        // changed after signing
        let good = terminals.mint(&made("n3", 1_000));
        let (payload, tag) = good.split_once('.').unwrap();
        let mut forged = B64.decode(payload).unwrap();
        let at = forged.iter().position(|b| *b == b'n').unwrap();
        forged[at] = b'm';
        assert_eq!(
            terminals.redeem(&format!("{}.{tag}", B64.encode(forged)), 500),
            None
        );
        // another hub's
        let other = Terminals::new().unwrap().mint(&made("n4", 1_000));
        assert_eq!(terminals.redeem(&other, 500), None);
        assert_eq!(terminals.redeem("nonsense", 500), None);
    }

    #[test]
    fn each_browser_of_a_shell_gets_the_socket_dialled_for_it() {
        let terminals = Terminals::new().unwrap();
        let mut waits = ["desk", "phone"].map(|seat| terminals.expect("s1", "navi", seat));
        let meant = |host: &str, seat| terminals.meant("s1", host, seat).map(|w| w.arrive);

        // not that seat, that machine, that shell
        assert!(meant("navi", Some("tablet")).is_none());
        assert!(meant("krupik", Some("desk")).is_none());
        assert!(terminals.meant("s2", "navi", Some("desk")).is_none());

        // the one the machine names, and no other
        drop(meant("navi", Some("phone")).expect("it waits"));
        let given_up = |wait: &mut oneshot::Receiver<WebSocket>| {
            matches!(wait.try_recv(), Err(oneshot::error::TryRecvError::Closed))
        };
        assert!(given_up(&mut waits[1]) && !given_up(&mut waits[0]));
        assert!(meant("navi", Some("phone")).is_none());
        // a machine that names none has one browser on a shell
        assert!(meant("navi", None).is_some());
        assert!(meant("navi", None).is_none());

        let _wait = terminals.expect("s1", "navi", "desk");
        terminals.forget("desk");
        assert!(meant("navi", None).is_none());
    }
}
