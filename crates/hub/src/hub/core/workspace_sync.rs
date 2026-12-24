//! The workspace sync as the task sees it: the machines' reports, what
//! left, was seen or pushed, traffic and cost, the held snapshots, the
//! notification candidates, and the notes sent to the machines that serve
//! a workspace.
//!
//! The methods that hold an `async` block stand first, in a block of their
//! own: a line added above one of them has the next build write the crate's
//! async code again, a line added below them does not
//! (`docs/development.md`, "Where a change lands in a file").

use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use tokio::sync::{mpsc, oneshot};
use tracing::{info, warn};

use super::{Cmd, Core, FAILING_MS, FLUSH_MS, HOUR_MS, WorkspaceState};
use crate::{
    knowledge,
    model::Update,
    notify::{Category, Note},
    protocol::ToCollector,
    util::now_ms,
    workspace::{
        HeldAction, SeenUnit, Transfer, UnitKind, UnitState, UnitStatus, WorkspaceHost,
        WorkspaceStatus,
        hub::{self as wshub, Leaving, Left, TRANSFER_MIN},
    },
};

impl Core {
    // ---- the workspace sync ----

    pub(super) fn workspace_report(
        &mut self,
        host: &str,
        status: WorkspaceStatus,
        units: Vec<UnitStatus>,
        full: bool,
    ) {
        // NOTE: a renamed project's new unit is adopted where it waits for that
        let adopt: Vec<String> = units
            .iter()
            .filter(|u| u.state == UnitState::Unadopted)
            .filter(|u| self.adopt_wanted.remove(&(host.to_owned(), u.unit.clone())))
            .map(|u| u.unit.clone())
            .collect();
        for unit in adopt {
            info!("workspace: {host} adopts {unit}, a renamed project's");
            self.tell(host, ToCollector::WorkspaceAdopt { unit: Some(unit) });
        }
        let Some(ws) = &mut self.workspace else {
            return;
        };
        if let Some(cost) = &status.cost {
            ws.take_cost(host, cost);
        }
        // what the host says of worktrees that are going, where it is news
        let leaving: Vec<(String, Leaving)> = units
            .iter()
            .filter(|u| u.kind == UnitKind::Worktree && ws.repos.travels.worktrees)
            .filter_map(|u| {
                let said = match u.state {
                    UnitState::Removed => Leaving::Gone,
                    UnitState::Kept => Leaving::Kept(u.detail.clone().unwrap_or_default()),
                    _ => return None,
                };
                let news = match (&said, ws.setup.removed.get(&u.unit)) {
                    (Leaving::Gone, None) => {
                        ws.setup.units.get(&u.unit) == Some(&UnitKind::Worktree)
                    }
                    (Leaving::Gone, Some(removal)) => removal.holders.contains_key(host),
                    (Leaving::Kept(why), Some(removal)) => {
                        removal.holders.get(host).and_then(Option::as_deref) != Some(why.as_str())
                    }
                    (Leaving::Kept(_), None) => false,
                };
                news.then(|| (u.unit.clone(), said))
            })
            .collect();
        let report = ws.reports.entry(host.to_owned()).or_default();
        report.status = status;
        report.at = now_ms();
        if full {
            report.units.clear();
        }
        let store = self.store.clone();
        let host_owned = host.to_owned();
        let changed: Vec<(String, Vec<crate::workspace::ConflictReport>)> = units
            .iter()
            .map(|u| (u.unit.clone(), u.conflicts.clone()))
            .collect();
        // NOTE: a worktree's card shows how its unit stands
        let mut cards = false;
        for u in units {
            let shown = |s: &UnitStatus| (s.state, s.detail.clone(), s.conflicts.len());
            cards |= u.kind == UnitKind::Worktree
                && report.units.get(&u.unit).map(shown) != Some(shown(&u));
            report.units.insert(u.unit.clone(), u);
        }
        if cards {
            let _ = self.updates.send(Update::Worktrees {
                host: host.to_owned(),
            });
        }
        if !leaving.is_empty() {
            let host = host.to_owned();
            self.workspace_left(move |conn| wshub::left(conn, &host, &leaving, now_ms()));
        }
        tokio::spawn(async move {
            for (unit, conflicts) in changed {
                let host = host_owned.clone();
                let done = store
                    .exec(move |conn| {
                        wshub::reconcile_conflicts(conn, &host, &unit, &conflicts, now_ms())
                    })
                    .await;
                if let Err(e) = done.and_then(|r| r) {
                    warn!("recording workspace conflicts: {e:#}");
                }
            }
        });
        self.refresh_notes();
    }

