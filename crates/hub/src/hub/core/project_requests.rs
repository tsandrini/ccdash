//! Projects a session asks the owner for (`project_request`): a directory
//! of the workspace added to ccdash as a project, a removed project
//! brought back, or a new one made where nothing has the name (its
//! directory on the asking session's machine, by `hub::make` as the
//! panel's New project). The hub keeps the request (`project_requests`), shows it
//! as a prompt of its own on the asking session, and holds the tool call
//! until the owner answers or the budget runs out; an answer that comes
//! later reaches the session as a message.
//!
//! The approval is the hub's and not Claude Code's permission prompt: a
//! tool Claude Code asks for passes unasked in auto mode, under
//! `bypassPermissions` or with an allow rule.
//!
//! The methods that hold an `async` block stand first, in a block of their
//! own (`docs/development.md`, "Where a change lands in a file").

use std::{path::Path, time::Duration};

use anyhow::{Result, bail};
use futures_util::future::join_all;
use serde_json::json;
use tokio::sync::{mpsc, oneshot};
use tracing::{info, warn};

use super::{Caller, Cmd, Core, GONE, HOUR_MS};
use crate::{
    actors::Actor,
    ask::Answer,
    hub::{
        make::{self, NewDir},
        projects::{self as registry, Origin, ProjectRequest, Request, RequestState, Standing},
    },
    model::{Activity, Ask, AskKind, ProjectAsk, Session, Update},
    notify::{self, Category, Note},
    projects::{self, ProjectOp, ProjectReply},
    protocol::{REQUEST_BUDGET_MS, Reply, ToCollector},
    push::Press,
    settings::{self, Scope},
    state::Effects,
    store::Store,
    util::{self, now_ms},
    visibility,
};

/// A machine connected for this long has reported the sessions it runs: a
/// request whose session it does not know is withdrawn.
const SETTLE_MS: i64 = 120_000;
/// "Claude added the project" is worth a notification this long.
const ADDED_KEEP_MS: i64 = HOUR_MS;
/// A machine asked whether it has a directory answers within this, or the
/// owner is told that it did not: the request stays open.
const LOOK_WAIT: Duration = Duration::from_secs(20);

/// A request the owner has not answered.
pub struct Held {
    request: Request,
    view: ProjectRequest,
    /// The prompt's own secret: each device's button key is made from it.
    key: String,
    /// The tool calls waiting for the answer.
    waiters: Vec<Waiter>,
    /// The owner's answer is being written.
    deciding: bool,
}

/// A `project_request` call held open.
pub struct Waiter {
    workspace: String,
    host: String,
    /// The collector's number for the call; none for a replayed one.
    call: Option<u64>,
    session: String,
    since: i64,
}

/// What became of a `project_request` before anyone had to be asked.
pub enum Opened {
    /// The name is a project already.
    Listed,
    /// The workspace lets Claude add projects: it is one now.
    Added,
    /// The owner is asked.
    Waiting(Box<(Request, ProjectRequest)>),
}

/// The owner's answer to a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Add {
        private: bool,
    },
    Restore {
        notes: bool,
    },
    /// The session's machine makes the directory, and it is a project.
    Create {
        private: bool,
    },
    Refuse {
        message: Option<String>,
    },
    /// Nothing is left to answer: the owner made it a project elsewhere
    /// (New project, the board's Restore).
    Settled,
}

impl Decision {
    /// What `answer` says to a request of `kind`, or why it does not fit.
    pub fn of(kind: ProjectAsk, answer: &Answer) -> Result<Self, String> {
        Ok(match (kind, answer) {
            (_, Answer::Deny { message }) => Self::Refuse {
                message: message
                    .as_deref()
                    .map(str::trim)
                    .filter(|m| !m.is_empty())
                    .map(|m| util::truncate(m, 500)),
            },
            (ProjectAsk::Add, Answer::Allow) => Self::Add { private: false },
            (ProjectAsk::Add, Answer::Project { private, .. }) => Self::Add {
                private: *private == Some(true),
            },
            (ProjectAsk::Restore, Answer::Allow) => Self::Restore { notes: true },
            (ProjectAsk::Restore, Answer::Project { notes, .. }) => Self::Restore {
                notes: *notes != Some(false),
            },
            (ProjectAsk::Create, Answer::Allow) => Self::Create { private: false },
            (ProjectAsk::Create, Answer::Project { private, .. }) => Self::Create {
                private: *private == Some(true),
            },
            _ => return Err("that answer doesn't fit this prompt".into()),
        })
    }
}

