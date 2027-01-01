//! The collector's end of a terminal: one attachment of a browser to a
//! shell. It brings the shell up in tmux, dials the hub for this
//! attachment alone, says `Ready`, replays a kept shell's screen, and then
//! carries keys one way and the shell's bytes the other until either side
//! goes. A browser that goes leaves the shell running; a shell that goes
//! says why before the socket closes.

use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;
use tracing::debug;

use super::{
    Control, Ended, clamp,
    tmux::{Event, Tmux},
};
use crate::{collector::link, config::HubLink, paths};

/// Bytes of the shell's output put into one frame at most.
const FRAME: usize = 64 * 1024;

/// How an attachment starts.
#[derive(Debug, Clone)]
pub enum Opening {
    /// A new shell in `cwd`.
    New {
        cwd: String,
        title: Option<String>,
        session: Option<String>,
    },
    /// A shell tmux keeps.
    Kept,
}

fn frame(control: &Control) -> Message {
    Message::Text(
        serde_json::to_string(control)
            .expect("control frames serialize")
            .into(),
    )
}

/// The directory a new shell starts in: `cwd` when it is one, else home.
fn start_dir(cwd: &str) -> String {
    if std::path::Path::new(cwd).is_dir() {
        return cwd.to_owned();
    }
    paths::home()
        .map(|home| home.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/".to_owned())
}

/// Runs one attachment to its end. `attached` is called once the shell is
/// up and the hub reached: the list of shells changed. `gone` is asked why
/// a shell that is there no more ended.
///
/// # Errors
///
/// Before the socket to the hub is up, with why the shell could not be
/// brought to the browser: the caller tells the hub. After that an error
/// has been said on the socket, where the browser hears it.
pub async fn run(
    tmux: &Tmux,
    hub: &HubLink,
    id: &str,
    opening: Opening,
    size: (u16, u16),
    attached: impl FnOnce(),
    gone: impl FnOnce() -> Ended,
) -> Result<()> {
    let (cols, rows) = clamp(size.0, size.1);
    let existed = tmux.has(id).await;
    let cwd = match &opening {
        Opening::New { cwd, .. } => start_dir(cwd),
        Opening::Kept if !existed => bail!("that shell has ended"),
        Opening::Kept => "/".to_owned(),
    };
    let mut client = tmux.open(id, &cwd, cols, rows).await?;
    if !existed
        && let Opening::New { title, session, .. } = &opening
        && let Err(e) = tmux.label(id, title.as_deref(), session.as_deref()).await
    {
        debug!("terminal {id}: not labelled: {e:#}");
    }
    let mut socket = link::dial(hub, &format!("/terminal/{id}"))
        .await
        .context("reaching the hub")?;
    attached();

    let served = async {
        socket
            .send(frame(&Control::Ready {
                id: id.to_owned(),
                cols,
                rows,
                fresh: !existed,
            }))
            .await?;
        if existed {
            client.resize(cols, rows).await?;
            socket
                .send(Message::Binary(client.replay().await?.into()))
                .await?;
        } else {
            client.forward();
        }
        let mut events = client.events();
        loop {
            tokio::select! {
                incoming = socket.next() => match incoming {
                    Some(Ok(Message::Binary(keys))) => client.keys(&keys).await?,
                    Some(Ok(Message::Text(text))) => match serde_json::from_str::<Control>(&text) {
                        Ok(Control::Resize { cols, rows }) => {
                            let (cols, rows) = clamp(cols, rows);
                            client.resize(cols, rows).await?;
                        }
                        Ok(Control::Ping) => socket.send(frame(&Control::Pong)).await?,
                        // NOTE: one this build does not know
                        Ok(_) | Err(_) => {}
                    },
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return Ok(None),
                    Some(Ok(_)) => {}
                },
                event = events.recv() => match event {
                    Some(Event::Output(mut bytes)) => {
                        // NOTE: a program that prints fast comes in many small pieces
                        while bytes.len() < FRAME {
                            match events.try_recv() {
                                Ok(Event::Output(more)) => bytes.extend(more),
                                Ok(Event::Exit) => {
                                    socket.send(Message::Binary(bytes.into())).await?;
                                    return Ok(Some(()));
                                }
                                Err(_) => break,
                            }
                        }
                        // NOTE: awaited before tmux is read again: a slow browser slows the shell's reader
                        socket.send(Message::Binary(bytes.into())).await?;
                    }
                    Some(Event::Exit) | None => return Ok(Some(())),
                },
            }
        }
    }
    .await;

    let closed = match served {
        // the browser left: the shell stays
        Ok(None) => None,
        Ok(Some(())) => Some(Control::Closed {
            reason: if tmux.has(id).await {
                Ended::Replaced
            } else {
                gone()
            },
            error: None,
        }),
        Err(e) => {
            let e: anyhow::Error = e;
            debug!("terminal {id}: {e:#}");
            Some(Control::Closed {
                reason: Ended::Error,
                error: Some(format!("{e:#}")),
            })
        }
    };
    if let Some(closed) = closed {
        let _ = socket.send(frame(&closed)).await;
    }
    let _ = socket.close(None).await;
    Ok(())
}
