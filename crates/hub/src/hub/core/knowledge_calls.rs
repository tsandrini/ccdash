//! A session's knowledge calls (`Core::knowledge_call`: note, recall,
//! inject, tell, claim, release, import), where their author stands
//! (`Core::locate`, the project of a session), and the lifecycle pass
//! (`Core::reflect`).
//!
//! The methods that hold an `async` block stand first, in a block of their
//! own: a line added above one of them has the next build write the crate's
//! async code again, a line added below them does not
//! (`docs/development.md`, "Where a change lands in a file").

use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use tracing::{info, warn};

use super::run::AskedProject;
use super::{Around, Caller, ClaimSpec, Cmd, Core, MINUTE_MS, harness_machines, session_ref};
use crate::{
    claims,
    hub::projects::{self as registry, Origin, Standing},
    knowledge::{self, Query},
    messages,
    model::{Activity, Session},
    protocol::{Call, Injection, Reply, ToCollector, Who},
    settings::Scope,
    state::Effects,
    util::now_ms,
    visibility::Sight,
    worktrees,
};

/// What becomes of a call whose author is in no active workspace.
enum Unplaced {
    /// It lands in the archived workspace it was written in.
    Rests(Caller),
    /// Its session is told this.
    Told(String),
    Refused,
}

impl Core {
    /// Runs the lifecycle pass and resends the caches it changed.
    pub(super) fn reflect(&self) {
        let everywhere = Scope::everywhere();
        if !self.settings.get::<bool>("knowledge.reflect", &everywhere) {
            return;
        }
        let (unverified, unrecalled): (u32, u32) = (
            self.settings
                .get("knowledge.stale_unverified_days", &everywhere),
            self.settings
                .get("knowledge.stale_unrecalled_days", &everywhere),
        );
        let (store, cmds) = (self.store.clone(), self.cmds.clone());
        tokio::spawn(async move {
            let now = now_ms();
            match store
                .exec(move |conn| knowledge::reflect(conn, now, unverified, unrecalled))
                .await
            {
                Ok(Ok(flagged)) => {
                    if !flagged.is_empty() {
                        info!("reflect: {} notes flagged", flagged.len());
                        let _ = cmds.send(Cmd::NotesResync { workspace: None }).await;
                    }
                }
                Ok(Err(e)) => warn!("reflect: {e:#}"),
                Err(_) => {}
            }
        });
    }