/// What came of a decision that was written.
#[derive(Debug, Default)]
pub struct Outcome {
    /// The notes a restore brought back.
    back: usize,
    /// What the machine said it made, for a project that was made.
    made: Option<String>,
}

/// A project a session added by itself, for the owner's notification.
pub struct Added {
    pub(super) workspace: String,
    name: String,
    session: Option<String>,
    at: i64,
}

impl Core {
    /// `Call::ProjectRequest`: answers at once when there is nothing to ask
    /// (the name is a project, or the workspace lets Claude add the
    /// directory it is), else opens the request and holds the call. A name
    /// nothing has yet is always asked for: making a project is the
    /// owner's to say, whatever the workspace lets Claude add.
    pub(super) fn project_request(
        &mut self,
        c: &Caller,
        call: Option<u64>,
        project: &str,
        why: Option<String>,
        at: i64,
    ) {
        let Some(session) = c.session.clone() else {
            return self.request_result(
                &c.host,
                call,
                Err("cannot tell which session asks".into()),
            );
        };
        let name = project.trim().to_owned();
        let known = self.dirs_of(&c.workspace).contains(&name);
        // NOTE: before its machine's first report a directory there looks like a new name
        let reported = self.dirs.contains_key(&c.host);
        if let Err(odd) = projects::dir_of(Path::new("/"), &name) {
            return self.request_result(&c.host, call, Err(odd));
        }
        // NOTE: a private project out of sight is a taken name and no more
        if !self.sight_of(c).sees(&c.workspace, Some(&name)) {
            return self.request_result(&c.host, call, Err(registry::taken(&name, &c.workspace)));
        }
        let adds: bool = self
            .settings
            .get("projects.claude_adds", &Scope::workspace(&c.workspace));
        let waiter = Waiter {
            workspace: c.workspace.clone(),
            host: c.host.clone(),
            call,
            session: session.clone(),
            since: at,
        };
        let asked = Request {
            id: match util::random_hex(8) {
                Ok(id) => id,
                Err(e) => return self.request_result(&c.host, call, Err(format!("{e:#}"))),
            },
            workspace: c.workspace.clone(),
            name: name.clone(),
            kind: ProjectAsk::Add,
            session: session.clone(),
            host: c.host.clone(),
            also: Vec::new(),
            why,
            at,
        };
        let (store, cmds) = (self.store.clone(), self.cmds.clone());
        tokio::spawn(async move {
            let result = store
                .exec(move |conn| -> Result<Opened> {
                    let kind = match registry::standing(conn, &asked.workspace, &asked.name)? {
                        Standing::Listed => return Ok(Opened::Listed),
                        Standing::None if !known && !reported => bail!(
                            "{} has not said yet which directories it has: ask again in a minute",
                            asked.host
                        ),
                        Standing::None if !known => ProjectAsk::Create,
                        Standing::None if adds => {
                            let by = Actor::Session(asked.session.clone());
                            registry::add(
                                conn,
                                &asked.workspace,
                                &asked.name,
                                &by,
                                Origin::Session,
                                at,
                            )?;
                            return Ok(Opened::Added);
                        }
                        Standing::None => ProjectAsk::Add,
                        Standing::Removed => ProjectAsk::Restore,
                    };
                    let open = registry::request_open(conn, &Request { kind, ..asked })?;
                    let view = registry::request_view(conn, &open)?;
                    Ok(Opened::Waiting(Box::new((open, view))))
                })
                .await;
            let result = match result {
                Ok(Ok(opened)) => Ok(opened),
                Ok(Err(e)) | Err(e) => Err(format!("{e:#}")),
            };
            let _ = cmds
                .send(Cmd::ProjectRequested {
                    waiter,
                    name,
                    result,
                })
                .await;
        });
    }

