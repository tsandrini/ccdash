//! What the machines have of the hub's instructions and skills
//! (`crate::harness::machines`), and what sessions propose to them.
//!
//! A machine is told what it is to have after each welcome and after each
//! decision that changes it (`ToCollector::HarnessWanted`), is sent the
//! files it asks for, and says how each entry stands with it. A file it
//! found changed, and what a session proposes, become drafts; the owner is
//! told of them, and the session of what became of its own. No message of
//! a machine and no call of a session publishes anything.
//!
//! One task does it all in the order it came ([`Keeper`]), so that what a
//! machine is told last is what was decided last.
//!
//! The methods that hold an `async` block stand first, in a block of their
//! own (`docs/development.md`, "Where a change lands in a file").

use tokio::sync::mpsc;
use tracing::{info, warn};

use super::{Caller, Cmd, Core};
use crate::{
    conversation::PROPOSAL_EVENT,
    harness::{
        self, Body, Change, Kind, On, OriginKind, Proposal, Refused, Scope, WANTED_SINCE,
        machines::{self, Decided, Proposed, Stuck},
    },
    messages,
    model::Update,
    notify::{self, Category, Note},
    protocol::{Reply, ToCollector},
    state::{PREVIEW_LEN, StoreMsg},
    store::Store,
    util::now_ms,
};

/// The most names of what ccdash wrote that a session is told at its start.
const MAX_NAMED: usize = 24;

/// A linked machine: where its messages go, and its workspaces.
struct Machine {
    host: String,
    tx: mpsc::Sender<ToCollector>,
    workspaces: Vec<String>,
}

impl Machine {
    fn tell(&self, message: ToCollector) {
        // NOTE: a machine that misses it asks again, or is told with its next welcome
        if self.tx.try_send(message).is_err() {
            warn!(
                "collector {}: link backed up, dropping a message",
                self.host
            );
        }
    }
}

/// What the task does next.
enum Job {
    /// Tell the machine what it is to have.
    Wanted(Machine),
    /// Send it the files of a version.
    Files(Machine, i64, u32),
    /// Keep how the entries stand on it.
    On(String, Vec<On>),
    /// Make a draft of what it has in the place of what was written.
    Changed(Machine, Body),
    /// Read again which proposals wait.
    Proposed,
}

/// The one task that answers the machines, and its queue.
pub(super) struct Keeper(mpsc::UnboundedSender<Job>);

/// A refusal as a session or the log reads it.
fn said(refused: &Refused) -> &str {
    refused.message()
}

/// Does one job.
async fn work(store: &Store, cmds: &mpsc::Sender<Cmd>, job: Job) -> anyhow::Result<()> {
    match job {
        Job::Wanted(machine) => {
            let workspaces = machine.workspaces.clone();
            let (entries, gone) = store
                .exec(move |conn| machines::wanted(conn, &workspaces))
                .await??;
            machine.tell(ToCollector::HarnessWanted { entries, gone });
        }
        Job::Files(machine, id, version) => {
            let workspaces = machine.workspaces.clone();
            let body = store
                .exec(move |conn| machines::body(conn, &workspaces, id, version))
                .await??;
            // NOTE: none: another version was published meanwhile, and the machine is told of that
            if let Some(body) = body {
                machine.tell(ToCollector::HarnessFiles(body));
            }
        }
        Job::On(host, on) => {
            let changed = store
                .exec(move |conn| machines::stands(conn, &host, &on, now_ms()))
                .await??;
            if changed {
                let _ = cmds.send(Cmd::HarnessStands).await;
            }
        }
        Job::Changed(machine, body) => {
            let Machine {
                host, workspaces, ..
            } = machine;
            let from = host.clone();
            let (made, other) = store
                .exec(move |conn| {
                    let id = body.id;
                    let made = machines::changed(conn, &from, &workspaces, body, now_ms())?;
                    let why = made.as_ref().err().map(said);
                    let other = machines::refuse(conn, &from, id, why)?;
                    anyhow::Ok((made, other))
                })
                .await??;
            if other {
                let _ = cmds.send(Cmd::HarnessStands).await;
            }
            match made {
                Ok(Some(made)) => {
                    let (name, version) = (&made.entry.name, made.version.version);
                    info!("{host} changed `{name}` on its disk: version {version} waits");
                    let change = Change {
                        scope: made.entry.scope,
                        machines: false,
                        decided: None,
                        stuck: Vec::new(),
                    };
                    let _ = cmds.send(Cmd::HarnessChanged(change)).await;
                }
                Ok(None) => {}
                Err(refused) => warn!(
                    "what {host} changed of the harness is not kept: {}",
                    said(&refused)
                ),
            }
        }
        Job::Proposed => {
            let waiting = store.exec(|conn| machines::proposed(conn)).await??;
            let _ = cmds.send(Cmd::HarnessProposed(waiting)).await;
        }
    }
    Ok(())
}

