//! A machine's shells as its collector serves them: what the hub asks
//! (start one, attach one, end or name one) carried out on the tmux server,
//! and the list of shells reported whenever it changed. Each is reported
//! with what it does: a command runs in it, or it is idle since a time. The
//! hub decides from that which has been idle for too long; the machine
//! looks again before it ends one.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Result, bail};
use tokio::sync::mpsc;
use tracing::{info, warn};

use super::{
    Doing, Ended, Shell, TerminalAsk,
    relay::{self, Asked, Opening},
    tmux::{Kept, Tmux},
    valid_id,
    viewers::Viewers,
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
    pub(super) tmux: Tmux,
    pub(super) hub: HubLink,
    /// The browsers on each shell.
    pub(super) viewers: Arc<Viewers>,
    to_hub: mpsc::UnboundedSender<ToHub>,
    /// The list last reported; none forces the next report.
    reported: Mutex<Option<Vec<Shell>>>,
    /// When each shell was last seen in use (ms), where tmux has no time of
    /// it: a command that ran behind the prompt and ended without a word, a
    /// browser it was opened in, a key that was not echoed.
    in_use: Mutex<HashMap<String, i64>>,
}

/// What `kept` does: `runs` names the command under each of its processes,
/// `in_use` is when it was last seen in use.
fn doing(kept: &Kept, runs: &HashMap<u32, Option<String>>, in_use: Option<i64>) -> Doing {
    if let Some(command) = kept.pids.iter().find_map(|pid| runs.get(pid)?.clone()) {
        Doing::Running { command }
    } else if kept.pids.iter().any(|pid| !runs.contains_key(pid)) {
        Doing::Unknown
    } else {
        Doing::Idle {
            since: kept.used_at.max(in_use.unwrap_or_default()),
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
            viewers: Arc::default(),
            reported: Mutex::new(None),
            in_use: Mutex::new(HashMap::new()),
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
        let mut in_use = self.in_use.lock().expect("in_use");
        in_use.retain(|id, _| kept.iter().any(|k| k.shell.id == *id));
        kept.into_iter()
            .map(|k| {
                let doing = doing(&k, &runs, in_use.get(&k.shell.id).copied());
                if matches!(doing, Doing::Running { .. }) {
                    in_use.insert(k.shell.id.clone(), now);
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
        self.end(id, Ended::Idle).await?;
        info!("terminal {id}: ended, idle for {} min", idle / 60_000);
        Ok(())
    }

    /// Ends the shell `id`; the browsers on it are told `why`.
    async fn end(&self, id: &str, why: Ended) -> Result<()> {
        self.viewers.ending(id, Some(why));
        let done = self.tmux.kill(id).await;
        if done.is_err() {
            self.viewers.ending(id, None);
        }
        done
    }

    /// Takes note that the shell `id` is in use now.
    pub(super) fn used(&self, id: &str) {
        let mut in_use = self.in_use.lock().expect("in_use");
        in_use.insert(id.to_owned(), now_ms());
    }

    /// Reports the shells now that one was opened, and again once it runs
    /// more than tmux starting it.
    pub(super) fn changed(self: &Arc<Self>) {
        let machine = self.clone();
        tokio::spawn(async move {
            machine.look().await;
            tokio::time::sleep(SETTLE).await;
            machine.look().await;
        });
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
            let asked = match what {
                TerminalAsk::Kill => {
                    let done = machine.end(&id, Ended::Killed).await;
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
                    timeout_mins,
                    seat,
                } => {
                    info!("terminal {id}: a shell in {cwd}, for the panel");
                    Asked {
                        opening: Opening::New {
                            cwd,
                            title,
                            session,
                            timeout_mins,
                        },
                        size: (cols, rows),
                        take: true,
                        seat,
                    }
                }
                TerminalAsk::Attach {
                    cols,
                    rows,
                    take,
                    seat,
                } => Asked {
                    opening: Opening::Kept,
                    size: (cols, rows),
                    take,
                    seat,
                },
            };
            let served = relay::run(&machine, &id, asked).await;
            if let Err(e) = served {
                machine.answer(&ask, Some(format!("{e:#}")));
            }
            machine.look().await;
        });
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::terminal::tmux::tests::Server;

    /// A machine on a tmux server of the test's own, whose hub is at `url`.
    pub(in crate::terminal) fn machine(tag: &str, url: &str) -> (Server, Arc<Machine>) {
        let server = Server::new(tag);
        let (to_hub, _) = mpsc::unbounded_channel();
        // NOTE: a test's hub asks for no token, the machine wants to have one
        let token = server.token_file();
        std::fs::write(&token, "token").unwrap();
        let machine = Machine {
            tmux: server.0.clone(),
            hub: HubLink {
                url: url.to_owned(),
                token_file: Some(token),
            },
            to_hub,
            viewers: Arc::default(),
            reported: Mutex::new(None),
            in_use: Mutex::new(HashMap::new()),
        };
        (server, Arc::new(machine))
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
        let (_server, machine) = machine("doing", "");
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
        let (_server, machine) = machine("expire", "");
        let client = machine.tmux.open(ID, "/tmp", 80, 24).await.unwrap();
        let browsers = ["desk", "phone"].map(|name| machine.viewers.join(ID, name, true));
        until(&machine, IDLE).await;
        let said = |done: Result<()>| done.unwrap_err().to_string();

        // used since the hub heard of it
        assert!(said(machine.expire(ID, 3_600_000).await).contains("it was used"));
        // a command was started since
        client.keys(b"sleep 300\n").await.unwrap();
        until(&machine, RUNS).await;
        assert_eq!(said(machine.expire(ID, 0).await), "sleep runs in it");
        assert!(machine.tmux.has(ID).await);
        assert!(browsers.iter().all(|b| b.ending().is_none()));

        client.keys(b"\x03").await.unwrap();
        until(&machine, IDLE).await;
        machine.expire(ID, 0).await.unwrap();
        assert!(!machine.tmux.has(ID).await);
        // every browser on it is told why
        assert!(browsers.iter().all(|b| b.ending() == Some(Ended::Idle)));
        assert_eq!(said(machine.expire(ID, 0).await), "that shell has ended");
    }

    #[tokio::test]
    async fn a_browser_that_only_comes_back_does_not_use_the_shell() {
        let (_server, machine) = machine("used", "");
        let _client = machine.tmux.open(ID, "/tmp", 80, 24).await.unwrap();
        let Doing::Idle { since } = until(&machine, IDLE).await else {
            unreachable!()
        };
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let _again = machine.tmux.open(ID, "/tmp", 120, 40).await.unwrap();
        let idle = machine.shells().await.remove(0).doing;
        assert_eq!(idle, Doing::Idle { since });
        // one it is opened in, or typed in without an echo, does
        machine.used(ID);
        let Doing::Idle { since: used } = machine.shells().await.remove(0).doing else {
            unreachable!()
        };
        assert!(used > since);
    }

    #[tokio::test]
    async fn a_timeout_of_its_own_is_kept_with_the_shell() {
        let (_server, machine) = machine("timeout", "");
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