    /// Writes the owner's `decision` on request `id` and tells whoever
    /// waits; `reply` gets the request's session as it is afterwards.
    pub(super) fn decide_request(
        &mut self,
        id: &str,
        decision: Decision,
        by: Actor,
        reply: Option<oneshot::Sender<Result<Session, String>>>,
    ) {
        let open = match self.requests.get_mut(id) {
            None => Err(GONE),
            Some(held) if held.deciding => Err("that request is being answered"),
            Some(held) => {
                held.deciding = true;
                Ok(held)
            }
        };
        let held = match open {
            Ok(held) => held,
            Err(why) => {
                if let Some(reply) = reply {
                    let _ = reply.send(Err(why.to_owned()));
                }
                return;
            }
        };
        let request = held.request.clone();
        let (store, cmds, wanted) = (self.store.clone(), self.cmds.clone(), decision.clone());
        tokio::spawn(async move {
            let id = request.id.clone();
            // NOTE: the directory first: a request is approved only once it is there
            let made = match wanted {
                Decision::Create { private } => {
                    match make_asked(&cmds, &store, &request, private.then(|| by.clone())).await {
                        Ok(made) => made,
                        Err(why) => {
                            let why = format!("not made on {}: {why}", request.host);
                            let _ = cmds
                                .send(Cmd::ProjectDecided {
                                    id,
                                    decision,
                                    result: Err(why),
                                    reply,
                                })
                                .await;
                            return;
                        }
                    }
                }
                _ => None,
            };
            let result = store
                .exec(move |conn| -> Result<usize> {
                    let now = now_ms();
                    let tx = conn.unchecked_transaction()?;
                    let state = match wanted {
                        Decision::Refuse { .. } => RequestState::Refused,
                        _ => RequestState::Approved,
                    };
                    if !registry::request_close(&tx, &request.id, state, Some(&by), now)? {
                        bail!(GONE);
                    }
                    let (ws, name) = (&request.workspace, &request.name);
                    let asked_by = Actor::Session(request.session.clone());
                    // NOTE: how it stands now, not when it was asked for
                    let back = match (wanted, registry::standing(&tx, ws, name)?) {
                        (Decision::Refuse { .. } | Decision::Settled, _)
                        | (_, Standing::Listed) => 0,
                        (Decision::Add { private } | Decision::Create { private }, standing) => {
                            // NOTE: private before it is a project, so no session sees it for a moment
                            if private {
                                let scope = Scope::project(ws, name);
                                if let Err(e) = settings::set(
                                    &tx,
                                    visibility::SETTING,
                                    &scope,
                                    json!(true),
                                    &by,
                                    now,
                                )? {
                                    bail!("{e:?}");
                                }
                            }
                            if standing == Standing::Removed {
                                registry::restore(&tx, ws, name, false, &by, now)?;
                            } else {
                                registry::add(&tx, ws, name, &asked_by, Origin::Session, now)?;
                            }
                            0
                        }
                        (Decision::Restore { notes }, Standing::Removed) => {
                            registry::restore(&tx, ws, name, notes, &by, now)?
                        }
                        (Decision::Restore { .. }, Standing::None) => {
                            registry::add(&tx, ws, name, &asked_by, Origin::Session, now)?;
                            0
                        }
                    };
                    tx.commit()?;
                    Ok(back)
                })
                .await;
            let result = match result {
                Ok(Ok(back)) => Ok(Outcome { back, made }),
                Ok(Err(e)) | Err(e) => Err(format!("{e:#}")),
            };
            let _ = cmds
                .send(Cmd::ProjectDecided {
                    id,
                    decision,
                    result,
                    reply,
                })
                .await;
        });
    }

    /// Takes request `id` back: nobody is left to hear its answer.
    fn withdraw_request(&mut self, id: &str) {
        let Some(held) = self.requests.remove(id) else {
            return;
        };
        info!(
            "the request for the project {}/{} is withdrawn: its session ended",
            held.request.workspace, held.request.name
        );
        for w in &held.waiters {
            self.request_result(
                &w.host,
                w.call,
                Err("the request was withdrawn: its session ended".into()),
            );
        }
        self.drop_ask(&held.request);
        let _ = self.updates.send(Update::Notes {
            workspace: held.request.workspace.clone(),
        });
        let (store, id) = (self.store.clone(), id.to_owned());
        tokio::spawn(async move {
            let closed = store
                .exec(move |conn| {
                    registry::request_close(conn, &id, RequestState::Withdrawn, None, now_ms())
                })
                .await;
            if let Ok(Err(e)) | Err(e) = closed {
                warn!("withdrawing a project request: {e:#}");
            }
        });
    }

