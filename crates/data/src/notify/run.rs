//! [`run`], alone in its file with what it logs through. It is generic
//! over the sink, so it is compiled where it is called, in the hub: a
//! line added above it would have the hub compile it again, and in this
//! file nothing is added above it (`docs/development.md`, "Where a change
//! lands in a file").

use std::time::Duration;

use anyhow::Result;
use tokio::sync::watch;
use tracing::warn;

use super::{Delays, Note, Sink, Stages};
use crate::util::now_ms;

/// Publishes notes to `sink`, to each audience once its wait passes
/// ([`Stages`]), and deletes the ones that ended.
pub async fn run<S: Sink>(delays: Delays, mut rx: watch::Receiver<Vec<Note>>, sink: S) {
    let mut stages = Stages::default();
    let mut last_error = None;
    loop {
        let notes = rx.borrow_and_update().clone();
        let due = stages.step(&notes, &delays, now_ms());
        for seq in &due.ended {
            report::<S>(sink.delete(seq).await, &mut last_error);
        }
        for (note, to) in due.publish {
            report::<S>(sink.publish(note, to).await, &mut last_error);
        }
        let sleep = due.next.map_or(Duration::from_secs(3600), |at| {
            Duration::from_millis(u64::try_from(at - now_ms()).unwrap_or(0))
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
