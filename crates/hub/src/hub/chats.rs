//! Private chats on the hub: kept in memory only, and gone when they end.
//!
//! What the reducer would store for a private chat goes to a database of
//! its own in memory instead, so its page in the panel works as any
//! session's while it runs. The hub's database gets its numbers alone
//! (samples, process samples, telemetry, and the session's row without
//! its title or name). When the chat ends, the memory goes, and whatever
//! of it reached the hub's database, its synced files and the catalog is
//! deleted ([`purge_rows`], and the hub's purge task for the rest).

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use anyhow::Result;
use rusqlite::{Connection, params};
use tracing::warn;

use crate::{claims, sessions, state::StoreMsg, store, util::now_ms};

/// A private chat's database in memory.
pub type ChatStore = Arc<Mutex<Connection>>;

/// The private chats running now, by session id.
#[derive(Default)]
pub struct Chats {
    live: HashMap<String, ChatStore>,
}

impl Chats {
    /// Writes `msgs` of the chat `id` to its memory, which a first write
    /// opens.
    pub fn write(&mut self, id: &str, host: &str, msgs: Vec<StoreMsg>) {
        if msgs.is_empty() {
            return;
        }
        let chat = match self.live.get(id) {
            Some(chat) => chat.clone(),
            None => match store::memory_store() {
                Ok(conn) => {
                    let chat = Arc::new(Mutex::new(conn));
                    self.live.insert(id.to_owned(), chat.clone());
                    chat
                }
                Err(e) => return warn!("a private chat's memory: {e:#}"),
            },
        };
        let batch: Vec<(String, StoreMsg)> =
            msgs.into_iter().map(|m| (host.to_owned(), m)).collect();
        let mut conn = chat.lock().expect("a chat's memory");
        if let Err(e) = store::write_batch(&mut conn, &batch) {
            warn!("a private chat's memory: {e:#}");
        }
    }

    /// The memory of the chat `id`, while it runs.
    pub fn get(&self, id: &str) -> Option<ChatStore> {
        self.live.get(id).cloned()
    }

    /// Forgets the chat `id`: its memory goes.
    pub fn end(&mut self, id: &str) {
        self.live.remove(id);
    }
}

/// The session a stored message is about, when it is about one.
pub fn session_of(msg: &StoreMsg) -> Option<&str> {
    match msg {
        StoreMsg::Event { session, .. }
        | StoreMsg::Sample { session, .. }
        | StoreMsg::ProcSample { session, .. }
        | StoreMsg::Claim { session, .. }
        | StoreMsg::Placed { session, .. }
        | StoreMsg::Adopted { session }
        | StoreMsg::Telemetry { session, .. } => Some(session),
        StoreMsg::Session { id, .. } => Some(id),
        StoreMsg::Draft { key, .. } | StoreMsg::DraftRemove { key } => key
            .strip_prefix("session:")
            .or_else(|| key.strip_prefix("resume:")),
        StoreMsg::Worktrees { .. }
        | StoreMsg::Limit { .. }
        | StoreMsg::Host(_)
        | StoreMsg::ForgetHost => None,
    }
}

/// What of a private chat's message the hub's database keeps: its numbers
/// (cost, tokens, context, process usage) and its row without the words
/// that say what it was about.
pub fn on_disk(msg: &StoreMsg) -> Option<StoreMsg> {
    match msg {
        StoreMsg::Sample { .. }
        | StoreMsg::ProcSample { .. }
        | StoreMsg::Telemetry { .. }
        | StoreMsg::Adopted { .. }
        | StoreMsg::Placed { .. } => Some(msg.clone()),
        StoreMsg::Session {
            id,
            cwd,
            kind,
            started_at,
            ended_at,
            launched,
            workspace,
            project,
            pinned,
            parent,
            model,
            model_id,
            effort,
            ..
        } => Some(StoreMsg::Session {
            id: id.clone(),
            cwd: cwd.clone(),
            name: None,
            title: None,
            kind: *kind,
            started_at: *started_at,
            ended_at: *ended_at,
            branch: None,
            launched: *launched,
            workspace: workspace.clone(),
            project: project.clone(),
            pinned: *pinned,
            continues: None,
            parent: parent.clone(),
            model: model.clone(),
            model_id: model_id.clone(),
            effort: effort.clone(),
        }),
        _ => None,
    }
}

