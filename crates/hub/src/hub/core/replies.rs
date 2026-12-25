//! What the owner says to a session: the drafts of the composer and the
//! editors opened on them, a prompt shown and answered, a button pressed,
//! a title, a reply, a session resolved and closed.

use anyhow::Result;
use tracing::{info, warn};

use super::{Core, GONE, MAX_REPLY, MAX_TITLE, Pending, restarts::on_its_way};
use crate::{
    ask::{self, Answer},
    drafts,
    model::{Activity, Ask, Draft, Editing, Session, Update},
    notify, paths,
    protocol::ToCollector,
    push::Press,
    state::{Effects, StoreMsg},
    util::{self, now_ms},
    wire::Envelope,
};

impl Core {
    // ---- drafts: the panel's prompts, and editors opened on them ----

    fn publish_draft(&self, draft: &Draft) {
        let _ = self.updates.send(Update::Draft {
            draft: draft.clone(),
        });
    }

    /// The draft's text as the panel wrote it; an empty text drops it. A
    /// draft open in an editor keeps its text until the editor closes.
    pub(super) fn set_draft(&mut self, key: &str, text: String) -> Result<Draft, String> {
        drafts::check(key, &text)?;
        if let Some(e) = self.drafts.get(key).and_then(|d| d.editing.as_ref()) {
            return Err(format!(
                "the draft is open in an editor on {}; close or cancel that first",
                e.host
            ));
        }
        let now = now_ms();
        let draft = if text.trim().is_empty() {
            self.drafts.remove(key);
            self.keep_store(
                &self.host,
                StoreMsg::DraftRemove {
                    key: key.to_owned(),
                },
            );
            Draft {
                key: key.to_owned(),
                text: String::new(),
                updated_at: now,
                editing: None,
                notice: None,
            }
        } else {
            self.keep_store(
                &self.host,
                StoreMsg::Draft {
                    key: key.to_owned(),
                    text: text.clone(),
                    at: now,
                },
            );
            let draft = Draft {
                key: key.to_owned(),
                text,
                updated_at: now,
                editing: None,
                notice: None,
            };
            self.drafts.insert(key.to_owned(), draft.clone());
            draft
        };
        self.publish_draft(&draft);
        Ok(draft)
    }

    pub(super) fn edit_draft(
        &mut self,
        key: &str,
        host: &str,
        text: String,
    ) -> Result<Draft, String> {
        drafts::check(key, &text)?;
        if !self.links.contains_key(host) {
            return Err(format!("{host} is not connected"));
        }
        if !self.hosts.get(host).is_some_and(|h| h.features.edit) {
            return Err(format!(
                "{host} does not open an editor from the panel (`[edit] command` is off)"
            ));
        }
        if let Some(e) = self.drafts.get(key).and_then(|d| d.editing.as_ref()) {
            return Err(format!(
                "the draft is open in an editor on {} already",
                e.host
            ));
        }
        let id = util::random_hex(8).map_err(|e| format!("{e:#}"))?;
        let now = now_ms();
        self.keep_store(
            &self.host,
            StoreMsg::Draft {
                key: key.to_owned(),
                text: text.clone(),
                at: now,
            },
        );
        let draft = Draft {
            key: key.to_owned(),
            text: text.clone(),
            updated_at: now,
            editing: Some(Editing {
                id: id.clone(),
                host: host.to_owned(),
                since: now,
            }),
            notice: None,
        };
        self.drafts.insert(key.to_owned(), draft.clone());
        info!("edit {id}: draft {key} opens on {host}");
        self.tell(
            host,
            ToCollector::Edit {
                id,
                key: key.to_owned(),
                text,
            },
        );
        self.publish_draft(&draft);
        Ok(draft)
    }

    pub(super) fn cancel_edit(&mut self, key: &str) -> Result<Draft, String> {
        let Some(e) = self.drafts.get(key).and_then(|d| d.editing.clone()) else {
            return Err("no editor is open on that draft".into());
        };
        self.tell(&e.host, ToCollector::EditCancel { id: e.id.clone() });
        self.cancelled_edits.insert(e.id);
        self.settle_edit(key, None, Some("cancelled".into()));
        self.drafts
            .get(key)
            .cloned()
            .ok_or_else(|| "the draft is gone".into())
    }