    /// Carries out a knowledge call from `host`; with an `id` the result
    /// goes back to the collector, without one (a replayed write) it is
    /// only logged.
    pub(super) fn knowledge_call(&mut self, host: &str, id: Option<u64>, call: Call, at: i64) {
        let link = self.links.get(host).map(|l| l.tx.clone());
        let host = host.to_owned();
        let origin = host.clone();
        let answer = move |result: Result<Reply, String>| {
            let Some(id) = id else {
                if let Err(e) = &result {
                    warn!("replayed knowledge write from {origin}: {e}");
                }
                return;
            };
            if let Some(tx) = link
                && tx.try_send(ToCollector::Result { id, result }).is_err()
            {
                warn!("collector {origin}: link backed up, dropping a result");
            }
        };
        let who = match &call {
            Call::Note { who, .. }
            | Call::Recall { who, .. }
            | Call::Inject { who, .. }
            | Call::Tell { who, .. }
            | Call::Claim { who, .. }
            | Call::ProjectRequest { who, .. }
            | Call::HarnessPropose { who, .. }
            | Call::Release { who } => Some(who),
            _ => None,
        };
        let caller = match who {
            Some(who) => match self.locate(&host, who) {
                Ok(c) => Some(c),
                Err(refused) => match self.unplaced(&host, id.is_none(), &call, who) {
                    Unplaced::Rests(c) => Some(c),
                    Unplaced::Told(text) => return answer(Ok(Reply::Context(Some(text)))),
                    Unplaced::Refused => return answer(Err(refused)),
                },
            },
            None => None,
        };
        // NOTE: a private chat keeps nothing, so it leaves nothing either
        if let Some(c) = &caller
            && self.is_chat(c)
            && matches!(
                call,
                Call::Note { .. }
                    | Call::Claim { .. }
                    | Call::Tell { .. }
                    | Call::ProjectRequest { .. }
                    | Call::HarnessPropose { .. }
            )
        {
            return answer(Err(
                "this is a private chat: nothing of it is kept, so it writes no notes, claims \
                    nothing and sends no messages; recall still works"
                    .into(),
            ));
        }
        let store = self.store.clone();
        let cmds = self.cmds.clone();
        match call {
            Call::Note { op, .. } => {
                let c = caller.expect("located above");
                let by = c.session.clone();
                let session = c.session.clone();
                let replayed = id.is_none();
                let dirs = self.dirs_of(&c.workspace);
                let adds: bool = self
                    .settings
                    .get("projects.claude_adds", &Scope::workspace(&c.workspace));
                let sight = self.sight_of(&c);
                tokio::spawn(async move {
                    let workspace = c.workspace.clone();
                    let result = store
                        .exec(move |conn| {
                            // NOTE: a private project out of sight is no project at all
                            if let Some(p) = op.project()
                                && !sight.sees(&c.workspace, Some(p))
                            {
                                bail!(registry::no_directory(p, &c.workspace));
                            }
                            // NOTE: the note first, then where it landed: its project may be
                            // the session's, the issue's or the note's own from before
                            let tx = conn.unchecked_transaction()?;
                            let w = knowledge::apply(
                                &tx,
                                &c.workspace,
                                c.project.as_deref(),
                                by.as_deref(),
                                &op,
                                &sight,
                                at,
                            )?;
                            let landed =
                                knowledge::get(&tx, &c.workspace, &w.slug)?.and_then(|n| n.project);
                            let mut listed = None;
                            if let Some(p) = landed {
                                let author = format!("session:{}", by.as_deref().unwrap_or("?"));
                                let is_dir = dirs.contains(&p);
                                let placed = registry::place_write(
                                    &tx,
                                    &c.workspace,
                                    &p,
                                    is_dir,
                                    adds,
                                    &author,
                                    "note",
                                    at,
                                );
                                match placed {
                                    Ok(true) => listed = Some(p),
                                    Ok(false) => {}
                                    // NOTE: a write made offline has nobody to refuse: kept under
                                    // that name, on the board once the owner makes it a project
                                    Err(e) if replayed => warn!(
                                        "replayed write {} of {} kept under {p}: {e:#}",
                                        w.slug, c.workspace
                                    ),
                                    Err(e) => return Err(e),
                                }
                            }
                            tx.commit()?;
                            let mut slugs = vec![w.slug.clone()];
                            if let knowledge::NoteOp::Remember {
                                supersedes: Some(target),
                                ..
                            } = &op
                            {
                                slugs.push(target.clone());
                            }
                            let mut notes = Vec::new();
                            for slug in slugs {
                                if let Some(n) = knowledge::get(conn, &c.workspace, &slug)? {
                                    notes.push(n);
                                }
                            }
                            Ok::<_, anyhow::Error>((w, notes, listed))
                        })
                        .await;
                    match result {
                        Ok(Ok((w, notes, listed))) => {
                            answer(Ok(Reply::Written(w)));
                            let _ = cmds.send(Cmd::NotesChanged { notes }).await;
                            if let Some(name) = listed {
                                let _ = cmds
                                    .send(Cmd::ProjectsChanged {
                                        workspace,
                                        added: Some((name, session)),
                                    })
                                    .await;
                            }
                        }
                        Ok(Err(e)) => answer(Err(format!("{e:#}"))),
                        Err(e) => answer(Err(format!("{e:#}"))),
                    }
                });
            }
            Call::Recall { query, .. } => {
                let c = caller.expect("located above");
                let sight = self.sight_of(&c);
                tokio::spawn(async move {
                    let result = store
                        .exec(move |conn| recall(conn, &c.workspace, &query, &sight, at))
                        .await;
                    answer(flatten(result));
                });
            }
            Call::Inject { what, .. } => {
                let c = caller.expect("located above");
                let around = match &what {
                    Injection::Prompt { .. } => Around {
                        others: self.others_active(&c, at),
                        ..Around::default()
                    },
                    Injection::Edit { path } => Around {
                        // NOTE: a claim holds for the file in every worktree of its repository
                        claimed: self.claimed_by_others(&c, &worktrees::base_path(path), at),
                        sight: self.sight_of(&c),
                        harness: self.harness_places(&c.host),
                        ..Around::default()
                    },
                    Injection::SessionStart => Around {
                        worktrees: self.settings.get(
                            "knowledge.worktrees",
                            &Scope::of_session(Some(&c.workspace), c.project.as_deref()),
                        ),
                        shells: self.hosts.get(&c.host).is_some_and(|h| h.features.terminal),
                        ..Around::default()
                    },
                };
                let refused = (what == Injection::SessionStart)
                    .then_some(c.session.as_ref())
                    .flatten()
                    .and_then(|s| self.refused_projects.remove(s));
                tokio::spawn(async move {
                    let session = c.session.clone();
                    let result = store
                        .exec(move |conn| inject(conn, &c, &what, &around, at))
                        .await;
                    let delivered = matches!(&result, Ok(Ok((_, true))));
                    answer(match result {
                        Ok(Ok((text, _))) => Ok(Reply::Context(refused_note(refused, text))),
                        Ok(Err(e)) | Err(e) => Err(format!("{e:#}")),
                    });
                    if delivered && let Some(session) = session {
                        let _ = cmds.send(Cmd::Delivered { session }).await;
                    }
                });
            }
            Call::Tell { to, text, .. } => {
                let c = caller.expect("located above");
                self.tell_session(&c, &to, &text, id.is_none(), at, answer);
            }
            Call::Claim {
                what,
                paths,
                until,
                issue,
                project,
                ..
            } => {
                let mut c = caller.expect("located above");
                if let Some(p) = project {
                    // NOTE: only the owner places a session in a private project
                    if !self.sight_of(&c).sees(&c.workspace, Some(&p)) {
                        return answer(Err(registry::no_directory(&p, &c.workspace)));
                    }
                    if let Err(e) = self.is_project(&c.workspace, &p) {
                        return answer(Err(e));
                    }
                    // NOTE: a claim places a session, it never moves one
                    if let Some(own) = c.project.as_ref().filter(|own| **own != p) {
                        return answer(Err(format!(
                            "this session is in the project {own:?} and stays there: only the \
                            user moves a session, on its page in ccdash (Details, Project). \
                            Claim without `project`, or ask them to move it"
                        )));
                    }
                    let Some(session) = c.session.clone() else {
                        return answer(Err("cannot tell which session is claiming".into()));
                    };
                    let mut fx = Effects::default();
                    if let Some(state) = self.states.get_mut(&c.host) {
                        state.set_project(&session, Some(p.clone()), &mut fx);
                    }
                    self.flush(&c.host, fx);
                    c.project = Some(p);
                }
                let spec = ClaimSpec {
                    what: &what,
                    paths: &paths,
                    until,
                    issue: issue.as_deref(),
                };
                answer(self.claim(&c, Some(spec), id.is_none(), at));
            }
            Call::Release { .. } => {
                let c = caller.expect("located above");
                answer(self.claim(&c, None, id.is_none(), at));
            }
            Call::ProjectRequest { project, why, .. } => {
                let c = caller.expect("located above");
                self.project_request(&c, id, &project, why, at);
            }
            Call::HarnessPropose { proposal, .. } => {
                let c = caller.expect("located above");
                self.harness_propose(&c, *proposal, answer);
            }
            Call::Import { dir, notes } => {
                let placed = self.workspaces.locate(&host, &dir).map(|(ws, _)| ws);
                let Some(workspace) = placed.filter(|ws| self.workspaces.is_active(ws)) else {
                    return answer(Err(self.workspaces.outside(&host, &dir)));
                };
                tokio::spawn(async move {
                    let ws = workspace.clone();
                    let result = store
                        .exec(move |conn| {
                            let tx = conn.unchecked_transaction()?;
                            let (mut added, mut updated, mut unchanged, mut kept) = (0, 0, 0, 0);
                            for up in &notes {
                                let w =
                                    knowledge::upsert(&tx, &ws, up, Some(knowledge::IMPORT), at)
                                        .with_context(|| format!("importing {}", up.slug))?;
                                // NOTE: the owner runs an import: what it files under is a project
                                if let Some(p) = up.project.as_deref().filter(|p| !p.is_empty()) {
                                    registry::add(&tx, &ws, p, "import", Origin::Import, at)?;
                                }
                                match (w.created, w.changed, w.kept) {
                                    (true, _, _) => added += 1,
                                    (false, true, _) => updated += 1,
                                    (false, false, true) => kept += 1,
                                    (false, false, false) => unchanged += 1,
                                }
                            }
                            tx.commit()?;
                            Ok::<_, anyhow::Error>(Reply::Imported {
                                added,
                                updated,
                                unchanged,
                                kept,
                            })
                        })
                        .await;
                    let changed = matches!(
                        &result,
                        Ok(Ok(Reply::Imported {
                            added,
                            updated,
                            ..
                        })) if added + updated > 0
                    );
                    answer(flatten(result));
                    if changed {
                        let _ = cmds
                            .send(Cmd::NotesResync {
                                workspace: Some(workspace),
                            })
                            .await;
                    }
                });
            }
            Call::Rename { .. } | Call::Reply { .. } | Call::Answer { .. } | Call::Guard { .. } => {
                answer(Err("not a knowledge call".into()));
            }
        }
    }
}