impl Core {
    /// Hands `text` to the session that proposed, for its next prompt; one
    /// that ended reads it once it is resumed ([`messages::send_from_hub`]).
    fn harness_tell(&self, session: &str, text: String) {
        let (store, cmds) = (self.store.clone(), self.cmds.clone());
        let session = session.to_owned();
        tokio::spawn(async move {
            let sent = store.exec(move |conn| -> anyhow::Result<_> {
                let Some(sent) = messages::send_from_hub(conn, &session, &text, now_ms())? else {
                    return Ok(None);
                };
                let inbox = messages::pending(conn, &sent.to_session)?;
                let inbox = messages::previews(&inbox, PREVIEW_LEN);
                Ok(Some((sent.to_session, inbox)))
            });
            match sent.await.and_then(|sent| sent) {
                Ok(Some((session, inbox))) => {
                    let _ = cmds.send(Cmd::Inbox { session, inbox }).await;
                }
                Ok(None) => info!("a session that proposed is not known any more: not told"),
                Err(e) => warn!("what became of a proposal is not told its session: {e:#}"),
            }
        });
    }

    /// Gives `job` to the task, started with the first one.
    fn harness_job(&mut self, job: Job) {
        let keeper = self.harness_keeper.get_or_insert_with(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<Job>();
            let (store, cmds) = (self.store.clone(), self.cmds.clone());
            tokio::spawn(async move {
                while let Some(job) = rx.recv().await {
                    if let Err(e) = work(&store, &cmds, job).await {
                        warn!("the harness on the machines: {e:#}");
                    }
                }
            });
            Keeper(tx)
        });
        let _ = keeper.0.send(job);
    }

    /// `Call::HarnessPropose`: makes a draft of what the session asks for
    /// and answers what comes next. `answer` is called once.
    pub(super) fn harness_propose(
        &self,
        c: &Caller,
        proposal: Proposal,
        answer: impl FnOnce(Result<Reply, String>) + Send + 'static,
    ) {
        let Some(session) = c.session.clone() else {
            return answer(Err("cannot tell which session proposes".into()));
        };
        let (store, cmds) = (self.store.clone(), self.cmds.clone());
        let (workspace, url) = (c.workspace.clone(), self.public_url.clone());
        let host = self.resolve(&session).map(|(host, _)| host.to_owned());
        let by = session.clone();
        tokio::spawn(async move {
            let made = store
                .exec(move |conn| {
                    machines::propose(conn, &session, &workspace, &proposal, now_ms())
                })
                .await
                .and_then(|made| made);
            let made = match made {
                Ok(Ok(made)) => made,
                Ok(Err(refused)) => return answer(Err(said(&refused).to_owned())),
                Err(e) => return answer(Err(format!("{e:#}"))),
            };
            let mut text = format!(
                "Proposed: version {} of {}. It waits for the owner, who reads the difference \
                at {url}/harness/{}?tab=drafts and publishes or rejects it; until then no \
                machine has it. Carry on without it, and do not edit the file on disk.",
                made.version.version,
                named(made.entry.kind, &made.entry.scope, &made.entry.name),
                made.entry.id,
            );
            for warning in &made.warnings {
                text.push_str(&format!("\nNote: {warning}"));
            }
            // NOTE: the session's conversation shows the proposal where it was made
            if let Some(host) = host {
                let event = StoreMsg::Event {
                    ts: made.version.created_at,
                    session: by,
                    kind: PROPOSAL_EVENT,
                    data: machines::event(&made),
                };
                store.send(&host, event);
            }
            answer(Ok(Reply::Said(text)));
            let change = Change {
                scope: made.entry.scope,
                machines: false,
                decided: None,
                stuck: Vec::new(),
            };
            let _ = cmds.send(Cmd::HarnessChanged(change)).await;
        });
    }
}

/// A kind as a sentence names it.
fn kind_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Instruction => "instruction",
        Kind::Skill => "skill",
    }
}

