//! A session's conversation rebuilt from hook events: one exchange per
//! prompt, task notification or subagent message, holding the tool calls,
//! subagents, compactions and replies that followed it. A session that
//! continues another as a copy (Claude Code gave the conversation a new
//! id) shows that session's exchanges first: one chat over the chain.

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, named_params, params};
use serde::Serialize;
use serde_json::Value;
use ts_rs::TS;

use crate::{
    agent_message::{self, AgentMessage},
    history::{Transition, segments},
    markdown,
    model::Activity,
    store,
    task_notification::{self, TaskNotification},
    visibility::{SQL_SESSION_SEEN, Sight},
    waits::{self, CLOSERS, Close, Edges},
    workspace::IN_SCOPE,
};

const MAX_TOOLS_PER_EXCHANGE: usize = 200;
/// The sessions one chat reaches back over: a chain of copies.
const MAX_PARTS: usize = 32;

#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Conversation {
    pub exchanges: Vec<Exchange>,
    /// Older exchanges exist; ask again with `before` set to the first one's `at`.
    pub more: bool,
    /// Nothing older can be shown because it is past the age the texts
    /// are kept for (`store.text_days`): the session's numbers are still
    /// there, what was said is not.
    pub texts_gone: bool,
}

#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Exchange {
    /// The prompt's event id (the first event's before any prompt): the
    /// exchange's identity, as `at` may repeat.
    pub id: i64,
    pub at: i64,
    /// None for events that came before the first prompt in the store.
    pub prompt: Option<String>,
    /// `"ccdash"` for prompts sent from the dashboard.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub via: Option<String>,
    /// What started the exchange instead of a prompt: a background task
    /// reporting to Claude.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub task: Option<TaskNotification>,
    /// What started the exchange instead of a prompt: a subagent's message.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub agent: Option<AgentMessage>,
    /// The earlier session the exchange happened in, in the chat of a
    /// session that continues it as a copy.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub session: Option<String>,
    pub items: Vec<Item>,
    /// Oldest tool calls left out of `items` in very long exchanges.
    pub omitted: u32,
    /// Index and text of the newest `Message`, to drop it when the turn's
    /// reply repeats it.
    #[serde(skip)]
    last_message: Option<(usize, String)>,
}

impl Exchange {
    fn new(id: i64, at: i64, prompt: Option<String>) -> Self {
        Self {
            id,
            at,
            prompt,
            via: None,
            task: None,
            agent: None,
            session: None,
            items: Vec::new(),
            omitted: 0,
            last_message: None,
        }
    }

    fn push(&mut self, kind: &str, data: &Value, item: Item) {
        match kind {
            "message" => self.last_message = Some((self.items.len(), text(data, "text"))),
            "reply" => {
                if let Some((i, said)) = self.last_message.take()
                    && same_text(&said, &text(data, "text"))
                {
                    self.items.remove(i);
                }
            }
            // NOTE: the seam is the copy's start; "Session resumed" beside it says it twice
            "continues" if matches!(self.items.last(), Some(Item::Start { .. })) => {
                self.items.pop();
            }
            "start" if matches!(self.items.last(), Some(Item::Continued { .. })) => return,
            _ => {}
        }
        self.items.push(item);
    }
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
/// Every variant's `id` is its event's id: unique and stable, unlike `at`
/// (the events of parallel tool calls can share a millisecond).
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    Tool {
        id: i64,
        at: i64,
        name: String,
        summary: String,
        ms: Option<i64>,
        ok: bool,
        /// What Claude said the call does (a Bash call's `description`).
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        description: Option<String>,
        /// A Bash call's whole command (the summary is its first line).
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        command: Option<String>,
        /// A Bash call's output, or a failed call's error, capped by the hub.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        output: Option<String>,
    },
    Permission {
        id: i64,
        at: i64,
        tool: String,
        summary: String,
    },
    /// A prompt answered from ccdash (`via`: `web` or `notification`).
    Answered {
        id: i64,
        at: i64,
        tool: String,
        action: String,
        via: String,
    },
    /// Text Claude wrote during a turn (between tool calls).
    Message {
        id: i64,
        at: i64,
        html: String,
    },
    Reply {
        id: i64,
        at: i64,
        html: String,
    },
    Error {
        id: i64,
        at: i64,
        error: String,
    },
    Subagent {
        id: i64,
        at: i64,
        agent_type: String,
        description: Option<String>,
        ms: Option<i64>,
        tools: Option<u64>,
        html: String,
    },
    Compact {
        id: i64,
        at: i64,
        trigger: Option<String>,
        html: String,
    },
    Task {
        id: i64,
        at: i64,
        subject: String,
        status: String,
    },
    Start {
        id: i64,
        at: i64,
        source: String,
    },
    End {
        id: i64,
        at: i64,
        reason: String,
    },
    /// The seam of a chain: from here the conversation goes on as a copy
    /// of `session` under this session's id. What comes before it in the
    /// chat is that session's.
    Continued {
        id: i64,
        at: i64,
        session: String,
        /// The earlier session's title; none without one.
        title: Option<String>,
        /// The store has the earlier session, so its page opens.
        known: bool,
        /// What the earlier session ran on and what the copy started on,
        /// as far as the hub knew then.
        from_model: Option<String>,
        from_effort: Option<String>,
        model: Option<String>,
        effort: Option<String>,
    },
    /// The owner interrupted the turn from the panel.
    Interrupted {
        id: i64,
        at: i64,
    },
    /// The session published an HTML report (`hub::reports`).
    Report {
        id: i64,
        at: i64,
        workspace: String,
        slug: String,
        title: String,
        /// An earlier report under the slug was replaced.
        replaced: bool,
    },
}