impl Core {
    /// The session on `host` the pid names, else the id.
    pub(super) fn session_of(&self, host: &str, who: &Who) -> Option<&Session> {
        let state = self.states.get(host)?;
        who.pid
            .and_then(|pid| {
                state
                    .sessions()
                    .find(|s| s.pid == Some(pid) && s.activity != Activity::Gone)
            })
            .or_else(|| who.session.as_deref().and_then(|id| state.session(id)))
    }

    /// Places a knowledge call's author: the session the collector's pid
    /// or id names, else the directory it gave.
    pub(super) fn locate(&self, host: &str, who: &Who) -> Result<Caller, String> {
        let session = self.session_of(host, who);
        let cwd = session
            .map(|s| s.cwd.as_str())
            .or(who.cwd.as_deref())
            .filter(|c| !c.is_empty())
            .ok_or("cannot tell which session is asking")?;
        // NOTE: a session's project may be pinned (launch, claim, panel): never re-derive it
        let (workspace, project) = match session {
            Some(s) => (
                s.workspace
                    .clone()
                    .ok_or_else(|| self.workspaces.outside(host, cwd))?,
                s.project.clone(),
            ),
            None => self
                .workspaces
                .locate(host, cwd)
                .ok_or_else(|| self.workspaces.outside(host, cwd))?,
        };
        // NOTE: an archived workspace, and what a deleted one left, are found by their paths
        if !self.workspaces.is_active(&workspace) {
            return Err(self.workspaces.outside(host, cwd));
        }
        Ok(self.caller(host, who, session, (workspace, project), cwd))
    }

