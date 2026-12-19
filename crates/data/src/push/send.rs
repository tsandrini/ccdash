//! The async half of [`Push`], alone in its file: what picks the devices
//! and delivers to them, and the notifier's sink on top. An `async fn` is
//! compiled where it is awaited, in the hub: a line added above one would
//! have the hub compile it again, and this file is short
//! (`docs/development.md`, "Where a change lands in a file").

use std::sync::{Arc, PoisonError};

use anyhow::Result;
use serde_json::{Value, json};
use tracing::info;

use super::{Device, Outcome, Push, Subscription, devices, settle, shaped, summarize, topic};
use crate::{
    notify::{Audience, Note, Sink},
    permissions::Permission,
    util::now_ms,
};

impl Push {
    /// The subscriptions a message may go to now, each with its device.
    async fn devices(self: &Arc<Self>) -> Result<Vec<(Subscription, Device)>> {
        let store = self.store.clone();
        let private = self.private.borrow().clone();
        let known = self.workspaces.names();
        let now = now_ms();
        tokio::task::spawn_blocking(move || devices(&store.reader()?, &known, &private, now))
            .await?
    }

    /// Sends `payload` to every subscription whose token still works and
    /// holds `push:manage`, and records how it went; a later message with
    /// the same `topic` replaces an undelivered one. For a message that
    /// tells nothing of a session or a workspace (the test message).
    pub async fn send_all(
        self: &Arc<Self>,
        payload: &Value,
        urgent: bool,
        topic: &str,
    ) -> Result<Vec<(Subscription, Outcome)>> {
        let to = self
            .devices()
            .await?
            .into_iter()
            .filter(|(_, device)| device.grant.holds(Permission::PushManage))
            .map(|(sub, _)| (sub, payload.clone()))
            .collect();
        self.deliver(to, urgent, topic).await
    }

    /// Sends each subscription of `to` its own payload and records how it
    /// went.
    async fn deliver(
        self: &Arc<Self>,
        to: Vec<(Subscription, Value)>,
        urgent: bool,
        topic: &str,
    ) -> Result<Vec<(Subscription, Outcome)>> {
        let mut out = Vec::with_capacity(to.len());
        for (sub, payload) in to {
            let (this, s, body, topic) = (
                self.clone(),
                sub.clone(),
                payload.to_string(),
                topic.to_owned(),
            );
            let outcome =
                tokio::task::spawn_blocking(move || this.send(&s, body.as_bytes(), urgent, &topic))
                    .await?;
            if let Outcome::Dropped { status } = &outcome {
                info!(
                    "push: dropping subscription {} ({}): {status}",
                    sub.id,
                    sub.user_agent.as_deref().unwrap_or("unknown device")
                );
            }
            let (id, o, now) = (sub.id, outcome.clone(), now_ms());
            self.store
                .exec(move |conn| settle(conn, id, &o, now))
                .await??;
            out.push((sub, outcome));
        }
        Ok(out)
    }
}

impl Sink for Arc<Push> {
    const NAME: &'static str = "push";

    async fn publish(&self, note: &Note, audience: Audience) -> Result<()> {
        let category = note.content.category;
        let told = self.told(&note.seq);
        let mut to = Vec::new();
        for (sub, device) in self.devices().await? {
            // NOTE: once per device: one that changed sides between the two waits has it
            if !sub.among(audience) || !sub.wants(category) || told.contains(&sub.endpoint) {
                continue;
            }
            if let Some(payload) = shaped(note, &sub, &device)? {
                to.push((sub, payload));
            }
        }
        self.shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(note.seq.clone())
            .or_default()
            .extend(to.iter().map(|(sub, _)| sub.endpoint.clone()));
        summarize(
            &self
                .deliver(to, note.content.urgent, &topic(&note.seq))
                .await?,
        )
    }

    async fn delete(&self, seq: &str) -> Result<()> {
        // NOTE: a `close` names its note: it goes only where the note went
        let told = self
            .shown
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(seq)
            .unwrap_or_default();
        let payload = json!({ "type": "close", "tag": seq });
        let to = self
            .devices()
            .await?
            .into_iter()
            .filter(|(sub, _)| told.contains(&sub.endpoint))
            .map(|(sub, _)| (sub, payload.clone()))
            .collect();
        summarize(&self.deliver(to, false, &topic(seq)).await?)
    }
}
