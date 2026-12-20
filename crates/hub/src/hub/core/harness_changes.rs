//! What the core does when an instruction or a skill changed
//! (`crate::harness`, written by the HTTP handlers): the panels are told.
//! A change that says the machines are to have something else
//! (`Change::machines`) is where the linked collectors are told too.
//!
//! No async code here: a method that spawns goes into a first `impl Core`
//! block of its own (`docs/development.md`, "Where a change lands in a
//! file").

use super::Core;
use crate::{harness::Change, model::Update};

impl Core {
    /// Tells every open panel that an entry of the change's scope is to
    /// be read again; the update holds nothing of the entry.
    pub(super) fn harness_changed(&self, change: Change) {
        let _ = self.updates.send(Update::Harness {
            scope: change.scope,
        });
    }
}
