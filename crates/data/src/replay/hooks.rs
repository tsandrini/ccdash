//! A transcript read back as what Claude Code told while it was written:
//! the hooks and the status lines, each with the time of its line.

use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufRead, BufReader},
    path::Path,
};

use anyhow::{Context, Result};
use serde_json::{Value, json};

use crate::{
    util::parse_rfc3339,
    wire::{self, Envelope, Source},
};

/// Lines this much earlier than the one before them were written out of
/// turn; more is another time.
const OUT_OF_TURN_MS: i64 = 60_000;

/// The tool a subagent hands its report back with.
const HAND_BACK: &str = "SubagentHandback";
/// The tools that ask the owner something.
const ASKS: &[&str] = &["AskUserQuestion", "ExitPlanMode"];
/// Claude Code's own subagents, as its telemetry names them.
const BUILT_IN: &[&str] = &[
    "general-purpose",
    "Explore",
    "Plan",
    "fork",
    "claude",
    "claude-code-guide",
    "statusline-setup",
    "web-fetch",
];

/// One thing a transcript tells.
#[derive(Debug, Clone)]
pub struct Told {
    pub at: i64,
    pub what: What,
}

#[derive(Debug, Clone)]
pub enum What {
    /// A hook or a status line, as the collector would have sent it.
    Said(Box<Envelope>),
    /// The owner stopped the turn.
    Interrupted,
    /// A response of the model with its tokens, as telemetry has it.
    Tokens(Value),
    /// What the session cost in all, once it was over.
    Cost(Cost),
}

/// The totals Claude Code notes of a session.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cost {
    pub usd: f64,
    pub added: u64,
    pub removed: u64,
}

impl Cost {
    /// Out of a `cost-state` line.
    pub fn of(line: &Value) -> Option<Self> {
        let count = |key: &str| line[key].as_u64().unwrap_or(0);
        Some(Self {
            usd: line["totalCostUSD"].as_f64()?,
            added: count("totalLinesAdded"),
            removed: count("totalLinesRemoved"),
        })
    }

    /// Without what was spent `before`: a copy's totals go on from those of
    /// the session it was made of.
    pub fn since(self, before: Self) -> Self {
        if before.usd > self.usd {
            return self;
        }
        Self {
            usd: self.usd - before.usd,
            added: self.added.saturating_sub(before.added),
            removed: self.removed.saturating_sub(before.removed),
        }
    }
}

/// What is read of a transcript.
#[derive(Debug, Clone, Copy)]
pub struct Read<'a> {
    pub session: &'a str,
    /// The subagent it is of (its id and type); none for the session's own.
    pub agent: Option<(&'a str, &'a str)>,
    /// Lines (`uuid`) that are another session's: a copy starts with them.
    pub skip: &'a HashSet<String>,
    /// Only what was written before then.
    pub until: i64,
    pub title: Option<&'a str>,
    /// What the session it is a copy of had cost by then, for a copy whose
    /// own lines do not say.
    pub spent_before: Option<Cost>,
}

/// What the transcript at `path` tells, in the order of its lines.
///
/// # Errors
///
/// The file cannot be read.
pub fn read(path: &Path, what: Read<'_>) -> Result<Vec<Told>> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut reader = Reader::new(what);
    let mut lines = BufReader::with_capacity(1 << 16, file);
    let mut line = Vec::new();
    loop {
        line.clear();
        if lines.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        // NOTE: a last line that is still being written is none
        if let Ok(line) = serde_json::from_slice::<Value>(&line) {
            reader.line(&line);
        }
    }
    Ok(reader.end())
}

/// A tool call on its way.
struct Call {
    name: String,
    input: Value,
    at: i64,
}

