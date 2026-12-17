//! The collector's link to the hub: one outbound WebSocket, reconnecting
//! with backoff. Hook events wait in the on-disk queue while it is down;
//! polls are dropped (the next one replaces them).

use std::{path::PathBuf, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use tokio::{
    net::TcpStream,
    sync::{Notify, mpsc},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Message, client::IntoClientRequest, http::header::AUTHORIZATION},
};
use tracing::{info, warn};

use crate::{
    collector::LocalCmd,
    config::HubLink,
    model::HostFeatures,
    protocol::{self, Frame, ToCollector, ToHub, Unknown, VERSION},
    util::expand_env,
    workspace::Place,
};

use super::queue::Queue;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const WELCOME_TIMEOUT: Duration = Duration::from_secs(10);
const PING_EVERY: Duration = Duration::from_secs(30);
/// Three missed pings.
const IDLE: Duration = Duration::from_secs(90);
const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// The name this module's log lines carry: the Windows tray finds what the
/// link said by it (`win::tray`), so it is read from here, never written out.
pub const LOG_TARGET: &str = module_path!();

pub(crate) type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Link {
    pub cfg: HubLink,
    pub host: String,
    pub terminals: Vec<String>,
    /// What this collector does besides reporting.
    pub features: HostFeatures,
    /// Where this machine keeps its workspaces.
    pub place: Place,
    /// The keys of the configuration file this collector does not know.
    pub unknown_keys: Vec<String>,
    /// The lowest protocol number of a hub to work with
    /// (`protocol::MIN_HUB`; the tests name others).
    pub min_hub: u32,
    pub queue: Queue,
    /// Fires when the machine woke from a long sleep: the socket is most
    /// likely dead, so the link starts over at once.
    pub resumed: Arc<Notify>,
}

/// Runs until `rx` closes.
pub async fn run(
    mut link: Link,
    mut rx: mpsc::UnboundedReceiver<ToHub>,
    local: mpsc::Sender<LocalCmd>,
) {
    let mut backoff = Duration::ZERO;
    let mut last_error = None;
    loop {
        let wait = tokio::time::sleep(backoff);
        tokio::pin!(wait);
        loop {
            tokio::select! {
                msg = rx.recv() => match msg {
                    Some(msg) => link.queue.park(&msg),
                    None => return,
                },
                () = &mut wait => break,
                () = link.resumed.notified() => break,
            }
        }
        backoff = (backoff * 2).clamp(Duration::from_secs(1), MAX_BACKOFF);
        let socket = match connect(&link.cfg).await {
            Ok(socket) => socket,
            Err(e) => {
                let message = format!("{e:#}");
                if last_error.as_ref() != Some(&message) {
                    warn!("hub {}: {message}", link.cfg.url);
                    last_error = Some(message);
                }
                continue;
            }
        };
        let mut welcomed = false;
        let end = session(socket, &mut link, &mut rx, &local, &mut welcomed).await;
        // NOTE: a hub that refuses this collector is asked again ever more slowly, not every second
        if welcomed {
            last_error = None;
            backoff = Duration::from_secs(1);
        }
        match end {
            Ok(()) => info!("hub closed the link"),
            Err(e) => {
                let message = format!("{e:#}");
                if last_error.as_ref() != Some(&message) {
                    warn!("hub link: {message}");
                    last_error = Some(message);
                }
            }
        }
        if local.send(LocalCmd::LinkDown).await.is_err() {
            return;
        }
    }
}

async fn connect(cfg: &HubLink) -> Result<Socket> {
    dial(cfg, "").await
}

/// Opens a socket to the hub at `hub.url` with `below` appended, with
/// this machine's token: the link itself, and one per terminal
/// (`/terminal/<id>`).
pub(crate) async fn dial(cfg: &HubLink, below: &str) -> Result<Socket> {
    if cfg.url.is_empty() {
        bail!("hub.url is not set");
    }
    let path = cfg
        .token_file
        .as_ref()
        .context("hub.token_file is not set")?;
    let path = PathBuf::from(expand_env(&path.to_string_lossy()));
    let token =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let token = token.trim();
    if token.is_empty() {
        bail!("{} is empty", path.display());
    }
    let mut request = format!("{}{below}", cfg.url).into_client_request()?;
    request
        .headers_mut()
        .insert(AUTHORIZATION, format!("Bearer {token}").parse()?);
    let (socket, _) = tokio::time::timeout(CONNECT_TIMEOUT, connect_async(request))
        .await
        .context("connecting timed out")?
        .context("connecting")?;
    Ok(socket)
}

