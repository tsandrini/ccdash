//! What the core does when an instruction or a skill changed
//! (`crate::harness`, written by the HTTP handlers): the panels are told.
//! A change that says the machines are to have something else
//! (`Change::machines`) is where the linked collectors are told too, and
//! a session whose draft was decided hears of it (`harness_machines.rs`).
//!
//! And what it does with a machine's report of the files Claude Code
//! reads on its disk (`ToHub::HarnessFound`): the parts are put together,
//! the whole is kept in the place of what the machine said before
//! (`harness::found::replace`), and the panels are told of the scopes in
//! which something else is found now. Nothing of a report makes or decides
//! a version of an entry. What a report holds while its parts come is
//! bounded whatever a machine sends ([`FoundParts`]).
//!
//! The methods that hold an `async` block stand first, in a block of their
//! own (`docs/development.md`, "Where a change lands in a file").

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use tokio::sync::mpsc;
use tracing::warn;

use super::Core;
use crate::{
    harness::{
        Change, Found, FoundFile, MAX_FOUND_BYTES, MAX_FOUND_ITEMS, MAX_FOUND_PART, Scope, found,
    },
    model::Update,
    util::now_ms,
};

/// The most the items of an open report weigh together ([`weight`]): what
/// a machine reports at its bounds ([`MAX_FOUND_BYTES`] of contents, which
/// base64 writes a third longer) with every text of its items.
pub(super) const MAX_OPEN: usize = 2 * MAX_FOUND_BYTES;
/// The most the items of one part weigh together: twice what a collector
/// puts in one. A part beyond it drops its report.
pub(super) const MAX_PART: usize = 2 * MAX_FOUND_PART;
/// How much of why an item was left out is said in the log.
const MAX_WHY: usize = 200;

/// What `item` takes of the hub's memory while its report is open, about:
/// every text of it as it was sent, and a share for itself and for each of
/// its files, so that files without a name or a content weigh too.
pub(super) fn weight(item: &Found) -> usize {
    let texts = [
        &item.place.workspace,
        &item.place.project,
        &item.link,
        &item.problem,
    ];
    let texts: usize = texts.into_iter().flatten().map(String::len).sum();
    let file = |file: &FoundFile| size_of::<FoundFile>() + file.path.len() + file.content.len();
    let files: usize = item.files.iter().map(file).sum();
    size_of::<Found>() + item.path.len() + texts + files
}

/// The parts of one report of what a machine found, as far as they came:
/// at most [`MAX_FOUND_ITEMS`] items that weigh [`MAX_OPEN`] together,
/// each one checked when it came.
pub(super) struct FoundParts {
    /// The report they belong to, as the machine names it.
    walk: u64,
    /// The number the next part has.
    next: u32,
    items: Vec<Found>,
    /// What the items weigh together ([`weight`]).
    weight: usize,
    /// How many items were not taken: more than the hub keeps of a machine.
    over: usize,
    /// How many items were not taken for what they say of themselves
    /// ([`Found::check`]), and why the first one.
    refused: usize,
    why: Option<String>,
}

impl FoundParts {
    /// A report `walk` of which no part came yet.
    pub(super) fn new(walk: u64) -> Self {
        Self {
            walk,
            next: 0,
            items: Vec::new(),
            weight: 0,
            over: 0,
            refused: 0,
            why: None,
        }
    }

    /// Takes the items of the next part. Each one is checked as it comes
    /// ([`Found::check`]) and left out at once where it is none a machine
    /// reports, and where the report would hold more with it than the hub
    /// keeps of a machine ([`MAX_FOUND_ITEMS`], [`MAX_OPEN`]): what was
    /// left out is not held.
    ///
    /// # Errors
    ///
    /// What the part weighs, where that is more than a part may
    /// ([`MAX_PART`]): nothing of it is taken, and its report is to be
    /// dropped.
    pub(super) fn take(&mut self, items: Vec<Found>) -> Result<(), usize> {
        let part: usize = items.iter().map(weight).sum();
        if part > MAX_PART {
            return Err(part);
        }
        self.next += 1;
        for item in items {
            if let Err(why) = item.check() {
                self.refused += 1;
                self.why
                    .get_or_insert_with(|| why.chars().take(MAX_WHY).collect());
                continue;
            }
            let weight = weight(&item);
            if self.items.len() >= MAX_FOUND_ITEMS || self.weight + weight > MAX_OPEN {
                self.over += 1;
                continue;
            }
            self.weight += weight;
            self.items.push(item);
        }
        Ok(())
    }

    /// How many items are held, and what they weigh together.
    #[cfg(test)]
    pub(super) fn held(&self) -> (usize, usize) {
        (self.items.len(), self.weight)
    }

    /// The report's items, once its last part came; what was left out of
    /// what `host` sent is said in the log.
    fn whole(self, host: &str) -> Vec<Found> {
        if self.over > 0 {
            warn!(
                "the harness found on {host}: {} items more than the hub keeps of a machine \
                are left out",
                self.over
            );
        }
        if let Some(why) = &self.why {
            warn!(
                "the harness found on {host}: {} items are none a machine reports and are \
                left out, the first: {why}",
                self.refused
            );
        }
        self.items
    }
}

/// A whole report that waits to be kept, with the hub's workspaces when
/// it came.
type Waiting = (Vec<Found>, Vec<String>);

