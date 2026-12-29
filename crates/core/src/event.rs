//! What happens in a session, as the hub keeps it: a variant for every
//! kind. The reducer ([`state`](crate::state)) makes them, the store takes
//! them apart, and whoever reads them gets them whole again.
//!
//! Where a field is kept follows from its name as serde has it. One named
//! as a column of `events` or of `event_texts` is that column; every other
//! is in the JSON of `events.data`. What was said goes under the names of
//! `event_texts`, whatever Claude Code calls it: that table is what the
//! texts' age (`store.text_days`) empties, and an event read without its
//! texts has them empty. So a new kind is a variant, its word in
//! [`EventKind`] and a line in [`Event::kind`], and no migration.

use serde::{Deserialize, Serialize};

use crate::{
    attachments::Picture,
    harness,
    model::{Activity, TaskStatus},
    text_enum,
};

text_enum! {
    /// The word an event is stored under.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub enum EventKind {
        Activity = "activity",
        AgentMessage = "agent_message",
        AgentStart = "agent_start",
        AgentTold = "agent_told",
        AgentTool = "agent_tool",
        Answered = "answered",
        Compact = "compact",
        Continues = "continues",
        Denied = "denied",
        End = "end",
        Error = "error",
        Interrupted = "interrupted",
        Message = "message",
        Moved = "moved",
        Notification = "notification",
        Permission = "permission",
        Prompt = "prompt",
        Proposal = "proposal",
        Reply = "reply",
        Report = "report",
        Resolved = "resolved",
        Shown = "shown",
        Start = "start",
        Subagent = "subagent",
        Task = "task",
        TaskNotification = "task_notification",
        Tool = "tool",
    }
}

/// Something that happened in a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// It went from one state to another.
    Activity {
        from: Activity,
        #[serde(rename = "state")]
        to: Activity,
    },
    /// A subagent's message, which begins a turn.
    AgentMessage {
        #[serde(default)]
        text: String,
        /// The subagent's description and type, when it was known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_type: Option<String>,
    },
    /// A subagent began, or went on after another message.
    AgentStart {
        agent_type: String,
        #[serde(flatten)]
        told: Told,
    },
    /// A subagent was told something by itself, not with its start.
    AgentTold {
        /// This is its task, whatever its start was taken to be about.
        #[serde(default, skip_serializing_if = "is_false")]
        first: bool,
        #[serde(flatten)]
        told: Told,
    },
    /// A tool call of a subagent ended.
    AgentTool {
        agent: String,
        #[serde(flatten)]
        call: ToolCall,
    },
    /// A prompt of a tool answered from ccdash.
    Answered {
        tool: String,
        action: String,
        /// From where: `web` or `notification`.
        via: String,
    },
    Compact {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        trigger: Option<String>,
        /// The summary the session goes on with.
        #[serde(default)]
        text: String,
    },
    /// The session goes on from another one as a copy.
    Continues {
        session: String,
        /// What the earlier session ran on, and what the copy starts on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_effort: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
    /// A tool call was refused.
    Denied {
        tool: String,
        summary: String,
        /// Why.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    End {
        reason: String,
    },
    /// A turn ended on an error.
    Error {
        /// Claude Code's word for it, such as `rate_limit`.
        error: String,
    },
    /// The owner interrupted the turn.
    Interrupted {
        /// From the panel; else in the terminal, which only a transcript
        /// tells of.
        #[serde(default, skip_serializing_if = "is_false")]
        panel: bool,
    },
    /// Text Claude wrote during a turn.
    Message {
        #[serde(default)]
        text: String,
    },
    /// The session went on on another machine, or on its own with another
    /// model or effort.
    Moved {
        from: String,
        to: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_effort: Option<String>,
        /// What was picked for it, when it was not what it ran on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        /// Directories the workspace sync had not brought over by then.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        behind: Vec<String>,
    },
    Notification {
        /// Claude Code's word for what it is about, such as `idle_prompt`.
        about: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// Claude asked to be allowed a tool call.
    Permission {
        tool: String,
        summary: String,
    },
    /// The owner typed something, which begins a turn.
    Prompt {
        #[serde(default)]
        text: String,
        /// `ccdash` for one sent from the panel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via: Option<String>,
    },
    /// The session proposed an entry of the harness, or a change to one.
    Proposal {
        entry: i64,
        version: u32,
        kind: harness::Kind,
        name: String,
        /// The workspace the entry is for; none for everywhere.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        workspace: Option<String>,
    },
    /// What Claude said at the end of a turn; empty when it said nothing.
    Reply {
        #[serde(default)]
        text: String,
    },
    /// The session published an HTML report.
    Report {
        workspace: String,
        slug: String,
        title: String,
        bytes: u64,
        /// An earlier report under the slug was replaced.
        replaced: bool,
    },
    /// The owner marked the session resolved, or took the mark back.
    Resolved {
        /// It stays open: the mark is taken back.
        keep: bool,
    },
    /// Claude showed the owner a file.
    Shown {
        /// Its attachment.
        file: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
    },
    Start {
        source: String,
    },
    /// A subagent is done.
    Subagent {
        /// None for one from before the hub kept what subagents do.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
        agent_type: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        /// The subagent that started it; none for the session itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ms: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tools: Option<u32>,
        /// What it came back with.
        #[serde(default)]
        text: String,
    },
    /// An entry of Claude's task list as a change left it.
    Task {
        id: String,
        subject: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        active_form: Option<String>,
        status: TaskState,
    },
    /// A background task's report to Claude, which begins a turn.
    TaskNotification {
        #[serde(default)]
        text: String,
    },
    /// A tool call ended.
    Tool(ToolCall),
}

/// A tool call that ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub tool: String,
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<i64>,
    pub ok: bool,
    /// What Claude said the call does (a Bash call's `description`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// A Bash call's whole command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// A Bash call's output, or a failed call's error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// The pictures the call gave Claude.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<Picture>,
}

