//! A session that goes on with something changed: on another machine, on
//! another model, effort or permission mode, all one operation. Its
//! process is stopped, what it wrote travels (when the machine changes),
//! and Claude Code is started with it again, under the same id.
//!
//! Also what the hub makes of a session that turns up on another machine,
//! moved from the panel or by hand in two terminals ([`Core::arrive`]).
//!
//! No `async` here (`docs/development.md`, "Where a change lands in a
//! file").

use tracing::{info, warn};

use super::{Core, Input, LAUNCH_WAIT_MS, LaunchReq, MAX_TITLE, MINUTE_MS};
use crate::{
    actions::PERMISSION_MODES,
    model::{Activity, Kind, LaunchState, MoveStep, Moving, Session},
    protocol::{RESTARTS, ToCollector, Was},
    state::{Departed, Effects, RanOn},
    store, util,
};

/// A host that does not answer a stop, or whether its files are in step,
/// within this is not waited for any longer.
const STEP_WAIT_MS: i64 = MINUTE_MS;
/// A prompt this recent went through the guard while the hub was there;
/// an older one ran while the link was down, whatever the guard says now.
const GUARDED_MS: i64 = 15_000;

/// What the chat of a session is told once it goes on with something
/// changed ([`State::arrived`](crate::state::State::arrived)).
#[derive(Debug, Clone)]
pub(super) struct Seam {
    from: Departed,
    to: RanOn,
    /// The units of the workspace sync that were not in step.
    behind: Vec<String>,
}

/// The way of a running session to its new start.
#[derive(Debug)]
pub(super) struct Restart {
    /// The machine it is stopped on.
    from: String,
    step: Step,
    /// When the step began.
    since: i64,
    /// What starts it again, held back until its turn.
    start: Option<Box<ToCollector>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Stopping,
    /// The machine it leaves hands over what it wrote.
    Sending,
    /// The machine it goes to fetches that.
    Fetching,
    Starting,
}

impl Step {
    fn shown(self) -> MoveStep {
        match self {
            Self::Stopping => MoveStep::Stopping,
            Self::Sending | Self::Fetching => MoveStep::Syncing,
            Self::Starting => MoveStep::Starting,
        }
    }
}

/// How a session that goes on is started, from what it was and what was
/// picked for it.
pub(super) struct GoesOn {
    pub name: Option<String>,
    pub was: Was,
    pub permission_mode: Option<String>,
    /// None when nothing about it changes.
    pub seam: Option<Seam>,
}

impl Core {
    /// What of the resumed session's own goes into its start: its title,
    /// and what was not picked.
    pub(super) fn goes_on(&self, req: &LaunchReq) -> GoesOn {
        let Some(s) = req.resumed.as_deref() else {
            return GoesOn {
                name: None,
                was: Was::default(),
                permission_mode: req.permission_mode.clone(),
                seam: None,
            };
        };
        let changes = req.restart
            || s.host != req.host
            || req.model.is_some()
            || req.effort.is_some()
            || req.permission_mode.is_some();
        let kept = || {
            s.permission_mode
                .clone()
                .filter(|m| changes && PERMISSION_MODES.contains(&m.as_str()))
        };
        let mut to = RanOn::from(s);
        if let Some(value) = &req.model {
            let listed = self
                .models
                .get(&req.host)
                .into_iter()
                .flatten()
                .find(|m| &m.value == value);
            to.model = Some(listed.map_or_else(|| value.clone(), |m| m.label.clone()));
            to.model_id = listed
                .and_then(|m| m.resolved.clone())
                .or_else(|| Some(value.clone()));
        }
        if req.effort.is_some() {
            to.effort.clone_from(&req.effort);
        }
        GoesOn {
            name: s
                .title
                .as_ref()
                .or(s.name.as_ref())
                .filter(|_| changes)
                .map(|title| util::truncate(title, MAX_TITLE)),
            was: Was::from(s),
            permission_mode: req.permission_mode.clone().or_else(kept),
            seam: changes.then(|| Seam {
                from: Departed::from(s),
                to,
                behind: Vec::new(),
            }),
        }
    }