    /// What `host`'s editor made of edit `id`: the text when it saved, a
    /// notice when it did not. A result for an edit the hub no longer waits
    /// on (cancelled, or another one opened since) is dropped, except text
    /// for a draft with no editor at all: the hub restarted, or the machine
    /// was away, meanwhile, and the text is still the owner's.
    pub(super) fn edited(
        &mut self,
        host: &str,
        id: &str,
        key: &str,
        text: Option<String>,
        error: Option<String>,
    ) {
        if !drafts::valid_key(key) {
            warn!("edit {id} from {host}: {key:?} is not a draft key");
            return;
        }
        if self.cancelled_edits.remove(id) {
            info!("edit {id} from {host}: dropped, it was cancelled");
            return;
        }
        match self.drafts.get(key).and_then(|d| d.editing.as_ref()) {
            Some(e) if e.id == id => {}
            Some(e) => {
                info!("edit {id} from {host}: dropped, edit {} is open now", e.id);
                return;
            }
            None if text.is_some() => info!("edit {id} from {host}: late text taken"),
            None => return,
        }
        match (&text, &error) {
            (Some(_), _) => info!("edit {id}: saved"),
            (None, Some(e)) => info!("edit {id}: {e}"),
            (None, None) => info!("edit {id}: closed without text"),
        }
        self.settle_edit(key, text, error);
    }

    /// Closes the editor state of draft `key`, with the new text or why
    /// there is none.
    pub(super) fn settle_edit(&mut self, key: &str, text: Option<String>, notice: Option<String>) {
        let now = now_ms();
        let Some(draft) = self.drafts.get_mut(key) else {
            return;
        };
        draft.editing = None;
        draft.notice = notice;
        if let Some(text) = text {
            if text.chars().count() > drafts::MAX_TEXT {
                draft.notice = Some(format!(
                    "the editor's text is longer than {} characters; the draft kept the old one",
                    drafts::MAX_TEXT
                ));
            } else {
                draft.text = text;
                draft.updated_at = now;
            }
        }
        let draft = draft.clone();
        if draft.text.trim().is_empty() {
            self.drafts.remove(key);
            self.keep_store(
                &self.host,
                StoreMsg::DraftRemove {
                    key: key.to_owned(),
                },
            );
        } else {
            self.keep_store(
                &self.host,
                StoreMsg::Draft {
                    key: key.to_owned(),
                    text: draft.text.clone(),
                    at: draft.updated_at,
                },
            );
        }
        self.publish_draft(&draft);
    }

    pub(super) fn channel(&mut self, host: &str, pid: u32, up: bool) {
        if up {
            self.channels.insert((host.to_owned(), pid));
        } else {
            self.channels.remove(&(host.to_owned(), pid));
        }
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(host) {
            state.channel(pid, up, &mut fx);
        }
        self.flush(host, fx);
    }

    /// Shows the prompt in `env` under the collector's `id` and keeps what
    /// answering it needs, or lets the hook go.
    pub(super) fn open_ask(&mut self, host: &str, id: String, env: &Envelope) {
        let mut fx = Effects::default();
        let shown = self.states.get_mut(host).and_then(|state| {
            state.apply(env, &mut fx);
            let session = env.payload["session_id"].as_str()?.to_owned();
            let (kind, input, updates) = ask::parse(&env.payload);
            let key = util::random_hex(16).ok()?;
            let ask = Ask {
                id: id.clone(),
                agent_id: env.payload["agent_id"].as_str().map(str::to_owned),
                at: env.ts,
                kind,
            };
            state.add_ask(&session, ask, &mut fx).then_some(Pending {
                host: host.to_owned(),
                session,
                key,
                input,
                updates,
            })
        });
        match shown {
            Some(pending) => {
                self.pending.insert(id, pending);
            }
            None => self.tell(host, ToCollector::AskRelease { id }),
        }
        self.flush(host, fx);
    }