/// Deletes from the hub's database what it holds of the chat `id` beyond
/// its numbers: the conversation, its title, drafts, messages and claim.
pub fn purge_rows(conn: &Connection, id: &str) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM events WHERE session = ?1", [id])?;
    tx.execute("DELETE FROM event_facts WHERE session = ?1", [id])?;
    tx.execute(
        "UPDATE sessions SET title = NULL, name = NULL, branch = NULL, continues_id = NULL,
                parent_id = NULL, updated_at = ?2
            WHERE uuid = ?1",
        params![id, now_ms()],
    )?;
    tx.execute(
        "DELETE FROM drafts WHERE key = 'session:' || ?1 OR key = 'resume:' || ?1",
        [id],
    )?;
    let row = sessions::id_of(&tx, id)?;
    tx.execute(
        "DELETE FROM session_messages WHERE to_session_id = ?1 OR from_session_id = ?1",
        [row],
    )?;
    claims::save(&tx, id, None)?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::model::Kind;

    fn session(id: &str) -> StoreMsg {
        StoreMsg::Session {
            id: id.into(),
            cwd: "/w/secret".into(),
            name: Some("job".into()),
            title: Some("Salary talks".into()),
            kind: Kind::Interactive,
            started_at: 1,
            ended_at: None,
            branch: Some("main".into()),
            launched: true,
            workspace: Some("w".into()),
            project: Some("secret".into()),
            pinned: false,
            continues: None,
            parent: None,
            model: Some("Opus".into()),
            model_id: None,
            effort: None,
        }
    }

    #[test]
    fn only_numbers_reach_the_disk() {
        let event = StoreMsg::Event {
            ts: 1,
            session: "c".into(),
            kind: "prompt",
            data: json!({ "text": "what do I ask for" }),
        };
        assert!(on_disk(&event).is_none());
        let Some(StoreMsg::Session {
            title,
            name,
            branch,
            project,
            ..
        }) = on_disk(&session("c"))
        else {
            panic!("the row goes, stripped");
        };
        assert_eq!((title, name, branch), (None, None, None));
        assert_eq!(project.as_deref(), Some("secret"));
        assert_eq!(session_of(&event), Some("c"));
        let draft = StoreMsg::Draft {
            key: "session:c".into(),
            text: "x".into(),
            at: 1,
        };
        assert_eq!(session_of(&draft), Some("c"));
    }

    #[test]
    fn a_chat_lives_in_memory_and_its_rows_are_purged() {
        let mut chats = Chats::default();
        chats.write(
            "c",
            "navi",
            vec![
                session("c"),
                StoreMsg::Event {
                    ts: 2,
                    session: "c".into(),
                    kind: "prompt",
                    data: json!({ "text": "hello" }),
                },
            ],
        );
        let memory = chats.get("c").unwrap();
        let n: i64 = memory
            .lock()
            .unwrap()
            .query_row("SELECT count(*) FROM events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        chats.end("c");
        assert!(chats.get("c").is_none());

        let mut disk = store::memory();
        store::write_batch(
            &mut disk,
            &[
                ("navi".into(), session("c")),
                (
                    "navi".into(),
                    StoreMsg::Event {
                        ts: 2,
                        session: "c".into(),
                        kind: "prompt",
                        data: json!({ "text": "hello" }),
                    },
                ),
            ],
        )
        .unwrap();
        purge_rows(&disk, "c").unwrap();
        let (events, facts): (i64, i64) = disk
            .query_row(
                "SELECT (SELECT count(*) FROM events), (SELECT count(*) FROM event_facts)",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((events, facts), (0, 0));
        let title: Option<String> = disk
            .query_row("SELECT title FROM sessions WHERE uuid = 'c'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(
            title, None,
            "the row stays for its numbers, without its title"
        );
    }
}