struct Reader<'a> {
    what: Read<'a>,
    out: Vec<Told>,
    /// The line's time, directory, branch and effort.
    at: i64,
    cwd: String,
    branch: Option<String>,
    effort: Option<String>,
    calls: HashMap<String, Call>,
    model: Option<String>,
    /// What Claude said last, and whether its turn is over with it: a
    /// message has a line for each of its parts.
    said: String,
    turn_over: Option<(Value, i64)>,
    /// It may be over: a text whose line does not say why it stopped.
    may_be_over: Option<(Value, i64)>,
    /// A slash command, until it is known whether Claude got it.
    command: Option<(i64, Value)>,
    /// The last line of each response has all its tokens.
    tokens: Vec<(String, i64, Value)>,
    compacted_by: Option<String>,
    cost: Option<Cost>,
    spent_before: Option<Cost>,
    /// When the last hook ran: Claude Code writes on after a session is over.
    heard_at: i64,
    /// A line from `until` on was seen: the rest is not this reader's.
    cut: bool,
}

impl<'a> Reader<'a> {
    fn new(what: Read<'a>) -> Self {
        Self {
            what,
            out: Vec::new(),
            at: 0,
            cwd: String::new(),
            branch: None,
            effort: None,
            calls: HashMap::new(),
            model: None,
            said: String::new(),
            turn_over: None,
            may_be_over: None,
            command: None,
            tokens: Vec::new(),
            compacted_by: None,
            cost: None,
            spent_before: what.spent_before,
            heard_at: 0,
            cut: false,
        }
    }

    fn send(&mut self, source: Source, at: i64, mut payload: Value) {
        payload["session_id"] = self.what.session.into();
        payload["cwd"] = self.cwd.as_str().into();
        let env = Envelope {
            v: wire::VERSION,
            source,
            ts: at,
            pid: None,
            remote_id: None,
            applied_title: None,
            launch: None,
            project: None,
            started_by: None,
            branch: (source == Source::Statusline)
                .then(|| self.branch.clone())
                .flatten(),
            private: false,
            payload,
        };
        // NOTE: cut as on the way from a machine
        if let Some(env) = wire::encode(env).and_then(|b| serde_json::from_slice(&b).ok()) {
            let what = What::Said(Box::new(env));
            self.out.push(Told { at, what });
        }
    }

    fn hook(&mut self, at: i64, event: &str, mut payload: Value) {
        payload["hook_event_name"] = event.into();
        self.heard_at = self.heard_at.max(at);
        if let Some((id, kind)) = self.what.agent {
            payload["agent_id"] = id.into();
            payload["agent_type"] = kind.into();
        }
        if let Some(effort) = &self.effort {
            payload["effort"] = effort.as_str().into();
        }
        self.send(Source::Hook, at, payload);
    }

    fn status(&mut self, at: i64) {
        let mut payload = json!({ "session_name": self.what.title });
        if let Some(model) = &self.model {
            payload["model"] = json!({ "id": model, "display_name": model_name(model) });
        }
        self.send(Source::Statusline, at, payload);
    }

    fn line(&mut self, line: &Value) {
        let kind = line["type"].as_str().unwrap_or_default();
        if kind == "cost-state" {
            let cost = Cost::of(line);
            // NOTE: before its first own line these are the copied ones
            let slot = match self.at {
                0 => &mut self.spent_before,
                _ => &mut self.cost,
            };
            *slot = cost.or(*slot);
        }
        if !matches!(kind, "user" | "assistant" | "system" | "attachment")
            || (line["isSidechain"] == true && self.what.agent.is_none())
            || (line["uuid"].as_str()).is_some_and(|id| self.what.skip.contains(id))
        {
            return;
        }
        let Some(at) = line["timestamp"].as_str().and_then(parse_rfc3339) else {
            return;
        };
        if at >= self.what.until {
            self.cut(kind, line);
            return;
        }
        let first = self.at == 0;
        if at > self.at || self.at - at > OUT_OF_TURN_MS {
            self.at = at;
        }
        let owned = |key: &str| line[key].as_str().map(str::to_owned);
        if let Some(cwd) = owned("cwd").filter(|c| !c.is_empty()) {
            self.cwd = cwd;
        }
        if let Some(branch) = owned("gitBranch").filter(|b| !b.is_empty() && b != "HEAD") {
            self.branch = Some(branch);
        }
        if let Some(effort) = owned("effort") {
            self.effort = Some(effort);
        }
        if first {
            if self.what.agent.is_some() {
                self.hook(self.at, "SubagentStart", json!({}));
            } else {
                self.hook(self.at, "SessionStart", json!({ "source": "startup" }));
                self.status(self.at);
            }
        }
        let message = &line["message"];
        if self
            .turn_over
            .as_ref()
            .is_some_and(|(id, _)| kind != "assistant" || message["id"] != *id)
        {
            self.end_turn();
        }
        match kind {
            "user" => self.user(line),
            "assistant" => self.assistant(line),
            "attachment" => self.attachment(&line["attachment"]),
            _ => self.system(line),
        }
    }

