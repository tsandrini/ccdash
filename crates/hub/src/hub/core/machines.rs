//! The machines: a collector's link opened and closed, the machine's own
//! reports, suspend, lock and wake, a machine forgotten.
//!
//! The methods that hold an `async` block stand first, in a block of their
//! own: a line added above one of them has the next build write the crate's
//! async code again, a line added below them does not
//! (`docs/development.md`, "Where a change lands in a file").

use std::net::IpAddr;

use anyhow::Result;
use tokio::sync::{mpsc, oneshot};
use tracing::{info, warn};

use super::{ASLEEP_STALE_MS, Cmd, Core, Link, PowerWait, WAKING_KEEP_MS};
use crate::{
    machine::{self, MachineReport, Power, PowerAction, Wake},
    model::{Activity, HostFeatures, HostStatus, Session, Update},
    notify,
    protocol::{ToCollector, VERSION},
    state::{Effects, State, StoreMsg},
    store,
    util::now_ms,
    workspace::{Place, hub as wshub},
};

impl Core {
    /// Sends magic packets to `host` (in a task: they go out a few hundred
    /// milliseconds apart); `WakeSent` marks it waking.
    pub(super) fn wake_machine(
        &mut self,
        host: &str,
        reply: oneshot::Sender<Result<HostStatus, String>>,
    ) {
        self.refresh_wake(host);
        let target = match self.hosts.get(host) {
            None => Err(format!("no machine called {host}")),
            Some(s) if s.connected && !matches!(s.power, Some(Power::Asleep { .. })) => {
                Err(format!("{host} is awake"))
            }
            Some(s) => match &s.wake {
                Some(Wake::Ready { mac, to }) => Ok((mac.clone(), to.clone())),
                Some(Wake::Unavailable { why }) => {
                    Err(format!("the hub cannot wake {host}: {why}"))
                }
                None => Err(format!("the hub cannot wake {host} yet")),
            },
        };
        let (mac, to) = match target {
            Ok(target) => target,
            Err(e) => {
                let _ = reply.send(Err(e));
                return;
            }
        };
        info!("waking {host}: magic packets for {mac} to {to}");
        let (cmds, host) = (self.cmds.clone(), host.to_owned());
        tokio::spawn(async move {
            match machine::send_wake(&mac, &to).await {
                Ok(()) => {
                    let _ = cmds.send(Cmd::WakeSent { host, reply }).await;
                }
                Err(e) => {
                    warn!("waking {host}: {e}");
                    let _ = reply.send(Err(e));
                }
            }
        });
    }
}

impl Core {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn collector_open(
        &mut self,
        host: String,
        conn: u64,
        (protocol, unknown_keys): (u32, Vec<String>),
        terminals: Vec<String>,
        features: HostFeatures,
        place: Place,
        addr: Option<IpAddr>,
        tx: mpsc::Sender<ToCollector>,
    ) {
        let now = now_ms();
        info!("collector {host} connected");
        if protocol != VERSION {
            info!("collector {host} speaks protocol {protocol}, this hub {VERSION}");
        }
        if !unknown_keys.is_empty() {
            warn!(
                "collector {host}: its configuration file holds keys it does not know and \
                ignores: {}",
                unknown_keys.join(", ")
            );
        }
        // NOTE: before its sessions are read: their workspaces come from its directories
        let moved = self.workspaces.place(&host, place.clone());
        if moved {
            let own: Vec<String> = self
                .workspaces
                .of_host(&host)
                .into_iter()
                .map(|w| format!("{} in {}", w.name, w.dir))
                .collect();
            info!("workspaces of {host}: {}", own.join(", "));
        }
        if !self.states.contains_key(&host) {
            let open = self
                .reader
                .as_ref()
                .map(|conn| store::open_background(conn, &host))
                .transpose()
                .unwrap_or_else(|e| {
                    warn!("reading the open sessions of {host}: {e:#}");
                    None
                })
                .unwrap_or_default();
            let state = State::new(host.clone(), terminals, self.workspaces.clone())
                .with_tool_output_bytes(self.tool_output_bytes)
                .with_open_jobs(open);
            self.states.insert(host.clone(), state);
        }
        self.links.insert(
            host.clone(),
            Link {
                conn,
                addr,
                tx: tx.clone(),
            },
        );
        let old = self.hosts.remove(&host);
        if let Some(Power::Waking { since }) = old.as_ref().and_then(|h| h.power) {
            info!(
                "{host} is back {} s after the magic packets",
                (now - since) / 1000
            );
        }
        let (palette, machine) = old.map(|h| (h.palette, h.machine)).unwrap_or_default();
        self.hosts.insert(
            host.clone(),
            HostStatus {
                name: host.clone(),
                connected: true,
                since: now,
                rtt_ms: None,
                palette,
                machine,
                power: None,
                wake: None,
                features,
                place,
                protocol: Some(protocol),
                refused: None,
                unknown_keys,
            },
        );
        self.refresh_wake(&host);
        self.save_host(&host);
        let state = &self.states[&host];
        let mut sessions: Vec<Session> = state.sessions().cloned().collect();
        sessions.sort_by_key(|s| s.started_at);
        for s in &mut sessions {
            s.asks
                .retain(|a| crate::protocol::reads_ask(protocol, &a.kind));
        }
        let welcome = ToCollector::Welcome {
            v: VERSION,
            host: self.host.clone(),
            web_url: self.public_url.clone(),
            workspaces: self.workspaces.of_host(&host),
        };
        let snapshot = ToCollector::Snapshot {
            sessions,
            rate_limits: self.rate_limits(),
        };
        self.tell(&host, welcome);
        self.tell(&host, self.private_down(&host));
        self.tell(&host, self.pictures_down());
        self.tell(&host, snapshot);
        if let Some(ws) = &self.workspace {
            let setup = ws.setup.clone();
            self.tell(
                &host,
                ToCollector::WorkspaceSetup {
                    setup: Box::new(setup),
                },
            );
        }
        self.push_notes(vec![(host.clone(), tx)], None);
        self.harness_wanted(&host);
        self.run_removals(&host);
        self.hosts_changed();
    }