/// What a subagent is told: its task, or another message.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Told {
    pub agent: String,
    /// The subagent that told it; none for the session itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub text: String,
}

text_enum! {
    /// How an entry of the task list stands after a change.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum TaskState {
        Pending = "pending",
        InProgress = "in_progress",
        Completed = "completed",
        /// Taken off the list.
        Deleted = "deleted",
    }
}

impl From<TaskStatus> for TaskState {
    fn from(status: TaskStatus) -> Self {
        match status {
            TaskStatus::Pending => Self::Pending,
            TaskStatus::InProgress => Self::InProgress,
            TaskStatus::Completed => Self::Completed,
        }
    }
}

impl TaskState {
    /// None for an entry that is off the list.
    pub const fn status(self) -> Option<TaskStatus> {
        match self {
            Self::Pending => Some(TaskStatus::Pending),
            Self::InProgress => Some(TaskStatus::InProgress),
            Self::Completed => Some(TaskStatus::Completed),
            Self::Deleted => None,
        }
    }
}

impl Event {
    /// The word it is stored under.
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::Activity { .. } => EventKind::Activity,
            Self::AgentMessage { .. } => EventKind::AgentMessage,
            Self::AgentStart { .. } => EventKind::AgentStart,
            Self::AgentTold { .. } => EventKind::AgentTold,
            Self::AgentTool { .. } => EventKind::AgentTool,
            Self::Answered { .. } => EventKind::Answered,
            Self::Compact { .. } => EventKind::Compact,
            Self::Continues { .. } => EventKind::Continues,
            Self::Denied { .. } => EventKind::Denied,
            Self::End { .. } => EventKind::End,
            Self::Error { .. } => EventKind::Error,
            Self::Interrupted { .. } => EventKind::Interrupted,
            Self::Message { .. } => EventKind::Message,
            Self::Moved { .. } => EventKind::Moved,
            Self::Notification { .. } => EventKind::Notification,
            Self::Permission { .. } => EventKind::Permission,
            Self::Prompt { .. } => EventKind::Prompt,
            Self::Proposal { .. } => EventKind::Proposal,
            Self::Reply { .. } => EventKind::Reply,
            Self::Report { .. } => EventKind::Report,
            Self::Resolved { .. } => EventKind::Resolved,
            Self::Shown { .. } => EventKind::Shown,
            Self::Start { .. } => EventKind::Start,
            Self::Subagent { .. } => EventKind::Subagent,
            Self::Task { .. } => EventKind::Task,
            Self::TaskNotification { .. } => EventKind::TaskNotification,
            Self::Tool(_) => EventKind::Tool,
        }
    }
}

const fn is_false(it: &bool) -> bool {
    !*it
}

#[cfg(any(test, feature = "testing"))]
pub mod examples;
#[cfg(test)]
mod tests;