    /// The first line that is no longer read says what became of the last
    /// that was: whether its message went on, and who ran its command.
    fn cut(&mut self, kind: &str, line: &Value) {
        if std::mem::replace(&mut self.cut, true) {
            return;
        }
        self.may_be_over = None;
        let message = &line["message"];
        let same = |(id, _): &(Value, i64)| kind == "assistant" && message["id"] == *id;
        if self.turn_over.as_ref().is_some_and(same) {
            self.turn_over = None;
        }
        // NOTE: a response that goes on is counted where it ends
        if kind == "assistant" {
            self.tokens.retain(|(id, ..)| message["id"] != *id);
        }
        self.end_turn();
        if text_of(&message["content"])
            .trim()
            .starts_with("<local-command-std")
        {
            self.command = None;
        }
        self.flush_command();
    }

    fn end_turn(&mut self) {
        self.may_be_over = None;
        let Some((_, at)) = self.turn_over.take() else {
            return;
        };
        let event = match self.what.agent {
            Some(_) => "SubagentStop",
            None => "Stop",
        };
        let said = json!({ "last_assistant_message": self.said });
        self.hook(at, event, said);
    }

    fn user(&mut self, line: &Value) {
        let content = &line["message"]["content"];
        let results = |b: &&Value| b["type"] == "tool_result";
        let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
        if blocks.iter().any(|b| results(&b)) {
            for block in blocks.iter().filter(results) {
                self.result(line, block);
            }
            return;
        }
        let raw = text_of(content);
        let text = raw.trim();
        if text.starts_with("<local-command-std") {
            // NOTE: Claude Code ran it by itself: no hook tells of it
            self.command = None;
            return;
        }
        self.flush_command();
        // NOTE: `isMeta` is Claude Code's own line, but for what it hands over from somebody
        let from = line["origin"]["kind"].as_str().unwrap_or_default();
        let handed = ["channel", "peer", "task-notification"].contains(&from);
        if line["isMeta"] != true || handed {
            self.turn_over = self.turn_over.take().or(self.may_be_over.take());
            self.end_turn();
        }
        if text.starts_with("[Request interrupted") {
            if self.what.agent.is_none() {
                let (at, what) = (self.at, What::Interrupted);
                self.out.push(Told { at, what });
            }
            return;
        }
        if self.what.agent.is_some() {
            self.told_again();
            return;
        }
        if line["isCompactSummary"] == true {
            let trigger = self.compacted_by.take();
            let payload = json!({ "compact_summary": text, "trigger": trigger });
            self.hook(self.at, "PostCompact", payload);
            return;
        }
        if line["isMeta"] == true && !handed {
            return;
        }
        let mode = &line["permissionMode"];
        if let Some(name) = between(text, "<command-name>", "</command-name>") {
            let args = between(text, "<command-args>", "</command-args>").unwrap_or_default();
            let prompt = format!("{} {}", name.trim(), args.trim());
            let prompt = json!({ "prompt": prompt.trim(), "permission_mode": mode });
            self.command = Some((self.at, prompt));
            return;
        }
        let images = blocks.iter().any(|b| b["type"] == "image");
        let prompt = match text {
            "" if images => "[Image]",
            "" => return,
            t if ["<local-command-", "<bash-", "<system-reminder>"]
                .iter()
                .any(|tag| t.starts_with(tag)) =>
            {
                return;
            }
            // NOTE: what is said around a message is the transcript's alone
            t => (from == "peer")
                .then(|| t.find("<agent-message").map(|at| &t[at..]))
                .flatten()
                .unwrap_or(t),
        };
        let prompt = json!({ "prompt": prompt, "permission_mode": mode });
        self.hook(self.at, "UserPromptSubmit", prompt);
    }

