//! A session's conversation rebuilt from hook events: one exchange per
//! prompt, task notification or subagent message, holding the tool calls,
//! subagents, compactions and replies that followed it. A session that
//! continues another as a copy (Claude Code gave the conversation a new
//! id) shows that session's exchanges first: one chat over the chain.

use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, ToSql, params};
use serde::Serialize;

use crate::{
    TS,
    agent_message::{self, AgentMessage},
    attachments::Picture,
    db::Id,
    event::{Event, Told},
    events::{self, EventRecord, Happened},
    history::{Transition, segments},
    list::{self, List, Order, Spec, like_words},
    markdown,
    model::Activity,
    sessions::SessionRecord,
    store,
    task_notification::{self, TaskNotification},
    util::truncate,
    visibility::{SQL_SESSION_SEEN, Sight},
    waits::{self, CLOSERS, Close, Edges},
    workspace::IN_SCOPE,
};

const MAX_TOOLS_PER_EXCHANGE: usize = 200;
/// What a subagent came back with, as the chat has it: whole in its run.
const SUBAGENT_TEXT_LEN: usize = 4096;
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

    /// Adds what an event shows as; `said`: Claude's text in it.
    fn push(&mut self, said: Option<String>, item: Item) {
        match &item {
            Item::Message { .. } => {
                self.last_message = said.map(|said| (self.items.len(), said));
            }
            Item::Reply { .. } => {
                if let Some((i, before)) = self.last_message.take()
                    && said.is_some_and(|said| same_text(&before, &said))
                {
                    self.items.remove(i);
                }
            }
            // NOTE: the seam is the copy's start; "Session resumed" beside it says it twice
            Item::Continued { .. } | Item::Moved { .. }
                if matches!(self.items.last(), Some(Item::Start { .. })) =>
            {
                self.items.pop();
            }
            Item::Start { .. }
                if matches!(
                    self.items.last(),
                    Some(Item::Continued { .. } | Item::Moved { .. })
                ) =>
            {
                return;
            }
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
        /// The pictures the call gave Claude (a Read of one, a browser's
        /// screenshot); the hub may not have a file yet, or no longer.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[ts(optional, as = "Option<Vec<Picture>>")]
        pictures: Vec<Picture>,
    },
    /// A file Claude showed the owner.
    Shown {
        id: i64,
        at: i64,
        /// Its attachment.
        file: String,
        name: String,
        caption: Option<String>,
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
        /// Its id, to ask for its run with ([`agent_run`]); none for one
        /// from before the hub kept what subagents do.
        #[serde(skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        agent: Option<String>,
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
    /// The session went on on another machine, or on its own with another
    /// model or effort: from here it ran as said.
    Moved {
        id: i64,
        at: i64,
        from: String,
        to: String,
        from_model: Option<String>,
        from_effort: Option<String>,
        /// What was picked for it, when it was not what it ran on.
        model: Option<String>,
        effort: Option<String>,
        /// Directories the workspace sync had not brought over by then.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[ts(optional, as = "Option<Vec<String>>")]
        behind: Vec<String>,
    },
    /// The owner interrupted the turn.
    Interrupted {
        id: i64,
        at: i64,
        /// From the panel; else in the terminal, which only a transcript
        /// tells of.
        panel: bool,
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
    /// The session proposed an instruction or a skill, or a change to one
    /// (`harness_propose`): a draft that waits for the owner. Why, and what
    /// became of it, is its entry's to say to who may read that.
    Proposal {
        id: i64,
        /// When the draft was made: a merge gives it another number and
        /// leaves that.
        at: i64,
        /// The entry's id.
        entry: i64,
        /// The draft's number when it was made.
        version: u32,
        entry_kind: crate::harness::Kind,
        name: String,
        /// The workspace the entry is for; null for everywhere.
        workspace: Option<String>,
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
    id: Id<SessionRecord>,
    session: String,
    until: i64,
}

/// The sessions whose events make up `session`'s chat, newest first:
/// itself, then each session continued as a copy, up to when its copy
/// started (the original may have gone on by itself after that).
fn parts(conn: &Connection, session: &str) -> Result<Vec<Part>> {
    let mut parts: Vec<Part> = Vec::new();
    let mut stmt = conn.prepare_cached(
        "SELECT s.id, o.uuid, coalesce(s.started_at, ?2)
            FROM sessions s LEFT JOIN sessions o ON o.id = s.continues_id WHERE s.uuid = ?1",
    )?;
    let mut next = Some(session.to_owned());
    let mut until = i64::MAX;
    while let Some(session) = next.take().filter(|_| parts.len() < MAX_PARTS) {
        if parts.iter().any(|p| p.session == session) {
            break;
        }
        let row = stmt
            .query_row(params![session, until], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)?))
            })
            .optional()?;
        let Some((id, from, started_at)) = row else {
            break;
        };
        parts.push(Part { id, session, until });
        (next, until) = (from, started_at.min(until));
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
            more = has_events(conn, part.id, until)?;
            if more {
                break;
            }
            continue;
        }
        let mut page = page_of(conn, part.id, until, left)?;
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
    // NOTE: an event outlives its texts where those have an age
    let texts_gone = !more && {
        let oldest = exchanges.first().map_or(before, |first| first.at);
        conn.prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM events e JOIN sessions s ON s.id = e.session_id
                WHERE s.uuid = ?1 AND e.at < ?2 AND e.kind IN ('prompt', 'reply', 'tool')
                    AND NOT EXISTS (SELECT 1 FROM event_texts t WHERE t.id = e.id))",
        )?
        .query_row(params![session, oldest], |r| r.get(0))?
    };
    Ok(Conversation {
        exchanges,
        more,
        texts_gone,
    })
}

