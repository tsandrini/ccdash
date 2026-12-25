//! A session started and ended by the hub: the launch and how it settles,
//! a sleeping session woken, stop, interrupt, forget, open.

use anyhow::Result;
use tracing::{info, warn};

use super::{
    Core, LAUNCH_KEEP_MS, LaunchReq, MAX_CLAIM_TITLE, MAX_TITLE, Slot, restarts::on_its_way,
};
use crate::{
    ask::Answer,
    claims,
    model::{Activity, Launch, LaunchState, Session, Update},
    protocol::ToCollector,
    state::{Effects, RanOn},
    store,
    util::{self, now_ms},
};

impl Core {
    /// Asks `req.host` to start the session and keeps the launch until
    /// the session reports (its hooks carry the launch id) or it fails.
    pub(super) fn launch(&mut self, req: LaunchReq) -> Result<Launch, String> {
        if !self.links.contains_key(&req.host) {
            return Err(format!("{} is not connected", req.host));
        }
        let open_on = self.restartable(&req)?;
        let goes_on = self.goes_on(&req);
        let id = util::random_hex(16).map_err(|e| format!("{e:#}"))?;
        let launch = Launch {
            id: id.clone(),
            host: req.host.clone(),
            workspace: req.workspace,
            project: req.project,
            resume: req.resume.clone(),
            at: now_ms(),
            state: LaunchState::Pending,
        };
        info!(
            "launch {id} on {}: {}{}",
            req.host,
            req.cwd,
            req.resume
                .as_deref()
                .map(|r| format!(", continuing {r}"))
                .unwrap_or_default()
        );
        let start = ToCollector::Launch {
            launch: id.clone(),
            cwd: req.cwd.clone(),
            prompt: req.prompt,
            model: req.model,
            permission_mode: goes_on.permission_mode,
            effort: req.effort,
            resume: req.resume,
            private: req.private,
            name: goes_on.name,
            was: goes_on.was,
        };
        self.launches.insert(
            id.clone(),
            Slot {
                launch: launch.clone(),
                cwd: req.cwd,
                issue: req.issue,
                short: None,
                wakes: None,
                restart: None,
                seam: goes_on.seam,
            },
        );
        match open_on {
            Some(from) => self.restart(&id, from, start, now_ms()),
            None => self.tell(&req.host, start),
        }
        let _ = self.updates.send(Update::Launch {
            launch: launch.clone(),
        });
        Ok(launch)
    }

    pub(super) fn launched(
        &mut self,
        host: &str,
        launch: &str,
        session: Option<String>,
        error: Option<String>,
    ) {
        let Some(slot) = self
            .launches
            .get_mut(launch)
            .filter(|s| s.launch.host == host && s.launch.state == LaunchState::Pending)
        else {
            return;
        };
        match (session, error) {
            (_, Some(error)) => self.settle(launch, LaunchState::Failed { error }),
            (Some(short), None) => {
                slot.short = Some(short);
                self.link_printed(host);
            }
            (None, None) => self.settle(
                launch,
                LaunchState::Failed {
                    error: "claude --bg reported nothing".into(),
                },
            ),
        }
    }