    /// The machine a session to restart is stopped on, or why it is not
    /// restarted; asked before anything is stopped. None when no machine
    /// has it open: there is nothing to stop.
    pub(super) fn restartable(&self, req: &LaunchReq) -> Result<Option<String>, String> {
        let Some(id) = req.resume.as_deref() else {
            return Ok(None);
        };
        let moves_or_idles = req.prompt.trim().is_empty()
            || req.resumed.as_ref().is_some_and(|s| s.host != req.host);
        let theirs = self.hosts.get(&req.host).and_then(|h| h.protocol);
        if moves_or_idles && theirs.is_none_or(|v| v < RESTARTS) {
            return Err(format!(
                "ccdash on {} is too old to take the session over: update it there first",
                req.host
            ));
        }
        if !req.restart {
            return Ok(None);
        }
        let Some((from, s)) = self
            .preferred(id)
            .filter(|(_, s)| s.activity != Activity::Gone)
        else {
            return Ok(None);
        };
        if let Some(moving) = &s.moving {
            return Err(on_its_way(moving));
        }
        if s.private_chat {
            return Err("a private chat stays as it was started".into());
        }
        if s.asleep && s.activity == Activity::Working {
            return Err("the session is waking up: try again once it has answered".into());
        }
        if s.kind != Kind::Background && from == req.host {
            return Err(
                "only a background session restarts on its machine from here: change it in its \
                terminal"
                    .into(),
            );
        }
        if s.holds() && !self.links.contains_key(from) {
            return Err(format!(
                "{from} is not connected, so the session cannot be stopped there. If it is \
                closed on {from}, Forget it and then resume it on {}.",
                req.host
            ));
        }
        Ok(Some(from.to_owned()))
    }

    /// Begins the restart of launch `launch`, whose session is open on
    /// `from`; `start` goes out once the session is stopped and, on its
    /// way to another machine, its files are there.
    pub(super) fn restart(&mut self, launch: &str, from: String, start: ToCollector, now: i64) {
        let Some(slot) = self.launches.get_mut(launch) else {
            return;
        };
        let id = slot.launch.resume.clone().unwrap_or_default();
        slot.restart = Some(Restart {
            from: from.clone(),
            step: Step::Stopping,
            since: now,
            start: Some(Box::new(start)),
        });
        // NOTE: a sleeping one has no process: nothing to stop, and its machine may be away
        let runs = self
            .states
            .get(&from)
            .and_then(|st| st.session(&id))
            .is_some_and(Session::holds);
        if runs {
            self.enter(launch, Step::Stopping, now);
        } else {
            self.at_rest(launch, now);
        }
    }

    /// The session of `launch` has no process any more.
    fn at_rest(&mut self, launch: &str, now: i64) {
        let Some((from, to, id)) = self.way_of(launch) else {
            return;
        };
        let mut fx = Effects::default();
        let mut waiting = None;
        if let Some(state) = self.states.get_mut(&from) {
            // NOTE: marked first, so that no poll in between ends it
            state.rest(&id, now, &mut fx);
            waiting = state.session(&id).map(Departed::from);
        }
        self.flush(&from, fx);
        if let Some(seam) = self
            .launches
            .get_mut(launch)
            .and_then(|slot| slot.seam.as_mut())
            && let Some(waiting) = waiting
        {
            seam.from = waiting;
        }
        let next = if from == to {
            Step::Starting
        } else {
            Step::Sending
        };
        self.enter(launch, next, now);
    }