    /// Runs `change` on the worktrees that are going (a host's report of
    /// them, a host forgotten), takes the repositories of those nobody
    /// holds any more away, and hands the collectors the setup that
    /// follows.
    pub(super) fn workspace_left(
        &self,
        change: impl FnOnce(&mut rusqlite::Connection) -> Result<Left> + Send + 'static,
    ) {
        let Some(repos) = self.workspace.as_ref().map(|ws| ws.repos.clone()) else {
            return;
        };
        let (store, cmds) = (self.store.clone(), self.cmds.clone());
        tokio::spawn(async move {
            let left = match store.exec(change).await.and_then(|r| r) {
                Ok(left) => left,
                Err(e) => {
                    warn!("recording a worktree's removal: {e:#}");
                    return;
                }
            };
            for unit in left.purged.clone() {
                let repos = repos.clone();
                let gone = tokio::task::spawn_blocking(move || {
                    repos
                        .discard(&unit)
                        .inspect(|()| info!("workspace: {unit} is removed on every machine"))
                        .inspect_err(|e| warn!("removing what the hub kept of {unit}: {e:#}"))
                });
                let _ = gone.await;
            }
            if left.changed || !left.purged.is_empty() {
                let _ = cmds.send(Cmd::WorkspaceSetupChanged).await;
            }
        });
    }

    pub(super) fn workspace_seen(&mut self, host: &str, units: Vec<SeenUnit>) {
        let Some(travels) = self.workspace.as_ref().map(|ws| ws.repos.travels) else {
            return;
        };
        let (store, cmds, host) = (self.store.clone(), self.cmds.clone(), host.to_owned());
        tokio::spawn(async move {
            match store
                .exec(move |conn| wshub::seen(conn, &host, &units, now_ms(), travels))
                .await
            {
                Ok(Ok(changed)) => {
                    // NOTE: the waiting list changes with every report; the setup only when something was included
                    let _ = cmds.send(Cmd::WorkspaceSetupChanged).await;
                    let _ = changed;
                }
                Ok(Err(e)) => warn!("recording what a host sees: {e:#}"),
                Err(_) => {}
            }
        });
    }

    pub(super) fn workspace_pushed(&mut self, unit: &str, host: &str, bytes: u64) {
        let Some(ws) = &self.workspace else {
            return;
        };
        ws.repos.sizes_stale();
        // NOTE: where worktrees alone travel, a push to any other path is to
        // a repository's store: objects, no unit
        if !ws.repos.travels.units && crate::workspace::units::worktree_of(unit).is_none() {
            return;
        }
        let (repos, store, cmds) = (ws.repos.clone(), self.store.clone(), self.cmds.clone());
        let (unit, host) = (unit.to_owned(), host.to_owned());
        let new_unit = !ws.setup.units.contains_key(&unit);
        tokio::spawn(async move {
            let (repos2, unit2) = (repos.clone(), unit.clone());
            let refs = match tokio::task::spawn_blocking(move || repos2.sync_refs(&unit2)).await {
                Ok(Ok(refs)) => refs,
                Ok(Err(e)) => {
                    warn!("reading the refs of {unit}: {e:#}");
                    return;
                }
                Err(_) => return,
            };
            let (unit3, host3) = (unit.clone(), host.clone());
            let result = store
                .exec(move |conn| wshub::set_refs(conn, &unit3, &refs, &host3, bytes, now_ms()))
                .await;
            match result {
                Ok(Ok((moved, version))) => {
                    if !moved.is_empty() {
                        let _ = cmds
                            .send(Cmd::WorkspaceMoved {
                                unit,
                                host,
                                version,
                            })
                            .await;
                    }
                    if new_unit {
                        let _ = cmds.send(Cmd::WorkspaceSetupChanged).await;
                    }
                }
                Ok(Err(e)) => warn!("recording the refs of {unit}: {e:#}"),
                Err(_) => {}
            }
        });
    }

