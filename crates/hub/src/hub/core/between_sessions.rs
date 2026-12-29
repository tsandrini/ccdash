//! What sessions know of each other: the messages one leaves for another
//! (and the owner's from the panel), the inbox, the claims.
//!
//! The methods that hold an `async` block stand first, in a block of their
//! own: a line added above one of them has the next build write the crate's
//! async code again, a line added below them does not
//! (`docs/development.md`, "Where a change lands in a file").

use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use tokio::sync::oneshot;
use tracing::warn;

use super::{Caller, ClaimSpec, Cmd, Core, MINUTE_MS, session_ref};
use crate::{
    claims, messages,
    model::{Activity, Claim, Message},
    protocol::Reply,
    state::{Effects, PREVIEW_LEN},
    util::now_ms,
    worktrees,
};

impl Core {
    /// Stores a message for `target` (session id and host), found through
    /// `find` on the sessions table when the live state has no such
    /// session; refreshes the recipient's inbox.
    fn store_message(
        &self,
        target: Option<(String, String)>,
        find: Option<Finder>,
        out: Stored,
        at: i64,
        done: impl FnOnce(Result<Message, String>) + Send + 'static,
    ) {
        let (store, cmds) = (self.store.clone(), self.cmds.clone());
        tokio::spawn(async move {
            let result = store
                .exec(move |conn| -> Result<(Message, Vec<Message>)> {
                    let (id, host) = match target {
                        Some(target) => target,
                        None => find.context("no recipient")?(conn)?,
                    };
                    let message = messages::send(
                        conn,
                        &messages::Outgoing {
                            workspace: &out.workspace,
                            from_session: out.from_session.as_deref(),
                            from_host: out.from_host.as_deref(),
                            from_label: &out.from_label,
                            to_session: &id,
                            to_host: Some(&host),
                            text: &out.text,
                        },
                        at,
                    )?;
                    let inbox = messages::previews(&messages::pending(conn, &id)?, PREVIEW_LEN);
                    Ok((message, inbox))
                })
                .await;
            match result {
                Ok(Ok((message, inbox))) => {
                    let session = message.to_session.clone();
                    done(Ok(message));
                    let _ = cmds.send(Cmd::Inbox { session, inbox }).await;
                }
                Ok(Err(e)) | Err(e) => done(Err(format!("{e:#}"))),
            }
        });
    }

    /// The prompt hook of `session` printed the context that carried its
    /// messages: they were read.
    pub(super) fn injected(&mut self, host: &str, session: &str) {
        if !self.acks.remove(session)
            || self
                .states
                .get(host)
                .is_none_or(|st| st.session(session).is_none())
        {
            return;
        }
        let (store, session) = (self.store.clone(), session.to_owned());
        tokio::spawn(async move {
            let now = now_ms();
            if let Ok(Err(e)) = store
                .exec(move |conn| messages::acknowledge(conn, &session, now))
                .await
            {
                warn!("marking messages read: {e:#}");
            }
        });
    }

    /// Sets the caller's claim (`what`, paths, minutes until it lapses) or
    /// releases it. A `replayed` call may come before the collector has
    /// reported the session again after a hub restart: the claim then
    /// goes to the database and is restored with the session.
    pub(super) fn claim(
        &mut self,
        c: &Caller,
        spec: Option<ClaimSpec<'_>>,
        replayed: bool,
        at: i64,
    ) -> Result<Reply, String> {
        let id = c
            .session
            .clone()
            .ok_or("cannot tell which session is claiming")?;
        let live = self
            .states
            .get(&c.host)
            .and_then(|st| st.session(&id))
            .is_some_and(|s| s.activity != Activity::Gone);
        if !live && !replayed {
            return Err("the hub does not see this session running".into());
        }
        let claim = match spec {
            Some(spec) => {
                // NOTE: paths are relative to the project (a root session has a pinned one), not to cwd
                let root = self.root_of(&c.host, &c.cwd, c.project.as_deref());
                let claim = claims::new(
                    spec.what, spec.paths, spec.until, spec.issue, &root, &root, at,
                )?;
                if claim.until.is_some_and(|u| u <= now_ms()) {
                    return Err("that claim has already lapsed".into());
                }
                Some(claim)
            }
            None => None,
        };
        if !live {
            let (store, saved) = (self.store.clone(), claim.clone());
            tokio::spawn(async move {
                if let Ok(Err(e)) = store
                    .exec(move |conn| claims::save(conn, &id, saved.as_ref()))
                    .await
                {
                    warn!("storing a replayed claim: {e:#}");
                }
            });
            return Ok(Reply::Claimed(claim));
        }
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(&c.host) {
            state.set_claim(&id, claim.clone(), &mut fx);
        }
        self.flush(&c.host, fx);
        Ok(Reply::Claimed(claim))
    }
}