    /// Does what `step` of the restart begins with.
    fn enter(&mut self, launch: &str, step: Step, now: i64) {
        let Some((from, to, id)) = self.way_of(launch) else {
            return;
        };
        let speaks = |core: &Self, host: &str| {
            core.links.contains_key(host)
                && core
                    .hosts
                    .get(host)
                    .and_then(|h| h.protocol)
                    .is_some_and(|v| v >= RESTARTS)
        };
        // NOTE: a machine that is away has handed over what it could before
        let step = match step {
            Step::Sending if !speaks(self, &from) => Step::Fetching,
            step => step,
        };
        let Some(slot) = self.launches.get_mut(launch) else {
            return;
        };
        let since = slot.launch.at;
        let Some(restart) = slot.restart.as_mut() else {
            return;
        };
        restart.step = step;
        restart.since = now;
        let start = (step == Step::Starting)
            .then(|| restart.start.take())
            .flatten();
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(&from) {
            let moving = Moving {
                to: to.clone(),
                step: step.shown(),
                since,
            };
            state.set_moving(&id, Some(moving), &mut fx);
        }
        self.flush(&from, fx);
        let settle = || ToCollector::Settle {
            launch: launch.to_owned(),
        };
        match step {
            Step::Stopping => {
                info!("launch {launch}: stopping {id} on {from}, it goes on on {to}");
                let stop = self
                    .states
                    .get(&from)
                    .and_then(|st| st.session(&id))
                    .map(|s| ToCollector::Stop {
                        session: id.clone(),
                        pid: s.pid,
                        kind: s.kind,
                    });
                if let Some(stop) = stop {
                    self.tell(&from, stop);
                }
            }
            Step::Sending => self.tell(&from, settle()),
            Step::Fetching => self.tell(&to, settle()),
            Step::Starting => {
                if let Some(start) = start {
                    self.tell(&to, *start);
                }
            }
        }
    }

    /// Where the restarted session of `launch` comes from and goes to, and
    /// its id.
    fn way_of(&self, launch: &str) -> Option<(String, String, String)> {
        let slot = self.launches.get(launch)?;
        let restart = slot.restart.as_ref()?;
        Some((
            restart.from.clone(),
            slot.launch.host.clone(),
            slot.launch.resume.clone()?,
        ))
    }

    /// The restart that waits for `session` to be stopped on `host`.
    pub(super) fn stopping(&self, host: &str, session: &str) -> Option<String> {
        self.launches
            .iter()
            .find(|(_, slot)| {
                slot.launch.state == LaunchState::Pending
                    && slot.launch.resume.as_deref() == Some(session)
                    && slot
                        .restart
                        .as_ref()
                        .is_some_and(|r| r.from == host && r.step == Step::Stopping)
            })
            .map(|(launch, _)| launch.clone())
    }

    /// The host answered the stop of a restart.
    pub(super) fn stopped_to_restart(&mut self, launch: &str, error: Option<&str>, now: i64) {
        match error {
            Some(error) => self.settle(
                launch,
                LaunchState::Failed {
                    error: format!("the session was not stopped, so nothing changed: {error}"),
                },
            ),
            None => self.at_rest(launch, now),
        }
    }

    /// `host` is in step, or was not in time (`behind`): on with it.
    pub(super) fn files_settled(
        &mut self,
        host: &str,
        launch: &str,
        behind: Vec<String>,
        now: i64,
    ) {
        let Some((from, to, _)) = self.way_of(launch) else {
            return;
        };
        let Some(slot) = self
            .launches
            .get_mut(launch)
            .filter(|slot| slot.launch.state == LaunchState::Pending)
        else {
            return;
        };
        let next = match slot.restart.as_ref().map(|r| r.step) {
            Some(Step::Sending) if host == from => Step::Fetching,
            Some(Step::Fetching) if host == to => Step::Starting,
            _ => return,
        };
        if let Some(seam) = &mut slot.seam {
            seam.behind.extend(behind);
            seam.behind.sort();
            seam.behind.dedup();
        }
        self.enter(launch, next, now);
    }