    /// A subagent that was done got another message: a run of its own.
    fn told_again(&mut self) {
        let stopped = self.out.iter().rev().find_map(|t| match &t.what {
            What::Said(env) => env.payload["hook_event_name"].as_str(),
            _ => None,
        });
        if stopped == Some("SubagentStop") {
            self.hook(self.at, "SubagentStart", json!({}));
        }
    }

    fn flush_command(&mut self) {
        if let Some((at, prompt)) = self.command.take() {
            self.hook(at, "UserPromptSubmit", prompt);
        }
    }

    fn result(&mut self, line: &Value, block: &Value) {
        let id = block["tool_use_id"].as_str().unwrap_or_default();
        let Some(call) = self.calls.remove(id) else {
            return;
        };
        let mut payload = json!({
            "tool_name": call.name,
            "tool_input": call.input,
            "tool_use_id": id,
        });
        if let Some(why) = line["toolDenialKind"].as_str() {
            payload["reason"] = why.into();
            self.hook(self.at, "PermissionDenied", payload);
            return;
        }
        payload["duration_ms"] = (self.at - call.at).max(0).into();
        payload["tool_response"] = line["toolUseResult"].clone();
        if block["is_error"] == true {
            payload["error"] = text_of(&block["content"]).into();
            self.hook(self.at, "PostToolUseFailure", payload);
        } else {
            self.hook(self.at, "PostToolUse", payload);
        }
        // NOTE: how a subagent comes back since 2.1.33x, in place of a last text
        if call.name == HAND_BACK && self.what.agent.is_some() {
            if let Some(report) = call.input["message"].as_str() {
                report.clone_into(&mut self.said);
            }
            self.turn_over = Some((Value::Null, self.at));
            self.end_turn();
        }
    }

    fn assistant(&mut self, line: &Value) {
        self.flush_command();
        self.may_be_over = None;
        let message = &line["message"];
        let blocks = message["content"].as_array().map(Vec::as_slice);
        let blocks = blocks.unwrap_or_default();
        if line["isApiErrorMessage"] == true {
            // NOTE: `rate_limit` and its like, as the hook has it
            let error = line["error"].as_str().map(str::to_owned);
            let error = error.unwrap_or_else(|| text_of(&message["content"]));
            if self.what.agent.is_none() {
                self.hook(self.at, "StopFailure", json!({ "error": error }));
            }
            return;
        }
        let model = message["model"].as_str().unwrap_or_default();
        // NOTE: `<synthetic>`: Claude Code's own words
        if model.is_empty() || model.starts_with('<') {
            return;
        }
        if self.model.as_deref() != Some(model) {
            self.model = Some(model.to_owned());
            if self.what.agent.is_none() {
                self.status(self.at);
            }
        }
        if let (Some(id), true) = (message["id"].as_str(), message["usage"].is_object()) {
            let usage = &message["usage"];
            let used = json!({
                "model": model,
                "source": self.what.agent.map_or_else(
                    || "repl_main_thread".to_owned(),
                    |(_, kind)| match BUILT_IN.contains(&kind) {
                        true => format!("agent:builtin:{kind}"),
                        false => "agent:custom".to_owned(),
                    },
                ),
                "input": usage["input_tokens"],
                "output": usage["output_tokens"],
                "cache_read": usage["cache_read_input_tokens"],
                "cache_write": usage["cache_creation_input_tokens"],
            });
            match self.tokens.iter_mut().rev().take(8).find(|t| t.0 == id) {
                Some(known) => (known.1, known.2) = (self.at, used),
                None => self.tokens.push((id.to_owned(), self.at, used)),
            }
        }
        for (n, block) in blocks.iter().enumerate() {
            match block["type"].as_str() {
                Some("text") => {
                    let text = block["text"].as_str().unwrap_or_default();
                    if text.trim().is_empty() {
                        continue;
                    }
                    text.clone_into(&mut self.said);
                    if self.what.agent.is_none() {
                        let id = format!("{}-{n}", line["uuid"].as_str().unwrap_or_default());
                        let part = json!({ "message_id": id, "delta": text, "final": true });
                        self.hook(self.at, "MessageDisplay", part);
                    }
                }
                Some("tool_use") => {
                    let name = block["name"].as_str().unwrap_or("?").to_owned();
                    let id = block["id"].as_str().unwrap_or_default().to_owned();
                    let input = block["input"].clone();
                    let payload =
                        json!({ "tool_name": name, "tool_input": input, "tool_use_id": id });
                    // NOTE: these two wait for the owner, whatever is allowed
                    if self.what.agent.is_none() && ASKS.contains(&name.as_str()) {
                        self.hook(self.at, "PreToolUse", payload.clone());
                        self.hook(self.at, "PermissionRequest", payload);
                    } else {
                        self.hook(self.at, "PreToolUse", payload);
                    }
                    let at = self.at;
                    self.calls.insert(id, Call { name, input, at });
                }
                _ => {}
            }
        }
        let over = ["end_turn", "stop_sequence", "refusal", "max_tokens"];
        if (message["stop_reason"].as_str()).is_some_and(|why| over.contains(&why)) {
            self.turn_over = Some((message["id"].clone(), self.at));
        } else if message["stop_reason"].is_null()
            && blocks.last().is_some_and(|b| b["type"] == "text")
        {
            self.may_be_over = Some((message["id"].clone(), self.at));
        }
    }