    /// Counts a smart HTTP request into the host's traffic; a large one
    /// is kept on its own for the throughput view.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn workspace_transfer(
        &mut self,
        host: &str,
        unit: &str,
        kind: &str,
        bytes_in: u64,
        bytes_out: u64,
        ms: u64,
        ok: bool,
    ) {
        let Some(ws) = &mut self.workspace else {
            return;
        };
        let d = ws
            .traffic
            .entry((host.to_owned(), kind.to_owned()))
            .or_default();
        d.requests += 1;
        d.bytes_in += bytes_in;
        d.bytes_out += bytes_out;
        d.ms += ms;
        if !ok {
            d.failures += 1;
        }
        let bytes = bytes_in.max(bytes_out);
        if ok && bytes >= TRANSFER_MIN {
            let t = Transfer {
                host: host.to_owned(),
                unit: unit.to_owned(),
                kind: kind.to_owned(),
                bytes,
                ms,
                at: now_ms(),
            };
            let store = self.store.clone();
            tokio::spawn(async move {
                if let Err(e) = store
                    .exec(move |conn| wshub::add_transfer(conn, &t))
                    .await
                    .and_then(|r| r)
                {
                    warn!("recording a workspace transfer: {e:#}");
                }
            });
        }
    }

    /// Writes the traffic and cost deltas of the last minute to their
    /// rows of the hour.
    pub(super) fn workspace_flush(&mut self, now: i64) {
        let Some(ws) = &mut self.workspace else {
            return;
        };
        if now - ws.last_flush < FLUSH_MS {
            return;
        }
        ws.last_flush = now;
        let traffic = std::mem::take(&mut ws.traffic);
        let cost = std::mem::take(&mut ws.cost_acc);
        if traffic.is_empty() && cost.is_empty() {
            return;
        }
        let hour = now - now.rem_euclid(HOUR_MS);
        let store = self.store.clone();
        tokio::spawn(async move {
            let result = store
                .exec(move |conn| {
                    for ((host, kind), d) in &traffic {
                        wshub::add_traffic(conn, host, hour, kind, d)?;
                    }
                    for (host, c) in &cost {
                        wshub::add_cost(conn, host, hour, c)?;
                    }
                    Ok(())
                })
                .await
                .and_then(|r| r);
            if let Err(e) = result {
                warn!("recording workspace traffic and cost: {e:#}");
            }
        });
    }

    /// Sends the live notes of `workspace` (or every workspace) to the
    /// given collector links, each only the workspaces its machine serves
    /// and never a private project's notes: what a collector caches is on
    /// its disk, where every session can read it.
    pub(super) fn push_notes(
        &self,
        links: Vec<(String, mpsc::Sender<ToCollector>)>,
        workspace: Option<String>,
    ) {
        let names = match workspace {
            Some(ws) => vec![ws],
            None => self.workspaces.names(),
        };
        let targets: Vec<(String, Vec<mpsc::Sender<ToCollector>>)> = names
            .into_iter()
            .map(|ws| {
                let txs = links
                    .iter()
                    .filter(|(host, _)| self.serves(host, &ws))
                    .map(|(_, tx)| tx.clone())
                    .collect();
                (ws, txs)
            })
            .filter(|(_, txs): &(String, Vec<_>)| !txs.is_empty())
            .collect();
        let private = self.private.borrow().clone();
        let store = self.store.clone();
        tokio::spawn(async move {
            for (ws, txs) in targets {
                let name = ws.clone();
                let notes = match store.exec(move |conn| knowledge::active(conn, &name)).await {
                    Ok(Ok(notes)) => notes,
                    Ok(Err(e)) => {
                        warn!("loading notes of {ws}: {e:#}");
                        continue;
                    }
                    Err(_) => return,
                };
                let notes: Vec<knowledge::Note> = notes
                    .into_iter()
                    .filter(|n| !private.holds(&ws, n.project.as_deref()))
                    .collect();
                for tx in &txs {
                    let _ = tx
                        .send(ToCollector::Notes {
                            workspace: ws.clone(),
                            notes: notes.clone(),
                        })
                        .await;
                }
            }
        });
    }
}

