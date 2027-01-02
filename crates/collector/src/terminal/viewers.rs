//! Who is on a shell. Several browsers may be on one at once, each with an
//! attachment to tmux of its own; the shell has one size, though, and a
//! program that asks its terminal something wants one answer. Both are the
//! business of the browser the shell was last used from: the one that
//! *sizes* it. When that one goes, the one before it does.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use tokio::sync::watch;

use super::{Ended, Viewer};

#[derive(Debug, Default)]
struct Shell {
    /// Who is on it, by when they last used it: the last one sizes it.
    on: Vec<(u64, String)>,
    /// Why it is about to end, where ccdash ends it.
    ending: Option<Ended>,
}

/// Who is on each of the machine's shells.
#[derive(Debug, Default)]
pub struct Viewers {
    shells: Mutex<HashMap<String, watch::Sender<Shell>>>,
    next: AtomicU64,
}

/// A browser's place on a shell; given up when dropped.
#[derive(Debug)]
pub struct Place {
    viewers: Arc<Viewers>,
    shell: String,
    me: u64,
    changes: watch::Receiver<Shell>,
}

impl Viewers {
    /// Sits a browser called `name` down at `shell`. With `take` it sizes
    /// it; without, only where nobody else is on it.
    pub fn join(self: &Arc<Self>, shell: &str, name: &str, take: bool) -> Place {
        let me = self.next.fetch_add(1, Ordering::Relaxed);
        let mut shells = self.shells.lock().expect("viewers");
        let tell = shells
            .entry(shell.to_owned())
            .or_insert_with(|| watch::Sender::new(Shell::default()));
        tell.send_modify(|shell| {
            let at = if take { shell.on.len() } else { 0 };
            shell.on.insert(at, (me, name.to_owned()));
        });
        let mut changes = tell.subscribe();
        changes.mark_changed();
        Place {
            viewers: self.clone(),
            shell: shell.to_owned(),
            me,
            changes,
        }
    }

    /// Notes why `shell` is about to end, for the browsers on it; none
    /// when it does not end after all.
    pub fn ending(&self, shell: &str, why: Option<Ended>) {
        if let Some(tell) = self.shells.lock().expect("viewers").get(shell) {
            // NOTE: they hear of the end itself from tmux
            tell.send_if_modified(|shell| {
                shell.ending = why;
                false
            });
        }
    }
}

impl Place {
    /// The shell is used from here: this browser sizes it from now on.
    pub fn take(&self) {
        let shells = self.viewers.shells.lock().expect("viewers");
        if let Some(tell) = shells.get(&self.shell) {
            tell.send_if_modified(|shell| {
                let Some(at) = shell.on.iter().position(|(who, _)| *who == self.me) else {
                    return false;
                };
                let last = at + 1 == shell.on.len();
                let me = shell.on.remove(at);
                shell.on.push(me);
                !last
            });
        }
    }

    /// Whether this browser sizes the shell.
    pub fn sizes(&self) -> bool {
        let shell = self.changes.borrow();
        shell.on.last().is_some_and(|(who, _)| *who == self.me)
    }

    /// Everyone on the shell, this browser included, the one that sizes it
    /// first; what was told of it counts as seen.
    pub fn viewers(&mut self) -> Vec<Viewer> {
        let shell = self.changes.borrow_and_update();
        let on = shell.on.iter().rev().enumerate();
        on.map(|(at, (who, name))| Viewer {
            name: name.clone(),
            you: *who == self.me,
            sizes: at == 0,
        })
        .collect()
    }

    /// Returns once someone came, went, or took the shell's size since
    /// [`Self::viewers`] was last read; at once when it never was.
    pub async fn changed(&mut self) {
        // NOTE: no error: who would tell of a change is kept for as long as anyone is on the shell
        let _ = self.changes.changed().await;
    }

    /// Why the shell ended, where ccdash ended it.
    pub fn ending(&self) -> Option<Ended> {
        self.changes.borrow().ending
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut shells = self.viewers.shells.lock().expect("viewers");
        let Some(tell) = shells.get(&self.shell) else {
            return;
        };
        tell.send_modify(|shell| shell.on.retain(|(who, _)| *who != self.me));
        let empty = tell.borrow().on.is_empty();
        if empty {
            shells.remove(&self.shell);
        }
    }
}

#[cfg(test)]
mod tests;