/// What one subagent of a session was told, did and came back with.
#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct AgentRun {
    pub id: String,
    pub agent_type: String,
    pub description: Option<String>,
    /// The subagents it is under, the outermost first; none when the
    /// session itself started it.
    pub above: Vec<AgentName>,
    /// One for its task and one for every further message, oldest first;
    /// never empty.
    pub rounds: Vec<AgentRound>,
}

#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct AgentName {
    pub id: String,
    /// Its description, else its type.
    pub name: String,
}

/// From one message to a subagent to the next.
#[derive(Debug, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct AgentRound {
    pub at: i64,
    /// When it was done with it; none while it works, when it was stopped,
    /// or when the next message came before.
    pub ended_at: Option<i64>,
    /// What it was told, by Claude; empty when that was not seen.
    pub told_html: String,
    /// Its tool calls and the subagents it started that are done, oldest
    /// first.
    pub items: Vec<Item>,
    /// Earlier tool calls left out of `items`.
    pub omitted: u32,
    /// What it came back with, empty when it said nothing; none without
    /// `ended_at`.
    pub result_html: Option<String>,
}

/// The steps of a subagent, by the index `events_agent`.
const AGENT_EVENTS: &str = "WHERE e.session_id = ?1 AND e.agent = ?2 AND e.at < ?3
    AND e.kind IN ('agent_start', 'agent_told', 'agent_tool') ORDER BY e.at, e.id";

/// What it was told, of its steps.
const AGENT_CALLS: &str = "WHERE e.session_id = ?1 AND e.agent = ?2 AND e.at < ?3
    AND e.kind IN ('agent_start', 'agent_told') ORDER BY e.at, e.id";

/// What it came back with, and the subagents of its own that are done.
const AGENT_ENDS: &str = "WHERE e.session_id = ?1 AND e.kind = 'subagent' AND e.at < ?3
    AND ?2 IN (e.agent, e.data ->> 'by') ORDER BY e.at, e.id";