    pub(super) fn collector_closed(&mut self, host: &str, conn: u64) {
        if self.links.get(host).is_none_or(|l| l.conn != conn) {
            return;
        }
        info!("collector {host} disconnected");
        self.links.remove(host);
        self.requests_unlinked(host);
        self.harness_found_closed(host);
        let waiting: Vec<String> = self
            .stops
            .keys()
            .filter(|id| {
                self.states
                    .get(host)
                    .is_some_and(|st| st.session(id).is_some())
            })
            .cloned()
            .collect();
        for id in waiting {
            for reply in self.stops.remove(&id).unwrap_or_default() {
                let _ = reply.send(Err(format!("{host} disconnected")));
            }
        }
        let asked: Vec<String> = self
            .worktree_waits
            .iter()
            .filter(|(_, (asked, _))| asked == host)
            .map(|(id, _)| id.clone())
            .collect();
        for id in asked {
            if let Some((_, reply)) = self.worktree_waits.remove(&id) {
                let _ = reply.send(Err(format!("{host} disconnected")));
            }
        }
        let lost: Vec<String> = self
            .transcribe_waits
            .iter()
            .filter(|(_, (asked, _))| asked == host)
            .map(|(id, _)| id.clone())
            .collect();
        for id in lost {
            if let Some((_, reply)) = self.transcribe_waits.remove(&id) {
                let _ = reply.send(Err(format!("{host} disconnected")));
            }
        }
        let unread: Vec<String> = self
            .path_waits
            .iter()
            .filter(|(_, (asked, _))| asked == host)
            .map(|(id, _)| id.clone())
            .collect();
        for id in unread {
            if let Some((_, reply)) = self.path_waits.remove(&id) {
                let _ = reply.send(Err(format!("{host} disconnected")));
            }
        }
        let now = now_ms();
        let waiting = self.power_waits.remove(host);
        let asleep = waiting
            .as_ref()
            .is_some_and(|w| w.action == PowerAction::Suspend);
        if let Some(status) = self.hosts.get_mut(host) {
            status.connected = false;
            status.since = now;
            // NOTE: the link died before the answer: the freeze came first
            if asleep {
                status.power = Some(Power::Asleep { since: now });
            }
        }
        self.save_host(host);
        if let Some(w) = waiting {
            let result = if asleep {
                info!("{host} went to sleep before it answered");
                self.host_status(host)
            } else {
                Err(format!("{host} disconnected"))
            };
            let _ = w.reply.send(result);
        }
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(host) {
            let pids: Vec<u32> = self
                .channels
                .iter()
                .filter(|(h, _)| h == host)
                .map(|(_, pid)| *pid)
                .collect();
            for pid in pids {
                self.channels.remove(&(host.to_owned(), pid));
                state.channel(pid, false, &mut fx);
            }
            let asks: Vec<(String, String)> = self
                .pending
                .iter()
                .filter(|(_, p)| p.host == host)
                .map(|(id, p)| (id.clone(), p.session.clone()))
                .collect();
            for (id, session) in asks {
                self.pending.remove(&id);
                state.remove_ask(&session, &id, &mut fx);
            }
        }
        self.flush(host, fx);
        self.hosts_changed();
        let open: Vec<String> = self
            .drafts
            .values()
            .filter(|d| d.editing.as_ref().is_some_and(|e| e.host == host))
            .map(|d| d.key.clone())
            .collect();
        for key in open {
            self.settle_edit(
                &key,
                None,
                Some(format!("{host} disconnected while the editor was open")),
            );
        }
    }