/// The one task that keeps the machines' reports, and what waits for it:
/// of each machine its newest whole report, since a report stands in the
/// place of the one before. So the reports are kept in the order they
/// came, and a machine that reports faster than the store writes fills
/// nothing.
pub(super) struct FoundKeeper {
    waiting: Arc<Mutex<HashMap<String, Waiting>>>,
    /// A machine whose report waits; none: a machine was forgotten.
    jobs: mpsc::UnboundedSender<Option<String>>,
}

impl Core {
    /// The task that keeps the reports, started with the first one. It
    /// tells the panels of every scope in which a report changed what is
    /// found, and after a machine was forgotten of all of them.
    fn found_keeper(&mut self) -> &FoundKeeper {
        self.found_keeper.get_or_insert_with(|| {
            let (jobs, mut rx) = mpsc::unbounded_channel::<Option<String>>();
            let waiting: Arc<Mutex<HashMap<String, Waiting>>> = Arc::default();
            let (store, updates) = (self.store.clone(), self.updates.clone());
            let (reports, workspaces) = (waiting.clone(), self.workspaces.clone());
            tokio::spawn(async move {
                while let Some(job) = rx.recv().await {
                    let scopes = match job {
                        Some(host) => {
                            let report = {
                                let mut reports =
                                    reports.lock().unwrap_or_else(PoisonError::into_inner);
                                reports.remove(&host)
                            };
                            let Some((report, names)) = report else {
                                continue;
                            };
                            let of = host.clone();
                            let kept = store
                                .exec(move |conn| {
                                    found::replace(conn, &of, report, &names, now_ms())
                                })
                                .await
                                .and_then(|kept| kept);
                            match kept {
                                Ok(replaced) => replaced.scopes.into_iter().collect(),
                                Err(e) => {
                                    warn!("keeping what {host} found of the harness: {e:#}");
                                    continue;
                                }
                            }
                        }
                        None => {
                            // NOTE: queued behind the store's own forgetting: the panels read what is left
                            if store.exec(|_| ()).await.is_err() {
                                continue;
                            }
                            let names = workspaces.names();
                            let scopes = names.iter().map(|name| Scope::workspace(name));
                            std::iter::once(Scope::Everywhere).chain(scopes).collect()
                        }
                    };
                    let scopes: Vec<Scope> = scopes;
                    for scope in scopes {
                        let _ = updates.send(Update::Harness { scope });
                    }
                }
            });
            FoundKeeper { waiting, jobs }
        })
    }
}

impl Core {
    /// Tells every open panel that an entry of the change's scope is to
    /// be read again; the update holds nothing of the entry.
    pub(super) fn harness_changed(&mut self, change: Change) {
        let _ = self.updates.send(Update::Harness {
            scope: change.scope,
        });
        self.harness_proposals();
        self.harness_decided(change.machines, change.decided);
        for stuck in change.stuck {
            self.harness_stuck(stuck);
        }
    }

    /// Takes a part of what `host` found. With its last part the report
    /// waits to be kept in the place of the machine's last one
    /// ([`FoundKeeper`]). A part out of turn drops the report: what the
    /// machine said before stays.
    pub(super) fn harness_found(
        &mut self,
        host: String,
        walk: u64,
        part: u32,
        last: bool,
        items: Vec<Found>,
    ) {
        let Some(report) = self.found_part(&host, walk, part, last, items) else {
            return;
        };
        let workspaces = self.workspaces.names();
        let keeper = self.found_keeper();
        let mut waiting = keeper
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        // NOTE: a report that waits already has its job: the newer one takes its place
        if waiting.insert(host.clone(), (report, workspaces)).is_none() {
            let _ = keeper.jobs.send(Some(host));
        }
    }

    /// What `host` was reporting when its link closed is dropped: a
    /// report is whole or not kept.
    pub(super) fn harness_found_closed(&mut self, host: &str) {
        self.found_parts.remove(host);
    }

    /// The machine `host` was forgotten, and the store drops what it
    /// reported with the machine itself: a report of it that still waits
    /// is dropped too, and the panels are told that less may be found.
    pub(super) fn harness_found_gone(&mut self, host: &str) {
        self.found_parts.remove(host);
        let keeper = self.found_keeper();
        let mut waiting = keeper
            .waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        waiting.remove(host);
        let _ = keeper.jobs.send(None);
    }

    /// Adds a part to what `host` reports, and gives the whole report
    /// with its last part. A part 0 starts a report, whatever came before;
    /// any other part must be the next of the same one. No more is held
    /// meanwhile than [`FoundParts`] takes, and a part that weighs more
    /// than a part may drops its report like one out of turn.
    fn found_part(
        &mut self,
        host: &str,
        walk: u64,
        part: u32,
        last: bool,
        items: Vec<Found>,
    ) -> Option<Vec<Found>> {
        if part == 0 {
            self.found_parts
                .insert(host.to_owned(), FoundParts::new(walk));
        }
        let parts = self.found_parts.get_mut(host);
        let Some(parts) = parts.filter(|parts| parts.walk == walk && parts.next == part) else {
            self.found_parts.remove(host);
            warn!(
                "the harness found on {host}: part {part} of report {walk} came out of turn: \
                the report is dropped"
            );
            return None;
        };
        if let Err(weight) = parts.take(items) {
            self.found_parts.remove(host);
            warn!(
                "the harness found on {host}: part {part} of report {walk} weighs {weight} \
                bytes, more than the {MAX_PART} a part may: the report is dropped"
            );
            return None;
        }
        if !last {
            return None;
        }
        Some(self.found_parts.remove(host)?.whole(host))
    }
}