    /// Keeps who holds `request` now (another of its sessions took it over).
    fn keep_request(&self, request: &Request) {
        let (store, request) = (self.store.clone(), request.clone());
        tokio::spawn(async move {
            let kept = store
                .exec(move |conn| registry::request_sessions(conn, &request, now_ms()))
                .await;
            if let Ok(Err(e)) | Err(e) = kept {
                warn!("keeping a project request's session: {e:#}");
            }
        });
    }
}

impl Core {
    /// The requests the store holds from before this start: their prompts
    /// go back on their sessions as the machines report them.
    pub(super) fn load_requests(&mut self) {
        let Some(conn) = &self.reader else {
            return;
        };
        let pending = registry::requests_pending(conn).and_then(|list| {
            list.into_iter()
                .map(|r| Ok((registry::request_view(conn, &r)?, r)))
                .collect::<Result<Vec<_>>>()
        });
        match pending {
            Ok(list) => {
                for (view, request) in list {
                    self.hold(request, view);
                }
            }
            Err(e) => warn!("reading the project requests: {e:#}"),
        }
    }

    fn hold(&mut self, request: Request, view: ProjectRequest) -> Option<&mut Held> {
        let key = util::random_hex(16).ok()?;
        let held = self
            .requests
            .entry(request.id.clone())
            .or_insert_with(|| Held {
                request: request.clone(),
                view: view.clone(),
                key,
                waiters: Vec::new(),
                deciding: false,
            });
        held.request = request;
        held.view = view;
        Some(held)
    }

    /// The directories under `workspace` on any host that reported them.
    pub(super) fn dirs_of(&self, workspace: &str) -> std::collections::BTreeSet<String> {
        self.dirs
            .values()
            .filter_map(|dirs| dirs.get(workspace))
            .flatten()
            .cloned()
            .collect()
    }

    /// Answers a `project_request` call.
    fn request_result(&mut self, host: &str, call: Option<u64>, result: Result<Reply, String>) {
        match call {
            Some(id) => self.tell(host, ToCollector::Result { id, result }),
            None => {
                if let Err(e) = result {
                    warn!("replayed project request from {host}: {e}");
                }
            }
        }
    }

    /// What the store made of a `project_request`.
    pub(super) fn project_requested(
        &mut self,
        waiter: Waiter,
        name: &str,
        result: Result<Opened, String>,
    ) {
        match result {
            Err(e) => self.request_result(&waiter.host, waiter.call, Err(e)),
            Ok(Opened::Listed) => self.request_result(
                &waiter.host,
                waiter.call,
                Ok(Reply::Said(format!(
                    "{name} is a project in ccdash already: nothing to ask for. A note that was \
                        refused under it is taken now."
                ))),
            ),
            Ok(Opened::Added) => {
                self.project_added(&waiter.workspace, name, Some(waiter.session.clone()));
                self.request_result(
                    &waiter.host,
                    waiter.call,
                    Ok(Reply::Said(format!(
                        "{name} is a project in ccdash now (the owner lets Claude add projects \
                            here): write the note again."
                    ))),
                );
            }
            Ok(Opened::Waiting(open)) => {
                let (request, view) = *open;
                let (host, workspace) = (request.host.clone(), request.workspace.clone());
                info!(
                    "session {} asks to {} the project {}/{}",
                    waiter.session,
                    request.kind.name(),
                    request.workspace,
                    request.name
                );
                let Some(held) = self.hold(request, view) else {
                    return self.request_result(
                        &waiter.host,
                        waiter.call,
                        Err("the hub could not keep the request".into()),
                    );
                };
                held.waiters
                    .retain(|w| (w.host.as_str(), w.call) != (waiter.host.as_str(), waiter.call));
                held.waiters.push(waiter);
                self.flush(&host, Effects::default());
                let _ = self.updates.send(Update::Notes { workspace });
            }
        }
    }

    /// The prompts of the requests held for sessions on `host`, put on
    /// those that lack theirs: after every input, since a session the
    /// machine just reported has none yet.
    pub(super) fn hold_requests(&mut self, host: &str, fx: &mut Effects) {
        if self.requests.is_empty() {
            return;
        }
        let asks: Vec<(String, Ask)> = self
            .requests
            .values()
            .filter(|h| h.request.host == host)
            .map(|h| (h.request.session.clone(), ask_of(&h.view)))
            .collect();
        if let Some(state) = self.states.get_mut(host) {
            for (session, ask) in asks {
                state.hold_ask(&session, ask, fx);
            }
        }
    }