/// The run of one subagent, rebuilt from its events: those of `session`,
/// after those of the sessions it continues as a copy. None for one the
/// store has nothing of.
///
/// # Errors
///
/// Fails when the store cannot be read.
pub fn agent_run(conn: &Connection, session: &str, agent: &str) -> Result<Option<AgentRun>> {
    let mut parts = parts(conn, session)?;
    parts.reverse();
    let mut found: Vec<Happened> = Vec::new();
    for part in &parts {
        let mut of_part = Vec::new();
        for which in [AGENT_EVENTS, AGENT_ENDS] {
            let of = params![part.id, agent, part.until];
            of_part.append(&mut events::with_texts(conn, which, of)?);
        }
        of_part.sort_by_key(|told| (told.at, told.id.get()));
        found.append(&mut of_part);
    }
    let mut run = AgentRun {
        id: agent.to_owned(),
        agent_type: String::new(),
        description: None,
        above: Vec::new(),
        rounds: Vec::new(),
    };
    let mut by = None;
    let mut task: Option<Told> = None;
    for Happened { id, at, event } in found {
        match event {
            Event::AgentTold { first: true, told } => task = Some(told),
            Event::AgentTold { first: false, told } => {
                run.description = run.description.or(told.description);
                tell(&mut run.rounds, at, &told.text);
            }
            Event::AgentStart { agent_type, told } => {
                run.agent_type = agent_type;
                run.description = run.description.or(told.description);
                by = by.or(told.by);
                tell(&mut run.rounds, at, &told.text);
            }
            Event::AgentTool { call, .. } => {
                if run.rounds.is_empty() {
                    tell(&mut run.rounds, at - call.ms.unwrap_or(0), "");
                }
                if let Some(round) = run.rounds.last_mut() {
                    round.items.extend(item(id, at, Event::Tool(call)));
                }
            }
            Event::Subagent {
                agent: Some(ended),
                agent_type,
                description,
                by: its,
                ms,
                text,
                ..
            } if ended == agent => {
                run.agent_type = agent_type;
                run.description = run.description.or(description);
                by = by.or(its);
                if run.rounds.is_empty() {
                    tell(&mut run.rounds, at - ms.unwrap_or(0), "");
                }
                if let Some(round) = run.rounds.last_mut() {
                    round.ended_at = Some(at);
                    round.result_html = Some(markdown::render(&text));
                }
            }
            below => {
                if let Some(round) = run.rounds.last_mut() {
                    round.items.extend(item(id, at, below));
                }
            }
        }
    }
    let Some(first) = run.rounds.first_mut() else {
        return Ok(None);
    };
    // NOTE: what its own call said, over what its start was taken to be about
    if let Some(task) = task {
        first.told_html = markdown::render(&task.text);
        run.description = task.description.or(run.description);
        by = task.by;
    }
    for round in &mut run.rounds {
        round.omitted = cap_tools(&mut round.items);
    }
    run.above = above(conn, &parts, agent, by)?;
    Ok(Some(run))
}

/// Begins a round with what a subagent is told. Its start and the message
/// that woke it may be told apart: together they are one.
fn tell(rounds: &mut Vec<AgentRound>, at: i64, told: &str) {
    if let Some(last) = rounds.last_mut()
        && last.items.is_empty()
        && last.ended_at.is_none()
        && (told.is_empty() || last.told_html.is_empty())
    {
        if !told.is_empty() {
            last.told_html = markdown::render(told);
        }
        return;
    }
    rounds.push(AgentRound {
        at,
        ended_at: None,
        told_html: markdown::render(told),
        items: Vec::new(),
        omitted: 0,
        result_html: None,
    });
}

/// The subagents over one that `by` started, the outermost first.
fn above(
    conn: &Connection,
    parts: &[Part],
    agent: &str,
    mut by: Option<String>,
) -> Result<Vec<AgentName>> {
    let mut names: Vec<AgentName> = Vec::new();
    while let Some(id) = by.take() {
        if id == agent || names.len() >= MAX_PARTS || names.iter().any(|n| n.id == id) {
            break;
        }
        let mut name = None;
        let mut agent_type = None;
        for part in parts {
            for told in events::with_texts(conn, AGENT_CALLS, params![part.id, id, part.until])? {
                match told.event {
                    Event::AgentTold { first: true, told } => {
                        name = told.description.or(name);
                        by = told.by;
                    }
                    Event::AgentTold { first: false, told } => name = name.or(told.description),
                    Event::AgentStart {
                        agent_type: is,
                        told,
                    } => {
                        name = name.or(told.description);
                        agent_type = agent_type.or(Some(is));
                        by = by.or(told.by);
                    }
                    _ => {}
                }
            }
        }
        let name = name.or(agent_type).unwrap_or_else(|| "Subagent".to_owned());
        names.push(AgentName { id, name });
    }
    names.reverse();
    Ok(names)
}

