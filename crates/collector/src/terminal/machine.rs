//! A machine's shells as its collector serves them: what the hub asks
//! (start one, attach one, end or name one) carried out on the tmux server,
//! and the list of shells reported whenever it changed.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::sync::mpsc;
use tracing::{info, warn};

use super::{
    Shell, TerminalAsk,
    relay::{self, Opening},
    tmux::Tmux,
    valid_id,
};
use crate::{
    config::{CollectorConfig, HubLink},
    protocol::ToHub,
};

/// The oldest tmux that has everything used here.
const OLDEST: (u32, u32) = (3, 2);
/// How often the list of shells is looked at for a change nobody announced
/// (a shell that exited on its own, a program that changed directory).
const LOOK_EVERY: Duration = Duration::from_secs(30);
/// How long a new shell takes to be more than tmux starting it: the list
/// is looked at again then, for what really runs in it.
const SETTLE: Duration = Duration::from_secs(2);

pub struct Machine {
    tmux: Tmux,
    hub: HubLink,
    to_hub: mpsc::UnboundedSender<ToHub>,
    /// The list last reported; none forces the next report.
    reported: Mutex<Option<Vec<Shell>>>,
}

/// `3.5a` → `(3, 5)`; none for what is no version.
fn version(text: &str) -> Option<(u32, u32)> {
    let digits = |s: &str| {
        s.chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
    };
    let text = text.trim_start_matches(|c: char| !c.is_ascii_digit());
    let (major, rest) = text.split_once('.')?;
    Some((major.parse().ok()?, digits(rest).parse().ok()?))
}

impl Machine {
    /// The machine's shells, when `[shells] enable` is on and a tmux new
    /// enough is there; none otherwise, with the reason logged.
    pub async fn start(
        cfg: &CollectorConfig,
        to_hub: mpsc::UnboundedSender<ToHub>,
    ) -> Option<Arc<Self>> {
        if !cfg.shells.enable {
            return None;
        }
        if cfg.hub.token_file.is_none() {
            warn!("terminal: hub.token_file is not set: no shells");
            return None;
        }
        let tmux = Tmux {
            program: cfg.shells.tmux.clone(),
            socket: cfg.shells.socket.clone(),
            shell: (!cfg.shells.shell.is_empty()).then(|| cfg.shells.shell.clone()),
            scope: cfg.shells.scope,
        };
        match tmux.version().await.as_deref().map(|v| (v, version(v))) {
            Some((v, Some(found))) if found >= OLDEST => info!("terminal: shells kept by tmux {v}"),
            Some((v, _)) => {
                warn!(
                    "terminal: tmux {v} is older than {}.{}: no shells",
                    OLDEST.0, OLDEST.1
                );
                return None;
            }
            None => {
                warn!("terminal: `{}` cannot be run: no shells", cfg.shells.tmux);
                return None;
            }
        }
        let machine = Arc::new(Self {
            tmux,
            hub: cfg.hub.clone(),
            to_hub,
            reported: Mutex::new(None),
        });
        let looking = machine.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(LOOK_EVERY);
            loop {
                tick.tick().await;
                looking.look().await;
            }
        });
        Some(machine)
    }

    /// Reports the shells when they differ from the last report.
    async fn look(&self) {
        let shells = self.tmux.list().await;
        let mut reported = self.reported.lock().expect("reported");
        if reported.as_ref() != Some(&shells) {
            *reported = Some(shells.clone());
            let _ = self.to_hub.send(ToHub::Terminals { shells });
        }
    }

    /// Reports the shells now, whatever was reported before: the hub just
    /// linked and knows nothing.
    pub fn report(self: &Arc<Self>) {
        *self.reported.lock().expect("reported") = None;
        let machine = self.clone();
        tokio::spawn(async move { machine.look().await });
    }

    fn answer(&self, ask: &str, error: Option<String>) {
        let _ = self.to_hub.send(ToHub::TerminalAnswer {
            ask: ask.to_owned(),
            error,
        });
    }

    /// Carries out what the hub asks for the shell `id`.
    pub fn ask(self: &Arc<Self>, ask: String, id: String, what: TerminalAsk) {
        if !valid_id(&id) {
            self.answer(&ask, Some("that is no shell's id".into()));
            return;
        }
        let machine = self.clone();
        tokio::spawn(async move {
            // NOTE: tmux's own words for a shell that is gone name its socket, not the shell
            let ended = matches!(what, TerminalAsk::Kill | TerminalAsk::Rename { .. })
                && !machine.tmux.has(&id).await;
            if ended {
                machine.answer(&ask, Some("that shell has ended".into()));
                machine.look().await;
                return;
            }
            let (opening, cols, rows) = match what {
                TerminalAsk::Kill => {
                    let done = machine.tmux.kill(&id).await;
                    if done.is_ok() {
                        info!("terminal {id}: ended from the panel");
                    }
                    machine.answer(&ask, done.err().map(|e| format!("{e:#}")));
                    machine.look().await;
                    return;
                }
                TerminalAsk::Rename { title } => {
                    let done = machine.tmux.label(&id, Some(&title), None).await;
                    machine.answer(&ask, done.err().map(|e| format!("{e:#}")));
                    machine.look().await;
                    return;
                }
                TerminalAsk::Open {
                    cwd,
                    cols,
                    rows,
                    title,
                    session,
                } => {
                    info!("terminal {id}: a shell in {cwd}, for the panel");
                    (
                        Opening::New {
                            cwd,
                            title,
                            session,
                        },
                        cols,
                        rows,
                    )
                }
                TerminalAsk::Attach { cols, rows } => (Opening::Kept, cols, rows),
            };
            // NOTE: the list follows once the browser is on it, and again when it is off
            let attached = {
                let machine = machine.clone();
                move || {
                    tokio::spawn(async move {
                        machine.look().await;
                        tokio::time::sleep(SETTLE).await;
                        machine.look().await;
                    });
                }
            };
            let served = relay::run(
                &machine.tmux,
                &machine.hub,
                &id,
                opening,
                cols,
                rows,
                attached,
            )
            .await;
            if let Err(e) = served {
                machine.answer(&ask, Some(format!("{e:#}")));
            }
            machine.look().await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmux_versions_are_read() {
        assert_eq!(version("3.5a"), Some((3, 5)));
        assert_eq!(version("3.2"), Some((3, 2)));
        assert_eq!(version("next-3.6"), Some((3, 6)));
        assert_eq!(version("master"), None);
        assert!(version("3.1c").unwrap() < OLDEST);
    }
}
