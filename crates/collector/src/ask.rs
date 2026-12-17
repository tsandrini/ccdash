//! `ccdash ask`, the PermissionRequest hook: the half of `ask` that talks
//! to the daemon. What a prompt is and what answers it is the shared
//! crate's `ask`, given on here.

pub use ccdash_core::ask::*;

use std::io::{BufRead, BufReader, Read, Write};

use serde_json::{Value, json};

use crate::{emit, ipc, paths, wire::Source};

/// Runs the hook: never fails Claude Code, prints nothing unless ccdash
/// answered.
pub fn run() -> i32 {
    let mut input = Vec::new();
    let _ = std::io::stdin().take(4 << 20).read_to_end(&mut input);
    let Ok(payload) = serde_json::from_slice::<Value>(&input) else {
        return 0;
    };
    if let Some(decision) = wait(payload) {
        let output = json!({
            "hookSpecificOutput": { "hookEventName": "PermissionRequest", "decision": decision }
        });
        println!("{output}");
    }
    0
}

/// Sends the prompt and blocks until a decision or until the daemon closes
/// the connection.
fn wait(payload: Value) -> Option<Value> {
    let mut stream = ipc::Stream::connect(&paths::api_socket()).ok()?;
    let request = json!({ "cmd": "ask", "envelope": emit::envelope(Source::Hook, payload, None) });
    let mut line = serde_json::to_vec(&request).ok()?;
    line.push(b'\n');
    stream.write_all(&line).ok()?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).ok()?;
    let mut reply: Value = serde_json::from_str(&reply).ok()?;
    (reply["type"] == "decision").then(|| reply["decision"].take())
}