fn has_events(conn: &Connection, session: Id<SessionRecord>, before: i64) -> Result<bool> {
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM events e JOIN event_texts t ON t.id = e.id
                WHERE e.session_id = ?1 AND e.at < ?2
                    AND e.kind NOT IN ('notification', 'agent_start', 'agent_told', 'agent_tool'))",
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
fn page_of(
    conn: &Connection,
    session: Id<SessionRecord>,
    before: i64,
    limit: usize,
) -> Result<Page> {
    let prompts: Vec<i64> = conn
        .prepare_cached(
            "SELECT e.at FROM events e JOIN event_texts t ON t.id = e.id
                WHERE e.session_id = ?1 AND e.at < ?2
                    AND e.kind IN ('prompt', 'task_notification', 'agent_message')
                ORDER BY e.at DESC LIMIT ?3",
        )?
        .query_map(params![session, before, i64::try_from(limit)? + 1], |r| {
            r.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?;
    let more = prompts.len() > limit;
    let from = if more { prompts[limit - 1] } else { i64::MIN };

    let told = events::with_texts(
        conn,
        "WHERE e.session_id = ?1 AND e.at >= ?2 AND e.at < ?3
            AND (e.kind NOT IN ('notification', 'agent_start', 'agent_told', 'agent_tool')
                OR (e.kind = 'agent_told' AND e.data ->> 'first'))
            ORDER BY e.at, e.id",
        params![session, from, before],
    )?;
    let mut exchanges: Vec<Exchange> = Vec::new();
    // NOTE: a subagent's own call tells its name after its end, when it waited for it
    let mut names: HashMap<String, String> = HashMap::new();
    for Happened { id, at, event } in told {
        let begun = |prompt| Exchange::new(id.get(), at, prompt);
        match event {
            Event::AgentTold { told, .. } => {
                if let Some(name) = told.description {
                    names.insert(told.agent, name);
                }
            }
            Event::Prompt { text, via } => exchanges.push(Exchange {
                via,
                ..begun(Some(text))
            }),
            Event::TaskNotification { text } => {
                exchanges.push(match task_notification::parse(&text) {
                    Some(task) => Exchange {
                        task: Some(task),
                        ..begun(None)
                    },
                    None => begun(Some(text)),
                });
            }
            Event::AgentMessage {
                text,
                name,
                agent_type,
            } => {
                let agent = agent_message::parse(&text, name.as_deref(), agent_type.as_deref());
                exchanges.push(match agent {
                    Some(agent) => Exchange {
                        agent: Some(agent),
                        ..begun(None)
                    },
                    None => begun(Some(text)),
                });
            }
            event => {
                let said = match &event {
                    Event::Message { text } | Event::Reply { text } => Some(text.clone()),
                    _ => None,
                };
                let Some(mut item) = item(id, at, event) else {
                    continue;
                };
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
                    exchanges.push(begun(None));
                }
                exchanges.last_mut().expect("pushed above").push(said, item);
            }
        }
    }
    for exchange in &mut exchanges {
        for item in &mut exchange.items {
            if let Item::Subagent {
                agent: Some(agent),
                description,
                ..
            } = item
                && let Some(name) = names.get(agent)
            {
                *description = Some(name.clone());
            }
        }
        exchange.omitted = cap_tools(&mut exchange.items);
    }
    Ok(Page {
        exchanges,
        more,
        prompts: prompts.len().min(limit),
    })
}

/// What an event shows as in a chat; none for what begins an exchange, and
/// for what no chat shows.
fn item(id: Id<EventRecord>, at: i64, event: Event) -> Option<Item> {
    let id = id.get();
    Some(match event {
        Event::Tool(call) => Item::Tool {
            id,
            at,
            name: call.tool,
            summary: call.summary,
            ms: call.ms,
            ok: call.ok,
            description: call.description,
            command: call.command,
            output: call.output,
            pictures: call.pictures,
        },
        Event::Shown {
            file,
            name,
            caption,
        } => Item::Shown {
            id,
            at,
            file,
            name,
            caption,
        },
        Event::Permission { tool, summary } => Item::Permission {
            id,
            at,
            tool,
            summary,
        },
        Event::Answered { tool, action, via } => Item::Answered {
            id,
            at,
            tool,
            action,
            via,
        },
        Event::Message { text } => Item::Message {
            id,
            at,
            html: markdown::render(&text),
        },
        Event::Reply { text } if text.is_empty() => return None,
        Event::Reply { text } => Item::Reply {
            id,
            at,
            html: markdown::render(&text),
        },
        Event::Error { error } => Item::Error { id, at, error },
        Event::Proposal {
            entry,
            version,
            kind,
            name,
            workspace,
        } => Item::Proposal {
            id,
            at,
            entry,
            version,
            entry_kind: kind,
            name,
            workspace,
        },
        Event::Report {
            workspace,
            slug,
            title,
            replaced,
            ..
        } => Item::Report {
            id,
            at,
            workspace,
            slug,
            title,
            replaced,
        },
        Event::Subagent {
            agent,
            agent_type,
            description,
            ms,
            tools,
            text,
            ..
        } => Item::Subagent {
            id,
            at,
            agent,
            agent_type,
            description,
            ms,
            tools: tools.map(u64::from),
            html: markdown::render(&truncate(&text, SUBAGENT_TEXT_LEN)),
        },
        Event::Compact { trigger, text } => Item::Compact {
            id,
            at,
            trigger,
            html: markdown::render(&text),
        },
        Event::Task {
            subject, status, ..
        } => Item::Task {
            id,
            at,
            subject,
            status: status.name().to_owned(),
        },
        Event::Start { source } => Item::Start { id, at, source },
        Event::End { reason } => Item::End { id, at, reason },
        Event::Continues {
            session,
            from_model,
            from_effort,
            model,
            effort,
        } => Item::Continued {
            id,
            at,
            session,
            title: None,
            known: false,
            from_model,
            from_effort,
            model,
            effort,
        },
        Event::Moved {
            from,
            to,
            from_model,
            from_effort,
            model,
            effort,
            behind,
        } => Item::Moved {
            id,
            at,
            from,
            to,
            from_model,
            from_effort,
            model,
            effort,
            behind,
        },
        Event::Interrupted { panel } => Item::Interrupted { id, at, panel },
        Event::Activity { .. }
        | Event::AgentMessage { .. }
        | Event::AgentStart { .. }
        | Event::AgentTold { .. }
        | Event::AgentTool { .. }
        | Event::Denied { .. }
        | Event::Notification { .. }
        | Event::Prompt { .. }
        | Event::Resolved { .. }
        | Event::TaskNotification { .. } => return None,
    })
}

fn same_text(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

fn cap_tools(items: &mut Vec<Item>) -> u32 {
    let tools = items
        .iter()
        .filter(|i| matches!(i, Item::Tool { .. }))
        .count();
    let over = tools.saturating_sub(MAX_TOOLS_PER_EXCHANGE);
    let mut drop = over;
    items.retain(|i| {
        if drop > 0 && matches!(i, Item::Tool { .. }) {
            drop -= 1;
            return false;
        }
        true
    });
    u32::try_from(over).unwrap_or(u32::MAX)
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

/// What `GET /prompts` can be asked.
pub static PROMPTS: Spec = Spec {
    orders: &[Order::desc("at", "")],
    best: None,
    id: "",
    search: true,
    turns: false,
};

/// A page of the distinct prompts, newest first: of one session (with
/// those of the sessions it continues as a copy), or of every session
/// of `workspaces` (`workspace::workspaces_param`; every session when None). The search keeps the prompts
/// that hold every one of its words (ASCII letters match in either case).
pub fn prompts(
    conn: &Connection,
    session: Option<&str>,
    workspaces: Option<&str>,
    list: &List,
    sight: &Sight,
) -> Result<list::Page<Prompt>> {
    let words = serde_json::to_string(&like_words(list.q.as_deref().unwrap_or_default()))?;
    let parts = match session {
        Some(session) => parts(conn, session)?,
        None => Vec::new(),
    };
    let sessions = session
        .map(|_| serde_json::to_string(&parts.iter().map(|p| p.id.get()).collect::<Vec<_>>()))
        .transpose()?;
    // NOTE: written only when asked for: behind an OR it would not be read by its index
    let of_sessions = match sessions {
        Some(_) => "AND e.session_id IN (SELECT value FROM json_each(:sessions))",
        None => "",
    };
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT e.at, x.uuid, coalesce(t.text, ''), COALESCE(x.title, x.name)
            FROM events e
            JOIN event_texts t ON t.id = e.id
            JOIN sessions x ON x.id = e.session_id
            WHERE e.kind = 'prompt'
                {of_sessions}
                AND NOT EXISTS (SELECT 1 FROM json_each(:words) w
                    WHERE t.text NOT LIKE w.value ESCAPE '\\')
                AND {IN_SCOPE}
                AND {SQL_SESSION_SEEN}
            ORDER BY e.at DESC, e.id DESC"
    ))?;
    let sight = sight.sql();
    let mut bound: Vec<(&str, &dyn ToSql)> = vec![
        (":words", &words),
        (":workspaces", &workspaces),
        (":hosts", &None::<String>),
        (":sight", &sight),
    ];
    if let Some(sessions) = &sessions {
        bound.push((":sessions", sessions));
    }
    let mut rows = stmt.query(bound.as_slice())?;
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    while let Some(r) = rows.next()? {
        let (at, of): (i64, String) = (r.get(0)?, r.get(1)?);
        // NOTE: a continued session's prompts after its copy started are not the copy's
        if parts.iter().any(|p| p.session == of && at >= p.until) {
            continue;
        }
        let text = r.get_ref(2)?.as_str().unwrap_or_default();
        // NOTE: the words' hash, not their text: every prompt is counted, few are answered
        let mut key = std::hash::DefaultHasher::new();
        text.split_whitespace().for_each(|word| word.hash(&mut key));
        if text.trim().is_empty() || !seen.insert(key.finish()) {
            continue;
        }
        if seen.len() > list.offset && items.len() < list.limit {
            items.push(Prompt {
                at,
                session: of,
                title: r.get::<_, Option<String>>(3)?.filter(|t| !t.is_empty()),
                text: text.to_owned(),
            });
        }
    }
    Ok(list::Page {
        items,
        total: seen.len(),
        limit: list.limit,
        offset: list.offset,
    })
}

/// The session's process samples since `since`: `[ts, cpu %, memory bytes]`.
pub fn resources(conn: &Connection, session: &str, since: i64) -> Result<Vec<(i64, f64, i64)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT at, cpu_pct, mem_bytes FROM proc_samples
            WHERE session_id = (SELECT id FROM sessions WHERE uuid = ?1) AND at >= ?2 ORDER BY at",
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
            coalesce(sum(kind = 'tool' AND NOT ok), 0),
            coalesce(sum(kind = 'subagent'), 0),
            coalesce(sum(kind = 'compact'), 0)
            FROM events WHERE session_id = (SELECT id FROM sessions WHERE uuid = ?1)",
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
        "SELECT count(DISTINCT summary) FROM events
            WHERE session_id = (SELECT id FROM sessions WHERE uuid = ?1) AND kind = 'tool' AND ok
                AND tool IN ('Edit', 'Write', 'MultiEdit', 'NotebookEdit')",
        [session],
        |r| r.get(0),
    )?;

    let transitions: Vec<(i64, Transition)> = conn
        .prepare_cached(&format!(
            "SELECT e.at, {} FROM events e JOIN sessions s ON s.id = e.session_id
                WHERE s.uuid = ?1 AND e.kind = 'activity' ORDER BY e.at, e.id",
            Transition::COLUMNS
        ))?
        .query_map([session], |r| Ok((r.get(0)?, Transition::read_at(r, 1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if let Some((_, first)) = transitions.first() {
        let mut segments = segments(started_at, end, first.from, &transitions);
        let closes: Vec<Close> = conn
            .prepare_cached(&format!(
                "SELECT kind, at, ms FROM events
                    WHERE session_id = (SELECT id FROM sessions WHERE uuid = ?1)
                        AND kind IN ({CLOSERS}) ORDER BY at, id"
            ))?
            .query_map([session], |r| {
                Ok(Close::new(r.get(0)?, r.get(1)?, r.get(2)?))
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
mod tests;
