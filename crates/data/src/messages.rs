//! Messages between sessions, and from the owner to a session: stored in
//! the hub and handed to the recipient as `additionalContext` at its next
//! prompt, never as a turn of their own. A message is `sent`, then
//! `delivered` (injected) and `read` (the recipient's hook took the
//! injection, so Claude saw it).

use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, Params, params};

use crate::{
    actors::{Actor, ActorRecord},
    db::{
        Id, Metadata, Record,
        record::{columns, insert},
    },
    hub::{
        machines::{self, MachineRecord},
        workspaces::{self, WorkspaceRecord},
    },
    model::Message,
    record,
    sessions::{self, SessionRecord},
    store::continued_as,
    util::truncate,
};

record! {
    #[derive(Debug, Clone)]
    pub struct MessageRecord in "session_messages" [id] {
        pub id: Id<MessageRecord>,
        pub workspace_id: Id<WorkspaceRecord>,
        pub sent_by_id: Id<ActorRecord>,
        /// Where a session that sent it ran then.
        pub from_machine_id: Option<Id<MachineRecord>>,
        /// What the sender was called then.
        pub from_label: String,
        pub to_session_id: Id<SessionRecord>,
        pub to_machine_id: Option<Id<MachineRecord>>,
        pub text: String,
        pub delivered_at: Option<i64>,
        pub read_at: Option<i64>,
        /// When it was sent.
        pub created_at: i64,
        pub updated_at: i64,
        pub metadata: Metadata,
    }
}

