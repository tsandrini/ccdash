//! [`Store::exec`], alone in its file. It is generic, so it is compiled
//! where it is called, in the hub: a line added above it would have the
//! hub compile every caller again, and in this file nothing is added
//! above it (`docs/development.md`, "Where a change lands in a file").

use anyhow::{Context, Result};
use rusqlite::Connection;
use tokio::sync::oneshot;

use super::{Job, Store};

impl Store {
    /// Runs `f` on the writer connection (the one place that writes) and
    /// hands back its result; queued messages ahead of it land first.
    pub async fn exec<R, F>(&self, f: F) -> Result<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut Connection) -> R + Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        let job = Job::Exec(Box::new(move |conn| {
            let _ = tx.send(f(conn));
        }));
        self.tx.send(job).ok().context("store stopped")?;
        rx.await.context("store stopped")
    }

    /// [`Self::exec`] for a thread of its own: waits without a runtime.
    pub fn exec_waiting<R, F>(&self, f: F) -> Result<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut Connection) -> R + Send + 'static,
    {
        let (tx, rx) = oneshot::channel();
        let job = Job::Exec(Box::new(move |conn| {
            let _ = tx.send(f(conn));
        }));
        self.tx.send(job).ok().context("store stopped")?;
        rx.blocking_recv().context("store stopped")
    }
}