    /// Takes a request's prompt off its session.
    fn drop_ask(&mut self, request: &Request) {
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(&request.host) {
            state.remove_ask(&request.session, &registry::ask_id(&request.id), &mut fx);
        }
        self.flush(&request.host, fx);
    }

    /// Whether `session` runs on `host` as far as its machine said.
    fn runs(&self, host: &str, session: &str) -> Option<bool> {
        self.states
            .get(host)?
            .session(session)
            .map(|s| s.activity != Activity::Gone)
    }

    /// A request whose session is gone passes to the next session that
    /// asked for the same and still runs, or is withdrawn. `sure` are the
    /// requests whose session certainly ended.
    fn requests_orphaned(&mut self, ids: Vec<String>) {
        for id in ids {
            let Some(held) = self.requests.get(&id) else {
                continue;
            };
            let next = held
                .request
                .also
                .iter()
                .position(|(s, h)| self.runs(h, s) == Some(true));
            let Some(next) = next else {
                self.withdraw_request(&id);
                continue;
            };
            let old = held.request.clone();
            let Some(held) = self.requests.get_mut(&id) else {
                continue;
            };
            // NOTE: re-pointed before any flush: a flush looks for ended holders again
            let (session, host) = held.request.also.remove(next);
            held.request.session = session.clone();
            held.request.host = host.clone();
            held.view.session = session;
            held.view.host = host.clone();
            // NOTE: the ended session's own calls have nobody to hear them
            held.waiters.retain(|w| w.session != old.session);
            let request = held.request.clone();
            self.keep_request(&request);
            self.drop_ask(&old);
            self.flush(&host, Effects::default());
        }
    }

    /// After an input from `host`: the requests whose session ended there.
    pub(super) fn requests_after(&mut self, host: &str) {
        if self.requests.is_empty() {
            return;
        }
        let ended: Vec<String> = self
            .requests
            .values()
            .filter(|h| !h.deciding && h.request.host == host)
            .filter(|h| self.runs(host, &h.request.session) == Some(false))
            .map(|h| h.request.id.clone())
            .collect();
        self.requests_orphaned(ended);
    }

    /// The tick: a call that waited its budget is answered with the request
    /// still open, and a request whose machine has been back for a while
    /// without its session is withdrawn.
    pub(super) fn expire_requests(&mut self, now: i64) {
        self.added.retain(|a| now - a.at < ADDED_KEEP_MS);
        if self.requests.is_empty() {
            return;
        }
        let mut late = Vec::new();
        for held in self.requests.values_mut() {
            let (waited, waiting): (Vec<Waiter>, Vec<Waiter>) = std::mem::take(&mut held.waiters)
                .into_iter()
                .partition(|w| now - w.since >= REQUEST_BUDGET_MS);
            held.waiters = waiting;
            late.extend(waited);
        }
        for w in late {
            self.request_result(
                &w.host,
                w.call,
                Ok(Reply::Said(
                    "No answer yet: the request stays open on this session in ccdash, and the \
                        answer reaches the session with a later prompt. Carry on without the \
                        project for now."
                        .into(),
                )),
            );
        }
        let lost: Vec<String> = self
            .requests
            .values()
            .filter(|h| !h.deciding)
            .filter(|h| {
                let settled = self
                    .hosts
                    .get(&h.request.host)
                    .is_some_and(|host| host.connected && now - host.since >= SETTLE_MS);
                settled && self.runs(&h.request.host, &h.request.session) != Some(true)
            })
            .map(|h| h.request.id.clone())
            .collect();
        self.requests_orphaned(lost);
    }

    /// `host`'s link closed: its calls cannot be answered any more. The
    /// requests stay, and their answer reaches the sessions as a message.
    pub(super) fn requests_unlinked(&mut self, host: &str) {
        for held in self.requests.values_mut() {
            held.waiters.retain(|w| w.host != host);
        }
    }

