//! The `/collect` WebSocket: one link per collector, opened with that
//! machine's bearer token. Frames are JSON `ToHub` / `ToCollector`
//! messages (see `crate::protocol`).

use std::{
    collections::BTreeMap,
    net::{IpAddr, SocketAddr},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use axum::{
    extract::{
        ConnectInfo, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tracing::{debug, warn};

use crate::{
    hub::core::{Cmd, Hub, Input},
    model::HostFeatures,
    protocol::{self, Frame, MIN_COLLECTOR, ToCollector, ToHub, Unknown, VERSION},
    util::{constant_time_eq, expand_env},
    workspace::Place,
};

const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// A link with no frame for this long is dropped (collectors ping every 30 s).
const IDLE: Duration = Duration::from_secs(90);
/// The hub pings every link this often and keeps the round trip.
const PING_EVERY: Duration = Duration::from_secs(30);

/// Collector tokens by host name, read at every connection so a rotated
/// token needs no restart.
#[derive(Clone, Default)]
pub struct Tokens {
    files: BTreeMap<String, PathBuf>,
}

impl Tokens {
    pub fn new(files: BTreeMap<String, PathBuf>) -> Self {
        Self { files }
    }

    /// The host whose token `given` is.
    pub(crate) fn host_of(&self, given: &str) -> Option<String> {
        let mut hit = None;
        for (host, path) in &self.files {
            let path = PathBuf::from(expand_env(&path.to_string_lossy()));
            let token = match std::fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => {
                    debug!("collector token {}: {e}", path.display());
                    continue;
                }
            };
            let token = token.trim();
            if !token.is_empty() && constant_time_eq(token.as_bytes(), given.as_bytes()) {
                hit = Some(host.clone());
            }
        }
        hit
    }
}

pub async fn collect(
    State((hub, tokens, changed)): State<(Hub, Tokens, watch::Receiver<u64>)>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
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
    let addr = super::http::client_ip(&headers, peer);
    ws.on_upgrade(move |socket| async move {
        if let Err(e) = link(
            socket,
            host.clone(),
            Some(addr),
            hub,
            changed,
            MIN_COLLECTOR,
        )
        .await
        {
            debug!("collector {host}: {e:#}");
        }
    })
}

/// One collector's link, from its hello until it ends. `min` is the
/// lowest protocol number served ([`MIN_COLLECTOR`]; the tests name
/// others). A collector turned away at the hello is told why in plain
/// text, and the hub keeps the refusal with the machine.
pub async fn link(
    socket: WebSocket,
    host: String,
    addr: Option<IpAddr>,
    hub: Hub,
    mut changed: watch::Receiver<u64>,
    min: u32,
) -> Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let conn = NEXT.fetch_add(1, Ordering::Relaxed);
    let (mut sink, mut stream) = socket.split();
    let hello = tokio::time::timeout(HELLO_TIMEOUT, stream.next())
        .await
        .context("no hello")?
        .context("closed before hello")??;
    let (protocol, terminals, features, place, unknown_keys, refused) = match parse(&hello)? {
        Some(Frame::Known(ToHub::Hello {
            v,
            host: claimed,
            terminals,
            features,
            place,
            unknown_keys,
        })) => {
            let refused = protocol::collector_refused(VERSION, min, v).or_else(|| {
                (claimed != host).then(|| {
                    format!(
                        "this token is {host}'s, but the machine calls itself {claimed}: \
                        make the collector's `host` and the hub's `collectors` key agree"
                    )
                })
            });
            (v, terminals, features, place, unknown_keys, refused)
        }
        // NOTE: a hello this hub cannot read still names its number
        Some(Frame::Unknown(Unknown { kind, echo, why })) if kind == "hello" => {
            let v = echo.get("v").and_then(Value::as_u64).unwrap_or_default() as u32;
            let reason = format!(
                "the hub speaks protocol {VERSION} and cannot read the hello of protocol {v} \
                ({why}): update ccdash on the older of the two"
            );
            (
                v,
                Vec::new(),
                HostFeatures::default(),
                Place::default(),
                Vec::new(),
                Some(reason),
            )
        }
        _ => bail!("first message was not a hello"),
    };
    if let Some(reason) = refused {
        // NOTE: it asks again every half minute: one line for a refusal, not one a try
        if protocol::first_time(&format!("refused {host}: {reason}")) {
            warn!("collector {host}: refused: {reason}");
        } else {
            debug!("collector {host}: refused again: {reason}");
        }
        hub.send(Cmd::CollectorRefused {
            host: host.clone(),
            protocol,
            reason: reason.clone(),
        })
        .await?;
        let _ = sink.send(Message::Text(reason.clone().into())).await;
        bail!("{reason}");
    }
    let (tx, mut rx) = mpsc::channel(256);
    hub.send(Cmd::CollectorOpen {
        host: host.clone(),
        conn,
        protocol,
        unknown_keys,
        terminals,
        features,
        place,
        addr,
        tx,
    })
    .await?;
    changed.mark_unchanged();
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    let mut pinged: Option<Instant> = None;
    let result = async {
        loop {
            tokio::select! {
                gone = changed.changed() => {
                    gone?;
                    let seq = *changed.borrow_and_update();
                    let text = serde_json::to_string(&ToCollector::SyncChanged { seq })?;
                    sink.send(Message::Text(text.into())).await?;
                }
                _ = ping.tick() => {
                    pinged = Some(Instant::now());
                    sink.send(Message::Ping(Vec::new().into())).await?;
                }
                msg = tokio::time::timeout(IDLE, stream.next()) => {
                    let Some(msg) = msg.context("idle")? else { return Ok(()) };
                    let msg = msg?;
                    if matches!(msg, Message::Pong(_))
                        && let Some(at) = pinged.take()
                    {
                        hub.send(Cmd::CollectorRtt {
                            host: host.clone(),
                            conn,
                            ms: at.elapsed().as_millis() as u64,
                        })
                        .await?;
                        continue;
                    }
                    match parse(&msg)? {
                        Some(Frame::Known(msg)) => {
                            if let Some(cmd) = command(&host, msg) {
                                hub.send(cmd).await?;
                            }
                        }
                        Some(Frame::Unknown(unknown)) => {
                            if let Some(answer) = skipped(&host, protocol, &unknown) {
                                let text = serde_json::to_string(&answer)?;
                                sink.send(Message::Text(text.into())).await?;
                            }
                        }
                        None => {}
                    }
                }
                out = rx.recv() => {
                    let Some(out) = out else { return Ok(()) };
                    match serde_json::to_string(&out) {
                        Ok(text) => sink.send(Message::Text(text.into())).await?,
                        Err(e) => warn!("collector {host}: unserializable message: {e}"),
                    }
                }
            }
        }
    }
    .await;
    hub.send(Cmd::CollectorClosed { host, conn }).await?;
    result
}

/// A frame's message, understood or not; none for a ping or a pong.
///
/// # Errors
///
/// The collector closed the link.
fn parse(msg: &Message) -> Result<Option<Frame<ToHub>>> {
    match msg {
        Message::Text(text) => Ok(Some(protocol::decode(text))),
        Message::Binary(bytes) => Ok(Some(protocol::decode(&String::from_utf8_lossy(bytes)))),
        Message::Close(_) => bail!("closed"),
        _ => Ok(None),
    }
}

/// Logs a message of `host`'s collector (of protocol `theirs`) that this
/// hub does not understand, once per type and complaint, and gives what
/// the collector is told: a `Call` waits for its answer, anything else is
/// left out.
fn skipped(host: &str, theirs: u32, unknown: &Unknown) -> Option<ToCollector> {
    let Unknown { kind, echo, why } = unknown;
    if protocol::first_time(&format!("from {host}: {kind}: {why}")) {
        warn!(
            "collector {host} (protocol {theirs}): a `{kind}` message this hub \
            (protocol {VERSION}) does not understand is left out, and so is every one like \
            it: {why}"
        );
    }
    let id = echo
        .get("id")
        .and_then(serde_json::Value::as_u64)
        .filter(|_| kind == "call")?;
    Some(ToCollector::Result {
        id,
        result: Err(protocol::not_supported("the hub", VERSION, theirs)),
    })
}

/// The hub command for a collector message; None for a stray hello.
fn command(host: &str, msg: ToHub) -> Option<Cmd> {
    let host = host.to_owned();
    Some(match msg {
        ToHub::Hello { .. } => {
            warn!("collector {host}: repeated hello");
            return None;
        }
        ToHub::Envelope { envelope } => Cmd::Input(host, Input::Envelope(envelope)),
        ToHub::Agents { list, at, dead } => Cmd::Input(host, Input::Agents(list, at, dead)),
        ToHub::Niri { event } => Cmd::Input(host, Input::Niri(event)),
        ToHub::Procs { polls, at } => Cmd::Input(host, Input::Procs(polls, at)),
        ToHub::Usage { limits, at } => Cmd::Input(host, Input::Usage(limits, at)),
        ToHub::Telemetry { records } => Cmd::Input(host, Input::Telemetry(records)),
        ToHub::ChannelOpen { pid } => Cmd::ChannelOpen { host, pid },
        ToHub::ChannelClosed { pid } => Cmd::ChannelClosed { host, pid },
        ToHub::Ask { id, envelope } => Cmd::Ask {
            host,
            id,
            envelope: Box::new(envelope),
        },
        ToHub::AskGone { id } => Cmd::AskGone { host, id },
        ToHub::Call { id, call } => Cmd::Call { host, id, call },
        ToHub::Queued { call, at } => Cmd::Queued { host, call, at },
        ToHub::Injected { session } => Cmd::Injected { host, session },
        ToHub::Launched {
            launch,
            session,
            error,
        } => Cmd::Launched {
            host,
            launch,
            session,
            error,
        },
        ToHub::Settled { launch, behind } => Cmd::Settled {
            host,
            launch,
            behind,
        },
        ToHub::Stopped { session, error } => Cmd::Stopped {
            host,
            session,
            error,
        },
        ToHub::Interrupted { session, at } => Cmd::Interrupted { host, session, at },
        ToHub::Edited {
            id,
            key,
            text,
            error,
        } => Cmd::Edited {
            host,
            id,
            key,
            text,
            error,
        },
        ToHub::Dirs { dirs } => Cmd::Dirs { host, dirs },
        ToHub::Worktrees { worktrees } => Cmd::Worktrees { host, worktrees },
        ToHub::PathAnswer { id, listed, error } => Cmd::PathAnswer {
            host,
            id,
            listed,
            error,
        },
        ToHub::DirectoryAnswer {
            id,
            facts,
            done,
            error,
        } => Cmd::DirectoryAnswer {
            host,
            id,
            facts,
            done,
            error,
        },
        ToHub::ProjectAnswer {
            id,
            facts,
            done,
            error,
        } => Cmd::ProjectAnswer {
            host,
            id,
            facts,
            done,
            error,
        },
        ToHub::WorktreeAnswer {
            id,
            changes,
            done,
            error,
        } => Cmd::WorktreeAnswer {
            host,
            id,
            changes,
            done,
            error,
        },
        ToHub::Terminals { shells } => Cmd::Terminals { host, shells },
        ToHub::TerminalAnswer { ask, error } => Cmd::TerminalAnswer { host, ask, error },
        ToHub::Skills { skills } => Cmd::Skills { host, skills },
        ToHub::Models { models } => Cmd::Models { host, models },
        ToHub::HarnessFound(found) => Cmd::HarnessFound {
            host,
            walk: found.walk,
            part: found.part,
            last: found.last,
            items: found.items,
        },
        ToHub::HarnessNeed { id, version } => Cmd::HarnessNeed { host, id, version },
        ToHub::HarnessOn { entries } => Cmd::HarnessOn { host, entries },
        ToHub::HarnessChanged(body) => Cmd::HarnessChangedOn { host, body },
        ToHub::Palette { palette } => Cmd::Palette { host, palette },
        ToHub::Sync { status } => Cmd::SyncStatus { host, status },
        ToHub::SyncResolved { id, error, copy } => Cmd::SyncResolved {
            host,
            id,
            error,
            copy,
        },
        ToHub::WorkspaceUnits { units } => Cmd::WorkspaceSeen { host, units },
        ToHub::Workspace {
            status,
            units,
            full,
        } => Cmd::WorkspaceReport {
            host,
            status,
            units,
            full,
        },
        ToHub::WorkspaceResolved { id, error } => Cmd::WorkspaceResolved { host, id, error },
        ToHub::WorkspaceHeldDone { unit, error, .. } => {
            Cmd::WorkspaceHeldDone { host, unit, error }
        }
        ToHub::WorkspaceConfig { config } => Cmd::WorkspaceStarting { host, config },
        ToHub::Machine { report } => Cmd::Machine { host, report },
        ToHub::PowerDone { id, error } => Cmd::PowerDone { host, id, error },
        ToHub::Transcribed { id, text, error } => Cmd::Transcribed {
            host,
            id,
            text,
            error,
        },
        ToHub::Unsupported { kind, echo } => Cmd::Unsupported { host, kind, echo },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_name_their_host() {
        let dir = std::env::temp_dir().join(format!("ccdash-tokens-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a"), "tok-a\n").unwrap();
        std::fs::write(dir.join("b"), "tok-b").unwrap();
        let tokens = Tokens::new(BTreeMap::from([
            ("alpha".to_owned(), dir.join("a")),
            ("beta".to_owned(), dir.join("b")),
            ("gone".to_owned(), dir.join("missing")),
        ]));
        assert_eq!(tokens.host_of("tok-a").as_deref(), Some("alpha"));
        assert_eq!(tokens.host_of("tok-b").as_deref(), Some("beta"));
        assert_eq!(tokens.host_of("tok-c"), None);
        assert_eq!(tokens.host_of(""), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
