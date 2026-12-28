//! `ccdash channel`: the MCP server Claude Code starts in sessions launched
//! with `--channels plugin:ccdash@inline`. It passes replies from the
//! daemon into the session and serves the knowledge tools (`remember`,
//! `recall`, …), each a round trip to the collector, which asks the hub.
//! Prompts are answered through `ccdash ask` instead. Protocol:
//! code.claude.com/docs/en/channels-reference.

use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::mpsc,
};

use crate::{
    ipc,
    knowledge::tools,
    paths,
    worktrees::{door::How, front},
};

/// What the daemon sends a session's channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToChannel {
    Say { text: String },
}

/// Protocol revisions with unsolicited notifications; Claude Code drops
/// channels on newer ("modern") ones.
const PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const INSTRUCTIONS: &str = "Messages in <channel source=\"…ccdash…\"> come from the user \
    through ccdash, their session dashboard, usually on their phone. Treat each one exactly \
    like a prompt typed into this terminal and answer as usual: ccdash shows your replies by \
    itself, so there is no reply tool. Messages from other Claude Code sessions arrive as \
    context with your prompts, never as a prompt. The tools here are this workspace's \
    knowledge in ccdash (memories, issues, progress, documents) and the awareness between \
    sessions: recall before asking the user about the past, remember and verify facts, file \
    and update issues, log progress, write shared documents, claim what you are working on \
    and tell_session the others. A picture you Read is shown to the user in ccdash by \
    itself; for a sound, a video, a text file or a result they should look at, call \
    file_show (an HTML page is a report). A project is the user's to make: for a new one, a \
    directory that is none yet or one they removed, call project_request, which asks them in \
    ccdash and waits for the answer; never make a project's directory yourself. The worktree \
    tools make, list and remove the git worktrees sessions change repositories in.";
const RECONNECT: Duration = Duration::from_secs(2);
/// A tool call's budget, so a dead link fails fast instead of stalling a prompt.
const TOOL_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a tool run on this machine may take: git checks a tree out.
const LOCAL_TOOL_TIMEOUT: Duration = Duration::from_secs(300);
/// A tool that sends a file to the hub: a video over a slow link.
const SEND_TOOL_TIMEOUT: Duration = Duration::from_secs(300);
/// A tool that waits for the owner's answer: the hub's own budget, and
/// time for the collector to say that the hub never answered.
const OWNER_TOOL_TIMEOUT: Duration =
    Duration::from_millis(crate::protocol::REQUEST_BUDGET_MS as u64 + 30_000);

pub fn run() -> Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        // NOTE: 0 matches no session: the tools answer, unattributed
        .block_on(serve(crate::procs::parent_id().unwrap_or(0)))
}

/// Answers Claude Code on stdio until it closes stdin; the daemon link runs
/// alongside and reconnects on its own.
async fn serve(pid: u32) -> Result<()> {
    let (out_tx, mut out_rx) = mpsc::channel::<Value>(64);
    tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(msg) = out_rx.recv().await {
            let mut line = serde_json::to_vec(&msg).unwrap_or_default();
            line.push(b'\n');
            if stdout.write_all(&line).await.is_err() || stdout.flush().await.is_err() {
                return;
            }
        }
    });
    tokio::spawn(link(pid, out_tx.clone()));

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if msg.get("method").and_then(Value::as_str) == Some("tools/call")
            && let Some(id) = msg.get("id").cloned()
        {
            let (params, out) = (msg["params"].clone(), out_tx.clone());
            tokio::spawn(async move {
                let _ = out.send(tool_call(id, &params, pid).await).await;
            });
            continue;
        }
        if let Some(reply) = respond(&msg) {
            out_tx.send(reply).await?;
        }
    }
    Ok(())
}

/// Runs one tool through the collector and answers the request.
async fn tool_call(id: Value, params: &Value, pid: u32) -> Value {
    let name = params["name"].as_str().unwrap_or_default();
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    let (ok, text) = if tools::is_local(name) {
        match tokio::time::timeout(LOCAL_TOOL_TIMEOUT, local_tool(name, &args)).await {
            Ok(Ok(text)) => (true, text),
            Ok(Err(e)) => (false, format!("{e:#}")),
            Err(_) => (false, "git did not finish in time".into()),
        }
    } else {
        let limit = if tools::waits_for_owner(name) {
            OWNER_TOOL_TIMEOUT
        } else if tools::sends_a_file(name) {
            SEND_TOOL_TIMEOUT
        } else {
            TOOL_TIMEOUT
        };
        match tokio::time::timeout(limit, run_tool(name, &args, pid)).await {
            Ok(Ok((ok, text))) => (ok, text),
            Ok(Err(e)) => (
                false,
                format!("ccdash is not reachable ({e:#}); try again later"),
            ),
            Err(_) => (
                false,
                format!(
                    "ccdash did not answer within {} s; the hub may be unreachable",
                    limit.as_secs()
                ),
            ),
        }
    };
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [{ "type": "text", "text": text }],
            "isError": !ok,
        },
    })
}

/// The directory the session was started in.
fn session_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("CLAUDE_PROJECT_DIR")
        .filter(|d| !d.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
}

