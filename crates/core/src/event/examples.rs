//! One event of every kind, for the tests of what stores and reads them.

use super::{Event, TaskState, Told, ToolCall};
use crate::{attachments::Picture, harness, model::Activity};

fn some(word: &str) -> Option<String> {
    Some(word.to_owned())
}

fn told() -> Told {
    Told {
        agent: "a1".into(),
        by: some("a0"),
        description: some("Find callers"),
        text: "Who calls it?".into(),
    }
}

fn call() -> ToolCall {
    ToolCall {
        tool: "Bash".into(),
        summary: "cargo test".into(),
        ms: Some(1200),
        ok: false,
        description: some("Run the tests"),
        command: some("cargo test --all"),
        output: some("1 failed"),
        pictures: vec![Picture {
            id: "0123456789abcdef01234567".into(),
            name: "a.png".into(),
            width: Some(800),
            height: None,
        }],
    }
}

/// Every kind once, in the order of its words, with every field it can
/// have.
pub fn all() -> Vec<Event> {
    vec![
        Event::Activity {
            from: Activity::Working,
            to: Activity::YourTurn,
        },
        Event::AgentMessage {
            text: "<agent-message from=\"a1\">done</agent-message>".into(),
            name: some("Find callers"),
            agent_type: some("Explore"),
        },
        Event::AgentStart {
            agent_type: "Explore".into(),
            told: told(),
        },
        Event::AgentTold {
            first: true,
            told: told(),
        },
        Event::AgentTool {
            agent: "a1".into(),
            call: call(),
        },
        Event::Answered {
            tool: "Bash".into(),
            action: "allow".into(),
            via: "web".into(),
        },
        Event::Compact {
            trigger: some("auto"),
            text: "So far: everything".into(),
        },
        Event::Continues {
            session: "s0".into(),
            from_model: some("Opus 5.5"),
            from_effort: some("high"),
            model: some("claude-fable-5-2"),
            effort: some("xhigh"),
        },
        Event::Denied {
            tool: "Bash".into(),
            summary: "rm -rf /".into(),
            text: some("not that"),
        },
        Event::End {
            reason: "exited".into(),
        },
        Event::Error {
            error: "rate_limit".into(),
        },
        Event::Interrupted { panel: true },
        Event::Message {
            text: "Let me look.".into(),
        },
        Event::Moved {
            from: "navi".into(),
            to: "flat".into(),
            from_model: some("Opus 5.5"),
            from_effort: some("high"),
            model: some("Fable 5.2"),
            effort: some("low"),
            behind: vec!["w/p".into()],
        },
        Event::Notification {
            about: "idle_prompt".into(),
            text: some("Claude is waiting for your input"),
        },
        Event::Permission {
            tool: "Bash".into(),
            summary: "git push".into(),
        },
        Event::Prompt {
            text: "Fix it".into(),
            via: some("ccdash"),
        },
        Event::Proposal {
            entry: 7,
            version: 3,
            kind: harness::Kind::Skill,
            name: "ship".into(),
            workspace: some("acme"),
        },
        Event::Reply {
            text: "Fixed.".into(),
        },
        Event::Report {
            workspace: "acme".into(),
            slug: "x--2026-11-04".into(),
            title: "X".into(),
            bytes: 10,
            replaced: true,
        },
        Event::Resolved { keep: true },
        Event::Shown {
            file: "89abcdef0123456789abcdef".into(),
            name: "clip.mp4".into(),
            caption: some("the bug"),
        },
        Event::Start {
            source: "startup".into(),
        },
        Event::Subagent {
            agent: some("a1"),
            agent_type: "Explore".into(),
            description: some("Find callers"),
            by: some("a0"),
            ms: Some(60),
            tools: Some(7),
            text: "3 callers".into(),
        },
        Event::Task {
            id: "1".into(),
            subject: "Ship".into(),
            active_form: some("Shipping"),
            status: TaskState::Deleted,
        },
        Event::TaskNotification {
            text: "<task-notification>done</task-notification>".into(),
        },
        Event::Tool(call()),
    ]
}
