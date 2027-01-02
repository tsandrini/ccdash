//! The collector's end of a terminal: one attachment of a browser to a
//! shell. It brings the shell up in tmux, dials the hub for this
//! attachment alone, says `Ready`, replays a kept shell's screen, and then
//! carries keys one way and the shell's bytes the other until either side
//! goes. A browser that goes leaves the shell running; a shell that goes
//! says why before the socket closes. Several attachments may be on one
//! shell: who of them sizes it is kept in [`super::viewers`], and each
//! browser is told when that, or the shell's size, changes.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;
use tracing::debug;

use super::{
    Control, Ended, Seat, clamp,
    machine::Machine,
    tmux::{Client, Event},
    viewers::Place,
};
use crate::{
    collector::link::{self, Socket},
    paths,
};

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
        /// Its own idle timeout; none is as the shared setting says.
        timeout_mins: Option<u32>,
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

/// What the hub asked for.
#[derive(Debug, Clone)]
pub struct Asked {
    pub opening: Opening,
    /// The browser's screen: columns, rows.
    pub size: (u16, u16),
    /// The shell is used there from the start.
    pub take: bool,
    pub seat: Seat,
}

/// Where the machine dials the hub for the browser on `seat`.
fn meeting(id: &str, seat: &Seat) -> String {
    if seat.key.is_empty() {
        // NOTE: a hub below protocol 45, which knows one browser a shell
        format!("/terminal/{id}")
    } else {
        format!("/terminal/{id}?seat={}", seat.key)
    }
}

/// Runs one attachment to its end.
///
/// # Errors
///
/// Before the socket to the hub is up, with why the shell could not be
/// brought to the browser: the caller tells the hub. After that an error
/// has been said on the socket, where the browser hears it.
pub async fn run(machine: &Arc<Machine>, id: &str, asked: Asked) -> Result<()> {
    let Asked {
        opening,
        size,
        take,
        seat,
    } = asked;
    let tmux = &machine.tmux;
    let (cols, rows) = clamp(size.0, size.1);
    let existed = tmux.has(id).await;
    let cwd = match &opening {
        Opening::New { cwd, .. } => start_dir(cwd),
        Opening::Kept if !existed => bail!("that shell has ended"),
        Opening::Kept => "/".to_owned(),
    };
    let mut client = tmux.open(id, &cwd, cols, rows).await?;
    if !existed
        && let Opening::New {
            title,
            session,
            timeout_mins,
            ..
        } = &opening
    {
        let labelled = tmux.label(id, title.as_deref(), session.as_deref()).await;
        let timed = match timeout_mins {
            Some(_) => tmux.set_timeout(id, *timeout_mins).await,
            None => Ok(()),
        };
        if let Err(e) = labelled.and(timed) {
            debug!("terminal {id}: not labelled: {e:#}");
        }
    }
    let mut socket = link::dial(&machine.hub, &meeting(id, &seat))
        .await
        .context("reaching the hub")?;
    let mut place = machine.viewers.join(id, &seat.name, take);
    if take {
        machine.used(id);
    }
    machine.changed();

    let served = serve(machine, id, &mut client, &mut socket, &mut place, {
        Screen {
            browser: (cols, rows),
            fresh: !existed,
        }
    })
    .await;
    let closed = match served {
        // the browser left: the shell stays
        Ok(Gone::Browser) => None,
        // NOTE: nothing said: the browser comes back by itself
        Ok(Gone::Shell) if tmux.has(id).await => None,
        Ok(Gone::Shell) => Some(Control::Closed {
            reason: place.ending().unwrap_or(Ended::Exit),
            error: None,
        }),
        Err(e) => {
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

/// Which side of an attachment went.
enum Gone {
    Browser,
    /// The shell, or only this client of it.
    Shell,
}

/// The browser's screen as it asked for the shell.
struct Screen {
    browser: (u16, u16),
    /// The shell was started for it just now.
    fresh: bool,
}

/// Draws the shell, then carries bytes both ways until a side goes.
async fn serve(
    machine: &Machine,
    id: &str,
    client: &mut Client,
    socket: &mut Socket,
    place: &mut Place,
    screen: Screen,
) -> Result<Gone> {
    let Screen { mut browser, fresh } = screen;
    let mut yours = place.sizes();
    if yours && !fresh {
        client.resize(browser.0, browser.1).await?;
    }
    // NOTE: asked of tmux, which may be given another size meanwhile; the next is told as it comes
    let mut shell = client.size().await?;
    socket
        .send(frame(&Control::Ready {
            id: id.to_owned(),
            cols: shell.0,
            rows: shell.1,
            fresh,
            yours,
        }))
        .await?;
    if fresh {
        client.forward();
    } else {
        socket
            .send(Message::Binary(client.replay().await?.into()))
            .await?;
    }

    let mut events = client.events();
    // NOTE: read while output was gathered, and not yet dealt with
    let mut next: Option<Event> = None;
    loop {
        let event = match next.take() {
            Some(event) => Some(event),
            None => tokio::select! {
                incoming = socket.next() => {
                    match incoming {
                        Some(Ok(Message::Binary(keys))) => {
                            machine.used(id);
                            client.keys(&keys).await?;
                        }
                        Some(Ok(Message::Text(text))) => match serde_json::from_str(&text) {
                            Ok(Control::Resize { cols, rows }) => {
                                browser = clamp(cols, rows);
                                if place.sizes() {
                                    client.resize(browser.0, browser.1).await?;
                                }
                            }
                            Ok(Control::Take { cols, rows }) => {
                                browser = clamp(cols, rows);
                                machine.used(id);
                                place.take();
                                client.resize(browser.0, browser.1).await?;
                            }
                            Ok(Control::Ping) => socket.send(frame(&Control::Pong)).await?,
                            // NOTE: one this build does not know
                            Ok(_) | Err(_) => {}
                        },
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => {
                            return Ok(Gone::Browser);
                        }
                        Some(Ok(_)) => {}
                    }
                    continue;
                },
                () = place.changed() => {
                    let viewers = place.viewers();
                    socket.send(frame(&Control::Viewers { viewers })).await?;
                    if place.sizes() != yours {
                        yours = place.sizes();
                        let (cols, rows) = shell;
                        socket.send(frame(&Control::Size { cols, rows, yours })).await?;
                    }
                    continue;
                },
                event = events.recv() => event,
            },
        };
        match event {
            Some(Event::Output(mut bytes)) => {
                // NOTE: a program that prints fast comes in many small pieces
                while bytes.len() < FRAME {
                    match events.try_recv() {
                        Ok(Event::Output(more)) => bytes.extend(more),
                        Ok(other) => {
                            next = Some(other);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                // NOTE: awaited before tmux is read again: a slow browser slows its own reader
                socket.send(Message::Binary(bytes.into())).await?;
            }
            Some(Event::Size(cols, rows)) => {
                shell = (cols, rows);
                yours = place.sizes();
                socket
                    .send(frame(&Control::Size { cols, rows, yours }))
                    .await?;
            }
            Some(Event::Exit) | None => return Ok(Gone::Shell),
        }
    }
}

#[cfg(test)]
mod tests;
