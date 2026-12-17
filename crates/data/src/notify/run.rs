//! [`run`], alone in its file with what it logs through. It is generic
//! over the sink, so it is compiled where it is called, in the hub: a
//! line added above it would have the hub compile it again, and in this
//! file nothing is added above it (`docs/development.md`, "Where a change
//! lands in a file").

use std::{collections::HashSet, time::Duration};

use anyhow::Result;
use tokio::sync::watch;
use tracing::warn;

use super::{Delays, Note, Sink};
use crate::util::now_ms;

/// Publishes notes to `sink` once their wait passes and deletes the ones
/// that ended.
pub async fn run<S: Sink>(delays: Delays, mut rx: watch::Receiver<Vec<Note>>, sink: S) {
    let mut shown: HashSet<String> = HashSet::new();
    let mut last_error = None;
    loop {
        let notes = rx.borrow_and_update().clone();
        let now = now_ms();
        let live: HashSet<&str> = notes.iter().map(|n| n.seq.as_str()).collect();
        let ended: Vec<String> = shown
            .iter()
            .filter(|seq| !live.contains(seq.as_str()))
            .cloned()
            .collect();
        for seq in ended {
            shown.remove(&seq);
            report::<S>(sink.delete(&seq).await, &mut last_error);
        }
        let mut next = None::<i64>;
        for note in &notes {
            if shown.contains(&note.seq) {
                continue;
            }
            let wait = delays.of(note.focused);
            let due = note.opened_at + 1000 * i64::try_from(wait).unwrap_or(i64::MAX / 2000);
            if due <= now {
                shown.insert(note.seq.clone());
                report::<S>(sink.publish(note).await, &mut last_error);
            } else {
                next = Some(next.map_or(due, |n| n.min(due)));
            }
        }
        let sleep = next.map_or(Duration::from_secs(3600), |due| {
            Duration::from_millis(u64::try_from(due - now_ms()).unwrap_or(0))
        });
        tokio::select! {
            changed = rx.changed() => if changed.is_err() { return },
            () = tokio::time::sleep(sleep) => {}
        }
    }
}

/// Logs each new kind of failure once.
fn report<S: Sink>(result: Result<()>, last_error: &mut Option<String>) {
    match result {
        Ok(()) => *last_error = None,
        Err(e) => {
            let message = format!("{e:#}");
            if last_error.as_ref() != Some(&message) {
                warn!("{}: {message}", S::NAME);
                *last_error = Some(message);
            }
        }
    }
}