    /// The author of a knowledge call, once it is placed.
    fn caller(
        &self,
        host: &str,
        who: &Who,
        session: Option<&Session>,
        (workspace, project): (String, Option<String>),
        cwd: &str,
    ) -> Caller {
        Caller {
            host: host.to_owned(),
            workspace,
            project,
            session: session
                .map(|s| s.id.clone())
                .or_else(|| who.session.clone()),
            title: session.and_then(|s| s.title.clone()),
            cwd: cwd.to_owned(),
        }
    }

    /// What becomes of a call whose author is in no active workspace. A
    /// note that waited for the hub lands in an archived one all the same:
    /// its session was told that it would. One that cannot land is
    /// remembered, and the session hears of it with its next prompt.
    fn unplaced(&mut self, host: &str, replayed: bool, call: &Call, who: &Who) -> Unplaced {
        let session = self.session_of(host, who);
        let key = session
            .map(|s| s.id.clone())
            .or_else(|| who.session.clone());
        if let Call::Inject { what, .. } = call {
            let asks = matches!(what, Injection::SessionStart | Injection::Prompt { .. });
            let lost = asks.then_some(key).flatten();
            return match lost.and_then(|key| self.lost_notes.remove(&key)) {
                Some(lost) => Unplaced::Told(format!(
                    "ccdash: {lost} note(s) this session wrote while the hub was offline were \
                    not kept: their workspace is gone from ccdash. Tell the user when it matters."
                )),
                None => Unplaced::Refused,
            };
        }
        if !replayed || !matches!(call, Call::Note { .. }) {
            return Unplaced::Refused;
        }
        let cwd = session
            .map(|s| s.cwd.clone())
            .or_else(|| who.cwd.clone())
            .unwrap_or_default();
        let placed = match session {
            Some(s) => s.workspace.clone().map(|ws| (ws, s.project.clone())),
            None => self.workspaces.locate(host, &cwd),
        };
        match placed.filter(|(ws, _)| self.workspaces.is_archived(ws)) {
            Some(at) => Unplaced::Rests(self.caller(host, who, session, at, &cwd)),
            None => {
                if let Some(key) = key {
                    *self.lost_notes.entry(key).or_default() += 1;
                }
                Unplaced::Refused
            }
        }
    }