/// One connected stretch: hello, replay, then relay until something breaks.
async fn session(
    mut ws: Socket,
    link: &mut Link,
    rx: &mut mpsc::UnboundedReceiver<ToHub>,
    local: &mpsc::Sender<LocalCmd>,
    welcomed: &mut bool,
) -> Result<()> {
    let hello = ToHub::Hello {
        v: VERSION,
        host: link.host.clone(),
        terminals: link.terminals.clone(),
        features: link.features,
        place: link.place.clone(),
        unknown_keys: link.unknown_keys.clone(),
    };
    ws.send(Message::Text(serde_json::to_string(&hello)?.into()))
        .await?;
    let first = tokio::time::timeout(WELCOME_TIMEOUT, ws.next())
        .await
        .context("no welcome")?
        .context("closed before the welcome")??;
    if let Some(reason) = refusal(&first) {
        bail!("refused: {reason}");
    }
    let theirs = match parse(&first)? {
        Some(Frame::Known(welcome @ ToCollector::Welcome { v, .. })) => {
            if let Some(reason) = protocol::hub_refused(link.min_hub, v) {
                bail!("{reason}");
            }
            *welcomed = true;
            info!("connected to the hub at {}", link.cfg.url);
            if v != VERSION {
                info!("the hub is of protocol {v}, this collector of {VERSION}");
            }
            local.send(LocalCmd::FromHub(Box::new(welcome))).await?;
            v
        }
        // NOTE: a welcome this collector cannot read still names its number
        Some(Frame::Unknown(Unknown { kind, echo, why })) if kind == "welcome" => bail!(
            "the hub speaks protocol {}, and this collector ({VERSION}) cannot read its \
            welcome ({why}): update ccdash on the older of the two",
            echo.get("v")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or_default()
        ),
        Some(_) => bail!("the hub did not start with a welcome"),
        None => bail!("the hub answered the hello with {first:?}"),
    };
    let parked = link.queue.take();
    for (i, line) in parked.iter().enumerate() {
        if let Err(e) = ws.send(Message::Text(line.clone().into())).await {
            link.queue.restore(&parked[i..]);
            return Err(e).context("replaying the outbox");
        }
    }
    if !parked.is_empty() {
        info!("replayed {} queued events", parked.len());
    }
    local.send(LocalCmd::LinkUp).await?;
    let resumed = link.resumed.clone();
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    loop {
        tokio::select! {
            msg = rx.recv() => {
                let Some(msg) = msg else { return Ok(()) };
                let text = match serde_json::to_string(&msg) {
                    Ok(text) => text,
                    Err(e) => {
                        warn!("unserializable message for the hub: {e}");
                        continue;
                    }
                };
                if let Err(e) = ws.send(Message::Text(text.into())).await {
                    link.queue.park(&msg);
                    return Err(e.into());
                }
            }
            frame = tokio::time::timeout(IDLE, ws.next()) => {
                let frame = frame.context("no frame from the hub for 90 s")?
                    .context("the hub closed the link")??;
                match parse(&frame)? {
                    Some(Frame::Known(msg)) => {
                        local.send(LocalCmd::FromHub(Box::new(msg))).await?;
                    }
                    Some(Frame::Unknown(unknown)) => {
                        let (up, down) = skipped(theirs, unknown);
                        if let Some(msg) = down {
                            local.send(LocalCmd::FromHub(Box::new(msg))).await?;
                        }
                        ws.send(Message::Text(serde_json::to_string(&up)?.into())).await?;
                    }
                    None => {}
                }
            }
            _ = ping.tick() => ws.send(Message::Ping(Vec::new().into())).await?,
            () = resumed.notified() => bail!("the machine woke from sleep: connecting again"),
        }
    }
}

/// Why the hub turned the link down: it answers a hello in plain text.
fn refusal(msg: &Message) -> Option<&str> {
    match msg {
        Message::Text(text) if serde_json::from_str::<serde_json::Value>(text).is_err() => {
            Some(text.as_str())
        }
        _ => None,
    }
}

/// A frame's message, understood or not; none for a ping or a pong.
///
/// # Errors
///
/// The hub closed the link.
fn parse(msg: &Message) -> Result<Option<Frame<ToCollector>>> {
    match msg {
        Message::Text(text) => Ok(Some(protocol::decode(text))),
        Message::Binary(bytes) => Ok(Some(protocol::decode(&String::from_utf8_lossy(bytes)))),
        Message::Close(frame) => bail!("closed: {frame:?}"),
        _ => Ok(None),
    }
}

/// Logs a message of the hub (of protocol `theirs`) that this collector
/// does not understand, once per type and complaint, and gives what is
/// said of it: to the hub, so whoever asked hears why nothing happens;
/// and to this collector when it is the answer to one of its own calls,
/// which then fails instead of waiting.
fn skipped(theirs: u32, unknown: Unknown) -> (ToHub, Option<ToCollector>) {
    let Unknown { kind, echo, why } = unknown;
    if protocol::first_time(&format!("from the hub: {kind}: {why}")) {
        warn!(
            "the hub (protocol {theirs}) sent a `{kind}` message this collector \
            (protocol {VERSION}) does not understand: it is left out, and so is every one \
            like it: {why}"
        );
    }
    let answer = echo
        .get("id")
        .and_then(serde_json::Value::as_u64)
        .filter(|_| kind == "result")
        .map(|id| ToCollector::Result {
            id,
            result: Err(format!(
                "the hub (protocol {theirs}) answered in a way this version of ccdash \
                (protocol {VERSION}) does not understand: update ccdash on this machine"
            )),
        });
    (ToHub::Unsupported { kind, echo }, answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_read_as_text_and_messages_are_not() {
        let refused = Message::Text("the hub speaks protocol 12, not 11".into());
        assert_eq!(
            refusal(&refused),
            Some("the hub speaks protocol 12, not 11")
        );
        let welcome = Message::Text(r#"{"type":"welcome"}"#.into());
        assert_eq!(refusal(&welcome), None);
        assert_eq!(refusal(&Message::Ping(Vec::new().into())), None);
    }
}