    /// Whether launch `launch` has waited too long at `now`; a restart
    /// that waited for files goes on without them.
    pub(super) fn too_late(&mut self, launch: &str, now: i64) -> Option<String> {
        let slot = self.launches.get(launch)?;
        let Some(restart) = &slot.restart else {
            return (now - slot.launch.at > LAUNCH_WAIT_MS).then(|| no_report(slot.short.as_ref()));
        };
        let waited = now - restart.since;
        match restart.step {
            Step::Stopping if waited > STEP_WAIT_MS => Some(format!(
                "{} did not answer the stop: the session was not restarted",
                restart.from
            )),
            Step::Starting if waited > LAUNCH_WAIT_MS => Some(no_report(slot.short.as_ref())),
            Step::Sending | Step::Fetching if waited > STEP_WAIT_MS => {
                let next = if restart.step == Step::Sending {
                    Step::Fetching
                } else {
                    Step::Starting
                };
                warn!("launch {launch}: no word whether the files are in step, on without it");
                self.enter(launch, next, now);
                None
            }
            _ => None,
        }
    }

    /// The restart of `launch` failed with `error`: the session is where
    /// it was.
    pub(super) fn restart_failed(&mut self, launch: &str, error: &str, now: i64) {
        let Some((from, to, id)) = self.way_of(launch) else {
            return;
        };
        let runs_on = self
            .launches
            .get(launch)
            .and_then(|slot| slot.restart.as_ref())
            .is_some_and(|r| r.step == Step::Stopping);
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(&from) {
            if runs_on {
                state.set_moving(&id, None, &mut fx);
            } else {
                let what = if from == to {
                    "restarting it".to_owned()
                } else {
                    format!("moving it to {to}")
                };
                state.move_failed(&id, &format!("{what} failed: {error}"), now, &mut fx);
            }
        }
        self.flush(&from, fx);
    }

    /// The session of `launch` reported as `session`: what it left behind
    /// where it was goes.
    pub(super) fn restarted(&mut self, launch: &str, session: &str, now: i64) {
        let Some((from, to, id)) = self.way_of(launch) else {
            return;
        };
        if session != id {
            // NOTE: it went on as a copy (its old job had to stay): the original is over
            let mut fx = Effects::default();
            if let Some(state) = self.states.get_mut(&from) {
                state.set_moving(&id, None, &mut fx);
                state.replaced(&id, now, &mut fx);
            }
            self.flush(&from, fx);
        }
        if from != to {
            self.tell(&from, ToCollector::Left { session: id });
        }
    }

    /// Whether `launch` waits for its session's new process: until then
    /// the session its host lists is the stopped one.
    pub(super) fn awaits_process(&self, launch: &str, s: &Session) -> bool {
        self.launches
            .get(launch)
            .is_some_and(|slot| slot.restart.is_some())
            && !s.holds()
    }

    /// Looks at what `host` reports before it is applied. None when it is
    /// not to be: a prompt the guard turned away, which never ran. Else the
    /// sessions that may have come to `host` with it, and when.
    pub(super) fn before(&mut self, host: &str, input: &mut Input) -> Option<Vec<(String, i64)>> {
        match input {
            Input::Envelope(env) => {
                let Some(id) = env.payload["session_id"].as_str() else {
                    return Some(Vec::new());
                };
                let prompt = env.payload["hook_event_name"] == "UserPromptSubmit";
                if prompt
                    && util::now_ms() - env.ts < GUARDED_MS
                    && let Some((other, _)) = self.holder(host, id)
                {
                    info!("a prompt for {id} on {host} did not run: it is open on {other}");
                    return None;
                }
                let opened = (id.to_owned(), env.ts);
                self.forget_old_copy(host, &opened.0);
                Some(vec![opened])
            }
            Input::Agents(list, now, _) => {
                // NOTE: Claude Code lists a finished job for good, also of a session that went on elsewhere
                list.retain(|e| !(e.asleep() && self.left_behind(host, &e.session_id)));
                let running: Vec<(String, i64)> = list
                    .iter()
                    .filter(|e| e.pid.is_some())
                    .filter(|e| self.on.get(&e.session_id).is_none_or(|on| on != host))
                    .map(|e| (e.session_id.clone(), *now))
                    .collect();
                for (id, _) in &running {
                    self.forget_old_copy(host, id);
                }
                Some(running)
            }
            _ => Some(Vec::new()),
        }
    }