impl Core {
    pub(super) fn workspace_setup_changed(&mut self) {
        let Some(ws) = &mut self.workspace else {
            return;
        };
        let Some(conn) = &self.reader else {
            return;
        };
        let setup = match wshub::setup(conn) {
            Ok(setup) => setup,
            Err(e) => {
                warn!("loading the workspace setup: {e:#}");
                return;
            }
        };
        ws.waiting = wshub::new_dirs(conn, &setup.config)
            .unwrap_or_default()
            .into_iter()
            .filter(|n| n.state == "waiting")
            .collect();
        if setup != ws.setup {
            // NOTE: a worktree's card says whether it travels or was removed
            let cards =
                setup.removed != ws.setup.removed || setup.units.keys().ne(ws.setup.units.keys());
            ws.setup = setup.clone();
            let hosts: Vec<String> = self.links.keys().cloned().collect();
            for host in hosts {
                self.tell(
                    &host,
                    ToCollector::WorkspaceSetup {
                        setup: Box::new(setup.clone()),
                    },
                );
            }
            if cards {
                for host in self.worktrees.keys() {
                    let _ = self.updates.send(Update::Worktrees { host: host.clone() });
                }
            }
        }
        self.refresh_notes();
    }

    pub(super) fn workspace_state(&self) -> Option<WorkspaceState> {
        let ws = self.workspace.as_ref()?;
        let mut names: BTreeSet<String> = self.hosts.keys().cloned().collect();
        names.extend(ws.reports.keys().cloned());
        let hosts = names
            .into_iter()
            .map(|name| WorkspaceHost {
                connected: self.hosts.get(&name).is_some_and(|h| h.connected),
                rtt_ms: self.hosts.get(&name).and_then(|h| h.rtt_ms),
                status: ws.reports.get(&name).map(|r| r.status.clone()),
                host: name,
            })
            .collect();
        Some(WorkspaceState {
            hosts,
            reports: ws
                .reports
                .iter()
                .map(|(h, r)| (h.clone(), r.units.clone()))
                .collect(),
            config: ws.setup.config.clone(),
            version: ws.setup.version,
            removed: ws.setup.removed.clone(),
        })
    }

    /// Hands a held action to `host` and keeps the asker until the
    /// collector answers (`WorkspaceHeldDone`).
    pub(super) fn workspace_held(
        &mut self,
        host: String,
        unit: String,
        action: HeldAction,
        commit: Option<String>,
        reply: oneshot::Sender<Result<(), String>>,
    ) {
        let Some(ws) = &mut self.workspace else {
            let _ = reply.send(Err("the workspace sync is off".into()));
            return;
        };
        if !self.links.contains_key(&host) {
            let _ = reply.send(Err(format!("{host} is not connected")));
            return;
        }
        if let Some(previous) = ws.held_waits.insert((host.clone(), unit.clone()), reply) {
            let _ = previous.send(Err("superseded by a later choice".into()));
        }
        self.tell(
            &host,
            ToCollector::WorkspaceHeld {
                unit,
                action,
                commit,
            },
        );
    }

    /// Notification candidates of the workspace sync: held snapshots,
    /// conflicts, new directories over the threshold, units failing for a
    /// while.
    fn workspace_notes(&self, now: i64) -> Vec<Note> {
        let Some(ws) = &self.workspace else {
            return Vec::new();
        };
        let page = format!("{}/workspace/unit", self.public_url);
        let private = self.private.borrow().clone();
        let note =
            |seq: String, at: i64, title: String, body: String, unit: &str, category: Category| {
                Note {
                    seq,
                    opened_at: at,
                    focused: false,
                    // NOTE: as a request reads a unit for a token held to some workspaces: by
                    // where the machines keep it
                    place: self.workspaces.locate_unit(unit),
                    // NOTE: a unit is `<workspace>/<repository>`, the repository a project
                    private: unit
                        .split_once('/')
                        .is_some_and(|(ws, repo)| private.holds(ws, Some(repo))),
                    content: crate::notify::Content {
                        title,
                        body,
                        session: String::new(),
                        url: format!("{page}/{unit}"),
                        secret: None,
                        buttons: Vec::new(),
                        more: false,
                        urgent: true,
                        category,
                    },
                }
            };
        let mut out = Vec::new();
        for (host, report) in &ws.reports {
            for (unit, u) in &report.units {
                if let Some(h) = &u.held
                    && h.at >= ws.started
                {
                    out.push(note(
                        format!("ws-held-{host}-{unit}"),
                        h.at,
                        format!(
                            "{unit}: {} files added, {} deleted on {host}",
                            h.added, h.deleted
                        ),
                        "The snapshot is held: apply or drop it on the Workspace page.".into(),
                        unit,
                        Category::WsHeld,
                    ));
                }
                for c in &u.conflicts {
                    if c.at >= ws.started {
                        out.push(note(
                            format!("ws-conflict-{host}-{unit}-{}", c.path),
                            c.at,
                            format!("{unit}: conflict in {}", c.path),
                            format!(
                                "Edited on {host} and {} at once: fix the markers or choose a side on the Workspace page.",
                                c.other_host
                            ),
                            unit,
                            Category::WsConflict,
                        ));
                    }
                }
                if let Some(since) = u.failing_since
                    && now - since >= FAILING_MS
                    && since >= ws.started
                {
                    out.push(note(
                        format!("ws-fail-{host}-{unit}"),
                        since + FAILING_MS,
                        format!("{unit} keeps failing on {host}"),
                        u.detail
                            .clone()
                            .unwrap_or_else(|| "see the Workspace page".into()),
                        unit,
                        Category::WsFailing,
                    ));
                }
            }
        }
        for n in &ws.waiting {
            if n.at >= ws.started {
                out.push(note(
                    format!("ws-new-{}", n.unit),
                    n.at,
                    format!("New directory {} ({} MB)", n.unit, n.size >> 20),
                    "Larger than the auto-include threshold: include or ignore it on the Workspace page.".into(),
                    &n.unit,
                    Category::WsNew,
                ));
            }
        }
        out
    }

