//! What happened in the sessions, as rows. An [`Event`] is taken apart
//! into a row of `events`, with what is searched and counted in columns
//! and the rest as JSON, and one of `event_texts`, with what was said.
//! Which field goes where is told by its name (`core::event`).
//!
//! The two have ages of their own: a row of `event_texts` goes after
//! `store.text_days`, the event after `store.days`. Every event has texts
//! at first, if empty ones, but a change of state, which no chat shows. So
//! [`with_texts`] is what a chat reads: it begins where the texts do.
//! History and Analytics read [`without_texts`], which leaves the long
//! rows alone.

use anyhow::Result;
use rusqlite::{Connection, Params, Row};
use serde_json::{Map, Value};
use tracing::warn;

use crate::{
    db::{
        Id, Json, Metadata, Record,
        record::{columns, insert},
    },
    event::{Event, EventKind},
    hub::machines::MachineRecord,
    model::Activity,
    record,
    sessions::SessionRecord,
};

record! {
    /// An event without what was said.
    #[derive(Debug, Clone)]
    pub struct EventRecord in "events" [id] {
        pub id: Id<EventRecord>,
        pub at: i64,
        pub session_id: Id<SessionRecord>,
        /// Where it was: a session can move.
        pub machine_id: Option<Id<MachineRecord>>,
        /// An [`EventKind`], or one a newer ccdash wrote.
        pub kind: String,
        /// The subagent it is about.
        pub agent: Option<String>,
        /// The tool that was called, asked for or refused.
        pub tool: Option<String>,
        /// Whether a tool call succeeded.
        pub ok: Option<bool>,
        /// How long a tool call or a subagent took.
        pub ms: Option<i64>,
        /// The state a session went to.
        pub state: Option<Activity>,
        /// A tool call in a line: its file, the start of its command.
        pub summary: Option<String>,
        /// Its other fields.
        pub data: Metadata,
    }
}

record! {
    /// What was said in an event, under its id.
    #[derive(Debug, Clone)]
    pub struct EventTexts in "event_texts" [id] {
        pub id: Id<EventRecord>,
        /// The event's, to find what is past its age.
        pub at: i64,
        /// What the owner, Claude or a subagent said.
        pub text: Option<String>,
        /// What Claude said a call does.
        pub description: Option<String>,
        /// A Bash call's whole command.
        pub command: Option<String>,
        /// A tool call's output.
        pub output: Option<String>,
    }
}

/// An event as it is read.
#[derive(Debug, Clone, PartialEq)]
pub struct Happened {
    pub id: Id<EventRecord>,
    pub at: i64,
    pub event: Event,
}

/// Stores what happened in `session` on `machine`; none for a transcript
/// that came from no known one.
///
/// # Errors
///
/// The database refuses it.
pub fn put(
    conn: &Connection,
    session: Id<SessionRecord>,
    machine: Option<Id<MachineRecord>>,
    at: i64,
    event: &Event,
) -> Result<Id<EventRecord>> {
    let mut fields = match serde_json::to_value(event)? {
        Value::Object(tagged) => tagged.into_iter().next().map(|(_, fields)| fields),
        _ => None,
    };
    let mut nothing = Map::new();
    let fields = fields
        .as_mut()
        .and_then(Value::as_object_mut)
        .unwrap_or(&mut nothing);
    let mut word = |name: &str| match fields.remove(name) {
        Some(Value::String(word)) => Some(word),
        _ => None,
    };
    let texts = [
        word("text"),
        word("description"),
        word("command"),
        word("output"),
    ];
    let (agent, tool, summary) = (word("agent"), word("tool"), word("summary"));
    let state = word("state").and_then(|word| Activity::parse(&word));
    let id = insert(
        conn,
        &EventRecord {
            id: Id::NEW,
            at,
            session_id: session,
            machine_id: machine,
            kind: event.kind().name().to_owned(),
            agent,
            tool,
            ok: fields.remove("ok").and_then(|ok| ok.as_bool()),
            ms: fields.remove("ms").and_then(|ms| ms.as_i64()),
            state,
            summary,
            data: Json(std::mem::take(fields)),
        },
    )?;
    if event.kind() != EventKind::Activity {
        let [text, description, command, output] = texts;
        insert(
            conn,
            &EventTexts {
                id,
                at,
                text,
                description,
                command,
                output,
            },
        )?;
    }
    Ok(id)
}