    /// The session behind a pending launch reported: flag it and settle.
    pub(super) fn link(&mut self, host: &str, launch: &str, session: &str) {
        let pending = self
            .launches
            .get(launch)
            .is_some_and(|s| s.launch.host == host && s.launch.state == LaunchState::Pending);
        if !pending {
            return;
        }
        let slot = self.launches.get(launch);
        let project = slot.and_then(|s| s.launch.project.clone());
        let woken = slot
            .and_then(|s| s.wakes.clone())
            .filter(|old| old != session);
        // NOTE: Claude Code continues a session as a copy when options change or it still runs
        let copied = slot
            .and_then(|s| s.launch.resume.clone())
            .filter(|old| old != session);
        let claim = slot.and_then(|s| s.issue.as_ref()).and_then(|issue| {
            let what = util::truncate(&issue.title, MAX_CLAIM_TITLE);
            claims::new(&what, &[], None, Some(&issue.slug), "", "", now_ms())
                .inspect_err(|e| warn!("claiming {} for {session}: {e}", issue.slug))
                .ok()
        });
        let mut fx = Effects::default();
        let known = self.states.get_mut(host).is_some_and(|st| {
            let known = st.set_launched(session, project.as_deref(), &mut fx);
            if let Some(old) = woken.as_deref().filter(|_| known) {
                st.replaced(old, now_ms(), &mut fx);
            }
            if known && claim.is_some() {
                st.set_claim(session, claim, &mut fx);
            }
            known
        });
        self.flush(host, fx);
        if known {
            if let Some(old) = copied {
                self.continued(host, session, &old);
            }
            self.restarted(launch, session, now_ms());
            self.settle(
                launch,
                LaunchState::Started {
                    session: session.to_owned(),
                },
            );
        }
    }

    /// `session` on `host` is the copy a resume of `old` came back as:
    /// links the two (the old one may be another host's, or only the
    /// store's) and hands the copy the conversation's title, so the
    /// panel shows one conversation that went on.
    fn continued(&mut self, host: &str, session: &str, old: &str) {
        let live = self.states.iter().find_map(|(h, st)| {
            let s = st.session(old)?;
            Some((
                h.clone(),
                RanOn::from(s),
                s.title.clone().or(s.name.clone()),
            ))
        });
        let (old_host, ran_on, title) = match live {
            Some((h, ran_on, title)) => (Some(h), ran_on, title),
            None => {
                let stored = self.reader.as_ref().and_then(|conn| {
                    store::brief(conn, old)
                        .inspect_err(|e| warn!("reading what {old} ran on: {e:#}"))
                        .ok()
                        .flatten()
                });
                let (title, ran_on) = stored.unwrap_or_default();
                (None, ran_on, title)
            }
        };
        let mut fx = Effects::default();
        let linked = self
            .states
            .get_mut(host)
            .is_some_and(|st| st.continues(session, old, &ran_on, &mut fx));
        self.flush(host, fx);
        if !linked {
            return;
        }
        info!("{session} on {host} continues {old} as a copy");
        if let Some(old_host) = old_host {
            let mut fx = Effects::default();
            if let Some(st) = self.states.get_mut(&old_host) {
                st.continued_as(old, session, &mut fx);
            }
            self.flush(&old_host, fx);
        }
        let own = self
            .states
            .get(host)
            .and_then(|st| st.session(session))
            .and_then(|s| s.title.clone());
        let title = title.map(|t| util::truncate(&t, MAX_TITLE));
        if let Some(title) = title.filter(|t| own.as_ref() != Some(t))
            && let Err(e) = self.rename(session, &title)
        {
            warn!("{session} keeps its own title: {e}");
        }
    }

    /// Links pending launches on `host` whose printed id names a live
    /// session (for a session whose hooks did not carry the launch).
    pub(super) fn link_printed(&mut self, host: &str) {
        let Some(state) = self.states.get(host) else {
            return;
        };
        let found: Vec<(String, String)> = self
            .launches
            .iter()
            .filter(|(_, s)| s.launch.host == host && s.launch.state == LaunchState::Pending)
            .filter_map(|(id, slot)| {
                let short = slot.short.as_deref()?;
                // NOTE: a continued session may come back as a copy under a new id
                let session = state.sessions().find(|s| {
                    s.activity != Activity::Gone
                        && !self.awaits_process(id, s)
                        && (s.short_id.as_deref() == Some(short) || s.id.starts_with(short))
                })?;
                Some((id.clone(), session.id.clone()))
            })
            .collect();
        for (launch, session) in found {
            self.link(host, &launch, &session);
        }
    }

