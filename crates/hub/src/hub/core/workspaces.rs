//! The workspaces as they change while the hub runs (`hub::workspaces`
//! makes, archives and deletes them, and records their directories): what
//! is live follows, and the machines are told. Also the asks about a
//! workspace's directory.

use std::collections::BTreeMap;

use tokio::sync::oneshot;
use tracing::info;

use super::{Core, DirectoryAnswer, DirectoryReply};
use crate::{
    directory::{DirectoryFacts, DirectoryOp},
    model::Update,
    protocol::ToCollector,
    state::Effects,
    workspace::Kept,
};

impl Core {
    /// Takes `kept` as the workspaces there are. The live sessions are
    /// placed again and every connected machine gets its welcome anew: it
    /// serves these directories from then on, says what is in them and
    /// drops the notes of a workspace that is no more.
    pub(super) fn workspaces_changed(&mut self, kept: &[Kept]) {
        self.workspaces.set(kept);
        let hosts: Vec<String> = self.states.keys().cloned().collect();
        for host in hosts {
            let mut fx = Effects::default();
            if let Some(state) = self.states.get_mut(&host) {
                state.workspaces_changed(&mut fx);
            }
            self.flush(&host, fx);
        }
        let names = self.workspaces.names();
        info!("the workspaces are now: {}", names.join(", "));
        self.added.retain(|a| names.contains(&a.workspace));
        self.apply_settings();
        let linked: Vec<_> = self
            .links
            .iter()
            .map(|(host, link)| (host.clone(), link.tx.clone()))
            .collect();
        for (host, _) in &linked {
            self.tell(host, self.welcome(host));
        }
        self.push_notes(linked.clone(), None);
        for (host, _) in &linked {
            self.harness_wanted(host);
        }
        self.workspaces_told();
        let _ = self.updates.send(Update::Settings);
    }

    /// Tells every panel to read the workspaces again.
    pub(super) fn workspaces_told(&self) {
        let _ = self.updates.send(Update::Workspaces {
            workspaces: self.workspaces.names(),
            names: self.workspace_names(),
        });
    }

    /// What the active workspaces are called whose name is another than
    /// their identifier.
    pub(super) fn workspace_names(&self) -> BTreeMap<String, String> {
        let labels = self.workspaces.labels().into_iter();
        labels
            .filter(|label| label.id != label.name)
            .map(|label| (label.id, label.name))
            .collect()
    }

    /// Asks `host` about its directory `dir`; refused at once for a machine
    /// that is offline.
    pub(super) fn directory_ask(
        &mut self,
        host: &str,
        dir: String,
        op: DirectoryOp,
        reply: oneshot::Sender<DirectoryAnswer>,
    ) {
        let refusal = match self.hosts.get(host) {
            None => Some(format!("no machine called {host}")),
            Some(s) if !s.connected || !self.links.contains_key(host) => {
                Some(format!("{host} is not connected"))
            }
            Some(_) => None,
        };
        if let Some(why) = refusal {
            let _ = reply.send(Err(why));
            return;
        }
        self.directory_waits
            .retain(|_, (_, reply)| !reply.is_closed());
        self.next_directory_ask += 1;
        let id = format!("directory-{}", self.next_directory_ask);
        if op == DirectoryOp::Make {
            info!("{id}: making {dir} on {host}, for a workspace");
        }
        self.directory_waits
            .insert(id.clone(), (host.to_owned(), reply));
        self.tell(host, ToCollector::DirectoryAsk { id, dir, op });
    }

    pub(super) fn directory_answer(
        &mut self,
        host: &str,
        id: String,
        facts: Option<DirectoryFacts>,
        done: Option<String>,
        error: Option<String>,
    ) {
        // NOTE: an answer from another machine than the one asked is not one
        if self.directory_waits.get(&id).is_none_or(|w| w.0 != host) {
            return;
        }
        if let Some((_, reply)) = self.directory_waits.remove(&id) {
            let _ = reply.send(match (facts, done, error) {
                (Some(facts), _, None) => Ok(DirectoryReply::Facts(facts)),
                (None, Some(done), None) => Ok(DirectoryReply::Done(done)),
                (_, _, error) => Err(error.unwrap_or_else(|| "no answer came back".into())),
            });
        }
    }

    /// `host` is gone: nothing it was asked about a directory is answered.
    pub(super) fn directories_unasked(&mut self, host: &str) {
        let waits = std::mem::take(&mut self.directory_waits);
        for (id, (asked, reply)) in waits {
            if asked == host {
                let _ = reply.send(Err(format!("{host} disconnected")));
            } else {
                self.directory_waits.insert(id, (asked, reply));
            }
        }
    }
}
