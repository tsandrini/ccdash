//! What Claude Code told of itself through its OpenTelemetry export (the
//! collector's `otlp`): each request to the API in a table of its own, and
//! what it counts beside them, one kind to a row, in another. A record
//! comes as a name with fields; [`put`] takes it apart.

use anyhow::Result;
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    db::{Id, record::insert},
    hub::machines::MachineRecord,
    record,
    sessions::SessionRecord,
    text_enum,
};

/// The name of a request that was answered.
const REQUEST: &str = "api_request";
/// The name of one that failed.
const ERROR: &str = "api_error";

record! {
    /// A request to the API.
    #[derive(Debug, Clone)]
    pub struct ApiRequestRecord in "api_requests" [id] {
        pub id: Id<ApiRequestRecord>,
        pub at: i64,
        pub session_id: Id<SessionRecord>,
        /// Where it was: a session can move.
        pub machine_id: Option<Id<MachineRecord>>,
        /// The model's id, `claude-opus-5-5`.
        pub model: Option<String>,
        /// What asked: `repl_main_thread`, `agent:builtin:Explore`,
        /// `compact`.
        pub source: Option<String>,
        /// Whether it was answered.
        pub ok: bool,
        /// What the API said to one that failed: `529`.
        pub status: Option<String>,
        /// How long it took.
        pub ms: Option<i64>,
        /// How long the first token took.
        pub ttft_ms: Option<i64>,
        pub input_tokens: i64,
        pub output_tokens: i64,
        pub cache_read_tokens: i64,
        pub cache_write_tokens: i64,
        /// At the API's prices.
        pub cost_usd: Option<f64>,
    }
}

record! {
    /// Something Claude Code counts.
    #[derive(Debug, Clone)]
    pub struct MetricRecord in "metrics" [id] {
        pub id: Id<MetricRecord>,
        pub at: i64,
        pub session_id: Id<SessionRecord>,
        /// Where it was: a session can move.
        pub machine_id: Option<Id<MachineRecord>>,
        /// A [`MetricKind`], or one a newer ccdash wrote.
        pub kind: String,
        /// How many, or how many seconds.
        pub value: f64,
        /// The tool a decision was on.
        pub tool: Option<String>,
        /// `accept` or `reject`.
        pub decision: Option<String>,
        /// Who decided (`config`, `user_temporary`), or whose time it was:
        /// `user` or `cli`.
        pub source: Option<String>,
        /// The language of the edited file.
        pub language: Option<String>,
    }
}

text_enum! {
    /// What Claude Code counts.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum MetricKind {
        /// A tool call that was let through or refused.
        ToolDecision = "tool_decision",
        /// Edits that were taken or refused.
        EditDecision = "edit_decision",
        Commit = "commit",
        PullRequest = "pull_request",
        /// Seconds someone typed or Claude worked.
        ActiveTime = "active_time",
    }
}

/// Stores the record `name` with its fields `data`. One of a name nobody
/// knows is a metric without more than how many there were.
///
/// # Errors
///
/// The database refuses it.
pub fn put(
    conn: &Connection,
    session: Id<SessionRecord>,
    machine: Option<Id<MachineRecord>>,
    at: i64,
    name: &str,
    data: &Value,
) -> Result<()> {
    let text = |key: &str| match &data[key] {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    };
    let number = |key: &str| data[key].as_f64();
    // NOTE: the export has every number as a float
    let whole = |key: &str| number(key).map(|n| n as i64);
    let tokens = |key: &str| whole(key).unwrap_or(0).max(0);
    if [REQUEST, ERROR].contains(&name) {
        insert(
            conn,
            &ApiRequestRecord {
                id: Id::NEW,
                at,
                session_id: session,
                machine_id: machine,
                model: text("model"),
                source: text("source"),
                ok: name == REQUEST,
                status: text("status"),
                ms: whole("ms"),
                ttft_ms: whole("ttft"),
                input_tokens: tokens("input"),
                output_tokens: tokens("output"),
                cache_read_tokens: tokens("cache_read"),
                cache_write_tokens: tokens("cache_write"),
                cost_usd: number("cost"),
            },
        )?;
        return Ok(());
    }
    insert(
        conn,
        &MetricRecord {
            id: Id::NEW,
            at,
            session_id: session,
            machine_id: machine,
            kind: name.to_owned(),
            value: number("secs").or_else(|| number("n")).unwrap_or(1.0),
            tool: text("tool"),
            decision: text("decision"),
            source: text("source").or_else(|| text("type")),
            language: text("language"),
        },
    )?;
    Ok(())
}

/// [`put`] by names: `session` on `host`, both held where there is none.
#[cfg(any(test, feature = "testing"))]
pub fn put_json(conn: &Connection, host: &str, session: &str, at: i64, name: &str, data: Value) {
    let session = crate::sessions::reserve(conn, session, at).expect("a session's row");
    let machine = crate::hub::machines::reserve_any(conn, host, at).expect("a machine's row");
    put(conn, session, machine, at, name, &data).expect("a stored record");
}

#[cfg(test)]
mod tests;
