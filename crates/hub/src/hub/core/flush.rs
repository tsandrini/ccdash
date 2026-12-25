//! What an input changed, restored, stored and broadcast (`Core::flush`),
//! and the end of a private chat, which it finds.

use std::collections::{HashMap, HashSet};

use tracing::{info, warn};

use super::Core;
use crate::{
    hub::chats,
    model::{Activity, Update},
    protocol::{ToCollector, reads_ask},
    state::{Effects, StoreMsg},
    store,
};

impl Core {
    /// A private chat ended: its memory goes, and so does whatever of it
    /// reached the disk beyond its numbers: here, in the synced files and
    /// the catalog (the purge task), and on every machine.
    fn end_chat(&mut self, id: &str) {
        self.chats_ended.insert(id.to_owned());
        self.chats.end(id);
        let (store, gone) = (self.store.clone(), id.to_owned());
        tokio::spawn(async move {
            if let Ok(Err(e)) = store.exec(move |conn| chats::purge_rows(conn, &gone)).await {
                warn!("purging a private chat: {e:#}");
            }
        });
        let _ = self.chat_ended.send(id.to_owned());
        let hosts: Vec<String> = self.links.keys().cloned().collect();
        for host in hosts {
            self.tell(
                &host,
                ToCollector::Purge {
                    session: id.to_owned(),
                },
            );
        }
        info!("private chat {} ended: purged", &id[..id.len().min(8)]);
    }

    /// Restores, stores and broadcasts what an input changed on `host`;
    /// lets go of asks the state closed, refreshes the notification
    /// candidates and closes the sessions that wrapped up.
    pub(super) fn flush(&mut self, host: &str, mut fx: Effects) {
        let close = std::mem::take(&mut fx.close);
        self.hold_requests(host, &mut fx);
        // NOTE: an older collector cannot read every prompt the hub holds itself
        let speaks = self.hosts.get(host).and_then(|h| h.protocol);
        let Some(state) = self.states.get_mut(host) else {
            return;
        };
        if let Some(conn) = &self.reader {
            for id in fx.created.clone() {
                match store::restored(conn, host, &id) {
                    Ok(saved) => {
                        if let Some(on) = &saved.host {
                            self.on.entry(id.clone()).or_insert_with(|| on.clone());
                        }
                        // NOTE: a finished job Claude Code still lists on a machine the session left
                        let left_behind = saved.host.as_deref().is_some_and(|on| on != host)
                            && state.session(&id).is_some_and(|s| s.asleep);
                        if left_behind {
                            state.drop_copy(&id);
                            fx.store
                                .retain(|msg| chats::session_of(msg) != Some(id.as_str()));
                        } else {
                            state.restore(&id, saved, &mut fx);
                        }
                    }
                    Err(e) => {
                        warn!("restoring {id}, not shown until it can be read: {e:#}");
                        state.unread(&id);
                        fx.store
                            .retain(|msg| chats::session_of(msg) != Some(id.as_str()));
                    }
                }
            }
        }
        // NOTE: a private chat's words stay in memory; the disk gets its numbers
        let private: HashSet<String> = state
            .sessions()
            .filter(|s| s.private_chat)
            .map(|s| s.id.clone())
            .collect();
        let marked: Vec<String> = private
            .iter()
            .filter(|id| !self.chat_ids.borrow().contains(*id))
            .cloned()
            .collect();
        for id in marked {
            self.chat_ids.send_modify(|set| {
                set.insert(id.clone());
            });
            // NOTE: what was stored before the mark arrived (the agents poll) goes
            let store = self.store.clone();
            tokio::spawn(async move {
                if let Ok(Err(e)) = store.exec(move |conn| chats::purge_rows(conn, &id)).await {
                    warn!("purging a private chat: {e:#}");
                }
            });
        }
        let mut kept: HashMap<String, Vec<StoreMsg>> = HashMap::new();
        for msg in fx.store {
            match chats::session_of(&msg).filter(|id| private.contains(*id)) {
                Some(id) => {
                    let id = id.to_owned();
                    if let Some(numbers) = chats::on_disk(&msg) {
                        self.store.send(host, numbers);
                    }
                    kept.entry(id).or_default().push(msg);
                }
                None => self.store.send(host, msg),
            }
        }
        for (id, msgs) in kept {
            self.chats.write(&id, host, msgs);
        }
        let mut down: Vec<ToCollector> = Vec::new();
        let mut changed = Vec::new();
        for id in fx.touched {
            let Some(session) = state.session(&id) else {
                continue;
            };
            let key = (host.to_owned(), id.clone());
            if self.published.get(&key) != Some(session) {
                self.published.insert(key, session.clone());
                let mut sent = session.clone();
                if let Some(protocol) = speaks {
                    sent.asks.retain(|a| reads_ask(protocol, &a.kind));
                }
                down.push(ToCollector::Update {
                    update: Box::new(Update::Session {
                        session: Box::new(sent),
                    }),
                });
                changed.push(id);
            }
        }
        for id in fx.removed {
            self.published.remove(&(host.to_owned(), id.clone()));
            down.push(ToCollector::Update {
                update: Box::new(Update::Removed {
                    host: host.to_owned(),
                    id: id.clone(),
                }),
            });
            changed.push(id);
        }
        for id in &changed {
            self.show(id, host);
        }
        let ended: Vec<String> = changed
            .iter()
            .filter(|id| !self.chats_ended.contains(*id))
            .filter(|id| {
                self.states
                    .get(host)
                    .is_none_or(|st| st.session(id).is_none_or(|s| s.activity == Activity::Gone))
            })
            .filter(|id| self.chat_ids.borrow().contains(*id))
            .cloned()
            .collect();
        for id in ended {
            self.end_chat(&id);
        }
        let limits_changed = fx.rate_limits;
        let closed: Vec<(String, String)> = self
            .pending
            .iter()
            .filter(|(id, p)| {
                p.host == host
                    && self
                        .states
                        .get(host)
                        .is_none_or(|s| s.ask(&p.session, id).is_none())
            })
            .map(|(id, p)| (id.clone(), p.host.clone()))
            .collect();
        for (id, _) in &closed {
            self.pending.remove(id);
            down.push(ToCollector::AskRelease { id: id.clone() });
        }
        for msg in down {
            self.tell(host, msg);
        }
        if limits_changed && let Some(limits) = self.rate_limits() {
            let update = Update::RateLimits {
                rate_limits: limits,
            };
            let hosts: Vec<String> = self.links.keys().cloned().collect();
            for h in hosts {
                self.tell(
                    &h,
                    ToCollector::Update {
                        update: Box::new(update.clone()),
                    },
                );
            }
            let _ = self.updates.send(update);
        }
        self.refresh_notes();
        for id in close {
            self.close_resolved(host, &id);
        }
        self.requests_after(host);
    }
}