    /// What was typed, or came in, while Claude worked.
    fn attachment(&mut self, attachment: &Value) {
        if attachment["type"] != "queued_command" || self.what.agent.is_some() {
            return;
        }
        let text = text_of(&attachment["prompt"]);
        if !text.trim().is_empty() {
            self.end_turn();
            let prompt = json!({ "prompt": text.trim() });
            self.hook(self.at, "UserPromptSubmit", prompt);
        }
    }

    fn system(&mut self, line: &Value) {
        if line["subtype"] == "compact_boundary" {
            let trigger = line["compactMetadata"]["trigger"].as_str();
            self.compacted_by = trigger.map(str::to_owned);
        }
        if (line["content"].as_str()).is_some_and(|c| c.trim().starts_with("<local-command-std")) {
            self.command = None;
        }
    }

    fn end(mut self) -> Vec<Told> {
        self.turn_over = self.turn_over.take().or(self.may_be_over.take());
        self.end_turn();
        self.flush_command();
        // NOTE: where the hub's own record goes on, its totals have it all
        if self.what.agent.is_none()
            && !self.cut
            && self.heard_at > 0
            && let Some(cost) = self.cost
        {
            let cost = cost.since(self.spent_before.unwrap_or_default());
            let (at, what) = (self.heard_at, What::Cost(cost));
            self.out.push(Told { at, what });
        }
        let tokens = std::mem::take(&mut self.tokens);
        self.out
            .extend(tokens.into_iter().map(|(_, at, used)| Told {
                at,
                what: What::Tokens(used),
            }));
        self.out
    }
}

/// The text of a message's content: itself, or that of its blocks.
fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n\n"),
        _ => String::new(),
    }
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..].find(close)? + start;
    Some(&text[start..end])
}

/// A model as Claude Code's status line names it: `claude-opus-5-5` is
/// "Opus 5.5". An id of another shape stays as it is.
pub fn model_name(id: &str) -> String {
    let (plain, long) = match id.strip_suffix("[1m]") {
        Some(plain) => (plain, " (1M context)"),
        None => (id, ""),
    };
    let mut parts = plain.strip_prefix("claude-").unwrap_or("").split('-');
    let family = parts
        .next()
        .filter(|f| !f.is_empty() && f.chars().all(char::is_alphabetic));
    let version: Vec<&str> = parts
        .take_while(|p| p.len() < 3 && p.chars().all(|c| c.is_ascii_digit()))
        .collect();
    let Some(family) = family.filter(|_| !version.is_empty()) else {
        return id.to_owned();
    };
    let (first, rest) = family.split_at(1);
    format!("{}{rest} {}{long}", first.to_uppercase(), version.join("."))
}

#[cfg(test)]
mod tests;