    pub(super) fn answer_session(
        &mut self,
        key: &str,
        ask: &str,
        answer: &Answer,
        via: &str,
    ) -> Result<Session, String> {
        // NOTE: the owner's alone: a session could answer its own request from its machine
        if crate::hub::projects::request_of_ask(ask).is_some() {
            return Err(
                "a project request is answered in the panel or from its notification".into(),
            );
        }
        let (host, id) = self
            .resolve(key)
            .map(|(host, s)| (host.to_owned(), s.id.clone()))
            .ok_or_else(|| format!("no session matches {key:?}"))?;
        self.answer(&host, &id, ask, answer, via)?;
        self.states[&host]
            .session(&id)
            .cloned()
            .ok_or_else(|| GONE.to_owned())
    }

    /// Hands the decision for `answer` to the collector whose hook holds
    /// ask `id`.
    pub(super) fn answer(
        &mut self,
        host: &str,
        session: &str,
        id: &str,
        answer: &Answer,
        via: &str,
    ) -> Result<(), String> {
        let decision = {
            let state = self.states.get(host).ok_or(GONE)?;
            let p = self
                .pending
                .get(id)
                .filter(|p| p.session == session && p.host == host)
                .ok_or(GONE)?;
            let ask = state.ask(session, id).ok_or(GONE)?;
            ask::decision(&ask.kind, &p.input, &p.updates, answer)?
        };
        if !self.links.contains_key(host) {
            return Err(format!("{host} is not connected"));
        }
        self.pending.remove(id);
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(host) {
            state.answered(session, id, answer, via, now_ms(), &mut fx);
        }
        self.tell(
            host,
            ToCollector::Decision {
                id: id.to_owned(),
                decision,
            },
        );
        self.flush(host, fx);
        Ok(())
    }

    /// Answers the ask the pressed button's key was made for: one of this
    /// device's own, checked now against what its token holds and sees.
    pub(super) fn button(&mut self, press: &Press) -> Result<(), String> {
        if let Some(answered) = self.request_button(press) {
            return answered;
        }
        let (id, host, session) = self
            .pending
            .iter()
            .find(|(_, p)| press.fits(&p.key))
            .map(|(id, p)| (id.clone(), p.host.clone(), p.session.clone()))
            .ok_or("no open prompt has this key")?;
        let state = self.states.get(&host).ok_or(GONE)?;
        let placed = state.session(&session).ok_or(GONE)?;
        if !press
            .device
            .sees(placed.workspace.as_deref(), placed.project.as_deref())
        {
            return Err("its token does not see the session".into());
        }
        let codes = notify::button_codes(&press.action).ok_or("unknown button")?;
        if let Some(code) = codes.iter().find(|code| !press.device.grant.holds(**code)) {
            return Err(format!("its token lacks {code}"));
        }
        let ask = state.ask(&session, &id).ok_or(GONE)?;
        let answer = Answer::from_button(&ask.kind, &press.action).ok_or("unknown button")?;
        self.answer(&host, &session, &id, &answer, "notification")
    }