    pub(super) fn settle(&mut self, launch: &str, state: LaunchState) {
        if let LaunchState::Failed { error } = &state {
            self.restart_failed(launch, error, now_ms());
        }
        let Some(slot) = self.launches.get_mut(launch) else {
            return;
        };
        if let LaunchState::Failed { error } = &state {
            warn!("launch {launch} in {}: {error}", slot.cwd);
        }
        let failed = match &state {
            LaunchState::Failed { error } => slot
                .wakes
                .clone()
                .map(|session| (slot.launch.host.clone(), session, error.clone())),
            _ => None,
        };
        slot.launch.state = state;
        let _ = self.updates.send(Update::Launch {
            launch: slot.launch.clone(),
        });
        if let Some((host, session, error)) = failed {
            let mut fx = Effects::default();
            if let Some(state) = self.states.get_mut(&host) {
                state.wake_failed(&session, &error, now_ms(), &mut fx);
            }
            self.flush(&host, fx);
        }
    }

    /// Restarts a sleeping session with `text` as its prompt: `claude --bg
    /// --resume`, which its host runs as a launch. Answers at once; a
    /// failure lands on the session (see [`Self::settle`]).
    pub(super) fn wake(
        &mut self,
        host: &str,
        session: &Session,
        text: &str,
    ) -> Result<Session, String> {
        let id = session.id.clone();
        if !self.links.contains_key(host) {
            return Err(format!("{host} is not connected"));
        }
        // NOTE: `--resume` of a job that is starting would make a copy of it
        if session.activity == Activity::Working {
            return Err("the session is waking up: send this once it has answered".into());
        }
        let workspace = session
            .workspace
            .clone()
            .ok_or("the session ran outside every ccdash workspace: attach to it on its host")?;
        info!("waking {id} on {host}");
        let launch = self.launch(LaunchReq {
            host: host.to_owned(),
            workspace,
            // NOTE: it may come back as a copy, which belongs where this one does
            project: session.project.clone(),
            // NOTE: `cwd` followed Claude's `cd`
            cwd: session
                .started_in
                .clone()
                .unwrap_or_else(|| session.cwd.clone()),
            prompt: text.to_owned(),
            model: None,
            permission_mode: None,
            effort: None,
            resume: Some(id.clone()),
            resumed: Some(Box::new(session.clone())),
            restart: false,
            issue: None,
            private: false,
        })?;
        if let Some(slot) = self.launches.get_mut(&launch.id) {
            slot.wakes = Some(id.clone());
        }
        let mut fx = Effects::default();
        let state = self.states.get_mut(host).ok_or("session vanished")?;
        state.waking(&id, text, now_ms(), &mut fx);
        let woken = state.session(&id).cloned().ok_or("session vanished")?;
        self.flush(host, fx);
        Ok(woken)
    }

    /// Fails launches the session never reported for; forgets old ones.
    pub(super) fn expire_launches(&mut self, now: i64) {
        let pending: Vec<String> = self
            .launches
            .iter()
            .filter(|(_, s)| s.launch.state == LaunchState::Pending)
            .map(|(id, _)| id.clone())
            .collect();
        for id in pending {
            if let Some(error) = self.too_late(&id, now) {
                self.settle(&id, LaunchState::Failed { error });
            }
        }
        self.launches
            .retain(|_, s| now - s.launch.at <= LAUNCH_KEEP_MS);
    }

    /// The live session `key` names on a connected host, with its host.
    fn running(&self, key: &str) -> Result<(String, Session), String> {
        let (host, s) = self
            .resolve(key)
            .ok_or_else(|| format!("no session matches {key:?}"))?;
        if s.activity == Activity::Gone {
            return Err("the session has ended".into());
        }
        if let Some(moving) = &s.moving {
            return Err(on_its_way(moving));
        }
        if !self.links.contains_key(host) {
            return Err(format!("{host} is not connected"));
        }
        Ok((host.to_owned(), s.clone()))
    }

    /// Asks the session's host to stop it; the session id to answer under.
    pub(super) fn stop(&mut self, key: &str) -> Result<String, String> {
        let (host, s) = self.running(key)?;
        info!("stopping {} on {host}", s.id);
        self.tell(
            &host,
            ToCollector::Stop {
                session: s.id.clone(),
                pid: s.pid,
                kind: s.kind,
            },
        );
        Ok(s.id)
    }