#[derive(Debug, Default, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Stats {
    pub prompts: i64,
    pub tools: i64,
    pub failures: i64,
    /// Distinct files edited successfully.
    pub files: i64,
    pub subagents: i64,
    pub compactions: i64,
    pub working_ms: i64,
    pub permission_ms: i64,
    /// Waits on you; parked time is apart (see `waits`).
    pub your_turn_ms: i64,
    pub parked_ms: i64,
}

/// One session's share of a chat: its events before `until`.
struct Part {
    session: String,
    until: i64,
}

/// The sessions whose events make up `session`'s chat, newest first:
/// itself, then each session continued as a copy, up to when its copy
/// started (the original may have gone on by itself after that).
fn parts(conn: &Connection, session: &str) -> Result<Vec<Part>> {
    let mut parts = vec![Part {
        session: session.to_owned(),
        until: i64::MAX,
    }];
    let mut stmt =
        conn.prepare_cached("SELECT continues, started_at FROM sessions WHERE id = ?1")?;
    while parts.len() < MAX_PARTS {
        let last = parts.last().expect("starts with one");
        let row = stmt
            .query_row([&last.session], |r| {
                Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
            })
            .optional()?;
        let Some((Some(from), started_at)) = row else {
            break;
        };
        if parts.iter().any(|p| p.session == from) {
            break;
        }
        let until = started_at.min(last.until);
        parts.push(Part {
            session: from,
            until,
        });
    }
    Ok(parts)
}

/// The newest `limit` exchanges before `before` (all of them when `None`),
/// oldest first: the session's own, and before them those of the sessions
/// it continues as a copy, each marked with its session.
///
/// # Errors
///
/// Fails when the store cannot be read.
pub fn conversation(
    conn: &Connection,
    session: &str,
    before: Option<i64>,
    limit: usize,
) -> Result<Conversation> {
    let before = before.unwrap_or(i64::MAX);
    let mut left = limit.max(1);
    let mut exchanges: Vec<Exchange> = Vec::new();
    let mut more = false;
    for (i, part) in parts(conn, session)?.iter().enumerate() {
        let until = before.min(part.until);
        if left == 0 {
            more = has_events(conn, &part.session, until)?;
            if more {
                break;
            }
            continue;
        }
        let mut page = page_of(conn, &part.session, until, left)?;
        if i > 0 {
            for exchange in &mut page.exchanges {
                exchange.session = Some(part.session.clone());
            }
        }
        left -= page.prompts.min(left);
        page.exchanges.append(&mut exchanges);
        exchanges = page.exchanges;
        if page.more {
            more = true;
            break;
        }
    }
    // NOTE: the numbers of an event outlive its text where the texts have an age
    let texts_gone = !more && {
        let oldest = exchanges.first().map_or(before, |first| first.at);
        conn.prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM event_facts f WHERE f.session = ?1 AND f.ts < ?2
                AND f.kind IN ('prompt', 'reply', 'tool')
                AND NOT EXISTS (SELECT 1 FROM events e WHERE e.rowid = f.event
                    AND e.session = f.session AND e.ts = f.ts))",
        )?
        .query_row(params![session, oldest], |r| r.get(0))?
    };
    Ok(Conversation {
        exchanges,
        more,
        texts_gone,
    })
}

fn has_events(conn: &Connection, session: &str, before: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM events WHERE session = ?1 AND ts < ?2
                AND kind NOT IN ('activity', 'notification'))",
        )?
        .query_row(params![session, before], |r| r.get(0))?)
}

/// The exchanges of one session that [`page_of`] read.
struct Page {
    exchanges: Vec<Exchange>,
    /// Older exchanges of the session exist.
    more: bool,
    /// The exchanges a prompt (or a notification) started: what `limit` counts.
    prompts: usize,
}