    /// Places a session started with `claude --project`, or keeps why not
    /// for its startup context: a bad name does not stop the session.
    /// A conversation that goes on keeps the project it has: `/resume` in
    /// a process started for another project asks for that one too.
    pub(super) fn ask_project(&mut self, host: &str, asked: AskedProject) {
        let AskedProject {
            session,
            project,
            fresh,
        } = asked;
        let own = self
            .resolve(&session)
            .and_then(|(_, s)| s.project.clone())
            .filter(|own| !fresh && *own != project);
        let placed = match own {
            Some(own) => Err(format!(
                "this conversation is in the project {own:?} and stays there; the user moves it \
                on its page in ccdash"
            )),
            None => self.set_project(&session, Some(project)).map(|_| ()),
        };
        if let Err(e) = placed {
            warn!("session {session} on {host}: {e}");
            self.refused_projects.insert(session, e);
        }
    }

    /// The directory of `project` in the workspace holding `cwd` on `host`, else the
    /// workspace's, else `cwd` itself: the base claims resolve against and
    /// are shown relative to.
    pub(super) fn root_of(&self, host: &str, cwd: &str, project: Option<&str>) -> String {
        match self.workspaces.dir_of(host, cwd) {
            Some(dir) => match project {
                Some(p) => crate::workspace::join(&dir, p),
                None => dir,
            },
            None => cwd.to_owned(),
        }
    }

    /// Whether `name` is a project of `workspace` (a listed row of the
    /// registry), or why a session cannot be placed or claim there.
    fn is_project(&self, workspace: &str, name: &str) -> Result<(), String> {
        let standing = self
            .reader
            .as_ref()
            .ok_or_else(|| "the hub's store cannot be read".to_owned())
            .and_then(|conn| {
                registry::standing(conn, workspace, name).map_err(|e| format!("{e:#}"))
            })?;
        match standing {
            Standing::Listed => Ok(()),
            Standing::Removed => Err(registry::was_removed(name, "note")),
            Standing::None if self.dirs_of(workspace).contains(name) => {
                Err(registry::unlisted(name, "note"))
            }
            Standing::None => Err(registry::no_directory(name, workspace)),
        }
    }