    /// The owner's answer to the prompt `ask` (a request's) of a session,
    /// from the panel.
    pub(super) fn answer_request(
        &mut self,
        ask: &str,
        answer: &Answer,
        by: Actor,
        reply: oneshot::Sender<Result<Session, String>>,
    ) {
        let decision = registry::request_of_ask(ask)
            .and_then(|id| self.requests.get(id))
            .ok_or_else(|| GONE.to_owned())
            .and_then(|held| {
                Ok((
                    held.request.id.clone(),
                    Decision::of(held.request.kind, answer)?,
                ))
            });
        match decision {
            Ok((id, decision)) => self.decide_request(&id, decision, by, Some(reply)),
            Err(e) => {
                let _ = reply.send(Err(e));
            }
        }
    }

    /// The request whose prompt the pressed button's key was made for,
    /// answered when the device's token sees its session and may manage
    /// projects; none when the key is no request's.
    pub(super) fn request_button(&mut self, press: &Press) -> Option<Result<(), String>> {
        let (id, request) = self
            .requests
            .iter()
            .find(|(_, h)| press.fits(&h.key))
            .map(|(id, h)| (id.clone(), h.request.clone()))?;
        Some((|| {
            let placed = self
                .states
                .get(&request.host)
                .and_then(|st| st.session(&request.session))
                .ok_or(GONE)?;
            if !press
                .device
                .sees(placed.workspace.as_deref(), placed.project.as_deref())
                || !press
                    .device
                    .sees(Some(&request.workspace), Some(&request.name))
            {
                return Err("its token does not see the request".to_owned());
            }
            let answer = match press.action.as_str() {
                notify::PROJECT_ALLOW => Answer::Allow,
                notify::PROJECT_DENY => Answer::Deny { message: None },
                _ => return Err("unknown button".to_owned()),
            };
            let codes = notify::button_codes(&press.action).ok_or("unknown button")?;
            if let Some(code) = codes.iter().find(|code| !press.device.grant.holds(**code)) {
                return Err(format!("its token lacks {code}"));
            }
            let decision = Decision::of(request.kind, &answer)?;
            self.decide_request(&id, decision, press.device.by.clone(), None);
            Ok(())
        })())
    }

    /// What the store made of the owner's decision.
    pub(super) fn request_decided(
        &mut self,
        id: &str,
        decision: &Decision,
        result: Result<Outcome, String>,
        reply: Option<oneshot::Sender<Result<Session, String>>>,
    ) {
        let Outcome { back, made } = match result {
            Ok(outcome) => outcome,
            Err(e) => {
                // NOTE: closed meanwhile (another device answered): it is gone here too
                if e == GONE {
                    if let Some(held) = self.requests.remove(id) {
                        self.drop_ask(&held.request);
                    }
                } else if let Some(held) = self.requests.get_mut(id) {
                    // NOTE: still open: the owner answers again (a machine that did not make it)
                    held.deciding = false;
                    warn!(
                        "the request for the project {}/{} stays open: {e}",
                        held.request.workspace, held.request.name
                    );
                }
                if let Some(reply) = reply {
                    let _ = reply.send(Err(e));
                }
                return;
            }
        };
        let Some(held) = self.requests.remove(id) else {
            return;
        };
        let request = &held.request;
        let name = &request.name;
        info!(
            "the request to {} the project {}/{name}: {decision:?}",
            request.kind.name(),
            request.workspace
        );
        let said: Result<String, String> = match decision {
            Decision::Add { private: false } => Ok(format!(
                "The owner added {name} as a project in ccdash: write the note again."
            )),
            Decision::Add { private: true } => Ok(format!(
                "The owner added {name} as a private project in ccdash: only its own sessions \
                    write there."
            )),
            Decision::Restore { notes: true } => Ok(format!(
                "The owner restored the project {name} in ccdash, {back} of its notes with it: \
                    write the note again."
            )),
            Decision::Restore { notes: false } => Ok(format!(
                "The owner restored the project {name} in ccdash, without its former notes: \
                    write the note again."
            )),
            Decision::Create { private } => Ok(format!(
                "{} It is a{} project in ccdash now{}: work in its directory and file its notes \
                    under it.",
                match &made {
                    Some(made) => format!(
                        "The owner had {} make the new project {name}: {made}.",
                        request.host
                    ),
                    None => format!("The owner added {name}, whose directory is there by now."),
                },
                if *private { " private" } else { "" },
                if *private {
                    ", which only its own sessions see"
                } else {
                    ""
                },
            )),
            Decision::Settled => Ok(match request.kind {
                ProjectAsk::Create => {
                    format!("{name} is a project in ccdash now: the owner made it themselves.")
                }
                ProjectAsk::Add | ProjectAsk::Restore => {
                    format!("{name} is a project in ccdash now: write the note again.")
                }
            }),
            Decision::Refuse { message } => {
                let said = message
                    .as_deref()
                    .map(|m| format!(" (\"{m}\")"))
                    .unwrap_or_default();
                Err(match request.kind {
                    ProjectAsk::Create => format!(
                        "The owner refused: the project {name} is not made{said}. Do not ask \
                            again, and do not make its directory yourself."
                    ),
                    ProjectAsk::Add | ProjectAsk::Restore => format!(
                        "The owner refused: {name} is not a project in ccdash{said}. Do not ask \
                            again; file the note workspace-wide (an empty `project`) or leave it."
                    ),
                })
            }
        };
        for w in &held.waiters {
            self.request_result(&w.host, w.call, said.clone().map(Reply::Said));
        }
        // NOTE: a session whose call gave up waiting hears it with its next prompt
        let text = match &said {
            Ok(text) | Err(text) => format!("About your project_request: {text}"),
        };
        let asked = std::iter::once((request.session.clone(), request.host.clone()))
            .chain(request.also.iter().cloned());
        for (session, host) in asked {
            if !held.waiters.iter().any(|w| w.session == session)
                && self.runs(&host, &session) == Some(true)
            {
                self.tell_from_hub(&request.workspace, &session, &host, &text);
            }
        }
        self.drop_ask(request);
        if matches!(
            decision,
            Decision::Add { private: true } | Decision::Create { private: true }
        ) {
            self.apply_settings();
            let _ = self.updates.send(Update::Settings);
        }
        self.notes_resync(Some(request.workspace.clone()));
        if let Some(reply) = reply {
            let _ = reply.send(
                self.resolve(&request.session)
                    .map(|(_, s)| s.clone())
                    .ok_or_else(|| "the session is gone".to_owned()),
            );
        }
    }