/// An entry as a sentence names it.
fn named(kind: Kind, scope: &Scope, name: &str) -> String {
    let kind = kind_of(kind);
    match scope {
        Scope::Everywhere => format!("the {kind} `{name}` (everywhere)"),
        Scope::Workspace { workspace } => format!("the {kind} `{name}` ({workspace})"),
    }
}

impl Core {
    /// `host` as the task answers it; none for one that is not linked, or
    /// that speaks an older protocol.
    fn harness_machine(&self, host: &str) -> Option<Machine> {
        let link = self.links.get(host)?;
        let protocol = self.hosts.get(host)?.protocol?;
        let of_host = self.workspaces.of_host(host);
        (protocol >= WANTED_SINCE).then(|| Machine {
            host: host.to_owned(),
            tx: link.tx.clone(),
            workspaces: of_host.into_iter().map(|dir| dir.name).collect(),
        })
    }

    /// Tells `host` what it is to have.
    pub(super) fn harness_wanted(&mut self, host: &str) {
        if let Some(machine) = self.harness_machine(host) {
            self.harness_job(Job::Wanted(machine));
        }
    }

    /// `ToHub::HarnessNeed`.
    pub(super) fn harness_need(&mut self, host: &str, id: i64, version: u32) {
        if let Some(machine) = self.harness_machine(host) {
            self.harness_job(Job::Files(machine, id, version));
        }
    }

    /// `ToHub::HarnessOn`.
    pub(super) fn harness_on(&mut self, host: String, on: Vec<On>) {
        self.harness_job(Job::On(host, on));
    }

    /// `ToHub::HarnessChanged`.
    pub(super) fn harness_changed_on(&mut self, host: &str, body: Body) {
        if let Some(machine) = self.harness_machine(host) {
            self.harness_job(Job::Changed(machine, body));
        }
    }

    /// Reads which proposals wait, at the hub's start and after a change.
    pub(super) fn harness_proposals(&mut self) {
        self.harness_job(Job::Proposed);
    }

    /// Tells every panel that entries stand otherwise on a machine. For
    /// all scopes: the update holds nothing of what changed.
    pub(super) fn harness_stands(&self) {
        let names = self.workspaces.names();
        let scopes = names.iter().map(|name| Scope::workspace(name));
        for scope in std::iter::once(Scope::Everywhere).chain(scopes) {
            let _ = self.updates.send(Update::Harness { scope });
        }
    }

    /// What a decision of the owner's asks for: the machines are told what
    /// they are to have now, and the session whose draft it was hears of
    /// it with its next prompt.
    pub(super) fn harness_decided(&mut self, machines: bool, decided: Option<Decided>) {
        if machines {
            let hosts: Vec<String> = self.links.keys().cloned().collect();
            for host in hosts {
                self.harness_wanted(&host);
            }
        }
        let Some(decided) = decided else { return };
        let kind = kind_of(decided.kind);
        let became = if decided.published {
            "The owner published it: the machines have it within seconds. Read the file again \
                before you use it or propose another change"
        } else if decided.note.is_some() {
            "The owner rejected it and says"
        } else {
            "The owner rejected it: leave it as it is, and do not propose the same again"
        };
        let mut text = format!(
            "About your harness_propose, version {} of the {kind} `{}`: {became}",
            decided.version, decided.name
        );
        match &decided.note {
            Some(note) => text.push_str(&format!(":\n{note}")),
            None => text.push('.'),
        }
        self.harness_tell(&decided.session, text);
    }

    /// Tells a session that its draft could not be merged with what was
    /// published: one that fits is merged without a word.
    pub(super) fn harness_stuck(&mut self, stuck: Stuck) {
        let Stuck {
            session,
            kind,
            name,
            why,
            published,
        } = stuck;
        let (kind, version) = (kind_of(kind), why.version);
        let again = "Read the file again and propose your change on what it says now, if it is \
            still wanted: this one is withdrawn with that";
        let what = if why.nothing_new {
            "has your change in it already. There is nothing more to propose".to_owned()
        } else if why.clashes.is_empty() {
            let why = why.refused.unwrap_or_default();
            format!("could not be merged with yours: {why}. {again}")
        } else {
            let files = why.clashes.join("`, `");
            format!("changes the same lines of `{files}`, so yours waits behind it. {again}")
        };
        let text = format!(
            "About your harness_propose, version {version} of the {kind} `{name}`: the owner \
            published version {published} meanwhile, which {what}."
        );
        self.harness_tell(&session, text);
    }