    /// Pins the project of the session `key` names (None: the directory's
    /// again); the updated session, or why not.
    pub(super) fn set_project(
        &mut self,
        key: &str,
        project: Option<String>,
    ) -> Result<Session, String> {
        let (host, s) = self
            .resolve(key)
            .ok_or_else(|| format!("no session matches {key:?}"))?;
        let (host, id) = (host.to_owned(), s.id.clone());
        let workspace = s
            .workspace
            .clone()
            .ok_or("the session runs outside every ccdash workspace")?;
        if let Some(p) = &project {
            self.is_project(&workspace, p)?;
        }
        let mut fx = Effects::default();
        if let Some(state) = self.states.get_mut(&host) {
            state.set_project(&id, project, &mut fx);
        }
        self.flush(&host, fx);
        self.resolve(&id)
            .map(|(_, s)| s.clone())
            .ok_or_else(|| "the session is gone".into())
    }

    /// Live sessions of the caller's project, on any host, as lines for
    /// the prompt injection; parked ones only when they hold a claim.
    fn others_active(&self, c: &Caller, now: i64) -> Vec<String> {
        let mut lines = Vec::new();
        for (host, state) in &self.states {
            for s in state.sessions() {
                // NOTE: a private chat is invisible to the other sessions
                if Some(&s.id) == c.session.as_ref()
                    || s.activity == Activity::Gone
                    || s.private_chat
                    || (s.activity == Activity::Parked && s.claim.is_none())
                    || s.workspace.as_deref() != Some(c.workspace.as_str())
                {
                    continue;
                }
                if s.project != c.project {
                    continue;
                }
                let doing = match s.activity {
                    Activity::Working => "working",
                    Activity::Permission => "waiting for a permission",
                    Activity::YourTurn => "waiting for the user",
                    Activity::Idle => "idle",
                    Activity::Parked => "parked",
                    Activity::Gone => continue,
                };
                let since = (now - s.activity_since).max(0) / MINUTE_MS;
                let files = s
                    .turn
                    .as_ref()
                    .filter(|t| !t.files.is_empty())
                    .map(|t| {
                        let shown: Vec<&str> = t.files.iter().take(4).map(String::as_str).collect();
                        format!("; editing {}", shown.join(", "))
                    })
                    .unwrap_or_default();
                let claim = s
                    .claim
                    .as_ref()
                    .map(|claim| {
                        format!(
                            "; claims {}",
                            claims::describe(
                                claim,
                                &self.root_of(&s.host, &s.cwd, s.project.as_deref()),
                                now
                            )
                        )
                    })
                    .unwrap_or_default();
                lines.push(format!(
                    "- {}: {doing} for {since} min{files}{claim}",
                    session_ref(s, host)
                ));
            }
        }
        lines.sort();
        lines
    }
}

fn flatten(result: Result<Result<Reply>>) -> Result<Reply, String> {
    match result {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(e)) | Err(e) => Err(format!("{e:#}")),
    }
}

/// A read by slug (the full note) or a search; both count as recalls.
fn recall(
    conn: &Connection,
    workspace: &str,
    query: &Query,
    sight: &Sight,
    now: i64,
) -> Result<Reply> {
    if let Some(slug) = &query.slug {
        let view = knowledge::view(conn, workspace, slug, sight)?
            .with_context(|| format!("no note {slug:?} in this workspace"))?;
        knowledge::recalled(conn, workspace, std::slice::from_ref(slug), now)?;
        return Ok(Reply::Note(Box::new(view)));
    }
    let hits = knowledge::search(conn, workspace, query, sight)?;
    let slugs: Vec<String> = hits.iter().map(|h| h.card.slug.clone()).collect();
    knowledge::recalled(conn, workspace, &slugs, now)?;
    Ok(Reply::Hits(hits))
}

/// The startup context, opening with why the asked project was refused.
fn refused_note(refused: Option<String>, text: Option<String>) -> Option<String> {
    let Some(why) = refused else {
        return text;
    };
    let note = format!(
        "The owner started this session for a project that could not be applied: {why}. \
        Tell them in your first reply.\n"
    );
    Some(note + &text.unwrap_or_default())
}