impl Core {
    /// The live sessions of `host` seen in the directory `dir`.
    pub(super) fn sessions_in(&self, host: &str, dir: &str) -> Vec<String> {
        let Some(state) = self.states.get(host) else {
            return Vec::new();
        };
        let mut ids: Vec<String> = state
            .sessions()
            .filter(|s| s.activity != Activity::Gone)
            .filter(|s| {
                worktrees::within(&s.cwd, dir)
                    || s.turn.as_ref().is_some_and(|turn| {
                        turn.files.iter().any(|file| {
                            // NOTE: a turn's files are relative to the session's cwd
                            let file = match file.starts_with('/') {
                                true => file.clone(),
                                false => crate::workspace::join(&s.cwd, file),
                            };
                            worktrees::within(&file, dir)
                        })
                    })
            })
            .map(|s| s.id.clone())
            .collect();
        ids.sort();
        ids
    }

    /// Whether the claim of a session on `by` covers `path` on `host`: the
    /// path itself, or the same place below the workspace on a machine that
    /// keeps it under another path.
    fn claim_covers(&self, (by, claim): (&str, &Claim), (host, path): (&str, &str)) -> bool {
        claims::covers(claim, path)
            || self.workspaces.below(host, path).is_some_and(|at| {
                claim.paths.iter().any(|held| {
                    self.workspaces
                        .below(by, held)
                        .is_some_and(|held| at.within(&held))
                })
            })
    }

    /// Other live sessions of the caller's workspace whose claim covers
    /// `path`, one line each.
    pub(super) fn claimed_by_others(&self, c: &Caller, path: &str, now: i64) -> Vec<String> {
        let mut lines = Vec::new();
        let sight = self.sight_of(c);
        for (host, state) in &self.states {
            for s in state.sessions() {
                let Some(claim) = &s.claim else { continue };
                if Some(&s.id) == c.session.as_ref()
                    || s.activity == Activity::Gone
                    || s.workspace.as_deref() != Some(c.workspace.as_str())
                    || !sight.sees(&c.workspace, s.project.as_deref())
                    || !self.claim_covers((host, claim), (&c.host, path))
                {
                    continue;
                }
                let since = (now - claim.since).max(0) / MINUTE_MS;
                lines.push(format!(
                    "{} claims {}, since {since} min ago",
                    session_ref(s, host),
                    claims::describe(
                        claim,
                        &self.root_of(&s.host, &s.cwd, s.project.as_deref()),
                        now
                    )
                ));
            }
        }
        lines.sort();
        lines
    }

