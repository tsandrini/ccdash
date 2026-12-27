//! Datagram format between `ccdash emit`/`ccdash tee` and the daemon.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::util::truncate;

pub const VERSION: u8 = 1;
/// Well under the default unix datagram send buffer.
pub const MAX_DATAGRAM: usize = 60 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Hook,
    Statusline,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub v: u8,
    pub source: Source,
    /// Unix milliseconds at the time the emitter ran.
    pub ts: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// Remote Control session id (`CLAUDE_CODE_BRIDGE_SESSION_ID`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_id: Option<String>,
    /// A queued title this hook handed to Claude Code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applied_title: Option<String>,
    /// The launch that started the session (`CCDASH_LAUNCH`), when the
    /// panel did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch: Option<String>,
    /// The project the session was started for (`CCDASH_PROJECT`, which
    /// `claude --project` sets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The session whose command started this one's process, told when it
    /// starts: the process inherited that session's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_by: Option<String>,
    /// The git branch of the session's directory, read by the collector
    /// for statusline readings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// A private chat (`CCDASH_PRIVATE`, which `claude --private` and a
    /// private launch set): nothing of it is kept once it ends.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    pub payload: Value,
}

/// Tools whose `tool_response` the hub reads: TaskCreate returns the task
/// id; Bash's output is kept (reduced to its text, see [`bash_output`]), and
/// of an Agent call and a SendMessage which subagent it was about.
const KEPT_RESPONSES: &[&str] = &["TaskCreate", "Bash", "Agent", "SendMessage"];
const LONG_KEYS: &[(&str, usize)] = &[
    ("last_assistant_message", 32 * 1024),
    ("prompt", 8 * 1024),
    ("compact_summary", 8 * 1024),
    ("delta", 16 * 1024),
    ("stdout", 8 * 1024),
    ("stderr", 8 * 1024),
    ("error", 8 * 1024),
];
/// What a subagent is told: its task, a further message.
const TOLD_KEYS: &[(&str, usize)] = &[("prompt", 32 * 1024), ("message", 32 * 1024)];
const DEFAULT_LIMIT: usize = 2048;

/// Serializes `env`, shrinking the payload until it fits in one datagram.
pub fn encode(mut env: Envelope) -> Option<Vec<u8>> {
    let mut long = LONG_KEYS.to_vec();
    if let Value::Object(map) = &mut env.payload {
        let tool = map
            .get("tool_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        map.remove("permission_suggestions");
        if tool == "Bash" {
            if let Some(response) = map.get_mut("tool_response") {
                *response = bash_output(response);
            }
        } else if matches!(tool.as_str(), "Agent" | "Task" | "SendMessage") {
            long.splice(..0, TOLD_KEYS.iter().copied());
            if let Some(response) = map.get_mut("tool_response") {
                *response = json!({
                    "agentId": response.get("agentId"),
                    "pin": { "id": response.pointer("/pin/id") },
                });
            }
        } else if !KEPT_RESPONSES.contains(&tool.as_str()) {
            map.remove("tool_response");
        }
    }
    for divisor in [1, 4, 16] {
        clamp(&mut env.payload, DEFAULT_LIMIT / divisor, divisor, &long);
        let bytes = serde_json::to_vec(&env).ok()?;
        if bytes.len() <= MAX_DATAGRAM {
            return Some(bytes);
        }
    }
    None
}

/// What the hub stores of a Bash result: its text, and whether the command
/// was interrupted. `bashEditDiff` and anything else is dropped.
fn bash_output(response: &Value) -> Value {
    let mut out = serde_json::Map::new();
    match response {
        Value::Object(map) => {
            for key in ["stdout", "stderr", "interrupted"] {
                if let Some(v) = map.get(key).filter(|v| !v.is_null()) {
                    out.insert(key.to_owned(), v.clone());
                }
            }
        }
        Value::String(s) => {
            out.insert("stdout".to_owned(), Value::String(s.clone()));
        }
        _ => {}
    }
    Value::Object(out)
}

/// Cuts every text to `limit`, those under a key of `long` to its own.
fn clamp(value: &mut Value, limit: usize, divisor: usize, long: &[(&str, usize)]) {
    match value {
        Value::String(s) if s.len() > limit => *s = truncate(s, limit),
        Value::Array(items) => items
            .iter_mut()
            .for_each(|v| clamp(v, limit, divisor, long)),
        Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                let limit = long
                    .iter()
                    .find(|(k, _)| k == key)
                    .map_or(limit, |(_, l)| l / divisor);
                clamp(child, limit, divisor, long);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