    /// The notifications of the proposals that wait: one an entry's draft,
    /// open until it is decided.
    pub(super) fn harness_notes(&self) -> Vec<Note> {
        self.proposed
            .iter()
            .map(|one: &Proposed| {
                let what = named(one.kind, &one.scope, &one.name);
                let (title, session) = match one.origin.kind {
                    OriginKind::Session => (
                        format!("Claude proposes a change to {what}"),
                        one.origin.detail.clone().unwrap_or_default(),
                    ),
                    _ => {
                        let host = one.origin.detail.as_deref().unwrap_or("a machine");
                        (format!("{what} was changed on {host}"), String::new())
                    }
                };
                let workspace = one.scope.of_workspace().map(|name| (name.to_owned(), None));
                Note {
                    // NOTE: by its maker and when it was made, not by its number: a merge gives
                    // it another, and is no reason to notify again
                    seq: format!(
                        "harness-{}-{}-{}",
                        one.entry,
                        one.origin.detail.as_deref().unwrap_or_default(),
                        one.at
                    ),
                    opened_at: one.at,
                    focused: false,
                    place: workspace,
                    private: false,
                    content: notify::Content {
                        title,
                        body: format!("{}. Publish or reject it.", one.note.trim_end_matches('.')),
                        session,
                        url: format!("{}/harness/{}?tab=drafts", self.public_url, one.entry),
                        secret: None,
                        buttons: Vec::new(),
                        more: false,
                        urgent: false,
                        category: Category::Permission,
                    },
                }
            })
            .collect()
    }

    /// The directories of `host` in which ccdash writes, with the scope of
    /// what lies there.
    pub(super) fn harness_places(&self, host: &str) -> Vec<(String, Scope)> {
        let home = self.hosts.get(host).and_then(|h| h.place.home.clone());
        let dirs = self.workspaces.of_host(host).into_iter();
        home.map(|home| (home, Scope::Everywhere))
            .into_iter()
            .chain(dirs.map(|dir| (dir.dir, Scope::workspace(&dir.name))))
            .map(|(dir, scope)| (format!("{}/.claude", dir.trim_end_matches('/')), scope))
            .collect()
    }
}

/// What a session on `host` is told at its start of the files ccdash
/// wrote there that reach it; None where there are none.
pub(super) fn guide(
    conn: &rusqlite::Connection,
    host: &str,
    workspace: &str,
) -> anyhow::Result<Option<String>> {
    let names: Vec<String> = harness::machines::written_on(conn, host)?
        .into_iter()
        .filter(|(_, scope, _)| scope.of_workspace().is_none_or(|of| of == workspace))
        .map(|(_, _, name)| format!("`{name}`"))
        .collect();
    if names.is_empty() {
        return Ok(None);
    }
    let more = names.len().saturating_sub(MAX_NAMED);
    let mut list = names[..names.len() - more].join(", ");
    if more > 0 {
        list.push_str(&format!(" and {more} more"));
    }
    Ok(Some(format!(
        "### Instructions and skills kept in ccdash\n\
        ccdash writes these rules and skills to `.claude` on every machine: {list}. To change \
        one, or to add one, call `harness_propose`; the owner publishes it. Never edit them on disk.\n"
    )))
}

/// The entry ccdash wrote that the file at `path` belongs to, on a host
/// whose `places` these are.
pub(super) fn entry_at(
    conn: &rusqlite::Connection,
    host: &str,
    places: &[(String, Scope)],
    path: &str,
) -> anyhow::Result<Option<String>> {
    let path = path.replace('\\', "/");
    let Some((rest, scope)) = places.iter().find_map(|(dir, scope)| {
        let rest = path.strip_prefix(dir.as_str())?.strip_prefix('/')?;
        Some((rest, scope))
    }) else {
        return Ok(None);
    };
    let (kind, name) = match rest.split_once('/') {
        Some(("rules", file)) => (Kind::Instruction, file.strip_suffix(".md")),
        Some(("skills", in_skill)) => (Kind::Skill, in_skill.split('/').next()),
        _ => return Ok(None),
    };
    let there = machines::written_on(conn, host)?;
    Ok(there
        .iter()
        .find(|(k, s, n)| *k == kind && s == scope && Some(n.as_str()) == name)
        .map(|(kind, scope, name)| named(*kind, scope, name)))
}