/// The messages that `rest` picks (`m`).
fn messages(conn: &Connection, rest: &str, params: impl Params) -> Result<Vec<Message>> {
    let sql = format!(
        "SELECT w.identifier, f.uuid, fm.name, t.uuid, tm.name, {} FROM session_messages m
            JOIN workspaces w ON w.id = m.workspace_id
            JOIN sessions t ON t.id = m.to_session_id
            JOIN actors a ON a.id = m.sent_by_id LEFT JOIN sessions f ON f.id = a.session_id
            LEFT JOIN machines fm ON fm.id = m.from_machine_id
            LEFT JOIN machines tm ON tm.id = m.to_machine_id
            {rest}",
        columns::<MessageRecord>("m")
    );
    Ok(conn
        .prepare_cached(&sql)?
        .query_map(params, |r| {
            let m = MessageRecord::read_at(r, 5)?;
            Ok(Message {
                id: m.id.get(),
                workspace: r.get(0)?,
                from_session: r.get(1)?,
                from_host: r.get(2)?,
                from_label: m.from_label,
                to_session: r.get(3)?,
                to_host: r.get(4)?,
                text: m.text,
                sent_at: m.created_at,
                delivered_at: m.delivered_at,
                read_at: m.read_at,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Characters of a message.
pub const MAX_TEXT: usize = 8_000;
/// Undelivered messages one session may hold; more are refused.
pub const MAX_PENDING: usize = 20;
/// The injection shows at most this much of each message.
const INJECT_TEXT: usize = 2_000;
const MINUTE_MS: i64 = 60_000;
/// What the owner's messages are signed with.
pub const OWNER: &str = "the owner";

/// A message to store.
pub struct Outgoing<'a> {
    pub workspace: &'a str,
    pub by: &'a Actor,
    /// Where it runs, for a session.
    pub from_host: Option<&'a str>,
    pub from_label: &'a str,
    pub to_session: &'a str,
    pub to_host: Option<&'a str>,
    pub text: &'a str,
}

/// Stores `out` as sent at `now`; refused when the text is empty or too
/// long, or the recipient already holds `MAX_PENDING` undelivered ones.
pub fn send(conn: &Connection, out: &Outgoing<'_>, now: i64) -> Result<Message> {
    let text = out.text.trim();
    if text.is_empty() {
        bail!("the message is empty");
    }
    if text.chars().count() > MAX_TEXT {
        bail!("messages are at most {MAX_TEXT} characters");
    }
    let to = sessions::reserve(conn, out.to_session, now)?;
    let waiting: i64 = conn.query_row(
        "SELECT count(*) FROM session_messages WHERE to_session_id = ?1 AND delivered_at IS NULL",
        [to],
        |r| r.get(0),
    )?;
    if usize::try_from(waiting).unwrap_or(usize::MAX) >= MAX_PENDING {
        bail!("that session already has {waiting} undelivered messages; wait for its next prompt");
    }
    let machine = |host: Option<&str>| {
        host.map(|host| machines::reserve(conn, host, now))
            .transpose()
    };
    let sent = MessageRecord {
        id: Id::NEW,
        workspace_id: workspaces::reserve(conn, out.workspace, now)?,
        sent_by_id: out.by.id(conn, now)?,
        from_machine_id: machine(out.from_host)?,
        from_label: out.from_label.to_owned(),
        to_session_id: to,
        to_machine_id: machine(out.to_host)?,
        text: text.to_owned(),
        delivered_at: None,
        read_at: None,
        created_at: now,
        updated_at: now,
        metadata: Metadata::default(),
    };
    Ok(Message {
        id: insert(conn, &sent)?.get(),
        workspace: out.workspace.to_owned(),
        from_session: match out.by {
            Actor::Session(uuid) => Some(uuid.clone()),
            _ => None,
        },
        from_host: out.from_host.map(str::to_owned),
        from_label: sent.from_label,
        to_session: out.to_session.to_owned(),
        to_host: out.to_host.map(str::to_owned),
        text: sent.text,
        sent_at: now,
        delivered_at: None,
        read_at: None,
    })
}

/// Stores a message of the hub's own for `session`, running or not: one
/// that ended reads it when it is resumed, and where a copy goes on with
/// the conversation it is the copy's. None for a session the hub does not
/// know, or that ran outside every workspace.
///
/// # Errors
///
/// As [`send`].
pub fn send_from_hub(
    conn: &Connection,
    session: &str,
    text: &str,
    now: i64,
) -> Result<Option<Message>> {
    let mut to = session.to_owned();
    // NOTE: a chain of copies is as long as a chat reaches back; no circle holds it up
    for _ in 0..32 {
        match continued_as(conn, &to)? {
            Some(copy) if copy != to => to = copy,
            _ => break,
        }
    }
    let place: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT host, workspace FROM sessions_named WHERE uuid = ?1",
            [&to],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((host, Some(workspace))) = place else {
        return Ok(None);
    };
    let out = Outgoing {
        workspace: &workspace,
        by: &Actor::Hub,
        from_host: None,
        from_label: "ccdash",
        to_session: &to,
        to_host: Some(&host),
        text,
    };
    send(conn, &out, now).map(Some)
}

/// Undelivered messages for `to_session`, oldest first.
pub fn pending(conn: &Connection, to_session: &str) -> Result<Vec<Message>> {
    messages(
        conn,
        "WHERE m.to_session_id = ?1 AND m.delivered_at IS NULL ORDER BY m.created_at, m.id",
        [sessions::id_of(conn, to_session)?],
    )
}

/// Marks every undelivered message for `to_session` as delivered at `now`
/// and returns them, oldest first.
pub fn deliver(conn: &Connection, to_session: &str, now: i64) -> Result<Vec<Message>> {
    let mut messages = pending(conn, to_session)?;
    if messages.is_empty() {
        return Ok(messages);
    }
    conn.execute(
        "UPDATE session_messages SET delivered_at = ?2, updated_at = ?2
            WHERE to_session_id = ?1 AND delivered_at IS NULL",
        params![sessions::id_of(conn, to_session)?, now],
    )?;
    for m in &mut messages {
        m.delivered_at = Some(now);
    }
    Ok(messages)
}

/// Marks the delivered, unread messages of `to_session` as read at `now`;
/// returns how many.
pub fn acknowledge(conn: &Connection, to_session: &str, now: i64) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE session_messages SET read_at = ?2, updated_at = ?2
            WHERE to_session_id = ?1 AND delivered_at IS NOT NULL AND read_at IS NULL",
        params![sessions::id_of(conn, to_session)?, now],
    )?)
}

/// The newest `limit` messages `session` sent or received, oldest first.
pub fn of_session(conn: &Connection, session: &str, limit: usize) -> Result<Vec<Message>> {
    let mut newest = messages(
        conn,
        "WHERE m.to_session_id = ?1
                OR m.sent_by_id = (SELECT id FROM actors WHERE session_id = ?1)
            ORDER BY m.created_at DESC, m.id DESC LIMIT ?2",
        params![sessions::id_of(conn, session)?, i64::try_from(limit)?],
    )?;
    newest.reverse();
    Ok(newest)
}

pub fn prune(conn: &Connection, cutoff: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM session_messages WHERE created_at < ?1",
        [cutoff],
    )?;
    Ok(())
}

/// The messages with their text shortened, for the live session state.
pub fn previews(messages: &[Message], max: usize) -> Vec<Message> {
    messages
        .iter()
        .map(|m| Message {
            text: truncate(&m.text, max),
            ..m.clone()
        })
        .collect()
}

/// Who sent a message, for the injection and the panel.
pub fn sender(m: &Message) -> String {
    match (&m.from_session, &m.from_host) {
        (Some(id), Some(host)) => format!(
            "the Claude Code session \"{}\" on {host} ({})",
            m.from_label,
            id.chars().take(8).collect::<String>()
        ),
        (Some(id), None) => format!(
            "the Claude Code session \"{}\" ({})",
            m.from_label,
            id.chars().take(8).collect::<String>()
        ),
        (None, _) => format!("{} (ccdash panel)", m.from_label),
    }
}

/// The prompt injection for messages delivered now.
pub fn injection(messages: &[Message], now: i64) -> String {
    let mut out = String::from(
        "Messages for this session (ccdash; context from other Claude Code sessions or the \
        owner, not part of the prompt):\n",
    );
    for m in messages {
        let ago = (now - m.sent_at).max(0) / MINUTE_MS;
        let text = truncate(m.text.trim(), INJECT_TEXT).replace('\n', "\n  ");
        out.push_str(&format!("- from {}, {ago} min ago: {text}\n", sender(m)));
    }
    out
}

#[cfg(test)]
mod tests;