    /// Stores `text` from the caller for another session of its
    /// workspace, to be handed over at that session's next prompt. A
    /// `replayed` message (queued while the hub was away) may name a
    /// session that has ended meanwhile: it is kept for a resume.
    pub(super) fn tell_session(
        &mut self,
        c: &Caller,
        to: &str,
        text: &str,
        replayed: bool,
        at: i64,
        answer: impl FnOnce(Result<Reply, String>) + Send + 'static,
    ) {
        let sight = self.sight_of(c);
        // NOTE: a message never crosses into or out of a private project
        let reachable = move |workspace: &str, project: Option<&str>| {
            sight.sees(workspace, project) && sight.confined().is_none_or(|p| project == Some(p))
        };
        let live = self.resolve(to).map(|(host, s)| {
            (
                s.id.clone(),
                host.to_owned(),
                s.workspace.clone(),
                s.project.clone(),
                s.activity == Activity::Gone,
            )
        });
        let target = match live {
            Some((id, host, workspace, project, gone)) => {
                if workspace.as_deref() != Some(c.workspace.as_str()) {
                    return answer(Err("that session works in another workspace".into()));
                }
                if !reachable(&c.workspace, project.as_deref())
                    || self.chat_ids.borrow().contains(&id)
                {
                    return answer(Err(format!("no session matches {to:?}")));
                }
                if Some(&id) == c.session.as_ref() {
                    return answer(Err("that is this session".into()));
                }
                if gone && !replayed {
                    return answer(Err("that session has ended".into()));
                }
                Some((id, host))
            }
            // NOTE: right after a hub restart a live session is only in the store
            None => None,
        };
        let out = Stored {
            workspace: c.workspace.clone(),
            from_session: c.session.clone(),
            from_host: Some(c.host.clone()),
            from_label: c.label(),
            text: text.to_owned(),
        };
        // NOTE: a replayed message may name a session the state has dropped
        let (to, workspace) = (to.to_owned(), c.workspace.clone());
        let find = move |conn: &Connection| -> Result<(String, String)> {
            let mut stmt = conn.prepare(
                "SELECT uuid, host, COALESCE(workspace, ''), ended_at, project FROM sessions_named
                    WHERE uuid = ?1 OR uuid LIKE ?1 || '%' LIMIT 2",
            )?;
            type Row = (String, String, String, Option<i64>, Option<String>);
            let rows: Vec<Row> = stmt
                .query_map([&to], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let (id, host, at, ended, project) = match rows.as_slice() {
                [one] => one.clone(),
                [] => bail!("no session matches {to:?}"),
                _ => bail!("{to:?} matches more than one session"),
            };
            if at != workspace {
                bail!("that session works in another workspace");
            }
            if !reachable(&workspace, project.as_deref()) {
                bail!("no session matches {to:?}");
            }
            if ended.is_some() && !replayed {
                bail!("that session has ended");
            }
            Ok((id, host))
        };
        self.store_message(target, Some(Box::new(find)), out, at, move |result| {
            answer(result.map(|_| Reply::Sent))
        });
    }

    /// The owner's message to the session `key` names, from the panel.
    pub(super) fn message(
        &mut self,
        key: &str,
        text: &str,
        reply: oneshot::Sender<Result<Message, String>>,
    ) {
        let found = self
            .resolve(key)
            .ok_or_else(|| format!("no session matches {key:?}"))
            .and_then(|(host, s)| {
                if s.activity == Activity::Gone {
                    return Err("the session has ended".to_owned());
                }
                if !s.hooked {
                    return Err(
                        "the session runs without the ccdash hooks, so nothing reaches it".into(),
                    );
                }
                Ok((
                    s.id.clone(),
                    host.to_owned(),
                    s.workspace.clone().unwrap_or_default(),
                ))
            });
        let (id, host, workspace) = match found {
            Ok(found) => found,
            Err(e) => {
                let _ = reply.send(Err(e));
                return;
            }
        };
        let out = Stored {
            workspace,
            from_session: None,
            from_host: None,
            from_label: messages::OWNER.into(),
            text: text.to_owned(),
        };
        self.store_message(Some((id, host)), None, out, now_ms(), move |result| {
            let _ = reply.send(result);
        });
    }

    /// A message of the hub's own to `session` on `host`, for its next
    /// prompt: the answer to something it asked and no longer waits for.
    pub(super) fn tell_from_hub(&self, workspace: &str, session: &str, host: &str, text: &str) {
        let out = Stored {
            workspace: workspace.to_owned(),
            from_session: None,
            from_host: None,
            from_label: "ccdash".into(),
            text: text.to_owned(),
        };
        let target = Some((session.to_owned(), host.to_owned()));
        self.store_message(target, None, out, now_ms(), |result| {
            if let Err(e) = result {
                warn!("a message of the hub's own was not kept: {e}");
            }
        });
    }

    /// Shows the messages waiting for `session`, wherever it runs.
    pub(super) fn set_inbox(&mut self, session: &str, inbox: Vec<Message>) {
        let host = self
            .states
            .iter()
            .find(|(_, st)| st.session(session).is_some())
            .map(|(host, _)| host.clone());
        let Some(host) = host else { return };
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(&host) {
            state.set_inbox(session, inbox, &mut fx);
        }
        self.flush(&host, fx);
    }
}

/// A message before its recipient is settled.
struct Stored {
    workspace: String,
    from_session: Option<String>,
    from_host: Option<String>,
    from_label: String,
    text: String,
}

/// Looks a recipient up on the sessions table: `(id, host)`.
type Finder = Box<dyn FnOnce(&Connection) -> Result<(String, String)> + Send>;