    /// The projects of `workspace` changed in the panel: a request for
    /// what is a project by now has its answer.
    pub(super) fn requests_settle(&mut self, workspace: &str) {
        let Some(conn) = &self.reader else {
            return;
        };
        let settled: Vec<String> = self
            .requests
            .values()
            .filter(|h| !h.deciding && h.request.workspace == workspace)
            .filter(|h| {
                registry::standing(conn, workspace, &h.request.name)
                    .is_ok_and(|s| s == Standing::Listed)
            })
            .map(|h| h.request.id.clone())
            .collect();
        for id in settled {
            self.decide_request(&id, Decision::Settled, Actor::Hub, None);
        }
    }

    /// A session's write made `name` a project (the workspace lets Claude
    /// add them): the owner is told, quietly.
    pub(super) fn project_added(&mut self, workspace: &str, name: &str, session: Option<String>) {
        info!("the project {workspace}/{name} was added by a session's write");
        self.added.push(Added {
            workspace: workspace.to_owned(),
            name: name.to_owned(),
            session,
            at: now_ms(),
        });
        self.notes_resync(Some(workspace.to_owned()));
        self.refresh_notes();
    }

    /// The notifications of projects sessions added by themselves.
    pub(super) fn added_notes(&self) -> Vec<Note> {
        let private = self.private.borrow();
        self.added
            .iter()
            .map(|a| Note {
                seq: format!("project-added-{}-{}-{}", a.workspace, a.name, a.at),
                opened_at: a.at,
                focused: false,
                place: Some((a.workspace.clone(), Some(a.name.clone()))),
                private: private.holds(&a.workspace, Some(&a.name)),
                content: notify::Content {
                    title: format!("Claude added the project {}", a.name),
                    body: format!(
                        "{} is a project of {} now. Remove it on the Projects page if it should \
                            not be one.",
                        a.name, a.workspace
                    ),
                    session: a.session.clone().unwrap_or_default(),
                    url: format!("{}/projects/{}/{}", self.public_url, a.workspace, a.name),
                    secret: None,
                    buttons: Vec::new(),
                    more: false,
                    urgent: false,
                    category: Category::Permission,
                },
            })
            .collect()
    }

    /// The keys of the requests' prompts, for the notifications' buttons.
    pub(super) fn request_keys(&self) -> impl Iterator<Item = (String, &str)> {
        self.requests
            .values()
            .map(|h| (registry::ask_id(&h.request.id), h.key.as_str()))
    }