    pub(super) fn hosts_changed(&self) {
        let _ = self.updates.send(Update::Hosts {
            hosts: self.hosts.values().cloned().collect(),
        });
    }

    // ---- machines: reports, suspend, lock, wake ----

    pub(super) fn host_status(&self, host: &str) -> Result<HostStatus, String> {
        self.hosts
            .get(host)
            .cloned()
            .ok_or_else(|| format!("no machine called {host}"))
    }

    /// Keeps `host`'s status for the next start of the hub.
    pub(super) fn save_host(&self, host: &str) {
        if let Some(status) = self.hosts.get(host) {
            self.store
                .send(host, StoreMsg::Host(Box::new(status.clone())));
        }
    }

    /// Works out again whether and how the hub can wake `host`.
    pub(super) fn refresh_wake(&mut self, host: &str) {
        let own = machine::ipv4_addresses();
        let via = self.wake_via.get(host).cloned();
        if let Some(status) = self.hosts.get_mut(host) {
            let report = status.machine.as_ref();
            // NOTE: the panel says why; a log line would repeat with every report
            status.wake = Some(match &own {
                Ok(own) => machine::wake_path(report, own, via.as_deref()),
                Err(e) if via.is_none() => Wake::Unavailable {
                    why: format!("the hub cannot list its own addresses ({e})"),
                },
                Err(_) => machine::wake_path(report, &[], via.as_deref()),
            });
        }
    }

    pub(super) fn machine_report(&mut self, host: &str, mut report: MachineReport) {
        let Some(status) = self.hosts.get_mut(host) else {
            return;
        };
        if let Some(old) = &status.machine {
            machine::keep_addresses(&mut report, old);
        }
        if let Some(Power::Asleep { since }) = status.power
            && status.connected
            && report.at > since + ASLEEP_STALE_MS
        {
            status.power = None;
        }
        status.machine = Some(report);
        self.refresh_wake(host);
        self.save_host(host);
        self.hosts_changed();
    }

    /// Asks `host` to suspend or lock; the reply waits for its answer (or,
    /// for a suspend, for the link to drop, which the freeze does). Refused
    /// for a machine that is offline or has not opted in, and a suspend
    /// while sessions there work or wait on a prompt, unless `force`: that
    /// refusal names them only with `names`.
    pub(super) fn power(
        &mut self,
        host: &str,
        action: PowerAction,
        force: bool,
        names: bool,
        reply: oneshot::Sender<Result<HostStatus, String>>,
    ) -> Result<(), String> {
        if let Some(why) = self.power_refusal(host, action, force, names) {
            let _ = reply.send(Err(why.clone()));
            return Err(why);
        }
        self.next_power += 1;
        let id = format!("{}-{}", action.name(), self.next_power);
        info!("{id}: {host}, for the panel");
        self.power_waits.insert(
            host.to_owned(),
            PowerWait {
                id: id.clone(),
                action,
                reply,
            },
        );
        self.tell(host, ToCollector::Power { id, action });
        Ok(())
    }

    /// Asks `host` to put recording `attachment` into words; refused for
    /// a machine that is offline or has no command for it.
    pub(super) fn transcribe(
        &mut self,
        host: &str,
        attachment: String,
        reply: oneshot::Sender<Result<String, String>>,
    ) {
        let refusal = match self.hosts.get(host) {
            None => Some(format!("no machine called {host}")),
            Some(s) if !s.connected || !self.links.contains_key(host) => {
                Some(format!("{host} is not connected"))
            }
            Some(s) if !s.features.transcribe => Some(format!(
                "{host} puts no recordings into words: set `[transcribe] command` in its collector's settings"
            )),
            Some(_) => None,
        };
        if let Some(why) = refusal {
            let _ = reply.send(Err(why));
            return;
        }
        self.next_transcribe += 1;
        let id = format!("transcribe-{}", self.next_transcribe);
        info!("{id}: {attachment} on {host}, for the panel");
        self.transcribe_waits
            .insert(id.clone(), (host.to_owned(), reply));
        self.tell(host, ToCollector::Transcribe { id, attachment });
    }