    /// Interrupts the session's turn. Open prompts are denied with Claude
    /// Code's stop (the turn ends at once); otherwise the session is marked
    /// and its collector makes the next tool hook end the turn.
    pub(super) fn interrupt(&mut self, key: &str) -> Result<Session, String> {
        let (host, s) = self.running(key)?;
        if !s.hooked {
            return Err("the session runs without hooks: interrupt it in its terminal".into());
        }
        if !matches!(s.activity, Activity::Working | Activity::Permission) {
            return Err("the session is not working".into());
        }
        if s.interrupting.is_some() {
            return Err("asked already: Claude stops at its next step".into());
        }
        let id = s.id.clone();
        // NOTE: a prompt the hub holds is no part of the turn
        let asks: Vec<String> = s
            .asks
            .iter()
            .filter(|a| !a.kind.held_by_hub())
            .map(|a| a.id.clone())
            .collect();
        info!(
            "interrupting {id} on {host} ({} open prompt(s))",
            asks.len()
        );
        let now = now_ms();
        let mut fx = Effects::default();
        if asks.is_empty() {
            let state = self.states.get_mut(&host).ok_or("session vanished")?;
            state.interrupting(&id, now, &mut fx);
            self.tell(
                &host,
                ToCollector::Interrupt {
                    session: id.clone(),
                    at: now,
                },
            );
        } else {
            for ask in &asks {
                self.answer(&host, &id, ask, &Answer::Deny { message: None }, "web")?;
            }
            let state = self.states.get_mut(&host).ok_or("session vanished")?;
            state.interrupted(&id, now, &mut fx);
        }
        self.flush(&host, fx);
        self.states[&host]
            .session(&id)
            .cloned()
            .ok_or_else(|| "session vanished".to_owned())
    }

    pub(super) fn interrupted(&mut self, host: &str, session: &str, at: i64) {
        info!("interrupted {session} on {host}");
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(host) {
            state.interrupted(session, at, &mut fx);
        }
        self.flush(host, fx);
    }

    pub(super) fn stopped(&mut self, host: &str, session: &str, error: Option<String>) {
        if let Some(launch) = self.stopping(host, session) {
            self.stopped_to_restart(&launch, error.as_deref(), now_ms());
        } else if let Some(e) = &error {
            self.close_failed(host, session, e);
        } else {
            let mut fx = Effects::default();
            if let Some(state) = self.states.get_mut(host) {
                state.stopped(session, now_ms(), &mut fx);
            }
            self.flush(host, fx);
        }
        let current = self
            .states
            .get(host)
            .and_then(|st| st.session(session))
            .cloned();
        for reply in self.stops.remove(session).unwrap_or_default() {
            let result = match (&error, &current) {
                (Some(e), _) => Err(e.clone()),
                (None, Some(s)) => Ok(s.clone()),
                (None, None) => Err("the session vanished".into()),
            };
            let _ = reply.send(result);
        }
    }

    pub(super) fn forget(&mut self, key: &str) -> Result<Session, String> {
        let (host, id) = self
            .resolve(key)
            .map(|(host, s)| (host.to_owned(), s.id.clone()))
            .ok_or_else(|| format!("no session matches {key:?}"))?;
        info!("forgetting {id} on {host}");
        let mut fx = Effects::default();
        let state = self.states.get_mut(&host).ok_or("session vanished")?;
        state.forget(&id, now_ms(), &mut fx);
        let session = state.session(&id).cloned().ok_or("session vanished")?;
        self.flush(&host, fx);
        Ok(session)
    }

    pub(super) fn open(&mut self, key: &str) -> Result<Session, String> {
        let (host, s) = self.running(key)?;
        self.tell(
            &host,
            ToCollector::Open {
                session: s.id.clone(),
            },
        );
        Ok(s)
    }
}