/// The newest `limit` exchanges of one session before `before`, oldest first.
fn page_of(conn: &Connection, session: &str, before: i64, limit: usize) -> Result<Page> {
    let prompts: Vec<i64> = conn
        .prepare_cached(
            "SELECT ts FROM events
                WHERE session = ?1 AND kind IN ('prompt', 'task_notification', 'agent_message')
                    AND ts < ?2
                ORDER BY ts DESC LIMIT ?3",
        )?
        .query_map(params![session, before, i64::try_from(limit)? + 1], |r| {
            r.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?;
    let more = prompts.len() > limit;
    let from = if more { prompts[limit - 1] } else { i64::MIN };

    let mut stmt = conn.prepare_cached(
        "SELECT rowid, ts, kind, data FROM events
            WHERE session = ?1 AND ts >= ?2 AND ts < ?3 AND kind != 'activity'
                AND kind != 'notification'
            ORDER BY ts, rowid",
    )?;
    let rows = stmt.query_map(params![session, from, before], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut exchanges: Vec<Exchange> = Vec::new();
    for row in rows {
        let (id, at, kind, data) = row?;
        let data: Value = serde_json::from_str(&data).unwrap_or_default();
        if kind == "prompt" {
            let mut exchange = Exchange::new(id, at, Some(text(&data, "text")));
            exchange.via = data.get("via").and_then(Value::as_str).map(str::to_owned);
            exchanges.push(exchange);
        } else if kind == task_notification::KIND {
            let raw = text(&data, "text");
            let mut exchange = Exchange::new(id, at, None);
            match task_notification::parse(&raw) {
                Some(task) => exchange.task = Some(task),
                None => exchange.prompt = Some(raw),
            }
            exchanges.push(exchange);
        } else if kind == agent_message::KIND {
            let raw = text(&data, "text");
            let mut exchange = Exchange::new(id, at, None);
            match agent_message::parse(&raw, data["name"].as_str(), data["agent_type"].as_str()) {
                Some(agent) => exchange.agent = Some(agent),
                None => exchange.prompt = Some(raw),
            }
            exchanges.push(exchange);
        } else if let Some(mut item) = item(id, at, &kind, &data) {
            if let Item::Continued {
                session,
                title,
                known,
                ..
            } = &mut item
                && let Some((stored, _)) = store::brief(conn, session)?
            {
                (*known, *title) = (true, stored);
            }
            if exchanges.is_empty() {
                exchanges.push(Exchange::new(id, at, None));
            }
            exchanges
                .last_mut()
                .expect("pushed above")
                .push(&kind, &data, item);
        }
    }
    for exchange in &mut exchanges {
        cap_tools(exchange);
    }
    Ok(Page {
        exchanges,
        more,
        prompts: prompts.len().min(limit),
    })
}

fn item(id: i64, at: i64, kind: &str, data: &Value) -> Option<Item> {
    Some(match kind {
        "tool" => Item::Tool {
            id,
            at,
            name: text(data, "name"),
            summary: text(data, "summary"),
            ms: data["ms"].as_i64(),
            ok: data["ok"].as_bool().unwrap_or(true),
            description: data["description"].as_str().map(str::to_owned),
            command: data["command"].as_str().map(str::to_owned),
            output: data["output"].as_str().map(str::to_owned),
        },
        "permission" => Item::Permission {
            id,
            at,
            tool: text(data, "tool"),
            summary: text(data, "summary"),
        },
        "answered" => Item::Answered {
            id,
            at,
            tool: text(data, "tool"),
            action: text(data, "action"),
            via: text(data, "via"),
        },
        "message" => Item::Message {
            id,
            at,
            html: markdown::render(&text(data, "text")),
        },
        "reply" => {
            let reply = text(data, "text");
            if reply.is_empty() {
                return None;
            }
            Item::Reply {
                id,
                at,
                html: markdown::render(&reply),
            }
        }
        "error" => Item::Error {
            id,
            at,
            error: text(data, "error"),
        },
        "report" => Item::Report {
            id,
            at,
            workspace: text(data, "workspace"),
            slug: text(data, "slug"),
            title: text(data, "title"),
            replaced: data["replaced"].as_bool().unwrap_or(false),
        },
        "subagent" => Item::Subagent {
            id,
            at,
            agent_type: text(data, "agent_type"),
            description: data["description"].as_str().map(str::to_owned),
            ms: data["ms"].as_i64(),
            tools: data["tools"].as_u64(),
            html: markdown::render(&text(data, "text")),
        },
        "compact" => Item::Compact {
            id,
            at,
            trigger: data["trigger"].as_str().map(str::to_owned),
            html: markdown::render(&text(data, "summary")),
        },
        "task" => Item::Task {
            id,
            at,
            subject: text(data, "subject"),
            status: text(data, "status"),
        },
        "start" => Item::Start {
            id,
            at,
            source: text(data, "source"),
        },
        "end" => Item::End {
            id,
            at,
            reason: text(data, "reason"),
        },
        "continues" => Item::Continued {
            id,
            at,
            session: text(data, "session"),
            title: None,
            known: false,
            from_model: data["from_model"].as_str().map(str::to_owned),
            from_effort: data["from_effort"].as_str().map(str::to_owned),
            model: data["model"].as_str().map(str::to_owned),
            effort: data["effort"].as_str().map(str::to_owned),
        },
        "interrupted" => Item::Interrupted { id, at },
        _ => return None,
    })
}

fn same_text(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

fn text(data: &Value, key: &str) -> String {
    data[key].as_str().unwrap_or_default().to_owned()
}

fn cap_tools(exchange: &mut Exchange) {
    let tools = exchange
        .items
        .iter()
        .filter(|i| matches!(i, Item::Tool { .. }))
        .count();
    let mut drop = tools.saturating_sub(MAX_TOOLS_PER_EXCHANGE);
    exchange.omitted = u32::try_from(drop).unwrap_or(u32::MAX);
    exchange.items.retain(|i| {
        if drop > 0 && matches!(i, Item::Tool { .. }) {
            drop -= 1;
            return false;
        }
        true
    });
}

/// A prompt as typed, for the composer's history.
#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Prompt {
    pub at: i64,
    pub session: String,
    /// The session's title, else its name; None when it has neither.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    pub text: String,
}

/// The words of a history search as `LIKE` patterns, at most eight.
fn like_patterns(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .take(8)
        .map(|word| {
            let mut pattern = String::with_capacity(word.len() + 2);
            pattern.push('%');
            for c in word.chars() {
                if matches!(c, '%' | '_' | '\\') {
                    pattern.push('\\');
                }
                pattern.push(c);
            }
            pattern.push('%');
            pattern
        })
        .collect()
}

/// The newest `limit` distinct prompts, newest first: of one session (with
/// those of the sessions it continues as a copy), or of every session
/// under `dirs` (every session when None). `query` keeps the prompts that
/// hold every one of its words (ASCII letters match in either case).
pub fn prompts(
    conn: &Connection,
    session: Option<&str>,
    dirs: Option<&str>,
    query: Option<&str>,
    sight: &Sight,
    limit: usize,
) -> Result<Vec<Prompt>> {
    let words = serde_json::to_string(&like_patterns(query.unwrap_or_default()))?;
    let parts = match session {
        Some(session) => parts(conn, session)?,
        None => Vec::new(),
    };
    let sessions = session
        .map(|_| serde_json::to_string(&parts.iter().map(|p| &p.session).collect::<Vec<_>>()))
        .transpose()?;
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT e.ts, e.session, json_extract(e.data, '$.text'), COALESCE(x.title, x.name)
            FROM events e
            JOIN sessions x ON x.id = e.session
            WHERE e.kind = 'prompt'
                AND (:sessions IS NULL OR e.session IN (SELECT value FROM json_each(:sessions)))
                AND NOT EXISTS (SELECT 1 FROM json_each(:words) w
                    WHERE json_extract(e.data, '$.text') NOT LIKE w.value ESCAPE '\\')
                AND {IN_SCOPE}
                AND {SQL_SESSION_SEEN}
            ORDER BY e.ts DESC LIMIT :scan"
    ))?;
    let scan = i64::try_from(limit.saturating_mul(4).max(limit))?;
    let rows = stmt.query_map(
        named_params! {
            ":sessions": sessions,
            ":words": words,
            ":dirs": dirs,
            ":host": Option::<String>::None,
            ":hidden": sight.hidden_json(),
            ":scan": scan,
        },
        |r| {
            Ok(Prompt {
                at: r.get(0)?,
                session: r.get(1)?,
                title: r.get::<_, Option<String>>(3)?.filter(|t| !t.is_empty()),
                text: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            })
        },
    )?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for row in rows {
        let prompt = row?;
        // NOTE: a continued session's prompts after its copy started are not the copy's
        if parts
            .iter()
            .any(|p| p.session == prompt.session && prompt.at >= p.until)
        {
            continue;
        }
        let key: String = prompt.text.split_whitespace().collect::<Vec<_>>().join(" ");
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        out.push(prompt);
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

/// The session's process samples since `since`: `[ts, cpu %, memory bytes]`.
pub fn resources(conn: &Connection, session: &str, since: i64) -> Result<Vec<(i64, f64, i64)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT ts, cpu_pct, mem_bytes FROM proc_samples WHERE session = ?1 AND ts >= ?2 ORDER BY ts",
    )?;
    let rows = stmt.query_map(params![session, since], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Totals over the whole session; time in each activity runs from
/// `started_at` to `end` (now for `live` sessions).
pub fn stats(
    conn: &Connection,
    session: &str,
    started_at: i64,
    end: i64,
    live: bool,
) -> Result<Stats> {
    let mut stats = conn.query_row(
        "SELECT
            coalesce(sum(kind = 'prompt'), 0),
            coalesce(sum(kind = 'tool'), 0),
            coalesce(sum(kind = 'tool' AND json_extract(data, '$.ok') = 0), 0),
            coalesce(sum(kind = 'subagent'), 0),
            coalesce(sum(kind = 'compact'), 0)
            FROM events WHERE session = ?1",
        [session],
        |r| {
            Ok(Stats {
                prompts: r.get(0)?,
                tools: r.get(1)?,
                failures: r.get(2)?,
                subagents: r.get(3)?,
                compactions: r.get(4)?,
                ..Stats::default()
            })
        },
    )?;
    stats.files = conn.query_row(
        "SELECT count(DISTINCT json_extract(data, '$.summary')) FROM events
            WHERE session = ?1 AND kind = 'tool' AND json_extract(data, '$.ok') = 1
                AND json_extract(data, '$.name') IN ('Edit', 'Write', 'MultiEdit', 'NotebookEdit')",
        [session],
        |r| r.get(0),
    )?;

    let transitions: Vec<(i64, Transition)> = conn
        .prepare_cached(
            "SELECT ts, data FROM events WHERE session = ?1 AND kind = 'activity' ORDER BY ts, rowid",
        )?
        .query_map([session], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
        .filter_map(|row| {
            let (ts, data) = row.ok()?;
            Some((ts, serde_json::from_str(&data).ok()?))
        })
        .collect();
    if let Some((_, first)) = transitions.first() {
        let mut segments = segments(started_at, end, first.from, &transitions);
        let closes: Vec<Close> = conn
            .prepare_cached(&format!(
                "SELECT kind, ts, json_extract(data, '$.ms') FROM events
                    WHERE session = ?1 AND kind IN ({CLOSERS}) ORDER BY ts, rowid"
            ))?
            .query_map([session], |r| {
                Ok(Close::new(&r.get::<_, String>(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let edges = Edges {
            conn,
            session,
            since: started_at,
            until: end,
            live,
            now: end,
        };
        waits::settle(&mut segments, &closes, &edges)?;
        for (from, to, activity) in segments {
            let total = match activity {
                Activity::Working => &mut stats.working_ms,
                Activity::Permission => &mut stats.permission_ms,
                Activity::YourTurn => &mut stats.your_turn_ms,
                Activity::Parked => &mut stats.parked_ms,
                Activity::Idle | Activity::Gone => continue,
            };
            *total += to - from;
        }
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> Connection {
        store::memory()
    }

    /// `a` ← `b` ← `c`: `b` is a copy of `a` made at 20 (and `a` goes on by
    /// itself), `c` a copy of `b` made at 40; `d` continues a session the
    /// store never had.
    fn chain() -> Connection {
        use serde_json::json;
        let conn = db();
        for (id, title, started_at, continues) in [
            ("a", Some("Refactor"), 1, None),
            ("b", None, 20, Some("a")),
            ("c", Some("Refactor"), 40, Some("b")),
            ("d", None, 50, Some("lost")),
        ] {
            conn.execute(
                "INSERT INTO sessions (id, host, cwd, title, kind, started_at, continues)
                    VALUES (?1, 'h', '/w', ?2, 'background', ?3, ?4)",
                params![id, title, started_at, continues],
            )
            .unwrap();
        }
        let put = |session: &str, ts: i64, kind: &str, data: Value| {
            conn.execute(
                "INSERT INTO events VALUES (?1, 'h', ?2, ?3, ?4)",
                params![ts, session, kind, data.to_string()],
            )
            .unwrap();
        };
        put("a", 1, "start", json!({"source": "startup"}));
        put("a", 2, "prompt", json!({"text": "a1"}));
        put("a", 3, "reply", json!({"text": "ra1"}));
        put("a", 5, "prompt", json!({"text": "a2"}));
        put("a", 6, "reply", json!({"text": "ra2"}));
        put("b", 20, "start", json!({"source": "resume"}));
        put(
            "b",
            20,
            "continues",
            json!({"session": "a", "from_model": "Opus 5.5", "from_effort": "high",
                "model": "claude-fable-5-2", "effort": "high"}),
        );
        put("b", 21, "prompt", json!({"text": "b1"}));
        put("b", 22, "reply", json!({"text": "rb1"}));
        put("a", 25, "prompt", json!({"text": "a3, after its copy"}));
        put("b", 30, "end", json!({"reason": "stopped"}));
        // the agents poll saw `c` before its SessionStart did
        put("c", 40, "continues", json!({"session": "b"}));
        put("c", 41, "start", json!({"source": "resume"}));
        put("c", 42, "prompt", json!({"text": "c1"}));
        put("c", 43, "reply", json!({"text": "rc1"}));
        put("d", 50, "continues", json!({"session": "lost"}));
        conn
    }

    /// Each exchange as (the earlier session it is from, its prompt).
    fn outline(c: &Conversation) -> Vec<(Option<&str>, Option<&str>)> {
        c.exchanges
            .iter()
            .map(|e| (e.session.as_deref(), e.prompt.as_deref()))
            .collect()
    }

    #[test]
    fn a_copy_shows_what_it_continues_first() {
        let conn = chain();
        let c = conversation(&conn, "c", None, 10).unwrap();
        assert_eq!(
            outline(&c),
            [
                (Some("a"), None),
                (Some("a"), Some("a1")),
                (Some("a"), Some("a2")),
                (Some("b"), None),
                (Some("b"), Some("b1")),
                (None, None),
                (None, Some("c1")),
            ],
            "the chain, each part up to when its copy started"
        );
        assert!(!c.more);
        let [
            Item::Continued {
                at: 20,
                session,
                title,
                known: true,
                from_model,
                from_effort,
                model,
                effort,
                ..
            },
        ] = &c.exchanges[3].items[..]
        else {
            panic!(
                "the seam stands for the copy's start: {:?}",
                c.exchanges[3].items
            );
        };
        assert_eq!(
            (session.as_str(), title.as_deref()),
            ("a", Some("Refactor"))
        );
        assert_eq!(
            [from_model, from_effort, model, effort].map(|v| v.as_deref()),
            [
                Some("Opus 5.5"),
                Some("high"),
                Some("claude-fable-5-2"),
                Some("high")
            ]
        );
        assert!(
            matches!(
                c.exchanges[5].items[..],
                [Item::Continued { ref session, title: None, known: true, .. }] if session == "b"
            ),
            "{:?}",
            c.exchanges[5].items
        );
        assert!(matches!(
            c.exchanges[4].items[..],
            [Item::Reply { .. }, Item::End { .. }]
        ));

        // the session that was copied keeps its own chat, whole
        let a = conversation(&conn, "a", None, 10).unwrap();
        assert_eq!(
            outline(&a),
            [
                (None, None),
                (None, Some("a1")),
                (None, Some("a2")),
                (None, Some("a3, after its copy"))
            ]
        );

        // an earlier session the store never had: the seam alone
        let d = conversation(&conn, "d", None, 10).unwrap();
        assert!(matches!(
            d.exchanges[0].items[..],
            [Item::Continued { ref session, title: None, known: false, .. }] if session == "lost"
        ));
    }

    #[test]
    fn a_chain_pages_back_across_its_sessions() {
        let conn = chain();
        let newest = conversation(&conn, "c", None, 2).unwrap();
        assert_eq!(
            outline(&newest),
            [
                (Some("b"), None),
                (Some("b"), Some("b1")),
                (None, None),
                (None, Some("c1"))
            ]
        );
        assert!(newest.more, "the first session's exchanges are left");
        let older = conversation(&conn, "c", Some(newest.exchanges[0].at), 2).unwrap();
        assert_eq!(
            outline(&older),
            [
                (Some("a"), None),
                (Some("a"), Some("a1")),
                (Some("a"), Some("a2"))
            ]
        );
        assert!(!older.more);

        // a page that ends inside a session
        let one = conversation(&conn, "c", None, 1).unwrap();
        assert_eq!(outline(&one), [(None, None), (None, Some("c1"))]);
        assert!(one.more);
        let last = conversation(&conn, "b", Some(5), 5).unwrap();
        assert_eq!(outline(&last), [(Some("a"), None), (Some("a"), Some("a1"))]);
        assert!(!last.more);

        // the composer's history reaches back the same way
        let texts: Vec<String> = prompts(&conn, Some("c"), None, None, &Sight::everything(), 10)
            .unwrap()
            .into_iter()
            .map(|p| p.text)
            .collect();
        assert_eq!(texts, ["c1", "b1", "a2", "a1"]);
    }

    fn event(conn: &Connection, ts: i64, kind: &str, data: Value) {
        conn.execute(
            "INSERT INTO events VALUES (?1, 'h', 's', ?2, ?3)",
            params![ts, kind, data.to_string()],
        )
        .unwrap();
    }

    fn seed(conn: &Connection) {
        use serde_json::json;
        event(conn, 1, "start", json!({"source": "startup"}));
        event(
            conn,
            2,
            "activity",
            json!({"from": "idle", "to": "working"}),
        );
        event(conn, 2, "prompt", json!({"text": "first"}));
        event(
            conn,
            3,
            "tool",
            json!({"name": "Edit", "summary": "a.rs", "ms": 5, "ok": true}),
        );
        event(
            conn,
            4,
            "tool",
            json!({"name": "Bash", "summary": "make", "ms": 9, "ok": false}),
        );
        event(conn, 5, "reply", json!({"text": "**done**"}));
        event(
            conn,
            5,
            "activity",
            json!({"from": "working", "to": "your_turn"}),
        );
        event(conn, 10, "prompt", json!({"text": "second"}));
        event(
            conn,
            10,
            "activity",
            json!({"from": "your_turn", "to": "working"}),
        );
        event(
            conn,
            11,
            "tool",
            json!({"name": "Edit", "summary": "a.rs", "ms": 5, "ok": true}),
        );
        event(
            conn,
            12,
            "subagent",
            json!({"agent_type": "Explore", "description": "find it", "ms": 3, "tools": 4, "text": "found"}),
        );
    }

    #[test]
    fn a_conversation_says_when_its_texts_are_past_their_age() {
        use serde_json::json;
        let conn = db();
        let put = |ts: i64, kind: &str, data: Value| {
            conn.execute(
                "INSERT INTO events VALUES (?1, 'h', 's', ?2, ?3)",
                params![ts, kind, data.to_string()],
            )
            .unwrap();
        };
        put(10, "prompt", json!({ "text": "first" }));
        put(11, "reply", json!({ "text": "one" }));
        put(20, "prompt", json!({ "text": "second" }));
        put(21, "reply", json!({ "text": "two" }));
        let whole = conversation(&conn, "s", None, 10).unwrap();
        assert_eq!((whole.exchanges.len(), whole.texts_gone), (2, false));
        // more to page back to is said as that, not as gone
        let page = conversation(&conn, "s", None, 1).unwrap();
        assert_eq!((page.more, page.texts_gone), (true, false));

        // the first exchange's texts are dropped; its numbers stay
        conn.execute("DELETE FROM events WHERE ts < 20", [])
            .unwrap();
        let rest = conversation(&conn, "s", None, 10).unwrap();
        assert_eq!(
            (rest.exchanges.len(), rest.more, rest.texts_gone),
            (1, false, true)
        );
        // and all of them
        conn.execute("DELETE FROM events", []).unwrap();
        let none = conversation(&conn, "s", None, 10).unwrap();
        assert_eq!((none.exchanges.len(), none.texts_gone), (0, true));
        // a session that never said anything has nothing gone
        let never = conversation(&conn, "other", None, 10).unwrap();
        assert!(!never.texts_gone);
    }

    #[test]
    fn groups_events_under_prompts_and_pages_backwards() {
        let conn = db();
        seed(&conn);

        let all = conversation(&conn, "s", None, 10).unwrap();
        assert!(!all.more);
        assert_eq!(all.exchanges.len(), 3);
        assert_eq!(all.exchanges[0].prompt, None);
        assert_eq!(
            all.exchanges[0].items,
            [Item::Start {
                id: 1,
                at: 1,
                source: "startup".into()
            }]
        );
        assert_eq!(all.exchanges[1].prompt.as_deref(), Some("first"));
        assert_eq!(all.exchanges[1].items.len(), 3);
        assert_eq!(
            all.exchanges[1].items[2],
            Item::Reply {
                id: 6,
                at: 5,
                html: "<p><strong>done</strong></p>\n".into()
            }
        );

        let newest = conversation(&conn, "s", None, 1).unwrap();
        assert!(newest.more);
        assert_eq!(newest.exchanges.len(), 1);
        assert_eq!(newest.exchanges[0].prompt.as_deref(), Some("second"));
        assert!(matches!(
            newest.exchanges[0].items[1],
            Item::Subagent { tools: Some(4), .. }
        ));

        let older = conversation(&conn, "s", Some(newest.exchanges[0].at), 1).unwrap();
        assert!(!older.more);
        assert_eq!(older.exchanges.len(), 2);
        assert_eq!(older.exchanges[1].prompt.as_deref(), Some("first"));
    }

    #[test]
    fn messages_between_tools_and_no_duplicate_reply() {
        use serde_json::json;
        let conn = db();
        event(&conn, 1, "prompt", json!({"text": "go"}));
        event(&conn, 2, "message", json!({"text": "Let me look."}));
        event(
            &conn,
            3,
            "tool",
            json!({"name": "Read", "summary": "a", "ok": true}),
        );
        event(&conn, 4, "message", json!({"text": "All  done.\n"}));
        event(&conn, 5, "reply", json!({"text": "All done."}));
        let c = conversation(&conn, "s", None, 10).unwrap();
        let kinds: Vec<&str> = c.exchanges[0]
            .items
            .iter()
            .map(|i| match i {
                Item::Message { .. } => "message",
                Item::Tool { .. } => "tool",
                Item::Reply { .. } => "reply",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["message", "tool", "reply"]);
    }

    #[test]
    fn parallel_calls_in_one_millisecond_keep_their_own_ids() {
        use serde_json::json;
        let conn = db();
        event(&conn, 1, "prompt", json!({"text": "go"}));
        for summary in ["cat a", "cat b"] {
            event(
                &conn,
                2,
                "tool",
                json!({"name": "Bash", "summary": summary, "ok": true}),
            );
        }
        let c = conversation(&conn, "s", None, 10).unwrap();
        let ids: Vec<i64> = c.exchanges[0]
            .items
            .iter()
            .map(|i| match i {
                Item::Tool { id, at: 2, .. } => *id,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!((c.exchanges[0].id, ids.as_slice()), (1, [2, 3].as_slice()));
    }

    #[test]
    fn a_report_is_an_item_of_the_exchange_that_made_it() {
        use serde_json::json;
        let conn = db();
        event(&conn, 1, "prompt", json!({ "text": "make a report" }));
        event(
            &conn,
            2,
            crate::hub::reports::EVENT,
            json!({ "workspace": "ws", "slug": "x--2026-11-04", "title": "X", "bytes": 10, "replaced": true }),
        );
        event(&conn, 3, "reply", json!({ "text": "done" }));
        let c = conversation(&conn, "s", None, 10).unwrap();
        assert_eq!(c.exchanges.len(), 1);
        assert!(matches!(
            &c.exchanges[0].items[0],
            Item::Report { workspace, slug, title, replaced: true, .. }
                if workspace == "ws" && slug == "x--2026-11-04" && title == "X"
        ));
        assert!(matches!(&c.exchanges[0].items[1], Item::Reply { .. }));
    }

    #[test]
    fn a_task_notification_starts_an_exchange_and_a_page() {
        use serde_json::json;
        let conn = db();
        event(&conn, 1, "prompt", json!({"text": "go"}));
        event(&conn, 2, "reply", json!({"text": "started it"}));
        let note = "<task-notification>\n<status>completed</status>\n<summary>Agent \"Map it\" finished</summary>\n</task-notification>";
        event(&conn, 3, task_notification::KIND, json!({ "text": note }));
        event(&conn, 4, "reply", json!({"text": "it is mapped"}));

        let newest = conversation(&conn, "s", None, 1).unwrap();
        assert!(newest.more);
        let ex = &newest.exchanges[0];
        assert_eq!((ex.id, ex.at, ex.prompt.as_deref()), (3, 3, None));
        let task = ex.task.as_ref().unwrap();
        assert_eq!(
            (task.name.as_deref(), task.summary.as_str()),
            (Some("Map it"), "finished")
        );
        assert_eq!(ex.items.len(), 1);
        let json = serde_json::to_value(&conversation(&conn, "s", None, 10).unwrap().exchanges[0])
            .unwrap();
        assert!(json.get("task").is_none(), "absent on a prompt's exchange");
    }

    #[test]
    fn a_subagent_message_starts_an_exchange_with_its_name() {
        use serde_json::json;
        let conn = db();
        event(&conn, 1, "prompt", json!({"text": "go"}));
        let report = "<agent-message from=\"a1\">\nmapped\n</agent-message>";
        event(
            &conn,
            2,
            agent_message::KIND,
            json!({ "text": report, "name": "Map it", "agent_type": "Explore" }),
        );
        let c = conversation(&conn, "s", None, 1).unwrap();
        assert!(c.more);
        let agent = c.exchanges[0].agent.as_ref().unwrap();
        assert_eq!(
            (
                agent.from.as_str(),
                agent.name.as_deref(),
                agent.html.as_str()
            ),
            ("a1", Some("Map it"), "<p>mapped</p>\n")
        );
    }

    #[test]
    fn caps_tools_in_long_exchanges() {
        use serde_json::json;
        let conn = db();
        event(&conn, 1, "prompt", json!({"text": "go"}));
        for ts in 2..(2 + MAX_TOOLS_PER_EXCHANGE as i64 + 5) {
            event(
                &conn,
                ts,
                "tool",
                json!({"name": "Read", "summary": ts.to_string(), "ok": true}),
            );
        }
        let c = conversation(&conn, "s", None, 10).unwrap();
        assert_eq!(c.exchanges[0].omitted, 5);
        assert_eq!(c.exchanges[0].items.len(), MAX_TOOLS_PER_EXCHANGE);
        assert!(matches!(&c.exchanges[0].items[0], Item::Tool { summary, .. } if summary == "7"));
    }

    #[test]
    fn tool_output_and_command_ride_along() {
        use serde_json::json;
        let conn = db();
        event(&conn, 1, "prompt", json!({"text": "go"}));
        event(
            &conn,
            2,
            "tool",
            json!({"name": "Bash", "summary": "make", "ok": false, "command": "make\nmake test", "output": "Exit code 2"}),
        );
        let c = conversation(&conn, "s", None, 10).unwrap();
        assert_eq!(
            c.exchanges[0].items[0],
            Item::Tool {
                id: 2,
                at: 2,
                name: "Bash".into(),
                summary: "make".into(),
                ms: None,
                ok: false,
                description: None,
                command: Some("make\nmake test".into()),
                output: Some("Exit code 2".into()),
            }
        );
        let json = serde_json::to_value(&c.exchanges[0].items[0]).unwrap();
        assert_eq!(json["output"], "Exit code 2");
        let json = serde_json::to_value(&Item::Tool {
            id: 1,
            at: 1,
            name: "Read".into(),
            summary: "a".into(),
            ms: None,
            ok: true,
            description: None,
            command: None,
            output: None,
        })
        .unwrap();
        assert!(json.get("output").is_none() && json.get("command").is_none());
    }

    #[test]
    fn a_described_call_and_an_interrupt_show_in_the_exchange() {
        use serde_json::json;
        let conn = db();
        event(&conn, 1, "prompt", json!({"text": "go"}));
        event(
            &conn,
            2,
            "tool",
            json!({"name": "Bash", "summary": "cargo test", "description": "Run the tests", "ok": true, "ms": 1200}),
        );
        event(&conn, 3, "interrupted", json!({"via": "ccdash"}));
        let c = conversation(&conn, "s", None, 10).unwrap();
        let items = &c.exchanges[0].items;
        assert!(
            matches!(&items[0], Item::Tool { description: Some(d), .. } if d == "Run the tests")
        );
        assert_eq!(items[1], Item::Interrupted { id: 3, at: 3 });
        let json = serde_json::to_value(&items[1]).unwrap();
        assert_eq!(json["kind"], "interrupted");
    }

    #[test]
    fn prompts_are_distinct_and_scoped() {
        use serde_json::json;
        let conn = db();
        conn.execute(
            "INSERT INTO sessions (id, host, cwd, kind, started_at) VALUES
                ('s', 'h', '/work/a', 'interactive', 0), ('t', 'h', '/other', 'interactive', 0)",
            [],
        )
        .unwrap();
        event(&conn, 1, "prompt", json!({"text": "first"}));
        event(&conn, 2, "prompt", json!({"text": "second"}));
        event(&conn, 3, "prompt", json!({"text": "first "}));
        conn.execute(
            "INSERT INTO events VALUES (4, 'h', 't', 'prompt', ?1)",
            [json!({"text": "elsewhere"}).to_string()],
        )
        .unwrap();
        conn.execute(
            "UPDATE sessions SET title = 'Elsewhere, named' WHERE id = 't'",
            [],
        )
        .unwrap();
        let all = prompts(&conn, None, None, None, &Sight::everything(), 10).unwrap();
        assert_eq!(all[0].title.as_deref(), Some("Elsewhere, named"));
        assert_eq!(all[1].title, None);
        assert_eq!(
            all.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(),
            ["elsewhere", "first ", "second"]
        );
        let mine = prompts(&conn, Some("s"), None, None, &Sight::everything(), 10).unwrap();
        assert_eq!(mine.len(), 2);
        let scoped = prompts(
            &conn,
            None,
            Some(r#"["/work"]"#),
            None,
            &Sight::everything(),
            10,
        )
        .unwrap();
        assert_eq!(scoped.len(), 2);
        assert_eq!(
            prompts(&conn, None, None, None, &Sight::everything(), 1)
                .unwrap()
                .len(),
            1
        );

        // every word, in either case; `%` and `_` are plain characters
        event(
            &conn,
            5,
            "prompt",
            json!({"text": "Run the 100% check_all step"}),
        );
        let found = |q: &str| -> Vec<String> {
            prompts(&conn, None, None, Some(q), &Sight::everything(), 10)
                .unwrap()
                .into_iter()
                .map(|p| p.text)
                .collect()
        };
        assert_eq!(found("CHECK run"), ["Run the 100% check_all step"]);
        assert_eq!(found("100% check_"), ["Run the 100% check_all step"]);
        assert_eq!(found("check missing"), Vec::<String>::new());
        assert_eq!(found("sec%nd"), Vec::<String>::new());
        assert_eq!(found("  ").len(), 4);
    }

    #[test]
    fn stats_count_and_time() {
        let conn = db();
        seed(&conn);
        let s = stats(&conn, "s", 0, 20, false).unwrap();
        assert_eq!(
            s,
            Stats {
                prompts: 2,
                tools: 3,
                failures: 1,
                files: 1,
                subagents: 1,
                compactions: 0,
                working_ms: 3 + 10,
                permission_ms: 0,
                your_turn_ms: 5,
                parked_ms: 0,
            }
        );
    }
}