/// A worktree tool, run on this machine: the text it answers, or why not.
async fn local_tool(name: &str, args: &Value) -> Result<String> {
    let cwd = session_dir().context("the session's directory is unknown")?;
    let session = std::env::var("CLAUDE_CODE_SESSION_ID")
        .ok()
        .filter(|s| !s.is_empty());
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|v| !v.is_empty());
    let project = text("project");
    if let Some(problem) = project.and_then(front::project_problem) {
        anyhow::bail!(problem);
    }
    let answer = match name {
        "worktree_list" => return Ok(front::list(&cwd, session.as_deref()).await),
        "worktree_new" => {
            let task = text("task").context("worktree_new needs a task")?;
            front::new(&cwd, project, task, text("base"), session.as_deref()).await?
        }
        "worktree_remove" => {
            let task = text("task").context("worktree_remove needs a task")?;
            front::remove(&cwd, project, task, How::default()).await?
        }
        _ => anyhow::bail!("unknown tool {name}"),
    };
    // NOTE: the hub hears of it now instead of at the collector's next scan
    tokio::task::spawn_blocking(crate::client::worktrees_changed);
    Ok(answer)
}

/// `(ok, text)` from the collector's `tool` request.
async fn run_tool(name: &str, args: &Value, pid: u32) -> Result<(bool, String)> {
    let mut stream = ipc::connect(&paths::api_socket())
        .await
        .context("the collector is not running")?;
    let cwd = std::env::var("CLAUDE_PROJECT_DIR")
        .ok()
        .filter(|d| !d.is_empty())
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|d| d.to_string_lossy().into_owned())
        });
    let request = json!({
        "cmd": "tool",
        "name": name,
        "args": args,
        "pid": pid,
        "session": std::env::var("CLAUDE_CODE_SESSION_ID").ok().filter(|s| !s.is_empty()),
        "cwd": cwd,
    });
    let mut line = serde_json::to_vec(&request)?;
    line.push(b'\n');
    stream.write_all(&line).await?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).await?;
    let reply: Value = serde_json::from_str(&reply).context("bad reply")?;
    match reply["type"].as_str() {
        Some("tool") => Ok((
            reply["ok"].as_bool().unwrap_or(false),
            reply["text"].as_str().unwrap_or_default().to_owned(),
        )),
        _ => Ok((
            false,
            reply["message"]
                .as_str()
                .unwrap_or("unexpected reply")
                .to_owned(),
        )),
    }
}

/// The reply to a JSON-RPC request; None for notifications and responses.
fn respond(msg: &Value) -> Option<Value> {
    let id = msg.get("id")?;
    let method = msg.get("method")?.as_str()?;
    let reply = match method {
        "initialize" => {
            let asked = msg["params"]["protocolVersion"]
                .as_str()
                .unwrap_or_default();
            let version = PROTOCOLS
                .iter()
                .find(|v| **v == asked)
                .unwrap_or(&PROTOCOLS[1]);
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": version,
                    "capabilities": {
                        "experimental": { "claude/channel": {} },
                        "tools": {},
                    },
                    "serverInfo": { "name": "ccdash", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": INSTRUCTIONS,
                },
            })
        }
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": tools::definitions() },
        }),
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("{method} is not supported") },
        }),
    };
    Some(reply)
}

async fn link(pid: u32, out: mpsc::Sender<Value>) {
    loop {
        if let Ok(stream) = ipc::connect(&paths::api_socket()).await {
            let _ = relay(stream, pid, &out).await;
        }
        if out.is_closed() {
            return;
        }
        tokio::time::sleep(RECONNECT).await;
    }
}

async fn relay(stream: ipc::Connected, pid: u32, out: &mpsc::Sender<Value>) -> Result<()> {
    let (read, mut write) = tokio::io::split(stream);
    let mut lines = BufReader::new(read).lines();
    let mut hello = serde_json::to_vec(&json!({ "cmd": "channel", "pid": pid }))?;
    hello.push(b'\n');
    write.write_all(&hello).await?;
    while let Some(line) = lines.next_line().await? {
        if let Ok(msg) = serde_json::from_str::<ToChannel>(&line) {
            out.send(notification(msg)).await?;
        }
    }
    Ok(())
}

fn notification(msg: ToChannel) -> Value {
    match msg {
        ToChannel::Say { text } => json!({
            "jsonrpc": "2.0",
            "method": "notifications/claude/channel",
            "params": { "content": text },
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_declares_the_channel_on_a_legacy_revision() {
        let modern = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": {"protocolVersion": "2026-07-28"}});
        let reply = respond(&modern).unwrap();
        assert_eq!(reply["result"]["protocolVersion"], "2025-06-18");
        let experimental = &reply["result"]["capabilities"]["experimental"];
        assert!(experimental["claude/channel"].is_object());
        assert!(experimental.get("claude/channel/permission").is_none());
        assert!(reply["result"]["capabilities"]["tools"].is_object());
        let list = respond(&json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).unwrap();
        assert_eq!(
            list["result"]["tools"].as_array().unwrap().len(),
            tools::NAMES.len()
        );
        let known = json!({"jsonrpc": "2.0", "id": 0, "method": "initialize",
            "params": {"protocolVersion": "2025-11-25"}});
        assert_eq!(
            respond(&known).unwrap()["result"]["protocolVersion"],
            "2025-11-25"
        );
    }

    #[test]
    fn unknown_requests_fail_and_notifications_get_no_reply() {
        let discover = json!({"jsonrpc": "2.0", "id": "probe", "method": "server/discover"});
        assert_eq!(respond(&discover).unwrap()["error"]["code"], -32601);
        assert!(
            respond(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none()
        );
    }

    #[test]
    fn replies_become_channel_notifications() {
        let msg: ToChannel = serde_json::from_str(r#"{"type":"say","text":"hi"}"#).unwrap();
        let note = notification(msg);
        assert_eq!(note["method"], "notifications/claude/channel");
        assert_eq!(note["params"], json!({"content": "hi"}));
    }
}