    /// The pending requests, for the Projects page.
    pub(super) fn requests_view(&self) -> Vec<ProjectRequest> {
        let mut list: Vec<ProjectRequest> =
            self.requests.values().map(|h| h.view.clone()).collect();
        list.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
        list
    }
}

/// The prompt a request shows as on its session.
fn ask_of(view: &ProjectRequest) -> Ask {
    Ask {
        id: view.ask.clone(),
        agent_id: None,
        at: view.at,
        kind: AskKind::Project {
            workspace: view.workspace.clone(),
            name: view.name.clone(),
            request: view.kind,
            why: view.why.clone(),
            removed_at: view.removed_at,
            notes: view.notes,
        },
    }
}

/// Has the machine of `request`'s session make the directory of the
/// project it asks for and lists it, when nothing has the name still.
///
/// # Returns
///
/// What the machine said it made; none when the name stands differently
/// by now (a project, or a directory the session's machine has), which the
/// decision's own write then settles.
///
/// # Errors
///
/// Why the machine did not make it, in words for the owner: not connected,
/// no answer in time, `git init` failed; or another machine has a directory
/// of the name, which may be anything. Every machine is asked, since its
/// last report can be a minute old.
async fn make_asked(
    cmds: &mpsc::Sender<Cmd>,
    store: &Store,
    request: &Request,
    private: Option<Actor>,
) -> Result<Option<String>, String> {
    let words = |e: anyhow::Error| format!("{e:#}");
    let stopped = || "hub stopped".to_owned();
    let (ws, name) = (request.workspace.clone(), request.name.clone());
    let standing = store
        .exec(move |conn| registry::standing(conn, &ws, &name))
        .await
        .and_then(|standing| standing)
        .map_err(words)?;
    if standing != Standing::None {
        return Ok(None);
    }
    let (reply, places) = oneshot::channel();
    cmds.send(Cmd::ProjectPlaces {
        workspace: request.workspace.clone(),
        name: request.name.clone(),
        reply,
    })
    .await
    .map_err(|_| stopped())?;
    let places = places.await.map_err(|_| stopped())?;
    // NOTE: what a machine last reported can be a minute old
    let looks = places.hosts.iter().filter(|h| h.connected).map(|h| {
        let (reply, facts) = oneshot::channel();
        let ask = Cmd::ProjectAsk {
            host: h.host.clone(),
            workspace: request.workspace.clone(),
            name: request.name.clone(),
            op: ProjectOp::Inspect,
            reply,
        };
        async move {
            let sent = cmds.send(ask).await.is_ok();
            let said = tokio::time::timeout(LOOK_WAIT, facts).await;
            (h.host.as_str(), sent.then_some(said))
        }
    });
    let mut elsewhere: Option<&str> = None;
    let mut own = places
        .hosts
        .iter()
        .any(|h| h.host == request.host && h.has_dir == Some(true));
    for (host, said) in join_all(looks).await {
        let said = match said.ok_or_else(stopped)? {
            Ok(said) => said.map_err(|_| stopped())?,
            Err(_) => Err(format!(
                "{host} did not answer in {} s: nothing was made",
                LOOK_WAIT.as_secs()
            )),
        };
        match said {
            Ok(ProjectReply::Facts(facts)) if facts.exists && host == request.host => own = true,
            Ok(ProjectReply::Facts(facts)) if facts.exists => elsewhere = Some(host),
            Err(why) if host == request.host => return Err(why),
            Ok(_) | Err(_) => {}
        }
    }
    if own {
        return Ok(None);
    }
    if let Some(host) = elsewhere {
        let (ws, name) = (&request.workspace, &request.name);
        return Err(format!(
            "{host} has a directory {name} in {ws} already. If it is the same project, add it \
            under Projects › New project; if not, refuse and let Claude take another name"
        ));
    }
    let new = NewDir {
        workspace: request.workspace.clone(),
        name: request.name.clone(),
        hosts: vec![request.host.clone()],
        private,
        by: Actor::Session(request.session.clone()),
        unit: places.unit,
    };
    let made = make::make(cmds, store, &new)
        .await
        .map_err(|unmade| unmade.to_string())?;
    Ok(made.into_iter().find_map(|(_, said)| said.ok()))
}