    /// Validates `title`, shows it and has the collector queue it for the
    /// session's next prompt.
    pub(super) fn rename(&mut self, key: &str, title: &str) -> Result<Session, String> {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            return Err("the title is empty".into());
        }
        if title.chars().count() > MAX_TITLE {
            return Err(format!("titles are at most {MAX_TITLE} characters"));
        }
        let (host, id) = self
            .resolve(key)
            .map(|(host, s)| (host.to_owned(), s.id.clone()))
            .ok_or_else(|| format!("no session matches {key:?}"))?;
        if !paths::plain_session_id(&id) {
            return Err("unusual session id".into());
        }
        if !self.links.contains_key(&host) {
            return Err(format!("{host} is not connected"));
        }
        let mut fx = Effects::default();
        let state = self.states.get_mut(&host).ok_or("session vanished")?;
        state.rename(&id, &title, &mut fx)?;
        let session = state.session(&id).cloned().ok_or("session vanished")?;
        self.tell(&host, ToCollector::Title { session: id, title });
        self.flush(&host, fx);
        Ok(session)
    }

    /// Passes `text` to the session through the collector that runs its
    /// channel and shows it as queued until Claude takes it; `resolve`
    /// marks the session resolved with it (`text` is the wrap-up prompt).
    pub(super) fn reply(
        &mut self,
        key: &str,
        text: &str,
        resolve: bool,
    ) -> Result<Session, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("the message is empty".into());
        }
        if text.chars().count() > MAX_REPLY {
            return Err(format!("messages are at most {MAX_REPLY} characters"));
        }
        let (host, s) = self
            .resolve(key)
            .ok_or_else(|| format!("no session matches {key:?}"))?;
        if s.activity == Activity::Gone {
            return Err("the session has ended".into());
        }
        if let Some(moving) = &s.moving {
            return Err(on_its_way(moving));
        }
        if resolve && s.resolved.is_some() {
            return Err("the session is resolved already: it closes after its wrap-up".into());
        }
        if s.asleep {
            if resolve {
                return Err("the session is asleep: send it a message first, or kill it".into());
            }
            let (host, s) = (host.to_owned(), s.clone());
            return self.wake(&host, &s, text);
        }
        let (host, id) = (host.to_owned(), s.id.clone());
        let pid = s
            .pid
            .filter(|_| s.channel)
            .filter(|pid| self.channels.contains(&(host.clone(), *pid)))
            .ok_or(
                "the session runs without the ccdash channel; restart it with `claude --resume`",
            )?;
        if !self.links.contains_key(&host) {
            return Err(format!("{host} is not connected"));
        }
        let mut fx = Effects::default();
        let state = self.states.get_mut(&host).ok_or("session vanished")?;
        let now = now_ms();
        state.sent_reply(&id, text, now, &mut fx);
        if resolve {
            info!("resolving {id} on {host}");
            state.mark_resolved(&id, now, &mut fx);
        }
        let session = state.session(&id).cloned().ok_or("session vanished")?;
        self.tell(
            &host,
            ToCollector::Say {
                pid,
                text: text.to_owned(),
            },
        );
        self.flush(&host, fx);
        Ok(session)
    }

    /// Takes the session's resolved mark back: it stays open after its
    /// wrap-up.
    pub(super) fn keep_open(&mut self, key: &str) -> Result<Session, String> {
        let (host, id) = self
            .resolve(key)
            .map(|(host, s)| (host.to_owned(), s.id.clone()))
            .ok_or_else(|| format!("no session matches {key:?}"))?;
        let mut fx = Effects::default();
        let state = self.states.get_mut(&host).ok_or("session vanished")?;
        if !state.keep_open(&id, now_ms(), &mut fx) {
            return Err("the session is not marked resolved".into());
        }
        let session = state.session(&id).cloned().ok_or("session vanished")?;
        self.flush(&host, fx);
        Ok(session)
    }

    /// Closes a resolved session whose wrap-up turn ended, as Kill does;
    /// when that cannot start, the session is back on your turn with why.
    pub(super) fn close_resolved(&mut self, host: &str, id: &str) {
        let Some(s) = self.states.get(host).and_then(|st| st.session(id)) else {
            return;
        };
        let stop = ToCollector::Stop {
            session: s.id.clone(),
            pid: s.pid,
            kind: s.kind,
        };
        if self.links.contains_key(host) {
            info!("closing {id} on {host}: resolved and wrapped up");
            self.tell(host, stop);
        } else {
            self.close_failed(host, id, &format!("{host} is not connected"));
        }
    }

    pub(super) fn close_failed(&mut self, host: &str, id: &str, error: &str) {
        warn!("closing {id} on {host} after its wrap-up: {error}");
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(host) {
            state.close_failed(id, error, now_ms(), &mut fx);
        }
        self.flush(host, fx);
    }
}