/// Stores the event of `kind` with `fields`, by the names [`Event`] has
/// them, in `session` on `host`; both are held where there is none.
#[cfg(any(test, feature = "testing"))]
pub fn put_json(
    conn: &Connection,
    host: &str,
    session: &str,
    at: i64,
    kind: &str,
    fields: Value,
) -> Id<EventRecord> {
    let event = serde_json::from_value(serde_json::json!({ kind: fields }))
        .unwrap_or_else(|e| panic!("{kind} at {at}: {e}"));
    let session = crate::sessions::reserve(conn, session, at).expect("a session's row");
    let machine = crate::hub::machines::reserve_any(conn, host, at).expect("a machine's row");
    put(conn, session, machine, at, &event).expect("a stored event")
}

/// The columns [`read`] takes, of the table `events` under the name `e`.
pub fn bare() -> String {
    columns::<EventRecord>("e")
}

/// The event in the columns of [`bare`], from the row's column `first` on;
/// without its texts. None for one of a kind only a newer ccdash knows.
///
/// # Errors
///
/// The columns are others.
pub fn read(row: &Row<'_>, first: usize) -> rusqlite::Result<Option<Happened>> {
    Ok(whole(EventRecord::read_at(row, first)?, None))
}

/// The events `rest` picks (what follows `FROM events e`), without their
/// texts.
///
/// # Errors
///
/// The database cannot be read.
pub fn without_texts(conn: &Connection, rest: &str, params: impl Params) -> Result<Vec<Happened>> {
    let mut stmt = conn.prepare_cached(&format!("SELECT {} FROM events e {rest}", bare()))?;
    let rows = stmt.query_map(params, |row| read(row, 0))?;
    Ok(rows
        .filter_map(Result::transpose)
        .collect::<rusqlite::Result<_>>()?)
}

/// The events `rest` picks that still have their texts, with them: what
/// follows `FROM events e JOIN event_texts t`.
///
/// # Errors
///
/// The database cannot be read.
pub fn with_texts(conn: &Connection, rest: &str, params: impl Params) -> Result<Vec<Happened>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {}, {} FROM events e JOIN event_texts t ON t.id = e.id {rest}",
        bare(),
        columns::<EventTexts>("t"),
    ))?;
    let rows = stmt.query_map(params, |row| {
        let texts = EventTexts::read_at(row, EventRecord::COLUMNS.len())?;
        Ok(whole(EventRecord::read_at(row, 0)?, Some(texts)))
    })?;
    Ok(rows
        .filter_map(Result::transpose)
        .collect::<rusqlite::Result<_>>()?)
}

/// Puts an event together again.
fn whole(row: EventRecord, texts: Option<EventTexts>) -> Option<Happened> {
    EventKind::parse(&row.kind)?;
    let Json(mut fields) = row.data;
    let mut put = |name: &str, value: Option<Value>| {
        if let Some(value) = value {
            fields.insert(name.to_owned(), value);
        }
    };
    put("agent", row.agent.map(Value::from));
    put("tool", row.tool.map(Value::from));
    put("ok", row.ok.map(Value::from));
    put("ms", row.ms.map(Value::from));
    put("state", row.state.map(|state| state.name().into()));
    put("summary", row.summary.map(Value::from));
    if let Some(texts) = texts {
        put("text", texts.text.map(Value::from));
        put("description", texts.description.map(Value::from));
        put("command", texts.command.map(Value::from));
        put("output", texts.output.map(Value::from));
    }
    let tagged = Map::from_iter([(row.kind, Value::Object(fields))]);
    match serde_json::from_value(Value::Object(tagged)) {
        Ok(event) => Some(Happened {
            id: row.id,
            at: row.at,
            event,
        }),
        Err(e) => {
            warn!("event {}: {e}", row.id.get());
            None
        }
    }
}

#[cfg(test)]
mod tests;