    fn power_refusal(
        &self,
        host: &str,
        action: PowerAction,
        force: bool,
        names: bool,
    ) -> Option<String> {
        let Some(status) = self.hosts.get(host) else {
            return Some(format!("no machine called {host}"));
        };
        if !status.connected || !self.links.contains_key(host) {
            return Some(format!("{host} is not connected"));
        }
        if let Some(w) = self.power_waits.get(host) {
            return Some(match w.action {
                PowerAction::Suspend => format!("{host} is already on its way to sleep"),
                PowerAction::Lock => format!("{host} is locking already"),
            });
        }
        let allowed = status.machine.as_ref().is_some_and(|m| match action {
            PowerAction::Suspend => m.can_suspend,
            PowerAction::Lock => m.can_lock,
        });
        if !allowed {
            return Some(format!(
                "{host} does not allow it: turn on `power.{}` in its collector's settings",
                action.name()
            ));
        }
        if force || action == PowerAction::Lock {
            return None;
        }
        let busy: Vec<String> = self
            .states
            .get(host)
            .map(|st| {
                st.sessions()
                    .filter(|s| matches!(s.activity, Activity::Working | Activity::Permission))
                    .map(notify::label)
                    .collect()
            })
            .unwrap_or_default();
        (!busy.is_empty()).then(|| {
            format!(
                "{} on {host}{}; suspend anyway to pause {}",
                if busy.len() == 1 {
                    "a session is working".to_owned()
                } else {
                    format!("{} sessions are working", busy.len())
                },
                if names {
                    format!(": {}", busy.join(", "))
                } else {
                    String::new()
                },
                if busy.len() == 1 { "it" } else { "them" },
            )
        })
    }

    pub(super) fn power_done(&mut self, host: &str, id: &str, error: Option<String>) {
        if self.power_waits.get(host).is_none_or(|w| w.id != id) {
            return;
        }
        let Some(w) = self.power_waits.remove(host) else {
            return;
        };
        if let Some(e) = error {
            warn!("{id}: {host} refused: {e}");
            let _ = w.reply.send(Err(e));
            return;
        }
        if w.action == PowerAction::Suspend {
            info!("{host} is on its way to sleep");
            if let Some(status) = self.hosts.get_mut(host) {
                status.power = Some(Power::Asleep { since: now_ms() });
            }
            self.save_host(host);
            self.hosts_changed();
        } else {
            info!("{host} locked its session");
        }
        let _ = w.reply.send(self.host_status(host));
    }

    pub(super) fn expire_waking(&mut self, now: i64) {
        let stale: Vec<String> = self
            .hosts
            .iter()
            .filter(|(_, h)| {
                matches!(h.power, Some(Power::Waking { since }) if now - since > WAKING_KEEP_MS)
            })
            .map(|(name, _)| name.clone())
            .collect();
        for host in &stale {
            warn!("{host} did not come back after its magic packets");
            if let Some(status) = self.hosts.get_mut(host) {
                status.power = None;
            }
            self.save_host(host);
        }
        if !stale.is_empty() {
            self.hosts_changed();
        }
    }

    pub(super) fn forget_host(&mut self, host: &str) -> Result<(), String> {
        match self.hosts.get(host) {
            None => return Err(format!("no machine called {host}")),
            Some(s) if s.connected => {
                return Err(format!(
                    "{host} is connected: only an offline machine can be forgotten"
                ));
            }
            Some(_) => {}
        }
        info!("forgetting the machine {host}");
        self.hosts.remove(host);
        self.worktrees.remove(host);
        self.models.remove(host);
        self.workspaces.displace(host);
        self.store.send(host, StoreMsg::ForgetHost);
        self.harness_found_gone(host);
        // NOTE: a removed worktree does not wait for a machine that is gone
        let gone = host.to_owned();
        self.workspace_left(move |conn| wshub::forget_holder(conn, &gone, now_ms()));
        self.hosts_changed();
        Ok(())
    }
}