    /// Whether `id` went on on another machine and `host` only has what it
    /// left there.
    fn left_behind(&self, host: &str, id: &str) -> bool {
        self.on.get(id).is_some_and(|on| on != host)
            && self
                .states
                .get(host)
                .and_then(|st| st.session(id))
                .is_none_or(|s| s.activity == Activity::Gone)
    }

    /// Drops what `host` still remembers of a session that has been on
    /// another machine since: it comes back as the store has it by now.
    fn forget_old_copy(&mut self, host: &str, id: &str) {
        if self.left_behind(host, id)
            && let Some(state) = self.states.get_mut(host)
        {
            state.drop_copy(id);
        }
    }

    /// Session `id` reported from `host` at `ts` (that host's clock): when
    /// it runs there and was on another machine until now, or starts again
    /// with something changed, its chat is told and its copy elsewhere is
    /// over. Nothing while another machine still runs it.
    pub(super) fn arrive(&mut self, host: &str, id: &str, ts: i64) {
        let here = self
            .states
            .get(host)
            .and_then(|st| st.session(id))
            .is_some_and(Session::holds);
        if !here || self.holder(host, id).is_some() {
            return;
        }
        let seam = self
            .launches
            .values_mut()
            .filter(|slot| {
                slot.launch.host == host
                    && slot.launch.state == LaunchState::Pending
                    && slot.launch.resume.as_deref() == Some(id)
                    && slot
                        .restart
                        .as_ref()
                        .is_none_or(|r| r.step == Step::Starting)
            })
            .find_map(|slot| slot.seam.take());
        let was_on = self
            .on
            .insert(id.to_owned(), host.to_owned())
            .filter(|on| on != host);
        let seam = match (seam, was_on) {
            (Some(seam), _) => seam,
            (None, Some(old)) => {
                let from = self.departed(&old, id);
                Seam {
                    to: from.ran_on.clone(),
                    from,
                    behind: Vec::new(),
                }
            }
            (None, None) => return,
        };
        if seam.from.host == host {
            info!("{id} goes on on {host} with something changed");
        } else {
            info!("{id} goes on on {host}, it was on {}", seam.from.host);
        }
        // NOTE: before that copy is cleared
        let last = self
            .states
            .get(&seam.from.host)
            .filter(|_| seam.from.host != host)
            .and_then(|st| st.session(id))
            .cloned();
        let others: Vec<String> = self
            .states
            .iter()
            .filter(|(h, st)| h.as_str() != host && st.session(id).is_some())
            .map(|(h, _)| h.clone())
            .collect();
        for other in others {
            let mut fx = Effects::default();
            if let Some(state) = self.states.get_mut(&other) {
                state.left(id, ts, &mut fx);
            }
            self.flush(&other, fx);
        }
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(host) {
            if let Some(last) = &last {
                state.take_over(id, last, &mut fx);
            }
            // NOTE: a moment earlier, so the seam leads what the report itself put into the chat
            state.arrived(id, &seam.from, &seam.to, &seam.behind, ts - 1, &mut fx);
        }
        self.flush(host, fx);
    }

    /// What is known of session `id` as `old` had it.
    fn departed(&self, old: &str, id: &str) -> Departed {
        if let Some(s) = self.states.get(old).and_then(|st| st.session(id)) {
            return Departed::from(s);
        }
        let ran_on = self
            .reader
            .as_ref()
            .and_then(|conn| {
                store::brief(conn, id)
                    .inspect_err(|e| warn!("reading what {id} ran on: {e:#}"))
                    .ok()
                    .flatten()
            })
            .map(|(_, ran_on)| ran_on)
            .unwrap_or_default();
        Departed {
            host: old.to_owned(),
            ran_on,
            waiting: None,
        }
    }
}

/// Why nothing is asked of a session on its way.
pub(super) fn on_its_way(moving: &Moving) -> String {
    format!(
        "the session is on its way to go on on {}: wait until it is there",
        moving.to
    )
}

fn no_report(short: Option<&String>) -> String {
    match short {
        Some(short) => format!("started as {short}, but the session never reported"),
        None => "the host did not answer".into(),
    }
}
