//! A machine's shells as its collector serves them: what the hub asks
//! (start one, attach one, end or name one) carried out on the tmux server,
//! and the list of shells reported whenever it changed. Each is reported
//! with what it does: a command runs in it, or it is idle since a time. The
//! hub decides from that which has been idle for too long; the machine
//! looks again before it ends one.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Result, bail};
use tokio::sync::mpsc;
use tracing::{info, warn};

use super::{
    Doing, Ended, Shell, TerminalAsk,
    relay::{self, Opening},
    tmux::{Kept, Tmux},
    valid_id,
};
use crate::{
    config::{CollectorConfig, HubLink},
    procs,
    protocol::ToHub,
    util::now_ms,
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
    /// When a command was last seen in each shell (ms).
    // NOTE: one in the background may end without a word, which tmux has no time of
    ran: Mutex<HashMap<String, i64>>,
    /// Shells ended for being idle with a browser on them, until it is told.
    expired: Mutex<HashSet<String>>,
}

/// What `kept` does: `runs` names the command under each of its processes,
/// `ran` is when one was last seen.
fn doing(kept: &Kept, runs: &HashMap<u32, Option<String>>, ran: Option<i64>) -> Doing {
    if let Some(command) = kept.pids.iter().find_map(|pid| runs.get(pid)?.clone()) {
        Doing::Running { command }
    } else if kept.pids.iter().any(|pid| !runs.contains_key(pid)) {
        Doing::Unknown
    } else {
        Doing::Idle {
            since: kept.used_at.max(ran.unwrap_or_default()),
        }
    }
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
            ran: Mutex::new(HashMap::new()),
            expired: Mutex::new(HashSet::new()),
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

    /// The shells as they are now.
    async fn shells(&self) -> Vec<Shell> {
        let kept = self.tmux.list().await;
        if kept.is_empty() {
            return Vec::new();
        }
        let pids: Vec<u32> = kept.iter().flat_map(|k| k.pids.clone()).collect();
        // NOTE: off the runtime's thread: it reads every process
        let runs = tokio::task::spawn_blocking(move || procs::commands_run(&pids))
            .await
            .unwrap_or_default();
        let now = now_ms();
        let mut ran = self.ran.lock().expect("ran");
        ran.retain(|id, _| kept.iter().any(|k| k.shell.id == *id));
        kept.into_iter()
            .map(|k| {
                let doing = doing(&k, &runs, ran.get(&k.shell.id).copied());
                if matches!(doing, Doing::Running { .. }) {
                    ran.insert(k.shell.id.clone(), now);
                }
                Shell { doing, ..k.shell }
            })
            .collect()
    }

    /// Ends the shell `id` if it has sat idle for `idle_ms`.
    ///
    /// # Errors
    ///
    /// When it is gone, a command runs in it, or it was used since.
    async fn expire(&self, id: &str, idle_ms: i64) -> Result<()> {
        let shells = self.shells().await;
        let Some(shell) = shells.iter().find(|s| s.id == id) else {
            bail!("that shell has ended");
        };
        let idle = match shell.doing {
            Doing::Idle { since } => now_ms() - since,
            Doing::Running { ref command } => bail!("{command} runs in it"),
            Doing::Unknown => bail!("its processes cannot be read"),
        };
        if idle < idle_ms {
            bail!("it was used {} s ago", idle / 1000);
        }
        if shell.attached {
            self.expired.lock().expect("expired").insert(id.to_owned());
        }
        if let Err(e) = self.tmux.kill(id).await {
            self.expired.lock().expect("expired").remove(id);
            return Err(e);
        }
        info!("terminal {id}: ended, idle for {} min", idle / 60_000);
        Ok(())
    }

    /// Reports the shells when they differ from the last report.
    async fn look(&self) {
        let shells = self.shells().await;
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
            let opens = matches!(what, TerminalAsk::Open { .. } | TerminalAsk::Attach { .. });
            let ended = !opens && !machine.tmux.has(&id).await;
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
                TerminalAsk::Timeout { mins } => {
                    let done = machine.tmux.set_timeout(&id, mins).await;
                    machine.answer(&ask, done.err().map(|e| format!("{e:#}")));
                    machine.look().await;
                    return;
                }
                TerminalAsk::Expire { idle_ms } => {
                    let done = machine.expire(&id, idle_ms).await;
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
                (cols, rows),
                attached,
                || {
                    if machine.expired.lock().expect("expired").remove(&id) {
                        Ended::Idle
                    } else {
                        Ended::Exit
                    }
                },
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
    use crate::terminal::tmux::tests::Server;

    /// A machine on a tmux server of the test's own, with what it reports.
    fn machine(tag: &str) -> (Server, Machine) {
        let server = Server::new(tag);
        let (to_hub, _) = mpsc::unbounded_channel();
        let machine = Machine {
            tmux: server.0.clone(),
            hub: CollectorConfig::default().hub,
            to_hub,
            reported: Mutex::new(None),
            ran: Mutex::new(HashMap::new()),
            expired: Mutex::new(HashSet::new()),
        };
        (server, machine)
    }

    /// Looks at the one shell of `machine` until it does what is wanted.
    async fn until(machine: &Machine, wanted: impl Fn(&Doing) -> bool) -> Doing {
        let mut last = Doing::Unknown;
        for _ in 0..100 {
            last = machine.shells().await.remove(0).doing;
            if wanted(&last) {
                return last;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("it went on to be {last:?}");
    }

    const ID: &str = "eeeeeeee0005";
    const RUNS: fn(&Doing) -> bool = |d| matches!(d, Doing::Running { .. });
    const IDLE: fn(&Doing) -> bool = |d| matches!(d, Doing::Idle { .. });

    #[tokio::test]
    async fn a_shell_is_idle_at_its_prompt_and_not_while_anything_runs() {
        let (_server, machine) = machine("doing");
        let client = machine.tmux.open(ID, "/tmp", 80, 24).await.unwrap();
        until(&machine, IDLE).await;
        // in front
        client.keys(b"sleep 300\n").await.unwrap();
        until(&machine, RUNS).await;
        client.keys(b"\x03").await.unwrap();
        until(&machine, IDLE).await;
        // a shell in the shell waits like the first, and what it runs counts
        client.keys(b"bash --norc\n").await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        until(&machine, IDLE).await;
        client.keys(b"sleep 300\n").await.unwrap();
        until(&machine, RUNS).await;
        client.keys(b"\x03").await.unwrap();
        until(&machine, IDLE).await;
        // a subshell is no shell that waits
        client.keys(b"(read line)\n").await.unwrap();
        until(&machine, RUNS).await;
        client.keys(b"\n").await.unwrap();
        until(&machine, IDLE).await;
        // behind the prompt; its end is not printed, and still starts the count
        client.keys(b"sleep 300 &\n").await.unwrap();
        let sleeps = Doing::Running {
            command: "sleep".into(),
        };
        assert_eq!(until(&machine, RUNS).await, sleeps);
        let typed = machine.tmux.list().await[0].used_at;
        tokio::time::sleep(Duration::from_millis(1100)).await;
        until(&machine, RUNS).await;
        let job = machine.tmux.list().await[0].pids[0];
        for (pid, _) in procs::children(job) {
            for (sleeping, _) in procs::children(pid) {
                procs::end_group(sleeping, false);
            }
        }
        let Doing::Idle { since } = until(&machine, IDLE).await else {
            unreachable!()
        };
        assert!(since > typed, "{since} is when it ended, {typed} the key");
    }

    #[tokio::test]
    async fn only_a_shell_that_is_still_idle_is_ended() {
        let (_server, machine) = machine("expire");
        let client = machine.tmux.open(ID, "/tmp", 80, 24).await.unwrap();
        until(&machine, IDLE).await;
        let said = |done: Result<()>| done.unwrap_err().to_string();

        // used since the hub heard of it
        assert!(said(machine.expire(ID, 3_600_000).await).contains("it was used"));
        // a command was started since
        client.keys(b"sleep 300\n").await.unwrap();
        until(&machine, RUNS).await;
        assert_eq!(said(machine.expire(ID, 0).await), "sleep runs in it");
        assert!(machine.tmux.has(ID).await);
        assert!(machine.expired.lock().unwrap().is_empty());

        client.keys(b"\x03").await.unwrap();
        until(&machine, IDLE).await;
        machine.expire(ID, 0).await.unwrap();
        assert!(!machine.tmux.has(ID).await);
        // the browser on it is told why
        assert!(machine.expired.lock().unwrap().contains(ID));
        assert_eq!(said(machine.expire(ID, 0).await), "that shell has ended");
    }

    #[tokio::test]
    async fn a_timeout_of_its_own_is_kept_with_the_shell() {
        let (_server, machine) = machine("timeout");
        let _client = machine.tmux.open(ID, "/tmp", 80, 24).await.unwrap();
        let kept = async || machine.shells().await[0].timeout_mins;
        assert_eq!(kept().await, None);
        for mins in [Some(90), Some(0), None] {
            machine.tmux.set_timeout(ID, mins).await.unwrap();
            assert_eq!(kept().await, mins);
        }
    }

    #[test]
    fn a_shell_is_as_idle_as_the_last_of_its_panes() {
        let kept = Kept {
            shell: Shell {
                id: ID.into(),
                cwd: "/".into(),
                command: "sh".into(),
                title: None,
                session: None,
                created_at: 0,
                attached: false,
                doing: Doing::Unknown,
                timeout_mins: None,
            },
            pids: vec![1, 2],
            used_at: 50,
        };
        let does = |runs: &[(u32, Option<&str>)], ran| {
            let runs = runs
                .iter()
                .map(|&(pid, command)| (pid, command.map(str::to_owned)))
                .collect();
            doing(&kept, &runs, ran)
        };
        let vim = Doing::Running {
            command: "vim".into(),
        };
        assert_eq!(does(&[(1, None), (2, Some("vim"))], None), vim);
        assert_eq!(does(&[(1, Some("vim"))], None), vim);
        assert_eq!(does(&[(1, None)], None), Doing::Unknown, "2 was not read");
        let quiet = [(1, None), (2, None)];
        assert_eq!(does(&quiet, None), Doing::Idle { since: 50 });
        assert_eq!(does(&quiet, Some(70)), Doing::Idle { since: 70 });
        assert_eq!(does(&quiet, Some(30)), Doing::Idle { since: 50 });
    }

    #[test]
    fn tmux_versions_are_read() {
        assert_eq!(version("3.5a"), Some((3, 5)));
        assert_eq!(version("3.2"), Some((3, 2)));
        assert_eq!(version("next-3.6"), Some((3, 6)));
        assert_eq!(version("master"), None);
        assert!(version("3.1c").unwrap() < OLDEST);
    }
}