    /// Recomputes the notification candidates (sessions and the workspace).
    pub(super) fn refresh_notes(&self) {
        let Some(notes) = &self.notes else {
            return;
        };
        let requests: Vec<(String, &str)> = self.request_keys().collect();
        let keys: HashMap<&str, &str> = self
            .pending
            .iter()
            .map(|(id, p)| (id.as_str(), p.key.as_str()))
            .chain(requests.iter().map(|(id, key)| (id.as_str(), *key)))
            .collect();
        let now = now_ms();
        let mut next: Vec<Note> = self
            .states
            .values()
            .flat_map(|state| notes.composer.notes(state, &keys, now))
            .collect();
        next.extend(self.workspace_notes(now));
        next.extend(self.added_notes());
        next.extend(self.harness_notes());
        next.sort_by(|a, b| a.seq.cmp(&b.seq));
        notes.tx.send_if_modified(|current| {
            let changed = *current != next;
            if changed {
                *current = next;
            }
            changed
        });
    }

    /// Whether `host` keeps the notes of `workspace`: it serves it.
    pub(super) fn serves(&self, host: &str, workspace: &str) -> bool {
        self.workspaces
            .of_host(host)
            .iter()
            .any(|d| d.name == workspace)
    }

    pub(super) fn notes_changed(&mut self, notes: Vec<knowledge::Note>) {
        let mut workspaces: Vec<String> = Vec::new();
        let mut resync: Vec<String> = Vec::new();
        for note in notes {
            if !workspaces.contains(&note.workspace) {
                workspaces.push(note.workspace.clone());
            }
            if self
                .private
                .borrow()
                .holds(&note.workspace, note.project.as_deref())
            {
                // NOTE: it may have been moved in: the caches are sent anew, without it
                if !resync.contains(&note.workspace) {
                    resync.push(note.workspace.clone());
                }
                continue;
            }
            let hosts: Vec<String> = self
                .links
                .keys()
                .filter(|h| self.serves(h, &note.workspace))
                .cloned()
                .collect();
            for host in hosts {
                self.tell(
                    &host,
                    ToCollector::NoteChanged {
                        note: Box::new(note.clone()),
                    },
                );
            }
        }
        for workspace in resync {
            let links: Vec<_> = self
                .links
                .iter()
                .map(|(h, l)| (h.clone(), l.tx.clone()))
                .collect();
            self.push_notes(links, Some(workspace));
        }
        for workspace in workspaces {
            let _ = self.updates.send(Update::Notes { workspace });
        }
    }

    pub(super) fn notes_resync(&self, workspace: Option<String>) {
        let links: Vec<_> = self
            .links
            .iter()
            .map(|(h, l)| (h.clone(), l.tx.clone()))
            .collect();
        let names = match &workspace {
            Some(ws) => vec![ws.clone()],
            None => self.workspaces.names(),
        };
        if !links.is_empty() {
            self.push_notes(links, workspace);
        }
        for workspace in names {
            let _ = self.updates.send(Update::Notes { workspace });
        }
    }
}