/// The text a hook injects, and whether it hands over waiting messages.
fn inject(
    conn: &Connection,
    c: &Caller,
    what: &Injection,
    around: &Around,
    now: i64,
) -> Result<(Option<String>, bool)> {
    let mut delivered = false;
    let text = match what {
        Injection::SessionStart => {
            let cards: Vec<knowledge::Card> = knowledge::active(conn, &c.workspace)?
                .iter()
                .map(knowledge::Note::card)
                .collect();
            let notes = knowledge::session_start(&cards, &c.workspace, c.project.as_deref(), now);
            let text = worktrees::guided(notes, around.worktrees);
            let text = match harness_machines::guide(conn, &c.host, &c.workspace)? {
                Some(guide) => Some(match text {
                    Some(text) => format!("{}\n{guide}", text.trim_end()),
                    None => guide,
                }),
                None => text,
            };
            crate::terminal::guided(text, around.shells)
        }
        Injection::Prompt { since } => {
            let mut out = String::new();
            if let Some(since) = since {
                let cards: Vec<knowledge::Card> = knowledge::active(conn, &c.workspace)?
                    .iter()
                    .map(knowledge::Note::card)
                    .collect();
                let changed = knowledge::changed_since(&cards, c.project.as_deref(), *since);
                out.push_str("The ccdash hub is reachable again. ");
                if changed.is_empty() {
                    out.push_str("Nothing changed in this workspace's notes while it was away.\n");
                } else {
                    out.push_str("Notes changed while it was away:\n");
                    for card in changed.iter().take(20) {
                        out.push_str(&format!(
                            "- {} `{}` ({}, {})\n",
                            card.title,
                            card.slug,
                            card.kind,
                            card.status.name()
                        ));
                    }
                }
            }
            if let Some(session) = c.session.as_deref() {
                let messages = messages::deliver(conn, session, now)?;
                if !messages.is_empty() {
                    delivered = true;
                    out.push_str(&messages::injection(&messages, now));
                }
            }
            if !around.others.is_empty() {
                let scope = c.project.clone().unwrap_or_else(|| c.workspace.clone());
                out.push_str(&format!("Also active in {scope} right now (ccdash):\n"));
                for line in &around.others {
                    out.push_str(line);
                    out.push('\n');
                }
            }
            (!out.is_empty()).then_some(out)
        }
        Injection::Edit { path } => {
            let Some(session) = c.session.as_deref() else {
                return Ok((None, false));
            };
            let mut parts = Vec::new();
            if !around.claimed.is_empty() {
                parts.push(format!(
                    "ccdash: this file is claimed by another session: {}. Coordinate through \
                        `tell_session` before changing it.",
                    around.claimed.join("; ")
                ));
            }
            if let Some(entry) = harness_machines::entry_at(conn, &c.host, &around.harness, path)? {
                parts.push(format!(
                    "ccdash: this file is {entry}, which ccdash keeps and writes here. Do not edit \
                        it on disk: call `harness_propose`, and the owner publishes the change."
                ));
            }
            let edits =
                knowledge::recent_edits(conn, session, path, &c.workspace, &around.sight, now)?;
            let who = |elsewhere: bool| -> Vec<String> {
                edits
                    .iter()
                    .filter(|e| e.elsewhere.is_some() == elsewhere)
                    .map(|e| {
                        let label = e
                            .title
                            .clone()
                            .unwrap_or_else(|| e.session.chars().take(8).collect());
                        let ago = (now - e.at).max(0) / MINUTE_MS;
                        match &e.elsewhere {
                            Some(place) => {
                                format!("\"{label}\" on {} in {place} {ago} min ago", e.host)
                            }
                            None => format!("\"{label}\" on {} {ago} min ago", e.host),
                        }
                    })
                    .collect()
            };
            let (here, elsewhere) = (who(false), who(true));
            if !here.is_empty() {
                parts.push(format!(
                    "ccdash: another session edited this file recently ({}). Re-read it before \
                        changing it, and consider `tell_session` if you both work on it.",
                    here.join("; ")
                ));
            }
            if !elsewhere.is_empty() {
                parts.push(format!(
                    "ccdash: another session changed its own copy of this file recently ({}). \
                        The two copies meet when the branches are merged: consider \
                        `tell_session` before you both change the same lines.",
                    elsewhere.join("; ")
                ));
            }
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
    };
    Ok((text, delivered))
}
