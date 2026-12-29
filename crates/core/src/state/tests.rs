use serde_json::json;

use super::*;
use crate::wire::VERSION;

const SID: &str = "11111111-2222-3333-4444-555555555555";
const GHOSTTY: &str = "com.mitchellh.ghostty";

fn state() -> State {
    State::new(
        "testhost".into(),
        vec![GHOSTTY.into()],
        Workspaces::new(&["/work".into()], "/home/u"),
    )
}

fn envelope(source: Source, ts: i64, payload: Value) -> Envelope {
    Envelope {
        v: VERSION,
        source,
        ts,
        pid: Some(std::process::id()),
        remote_id: Some("session_remote".into()),
        applied_title: None,
        launch: None,
        project: None,
        started_by: None,
        branch: None,
        private: false,
        payload,
    }
}

fn hook(st: &mut State, ts: i64, event: &str, extra: Value) -> Effects {
    let mut payload = json!({
        "session_id": SID,
        "cwd": "/work/repo",
        "hook_event_name": event,
    });
    payload
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let mut fx = Effects::default();
    st.apply(&envelope(Source::Hook, ts, payload), &mut fx);
    fx
}

fn statusline(st: &mut State, ts: i64, title: &str) -> Effects {
    let mut fx = Effects::default();
    let payload = json!({
        "session_id": SID,
        "cwd": "/work/repo",
        "session_name": title,
        "model": {"id": "claude-haiku-5-5", "display_name": "Haiku 5.5"},
        "cost": {"total_cost_usd": 0.25, "total_lines_added": 3, "total_lines_removed": 1},
        "context_window": {"used_percentage": 4},
        "rate_limits": {
            "five_hour": {"used_percentage": 1, "resets_at": 1791691800},
            "seven_day": {"used_percentage": 27, "resets_at": 1792026000},
        },
    });
    st.apply(&envelope(Source::Statusline, ts, payload), &mut fx);
    fx
}

fn agents(st: &mut State, now: i64, kind: &str, status: &str) -> Effects {
    let mut fx = Effects::default();
    let entry = AgentEntry {
        session_id: SID.into(),
        pid: Some(std::process::id()),
        id: (kind == "background").then(|| "11111111".into()),
        kind: Some(kind.into()),
        name: Some("repo-a1".into()),
        status: Some(status.into()),
        ..Default::default()
    };
    st.agents(&[entry], now, &mut fx);
    fx
}

fn window(id: u64, title: &str, focused: bool) -> Window {
    Window {
        id,
        app_id: GHOSTTY.into(),
        title: title.into(),
        focused,
    }
}

fn session(st: &State) -> &Session {
    st.session(SID).unwrap()
}

/// The events, each as its kind and its fields.
fn events(fx: &Effects) -> Vec<(&'static str, Value)> {
    let fields = |event: &Event| match serde_json::to_value(event).unwrap() {
        Value::Object(mut tagged) => tagged.remove(event.kind().name()).unwrap(),
        other => panic!("{other}"),
    };
    fx.store
        .iter()
        .filter_map(|m| match m {
            StoreMsg::Event { event, .. } => Some((event.kind().name(), fields(event))),
            _ => None,
        })
        .collect()
}

fn kinds(fx: &Effects) -> Vec<&'static str> {
    events(fx).into_iter().map(|(kind, _)| kind).collect()
}

#[test]
fn full_turn() {
    let mut st = state();
    let fx = hook(
        &mut st,
        1,
        "SessionStart",
        json!({"source": "startup", "model": "claude-haiku-5-5"}),
    );
    assert_eq!(fx.created, vec![SID]);
    assert_eq!(session(&st).activity, Activity::Idle);

    hook(
        &mut st,
        2,
        "UserPromptSubmit",
        json!({"prompt": "do the thing", "permission_mode": "default"}),
    );
    assert_eq!(session(&st).activity, Activity::Working);
    assert_eq!(session(&st).prompt.as_ref().unwrap().text, "do the thing");
    assert_eq!(
        session(&st).remote_url.as_deref(),
        Some("https://claude.ai/code/session_remote")
    );

    hook(
        &mut st,
        3,
        "PreToolUse",
        json!({"tool_name": "Read", "tool_input": {"file_path": "/work/repo/src/main.rs"}}),
    );
    let tool = session(&st).tool.clone().unwrap();
    assert_eq!(
        (tool.name.as_str(), tool.summary.as_str()),
        ("Read", "src/main.rs")
    );

    let fx = hook(
        &mut st,
        50,
        "PostToolUse",
        json!({"tool_name": "Read", "tool_input": {}, "duration_ms": 47}),
    );
    assert!(session(&st).tool.is_none());
    let (_, data) = &events(&fx)[0];
    assert_eq!(data["ms"], 47);
    assert_eq!(data["summary"], "src/main.rs");

    let fx = hook(
        &mut st,
        60,
        "Stop",
        json!({"last_assistant_message": "- done"}),
    );
    let s = session(&st);
    assert_eq!((s.activity, s.activity_since), (Activity::YourTurn, 60));
    assert_eq!(s.reply.as_ref().unwrap().text, "- done");
    assert_eq!(kinds(&fx), vec!["activity", "reply"]);
}

#[test]
fn turn_progress_and_prompt_title() {
    let mut st = state();
    hook(
        &mut st,
        1,
        "UserPromptSubmit",
        json!({"prompt": "go", "session_title": "Fix the parser", "effort": "high"}),
    );
    let s = session(&st);
    assert!(s.hooked);
    assert_eq!(s.title.as_deref(), Some("Fix the parser"));
    assert_eq!(s.effort.as_deref(), Some("high"));
    for (ts, event, file) in [
        (2, "PostToolUse", "/work/repo/src/a.rs"),
        (3, "PostToolUse", "/work/repo/src/a.rs"),
        (4, "PostToolUseFailure", "/work/repo/src/b.rs"),
    ] {
        hook(
            &mut st,
            ts,
            event,
            json!({"tool_name": "Edit", "tool_input": {"file_path": file}}),
        );
    }
    hook(&mut st, 9, "Stop", json!({}));
    let turn = session(&st).turn.clone().unwrap();
    assert_eq!(
        turn,
        Turn {
            started_at: 1,
            ended_at: Some(9),
            tools: 3,
            failures: 1,
            subagent_tools: 0,
            files: vec!["src/a.rs".into()],
            steps: turn.steps.clone(),
        }
    );
}

#[test]
fn a_turn_keeps_its_last_steps_without_the_bookkeeping() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    for ts in 2..10 {
        hook(
            &mut st,
            ts,
            "PostToolUse",
            json!({"tool_name": "Read", "tool_input": {"file_path": format!("/work/repo/{ts}.rs")}}),
        );
    }
    hook(
        &mut st,
        10,
        "PostToolUse",
        json!({"tool_name": "TaskUpdate", "tool_input": {"taskId": "1", "status": "completed"}}),
    );
    hook(
        &mut st,
        11,
        "PostToolUseFailure",
        json!({
            "tool_name": "Bash",
            "tool_input": {"command": "cargo test", "description": "Run the tests"},
            "error": "boom\nmore detail",
        }),
    );
    let steps = session(&st).turn.clone().unwrap().steps;
    assert_eq!(steps.len(), 6);
    assert_eq!(steps[0].summary, "5.rs", "the oldest fell off");
    assert!(steps.iter().all(|s| s.name != "TaskUpdate"));
    let failed = steps.last().unwrap();
    assert_eq!(failed.description.as_deref(), Some("Run the tests"));
    assert_eq!(failed.error.as_deref(), Some("boom"), "its first line");
    assert_eq!(steps[1].error, None);

    hook(&mut st, 12, "UserPromptSubmit", json!({"prompt": "next"}));
    assert!(session(&st).turn.clone().unwrap().steps.is_empty());
}

#[test]
fn subagents_track_progress_without_moving_the_main_state() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "look"}));
    hook(
        &mut st,
        2,
        "PreToolUse",
        json!({"tool_name": "Agent", "tool_input": {"description": "Find callers", "subagent_type": "Explore", "run_in_background": true}}),
    );
    hook(
        &mut st,
        3,
        "SubagentStart",
        json!({"agent_id": "a1", "agent_type": "Explore"}),
    );
    hook(&mut st, 4, "PostToolUse", json!({"tool_name": "Agent"}));
    hook(
        &mut st,
        5,
        "Stop",
        json!({"last_assistant_message": "started"}),
    );
    assert_eq!(session(&st).activity, Activity::YourTurn);

    hook(
        &mut st,
        6,
        "PreToolUse",
        json!({"agent_id": "a1", "agent_type": "Explore", "tool_name": "Grep", "tool_input": {"pattern": "parse("}}),
    );
    let s = session(&st);
    assert_eq!(s.activity, Activity::YourTurn);
    assert!(s.tool.is_none());
    let sub = &s.subagents[0];
    assert_eq!(sub.description.as_deref(), Some("Find callers"));
    assert_eq!(sub.tool.as_ref().unwrap().summary, "parse(");

    let fx = hook(
        &mut st,
        7,
        "PostToolUse",
        json!({"agent_id": "a1", "tool_name": "Grep", "tool_input": {"pattern": "parse("}, "duration_ms": 40}),
    );
    assert_eq!(
        events(&fx),
        [(
            "agent_tool",
            json!({"agent": "a1", "tool": "Grep", "summary": "parse(", "ms": 40, "ok": true})
        )],
        "its own kind: it is no step of the session's"
    );
    assert_eq!(session(&st).subagents[0].tools, 1);
    assert_eq!(session(&st).turn.as_ref().unwrap().subagent_tools, 1);

    let fx = hook(
        &mut st,
        9,
        "SubagentStop",
        json!({"agent_id": "a1", "agent_type": "Explore", "last_assistant_message": "3 callers"}),
    );
    assert!(!session(&st).subagents[0].runs());
    let (kind, data) = &events(&fx)[0];
    assert_eq!(*kind, "subagent");
    assert_eq!(
        data,
        &json!({"agent": "a1", "agent_type": "Explore", "description": "Find callers", "ms": 6, "tools": 1, "text": "3 callers"})
    );
}

#[test]
fn subagent_permission_is_cleared_by_that_subagent_only() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(
        &mut st,
        2,
        "PermissionRequest",
        json!({"agent_id": "a1", "tool_name": "Bash", "tool_input": {"command": "rm x"}}),
    );
    hook(
        &mut st,
        3,
        "PostToolUse",
        json!({"agent_id": "a2", "tool_name": "Read"}),
    );
    assert_eq!(session(&st).activity, Activity::Permission);
    hook(
        &mut st,
        4,
        "PostToolUse",
        json!({"agent_id": "a1", "tool_name": "Bash"}),
    );
    assert_eq!(session(&st).activity, Activity::Working);
}

#[test]
fn task_list_from_hooks_and_tools() {
    let mut st = state();
    hook(
        &mut st,
        1,
        "PreToolUse",
        json!({"tool_name": "TaskCreate", "tool_input": {"subject": "Flash board", "activeForm": "Flashing board"}}),
    );
    hook(
        &mut st,
        2,
        "TaskCreated",
        json!({"task_id": "1", "task_subject": "Flash board"}),
    );
    let fx = hook(
        &mut st,
        3,
        "PostToolUse",
        json!({"tool_name": "TaskCreate", "tool_input": {"subject": "Flash board", "activeForm": "Flashing board"}, "tool_response": {"task": {"id": "1", "subject": "Flash board"}}}),
    );
    assert!(kinds(&fx).contains(&"tool") && !kinds(&fx).contains(&"task"));
    hook(
        &mut st,
        4,
        "PostToolUse",
        json!({"tool_name": "TaskCreate", "tool_input": {"subject": "Verify"}, "tool_response": {"task": {"id": 2}}}),
    );
    hook(
        &mut st,
        5,
        "PostToolUse",
        json!({"tool_name": "TaskUpdate", "tool_input": {"taskId": "1", "status": "in_progress"}}),
    );
    let tasks = &session(&st).tasks;
    assert_eq!(tasks.len(), 2);
    assert_eq!(
        tasks[0],
        Task {
            id: "1".into(),
            subject: "Flash board".into(),
            active_form: Some("Flashing board".into()),
            status: TaskStatus::InProgress,
        }
    );
    let fx = hook(
        &mut st,
        6,
        "TaskCompleted",
        json!({"task_id": "1", "task_subject": "Flash board"}),
    );
    let (_, data) = &events(&fx)[0];
    assert_eq!(data["status"], "completed");
    hook(
        &mut st,
        7,
        "PostToolUse",
        json!({"tool_name": "TaskUpdate", "tool_input": {"taskId": "2", "status": "deleted"}}),
    );
    assert_eq!(session(&st).tasks.len(), 1);
    assert_eq!(session(&st).tasks[0].status, TaskStatus::Completed);
}

#[test]
fn todo_write_replaces_the_list() {
    let mut st = state();
    let todos = |items: Value| json!({"tool_name": "TodoWrite", "tool_input": {"todos": items}});
    hook(
        &mut st,
        1,
        "PostToolUse",
        todos(json!([
            {"content": "a", "status": "completed", "activeForm": "Doing a"},
            {"content": "b", "status": "in_progress", "activeForm": "Doing b"},
        ])),
    );
    hook(
        &mut st,
        2,
        "PostToolUse",
        todos(json!([{"content": "b", "status": "completed"}])),
    );
    let tasks = &session(&st).tasks;
    assert_eq!(tasks.len(), 1);
    assert_eq!(
        (tasks[0].subject.as_str(), tasks[0].status),
        ("b", TaskStatus::Completed)
    );
}

#[test]
fn permission_round_trip() {
    let mut st = state();
    hook(
        &mut st,
        1,
        "UserPromptSubmit",
        json!({"prompt": "touch it"}),
    );
    hook(
        &mut st,
        2,
        "PreToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "touch /tmp/x\necho more"}}),
    );
    hook(
        &mut st,
        3,
        "PermissionRequest",
        json!({"tool_name": "Bash", "tool_input": {"command": "touch /tmp/x"}}),
    );
    hook(
        &mut st,
        4,
        "Notification",
        json!({"notification_type": "permission_prompt", "message": "Claude needs your permission"}),
    );
    let s = session(&st);
    assert_eq!((s.activity, s.activity_since), (Activity::Permission, 3));
    assert_eq!(s.waiting_for.as_deref(), Some("Bash: touch /tmp/x"));

    hook(&mut st, 9, "PostToolUse", json!({"tool_name": "Bash"}));
    let s = session(&st);
    assert_eq!(s.activity, Activity::Working);
    assert!(s.waiting_for.is_none());
}

#[test]
fn session_end_marks_gone_and_tick_expires() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "x"}));
    let fx = hook(&mut st, 2, "SessionEnd", json!({"reason": "other"}));
    assert_eq!(session(&st).activity, Activity::Gone);
    assert!(fx.store.iter().any(|m| matches!(
        m,
        StoreMsg::Session {
            ended_at: Some(2),
            ..
        }
    )));

    let mut fx = Effects::default();
    st.tick(2 + GONE_RETENTION_MS + 1, &mut fx);
    assert_eq!(fx.removed, vec![SID]);
    assert!(st.session(SID).is_none());
}

#[test]
fn scoped_limits_survive_statusline_updates() {
    let mut st = state();
    let fable = ScopedLimit {
        label: "Fable".into(),
        used_pct: 91.0,
        resets_at: 1_792_026_000,
        severity: "critical".into(),
        read_at: 500,
    };
    let mut fx = Effects::default();
    st.usage(vec![fable.clone()], 500, &mut fx);
    assert!(fx.rate_limits);
    assert!(
        matches!(&fx.store[..], [StoreMsg::Limit { ts: 500, key, limit }]
        if key == "Fable" && limit.resets_at == 1_792_026_000)
    );

    statusline(&mut st, 1_000, "Fix the parser");
    let limits = st.rate_limits().unwrap();
    assert_eq!((limits.scoped.len(), limits.updated_at), (1, 1_000));

    // The same reading again changes nothing to publish.
    let mut fx = Effects::default();
    st.usage(
        vec![ScopedLimit {
            read_at: 900,
            ..fable
        }],
        900,
        &mut fx,
    );
    assert!(!fx.rate_limits);
}

#[test]
fn statusline_sets_stats_and_throttles_samples() {
    let mut st = state();
    let fx = statusline(&mut st, 1_000, "Fix the parser");
    let s = session(&st);
    assert_eq!(s.title.as_deref(), Some("Fix the parser"));
    assert_eq!(s.model.as_deref(), Some("Haiku 5.5"));
    assert_eq!(
        (s.context_pct, s.cost_usd, s.lines_added),
        (Some(4.0), Some(0.25), Some(3))
    );
    assert!(fx.rate_limits);
    assert_eq!(
        st.rate_limits()
            .unwrap()
            .seven_day
            .as_ref()
            .unwrap()
            .used_pct,
        27.0
    );

    let fx = statusline(&mut st, 2_000, "Fix the parser");
    assert!(!fx.rate_limits);
    assert!(
        !fx.store
            .iter()
            .any(|m| matches!(m, StoreMsg::Sample { .. }))
    );
    let fx = statusline(&mut st, 1_000 + SAMPLE_EVERY_MS, "Fix the parser");
    assert!(
        fx.store
            .iter()
            .any(|m| matches!(m, StoreMsg::Sample { .. }))
    );
}

#[test]
fn a_status_line_tells_of_the_limits_only_when_they_are_news() {
    let mut st = state();
    // the minute, the session, its cost, its 5-hour and 7-day limit
    let mut told =
        |minute: i64, id: &str, cost: Option<f64>, five: Option<f64>, week: Option<f64>| {
            let mut fx = Effects::default();
            let mut payload = json!({
                "session_id": id,
                "cwd": "/work/repo",
                "cost": {"total_cost_usd": cost},
            });
            if let Some(week) = week {
                payload["rate_limits"]["seven_day"] =
                    json!({"used_percentage": week, "resets_at": 1_792_026_000});
            }
            if let Some(five) = five {
                payload["rate_limits"]["five_hour"] = json!({"used_percentage": five});
            }
            let line = envelope(Source::Statusline, minute * SAMPLE_EVERY_MS, payload);
            st.apply(&line, &mut fx);
            fx.store
                .into_iter()
                .filter_map(|m| match m {
                    StoreMsg::Limit { key, limit, .. } => {
                        Some((key, limit.used_pct, limit.resets_at))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
    let week = |pct| (SEVEN_DAY.to_owned(), pct, 1_792_026_000);
    let five = |pct| (FIVE_HOUR.to_owned(), pct, 0);
    let (works, idle) = (Some(1.0), Some(5.0));
    // the first ones have nothing to compare with
    assert_eq!(told(1, "works", works, Some(3.0), Some(20.0)), []);
    assert_eq!(told(1, "idle", idle, Some(90.0), Some(50.0)), []);
    assert_eq!(told(1, "unpriced", None, None, Some(30.0)), []);
    // the cost rose: also for the same numbers
    let same = [five(3.0), week(20.0)];
    assert_eq!(told(2, "works", Some(1.5), Some(3.0), Some(20.0)), same);
    assert_eq!(
        told(2, "idle", idle, Some(90.0), Some(50.0)),
        [],
        "it repeats"
    );
    // a sample is not due yet, but the news are not lost
    assert_eq!(told(2, "works", Some(1.6), Some(4.0), Some(21.0)), []);
    let news = [five(4.0), week(21.0)];
    assert_eq!(told(3, "works", Some(1.6), Some(4.0), Some(21.0)), news);
    assert_eq!(told(3, "unpriced", None, None, Some(31.0)), [week(31.0)]);
    // a new one has none before its first request, so its first are news
    assert_eq!(told(4, "new", Some(0.0), None, None), []);
    let first = [five(5.0), week(22.0)];
    assert_eq!(told(5, "new", Some(0.0), Some(5.0), Some(22.0)), first);
}

#[test]
fn agents_create_reconcile_and_vanish() {
    let mut st = state();
    let fx = agents(&mut st, 100_000, "background", "busy");
    assert_eq!(fx.created, vec![SID]);
    let s = session(&st);
    assert_eq!((s.kind, s.activity), (Kind::Background, Activity::Working));
    assert_eq!(s.short_id.as_deref(), Some("11111111"));

    // Fresh hooks win over a lagging poll.
    hook(
        &mut st,
        100_500,
        "Stop",
        json!({"last_assistant_message": "ok"}),
    );
    agents(&mut st, 101_000, "background", "busy");
    assert_eq!(session(&st).activity, Activity::YourTurn);

    // Missing twice with a dead pid → gone.
    st.sessions.get_mut(SID).unwrap().pid = Some(u32::MAX);
    st.report_dead(&[u32::MAX]);
    let mut fx = Effects::default();
    st.agents(&[], 200_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::YourTurn);
    st.agents(&[], 205_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::Gone);
}

#[test]
fn background_job_states() {
    let entry = |state: &str| AgentEntry {
        session_id: SID.into(),
        id: Some("11111111".into()),
        kind: Some("background".into()),
        name: Some("job".into()),
        state: Some(state.into()),
        ..Default::default()
    };
    // found blocked (no process, e.g. weeks old): parked, not waiting on you
    let mut st = state();
    let mut fx = Effects::default();
    st.agents(&[entry("blocked")], 100_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::Parked);
    // working, then its turn ends: your turn
    st.agents(&[entry("working")], 101_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::Working);
    st.agents(&[entry("blocked")], 102_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::YourTurn);
    // done is ready for the next prompt, not over
    st.agents(&[entry("working")], 103_000, &mut fx);
    let live = AgentEntry {
        pid: Some(4242),
        status: Some("idle".into()),
        ..entry("done")
    };
    st.agents(std::slice::from_ref(&live), 104_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::YourTurn);
    assert_eq!(
        (session(&st).pid, session(&st).asleep),
        (Some(4242), false),
        "its process still runs it"
    );
    // Claude Code retires the process: asleep, still open
    st.agents(&[entry("done")], 105_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::YourTurn);
    assert_eq!((session(&st).pid, session(&st).asleep), (None, true));
    // jobs that are over end it, and stay out
    for state_ in ["stopped", "failed"] {
        let mut st = state();
        let mut fx = Effects::default();
        st.agents(std::slice::from_ref(&live), 100_000, &mut fx);
        st.agents(&[entry(state_)], 101_000, &mut fx);
        assert_eq!(session(&st).activity, Activity::Gone);
        assert!(!session(&st).asleep);
    }
    // a finished job the state never knew is not created at all
    let mut st = state();
    let mut fx = Effects::default();
    st.agents(&[entry("stopped")], 100_000, &mut fx);
    assert!(st.session(SID).is_none() && fx.created.is_empty());
}

fn job(state: &str, pid: Option<u32>) -> AgentEntry {
    AgentEntry {
        session_id: SID.into(),
        id: Some("11111111".into()),
        cwd: Some("/work/repo".into()),
        kind: Some("background".into()),
        state: Some(state.into()),
        status: pid.map(|_| "idle".to_owned()),
        pid,
        ..Default::default()
    }
}

/// A background session whose turn ended, its process still alive.
fn finished(st: &mut State) {
    let mut fx = Effects::default();
    st.agents(&[job("working", Some(7))], 1_000, &mut fx);
    hook(st, 2_000, "Stop", json!({"last_assistant_message": "ok"}));
    st.agents(&[job("done", Some(7))], 3_000, &mut fx);
    assert_eq!(session(st).activity, Activity::YourTurn);
}

#[test]
fn a_listed_finished_job_never_brings_a_session_back() {
    let asleep = job("done", None);
    // `--all` lists every old job: none becomes a session
    let mut st = state();
    let mut fx = Effects::default();
    st.agents(std::slice::from_ref(&asleep), 100_000, &mut fx);
    assert!(st.session(SID).is_none() && fx.created.is_empty());
    // one that ended stays ended, poll after poll
    let mut st = state();
    finished(&mut st);
    let mut fx = Effects::default();
    st.stopped(SID, 4_000, &mut fx);
    for at in [5_000, 10_000, 15_000] {
        st.agents(std::slice::from_ref(&asleep), at, &mut fx);
    }
    assert_eq!(session(&st).activity, Activity::Gone);
    assert!(!session(&st).asleep);
    // nor does a job still waiting for an answer reopen it
    st.agents(&[job("blocked", None)], 20_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::Gone);
    assert!(!session(&st).asleep);
}

#[test]
fn a_hub_restart_keeps_the_sessions_that_were_asleep() {
    let open = HashSet::from([SID.to_owned()]);
    let mut st = state().with_open_jobs(open);
    let mut fx = Effects::default();
    let other = AgentEntry {
        session_id: "an-old-job".into(),
        ..job("done", None)
    };
    st.agents(&[job("done", None), other], 100_000, &mut fx);
    assert_eq!(fx.created, [SID]);
    assert_eq!(session(&st).activity, Activity::Parked);
    assert!(session(&st).asleep);
    assert!(st.session("an-old-job").is_none());
}

#[test]
fn a_retired_process_puts_the_session_to_sleep() {
    let mut st = state();
    finished(&mut st);
    hook(&mut st, 4_000, "SessionEnd", json!({"reason": "other"}));
    assert_eq!(session(&st).activity, Activity::YourTurn);
    assert!(session(&st).asleep && session(&st).pid.is_none());
    let mut fx = Effects::default();
    st.agents(&[job("done", None)], 5_000, &mut fx);
    assert!(session(&st).asleep);
    // the poll is the authority: a job no longer listed is over
    st.agents(&[], 6_000, &mut fx);
    st.agents(&[], 7_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::Gone);
    assert!(!session(&st).asleep);
}

#[test]
fn an_exited_process_does_not_end_a_job_the_poll_still_lists() {
    let mut st = state();
    finished(&mut st);
    st.report_dead(&[7]);
    let mut fx = Effects::default();
    st.tick(4_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::YourTurn);
    st.agents(&[job("done", None)], 5_000, &mut fx);
    st.tick(6_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::YourTurn);
    assert!(session(&st).asleep);
}

#[test]
fn agents_end_with_their_job_and_park_never() {
    let parent = |st: &mut State| {
        let id = st.sessions.get_mut(SID).unwrap();
        id.parent = Some("the-parent".into());
    };
    let mut st = state();
    let mut fx = Effects::default();
    st.agents(&[job("working", Some(7))], 1_000, &mut fx);
    parent(&mut st);
    assert!(session(&st).is_agent());
    st.agents(&[job("done", Some(7))], 2_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::Gone);
    // a process ending ends it too
    let mut st = state();
    let mut fx = Effects::default();
    st.agents(&[job("working", Some(7))], 1_000, &mut fx);
    parent(&mut st);
    hook(&mut st, 2_000, "SessionEnd", json!({"reason": "other"}));
    assert_eq!(session(&st).activity, Activity::Gone);
    // started from the panel, it is the owner's whatever started it
    let mut st = state();
    finished(&mut st);
    parent(&mut st);
    let mut fx = Effects::default();
    assert!(st.set_launched(SID, None, &mut fx));
    assert!(!session(&st).is_agent());
    st.tick(2_000 + PARKED_AFTER_MS + 1, &mut fx);
    assert_eq!(session(&st).activity, Activity::Parked);
}

#[test]
fn a_reply_wakes_a_sleeping_session() {
    let mut st = state();
    finished(&mut st);
    let mut fx = Effects::default();
    st.agents(&[job("done", None)], 20_000, &mut fx);
    st.waking(SID, "carry on", 30_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::Working);
    assert_eq!(session(&st).outbox.len(), 1);
    // the poll has not seen the new process yet
    st.agents(&[job("done", None)], 31_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::Working);
    assert!(session(&st).asleep, "until it reports");
    // its hooks report it, and the prompt arrives
    let mut start = envelope(
        Source::Hook,
        32_000,
        json!({"session_id": SID, "cwd": "/work/repo", "hook_event_name": "SessionStart",
            "source": "resume"}),
    );
    start.pid = Some(8);
    st.apply(&start, &mut fx);
    assert!(!session(&st).asleep);
    assert_eq!(session(&st).pid, Some(8));
    hook(
        &mut st,
        33_000,
        "UserPromptSubmit",
        json!({"prompt": "carry on"}),
    );
    assert_eq!(session(&st).activity, Activity::Working);
    assert!(session(&st).outbox.is_empty(), "it was picked up");
}

#[test]
fn a_failed_wake_lands_on_the_session() {
    let mut st = state();
    finished(&mut st);
    let mut fx = Effects::default();
    st.agents(&[job("done", None)], 20_000, &mut fx);
    st.waking(SID, "carry on", 30_000, &mut fx);
    st.wake_failed(SID, "no such conversation", 31_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::YourTurn);
    assert_eq!(
        session(&st).waiting_for.as_deref(),
        Some("error: waking it failed: no such conversation")
    );
    assert!(session(&st).asleep, "a reply can try again");
    assert_eq!(session(&st).outbox.len(), 1, "the text is not lost");
    // and the next try starts clean
    st.waking(SID, "again", 40_000, &mut fx);
    assert_eq!(session(&st).waiting_for, None);
    assert_eq!(session(&st).outbox.len(), 1);
}

#[test]
fn a_finished_job_left_asleep_for_a_week_stops_showing_as_open() {
    let mut st = state();
    finished(&mut st);
    let mut fx = Effects::default();
    st.agents(&[job("done", None)], 20_000, &mut fx);
    let parked = 2_000 + PARKED_AFTER_MS + 1;
    st.tick(parked, &mut fx);
    assert_eq!(session(&st).activity, Activity::Parked);
    st.tick(2_000 + ASLEEP_KEEP_MS - 1, &mut fx);
    assert_eq!(session(&st).activity, Activity::Parked);
    st.tick(2_000 + ASLEEP_KEEP_MS + 1, &mut fx);
    assert_eq!(session(&st).activity, Activity::Gone);
    // a job waiting for an answer keeps waiting
    let mut st = state();
    finished(&mut st);
    let mut fx = Effects::default();
    st.agents(&[job("blocked", None)], 20_000, &mut fx);
    st.tick(parked, &mut fx);
    st.tick(2_000 + ASLEEP_KEEP_MS + 1, &mut fx);
    assert_eq!(session(&st).activity, Activity::Parked);
}

#[test]
fn a_busy_poll_does_not_reopen_a_finished_turn() {
    let mut st = state();
    hook(&mut st, 1_000, "UserPromptSubmit", json!({"prompt": "hi"}));
    hook(
        &mut st,
        2_000,
        "Stop",
        json!({"last_assistant_message": "ok"}),
    );
    agents(&mut st, 60_000, "interactive", "busy");
    assert_eq!(session(&st).activity, Activity::YourTurn);

    // A running subagent makes the session busy for real.
    hook(
        &mut st,
        61_000,
        "SubagentStart",
        json!({"agent_id": "a1", "agent_type": "Explore"}),
    );
    agents(&mut st, 80_000, "interactive", "busy");
    assert_eq!(session(&st).activity, Activity::Working);
}

#[test]
fn your_turn_parks_after_an_hour() {
    let mut st = state();
    hook(&mut st, 1_000, "UserPromptSubmit", json!({"prompt": "hi"}));
    hook(
        &mut st,
        2_000,
        "Stop",
        json!({"last_assistant_message": "ok"}),
    );
    let mut fx = Effects::default();
    st.tick(2_000 + PARKED_AFTER_MS - 1, &mut fx);
    assert_eq!(session(&st).activity, Activity::YourTurn);
    st.tick(2_000 + PARKED_AFTER_MS + 10_000, &mut fx);
    let s = session(&st);
    assert_eq!((s.activity, s.activity_since), (Activity::Parked, 2_000));
    assert!(fx.touched.contains(SID));
    let parked = StoreMsg::Event {
        ts: 2_000 + PARKED_AFTER_MS,
        session: SID.into(),
        event: Event::Activity {
            from: Activity::YourTurn,
            to: Activity::Parked,
        },
    };
    assert_eq!(fx.store.last(), Some(&parked));

    // The poll's view of an idle session doesn't unpark it; a prompt does.
    agents(
        &mut st,
        2_000 + PARKED_AFTER_MS + 20_000,
        "interactive",
        "waiting",
    );
    assert_eq!(session(&st).activity, Activity::Parked);
    hook(
        &mut st,
        2_000 + PARKED_AFTER_MS + 30_000,
        "UserPromptSubmit",
        json!({"prompt": "next"}),
    );
    assert_eq!(session(&st).activity, Activity::Working);
}

#[test]
fn focus_claim_waits_for_kind_and_claude_title() {
    let mut st = state();
    let mut fx = Effects::default();
    st.niri(
        NiriEvent::Windows(vec![window(7, "~/P/repo", true), window(8, "other", false)]),
        &mut fx,
    );

    hook(&mut st, 1, "SessionStart", json!({"source": "startup"}));
    assert!(session(&st).window.is_none());

    // Claude has set its title by the time `claude agents` reports the session.
    st.niri(
        NiriEvent::WindowChanged(window(7, "✳ Claude Code", true)),
        &mut fx,
    );
    agents(&mut st, 2, "interactive", "idle");
    assert_eq!(
        session(&st).window,
        Some(WindowRef {
            id: 7,
            title: "Claude Code".into()
        })
    );

    // Spinner glyph changes don't count as title changes.
    let mut fx = Effects::default();
    st.niri(
        NiriEvent::WindowChanged(window(7, "◐ Claude Code", true)),
        &mut fx,
    );
    assert!(fx.touched.is_empty());

    st.niri(NiriEvent::WindowClosed(7), &mut fx);
    assert!(session(&st).window.is_none());
}

#[test]
fn a_task_notification_is_no_prompt_of_yours() {
    let mut st = state();
    let mut fx = Effects::default();
    st.niri(
        NiriEvent::Windows(vec![window(7, "✳ Claude Code", true)]),
        &mut fx,
    );
    hook(&mut st, 1, "Stop", json!({}));
    let note = "<task-notification>\n<status>completed</status>\n<summary>Agent \"Map it\" finished</summary>\n</task-notification>";
    let fx = hook(&mut st, 2, "UserPromptSubmit", json!({ "prompt": note }));
    agents(&mut st, 3, "interactive", "busy");
    let s = session(&st);
    assert!(s.prompt.is_none() && s.window.is_none());
    assert_eq!(s.activity, Activity::Working);
    assert_eq!(s.turn.as_ref().map(|t| t.started_at), Some(2));
    let told = ("task_notification", json!({ "text": note }));
    assert!(events(&fx).contains(&told));
    assert!(!kinds(&fx).contains(&"prompt"));

    hook(&mut st, 4, "UserPromptSubmit", json!({ "prompt": "typed" }));
    agents(&mut st, 5, "interactive", "busy");
    assert_eq!(session(&st).window.as_ref().map(|w| w.id), Some(7));
}

#[test]
fn a_subagent_message_is_named_and_a_glued_notification_stripped() {
    let mut st = state();
    hook(
        &mut st,
        1,
        "PreToolUse",
        json!({"tool_name": "Agent", "tool_input": {"description": "Largest files", "subagent_type": "Explore"}}),
    );
    hook(
        &mut st,
        2,
        "SubagentStart",
        json!({"agent_id": "af08", "agent_type": "Explore"}),
    );
    let note = "<task-notification>\n<status>completed</status>\n</task-notification>";
    let fx = hook(
        &mut st,
        3,
        "Stop",
        json!({ "last_assistant_message": format!("Both are running.\n\n{note}") }),
    );
    assert_eq!(
        session(&st).reply.as_ref().unwrap().text,
        "Both are running."
    );
    let reply = ("reply", json!({ "text": "Both are running." }));
    assert!(events(&fx).contains(&reply));

    let report = "<agent-message from=\"af08\">\n[Subagent hand-back] The report follows:\n  done\n</agent-message>";
    let fx = hook(&mut st, 4, "UserPromptSubmit", json!({ "prompt": report }));
    assert!(session(&st).prompt.is_none());
    let told = json!({ "text": report, "name": "Largest files", "agent_type": "Explore" });
    assert!(events(&fx).contains(&("agent_message", told)));
}

#[test]
fn background_sessions_never_claim_the_focused_terminal() {
    let mut st = state();
    let mut fx = Effects::default();
    st.niri(
        NiriEvent::Windows(vec![window(7, "✳ Some other chat", true)]),
        &mut fx,
    );
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "x"}));
    agents(&mut st, 2, "background", "busy");
    assert!(session(&st).window.is_none());
}

#[test]
fn title_match_and_mismatch() {
    let mut st = state();
    let mut fx = Effects::default();
    st.niri(
        NiriEvent::Windows(vec![
            window(3, "✳ Fix the parser", false),
            window(4, "✳ Something else", true),
        ]),
        &mut fx,
    );
    statusline(&mut st, 1, "Fix the parser");
    assert_eq!(session(&st).window.as_ref().map(|w| w.id), Some(3));

    // A prompt from the phone while another Claude window is focused must not steal it.
    agents(&mut st, 2, "interactive", "busy");
    hook(
        &mut st,
        3,
        "UserPromptSubmit",
        json!({"prompt": "from phone"}),
    );
    assert_eq!(session(&st).window.as_ref().map(|w| w.id), Some(3));
}

#[test]
fn resolve_by_prefix_and_short_id() {
    let mut st = state();
    agents(&mut st, 1, "background", "idle");
    assert!(st.resolve("11111111").is_some());
    assert!(st.resolve("11111111-2222").is_some());
    assert!(st.resolve("nope").is_none());
}

#[test]
fn message_display_streams_and_records_whole_messages() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    let delta = |index: u32, text: &str, last: bool| json!({"turn_id": "t", "message_id": "m1", "index": index, "final": last, "delta": text});
    let fx = hook(
        &mut st,
        2,
        "MessageDisplay",
        delta(0, "Let me check\n", false),
    );
    assert!(kinds(&fx).is_empty());
    assert_eq!(session(&st).message.as_ref().unwrap().text, "Let me check");
    let fx = hook(&mut st, 3, "MessageDisplay", delta(1, "the logs.", true));
    let (kind, data) = &events(&fx)[0];
    assert_eq!(
        (*kind, data["text"].as_str()),
        ("message", Some("Let me check\nthe logs."))
    );
    assert_eq!(session(&st).activity, Activity::Working);

    let fx = hook(
        &mut st,
        4,
        "MessageDisplay",
        json!({"agent_id": "a1", "message_id": "m2", "final": true, "delta": "sub"}),
    );
    assert!(kinds(&fx).is_empty(), "subagent text is not recorded");

    hook(&mut st, 5, "UserPromptSubmit", json!({"prompt": "next"}));
    assert!(session(&st).message.is_none());
}

#[test]
fn long_prompts_are_previews_on_the_session() {
    let mut st = state();
    let long = "x".repeat(PREVIEW_LEN * 3);
    let fx = hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": long}));
    assert!(session(&st).prompt.as_ref().unwrap().text.len() <= PREVIEW_LEN);
    let stored = fx.store.iter().find_map(|m| match m {
        StoreMsg::Event {
            event: Event::Prompt { text, .. },
            ..
        } => Some(text.len()),
        _ => None,
    });
    assert_eq!(stored, Some(PREVIEW_LEN * 3));
}

#[test]
fn resources_publish_and_sample_per_minute() {
    let mut st = state();
    hook(&mut st, 1, "SessionStart", json!({}));
    let poll = |cpu: f64, rss: u64| ProcPoll {
        session: SID.into(),
        cpu_pct: cpu,
        mem_bytes: rss,
        procs: 2,
        top: Vec::new(),
        forked_from: None,
    };
    let mut fx = Effects::default();
    st.resources(vec![poll(10.2, 300 << 20)], 1_000, &mut fx);
    assert!(fx.touched.contains(SID));
    assert!(fx.store.is_empty());
    let r = session(&st).resources.clone().unwrap();
    assert_eq!((r.cpu_pct, r.mem_bytes), (10.0, 300 << 20));

    let mut fx = Effects::default();
    st.resources(vec![poll(30.0, 400 << 20)], 61_000, &mut fx);
    let Some(StoreMsg::ProcSample {
        cpu_pct, mem_bytes, ..
    }) = fx.store.first()
    else {
        panic!("expected a sample")
    };
    assert_eq!((*cpu_pct, *mem_bytes), (20.1, 400 << 20));

    let mut fx = Effects::default();
    st.resources(Vec::new(), 66_000, &mut fx);
    assert!(session(&st).resources.is_none() && fx.touched.contains(SID));
}

#[test]
fn background_sessions_link_to_the_session_that_started_them() {
    let mut st = state();
    hook(
        &mut st,
        1,
        "PreToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "cd /tmp/x && claude --bg --model m \"go\""}}),
    );
    let start = |st: &mut State, id: &str, ts: i64| {
        let mut fx = Effects::default();
        let payload = json!({"session_id": id, "cwd": "/tmp/x", "hook_event_name": "SessionStart", "source": "startup"});
        st.apply(&envelope(Source::Hook, ts, payload), &mut fx);
    };
    start(&mut st, "child", 2_000);
    assert_eq!(st.session("child").unwrap().parent.as_deref(), Some(SID));
    start(&mut st, "later", 3_000);
    assert_eq!(
        st.session("later").unwrap().parent,
        None,
        "a spawn links once"
    );

    let entry = |id: &str, kind: &str| AgentEntry {
        session_id: id.into(),
        kind: Some(kind.into()),
        status: Some("idle".into()),
        pid: Some(std::process::id()),
        ..Default::default()
    };
    let mut fx = Effects::default();
    st.agents(
        &[entry("child", "background"), entry(SID, "interactive")],
        4_000,
        &mut fx,
    );
    assert_eq!(st.session("child").unwrap().kind, Kind::Background);
    assert_eq!(st.session("child").unwrap().parent.as_deref(), Some(SID));
    assert!(starts_background_session("/nix/store/x/bin/claude --bg hi"));
    assert!(!starts_background_session("claude agents --json"));
}

/// A session's first hook, with the session its process inherited.
fn starts(st: &mut State, ts: i64, id: &str, source: &str, by: Option<&str>) -> Effects {
    let mut fx = Effects::default();
    let payload = json!({"session_id": id, "cwd": "/tmp/x", "hook_event_name": "SessionStart", "source": source});
    let mut env = envelope(Source::Hook, ts, payload);
    env.started_by = by.map(str::to_owned);
    st.apply(&env, &mut fx);
    fx
}

fn parent_of(st: &State, id: &str) -> Option<String> {
    st.session(id).unwrap().parent.clone()
}

#[test]
fn a_scripted_session_links_to_the_one_whose_command_started_it() {
    let mut st = state();
    statusline(&mut st, 1, "Mine");
    let fx = starts(&mut st, 2, "child", "startup", Some(SID));
    assert_eq!(parent_of(&st, "child").as_deref(), Some(SID));
    assert!(
        fx.store
            .iter()
            .any(|m| matches!(m, StoreMsg::Session { parent: Some(p), .. } if p.as_str() == SID)),
        "the store keeps it"
    );
    // it inherits the launch of a parent the panel started, and is not launched by that
    let payload = json!({"session_id": "grandchild", "cwd": "/tmp/x", "hook_event_name": "SessionStart", "source": "startup"});
    let mut env = envelope(Source::Hook, 3, payload);
    env.started_by = Some("child".into());
    env.launch = Some("11111111-2222-4333-8444-555555555555".into());
    st.apply(&env, &mut Effects::default());
    assert_eq!(parent_of(&st, "grandchild").as_deref(), Some("child"));
    assert!(st.session("grandchild").unwrap().is_agent());

    // the poll calls it interactive: it is no less Claude's
    let entry = AgentEntry {
        session_id: "child".into(),
        kind: Some("interactive".into()),
        pid: Some(std::process::id()),
        ..Default::default()
    };
    st.agents(&[entry], 4, &mut Effects::default());
    assert_eq!(parent_of(&st, "child").as_deref(), Some(SID));

    // going back up starts no circle, and a session is not its own parent
    starts(&mut st, 5, SID, "resume", Some("grandchild"));
    assert_eq!(parent_of(&st, SID), None);
    starts(&mut st, 6, "alone", "startup", Some("alone"));
    assert_eq!(parent_of(&st, "alone"), None);
}

#[test]
fn a_session_claude_started_is_yours_once_you_go_on_with_it() {
    let mut st = state();
    statusline(&mut st, 1, "Mine");
    starts(&mut st, 2, "child", "startup", Some(SID));
    let mut fx = starts(&mut st, 3, "child", "resume", None);
    assert_eq!(parent_of(&st, "child"), None);
    assert!(
        fx.store
            .iter()
            .any(|m| matches!(m, StoreMsg::Adopted { session } if session == "child"))
    );
    let saved = Restored {
        parent: Some(SID.into()),
        ..Restored::default()
    };
    st.restore("child", saved, &mut fx);
    assert_eq!(parent_of(&st, "child"), None, "the store's word is older");
}

/// The poll's word on a session: how it runs.
fn polled(st: &mut State, ts: i64, id: &str, kind: &str) -> Effects {
    let mut fx = Effects::default();
    let entry = AgentEntry {
        session_id: id.into(),
        kind: Some(kind.into()),
        pid: Some(std::process::id()),
        ..Default::default()
    };
    st.agents(&[entry], ts, &mut fx);
    fx
}

fn adopted(fx: &Effects, id: &str) -> bool {
    fx.store
        .iter()
        .any(|m| matches!(m, StoreMsg::Adopted { session } if session == id))
}

#[test]
fn a_restarted_hub_keeps_who_started_a_session() {
    let mut st = state();
    let mut fx = polled(&mut st, 1, "child", "interactive");
    let saved = Restored {
        parent: Some(SID.into()),
        ..Restored::default()
    };
    st.restore("child", saved, &mut fx);
    let fx = polled(&mut st, 2, "child", "interactive");
    assert_eq!(parent_of(&st, "child").as_deref(), Some(SID));
    assert!(!adopted(&fx, "child"));
}

#[test]
fn a_background_session_gone_on_with_in_a_terminal_is_yours() {
    let mut st = state();
    statusline(&mut st, 1, "Mine");
    starts(&mut st, 2, "child", "startup", Some(SID));
    polled(&mut st, 3, "child", "background");
    // its service may have opened it again: the poll says who did
    starts(&mut st, 4, "child", "resume", None);
    polled(&mut st, 5, "child", "background");
    assert_eq!(parent_of(&st, "child").as_deref(), Some(SID));
    let fx = polled(&mut st, 6, "child", "interactive");
    assert_eq!(parent_of(&st, "child"), None);
    assert!(adopted(&fx, "child"), "the store forgets it too");
}

#[test]
fn a_session_of_yours_stays_yours_when_claude_goes_on_with_it() {
    let mut st = state();
    statusline(&mut st, 1, "Mine");
    starts(&mut st, 2, "yours", "startup", None);
    starts(&mut st, 3, "yours", "resume", Some(SID));
    assert_eq!(parent_of(&st, "yours"), None);
}

#[test]
fn a_link_guessed_by_the_time_goes_everywhere_when_it_was_wrong() {
    let start = json!({"tool_name": "Bash", "tool_input": {"command": "claude --bg go"}});
    let mut st = state();
    hook(&mut st, 1, "PreToolUse", start.clone());
    starts(&mut st, 2, "yours", "startup", None);
    assert_eq!(parent_of(&st, "yours").as_deref(), Some(SID));
    let fx = polled(&mut st, 3, "yours", "interactive");
    assert_eq!(parent_of(&st, "yours"), None);
    assert!(adopted(&fx, "yours"), "the store forgets it too");

    // a child that was told leaves no guess behind for the next session
    hook(&mut st, 4, "PreToolUse", start);
    starts(&mut st, 5, "child", "startup", Some(SID));
    starts(&mut st, 6, "next", "startup", None);
    assert_eq!(parent_of(&st, "next"), None);
}

#[test]
fn a_background_session_links_by_what_its_start_printed() {
    const CHILD: &str = "1e8d8b06-eadb-4100-9109-7d2445c95f49";
    const LATER: &str = "b5c17f8e-0000-4100-9109-7d2445c95f49";
    let printed = |id: &str| {
        json!({"tool_name": "Bash", "tool_input": {"command": "./start.sh"},
            "tool_response": {"stdout": format!("backgrounded · {id} · go\n  claude agents   list sessions")}})
    };
    let mut st = state();
    // the session is there before the command is done, and the other way round
    starts(&mut st, 1, CHILD, "startup", None);
    hook(&mut st, 2, "PostToolUse", printed("1e8d8b06"));
    assert_eq!(parent_of(&st, CHILD).as_deref(), Some(SID));
    hook(&mut st, 3, "PostToolUse", printed("b5c17f8e"));
    starts(&mut st, 4, LATER, "startup", None);
    assert_eq!(parent_of(&st, LATER).as_deref(), Some(SID));
    assert!(backgrounded("backgrounded · not-an-id · x\nbackgrounded").is_empty());
}

#[test]
fn subagents_know_the_one_that_started_them_and_stay_until_your_next_prompt() {
    let call = |by: Option<&str>, name: &str| {
        let mut p = json!({"tool_name": "Agent", "tool_input": {"description": name, "subagent_type": "general-purpose"}});
        if let Some(by) = by {
            p["agent_id"] = json!(by);
        }
        p
    };
    let start = |id: &str| json!({"agent_id": id, "agent_type": "general-purpose"});
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(&mut st, 2, "PreToolUse", call(None, "outer"));
    hook(&mut st, 3, "SubagentStart", start("a1"));
    hook(&mut st, 4, "PreToolUse", call(Some("a1"), "inner"));
    hook(&mut st, 5, "SubagentStart", start("a2"));
    let subs = &session(&st).subagents;
    assert_eq!(subs[0].parent, None);
    assert_eq!(subs[1].parent.as_deref(), Some("a1"));
    assert_eq!(subs[1].description.as_deref(), Some("inner"));

    hook(
        &mut st,
        6,
        "SubagentStop",
        json!({"agent_id": "a2", "agent_type": "general-purpose", "last_assistant_message": "found it"}),
    );
    let sub = &session(&st).subagents[1];
    assert_eq!(
        (sub.ended_at, sub.said.as_deref()),
        (Some(6), Some("found it"))
    );
    // another message sets a finished one to work again
    hook(&mut st, 7, "SubagentStart", start("a2"));
    let sub = &session(&st).subagents[1];
    assert!(sub.runs());
    assert_eq!((sub.started_at, sub.said.as_deref()), (7, None));
    assert_eq!(session(&st).subagents.len(), 2);

    // one under a listed one still works; a stopped one sends no SubagentStop
    let listed = json!([{"id": "a1", "type": "subagent", "status": "running"}]);
    hook(&mut st, 8, "Stop", json!({"background_tasks": listed}));
    assert!(session(&st).subagents.iter().all(Subagent::runs));
    // those of a workflow are not named, only it is
    let workflow = json!([{"id": "w1", "type": "workflow", "status": "running"}]);
    hook(&mut st, 8, "Stop", json!({"background_tasks": workflow}));
    assert!(session(&st).subagents.iter().all(Subagent::runs));
    hook(&mut st, 9, "Stop", json!({"background_tasks": []}));
    assert!(session(&st).subagents.iter().all(|a| a.ended_at == Some(9)));

    // one that uses a tool is at work, whatever a Stop left out
    let read = json!({"tool_name": "Read", "tool_input": {"file_path": "/x"}, "agent_id": "a1"});
    hook(&mut st, 10, "PreToolUse", read);
    assert!(session(&st).subagents[0].runs());
    hook(&mut st, 10, "Stop", json!({"background_tasks": []}));

    let report = "<task-notification>\n<task-id>a1</task-id>\n<status>completed</status>\n<summary>Agent \"outer\" finished</summary>\n</task-notification>";
    hook(&mut st, 10, "UserPromptSubmit", json!({"prompt": report}));
    assert_eq!(session(&st).subagents.len(), 2);
    hook(&mut st, 11, "UserPromptSubmit", json!({"prompt": "next"}));
    assert!(session(&st).subagents.is_empty());
}

#[test]
fn an_agent_call_that_names_its_subagent_puts_a_mixed_up_one_right() {
    let mut st = state();
    let call = |name: &str| json!({"tool_name": "Agent", "tool_input": {"description": name, "subagent_type": "Explore"}});
    hook(&mut st, 1, "PreToolUse", call("first"));
    hook(&mut st, 2, "PreToolUse", call("second"));
    hook(
        &mut st,
        3,
        "SubagentStart",
        json!({"agent_id": "b", "agent_type": "Explore"}),
    );
    let mut done = call("second");
    done["tool_response"] = json!({"agentId": "b"});
    hook(&mut st, 4, "PostToolUse", done);
    assert_eq!(
        session(&st).subagents[0].description.as_deref(),
        Some("second")
    );
}

#[test]
fn renames_show_at_once_and_end_when_claude_adopts_them() {
    let mut st = state();
    statusline(&mut st, 1, "Old title");
    let mut fx = Effects::default();
    assert_eq!(
        st.rename(&SID[..8], "New title", &mut fx),
        Ok(SID.to_owned())
    );
    assert!(fx.touched.contains(SID));
    let s = session(&st);
    assert_eq!((s.title.as_deref(), s.renaming), (Some("New title"), true));

    statusline(&mut st, 2, "Old title");
    hook(
        &mut st,
        3,
        "UserPromptSubmit",
        json!({"prompt": "x", "session_title": "Old title"}),
    );
    assert_eq!(
        session(&st).title.as_deref(),
        Some("New title"),
        "stale titles are ignored"
    );

    let mut env = envelope(
        Source::Hook,
        4,
        json!({"session_id": SID, "hook_event_name": "UserPromptSubmit", "prompt": "y"}),
    );
    env.applied_title = Some("New title".into());
    st.apply(&env, &mut Effects::default());
    assert!(!session(&st).renaming);
    statusline(&mut st, 5, "Renamed in Claude");
    assert_eq!(session(&st).title.as_deref(), Some("Renamed in Claude"));

    let mut fx = Effects::default();
    st.rename(SID, "Again", &mut fx).unwrap();
    statusline(&mut st, 6, "Again");
    assert!(
        !session(&st).renaming,
        "the statusline confirms a lost hand-off"
    );
}

#[test]
fn channel_replies_queue_until_claude_takes_them() {
    let mut st = state();
    let pid = std::process::id();
    let mut fx = Effects::default();
    st.channel(pid, true, &mut fx);
    assert!(fx.touched.is_empty(), "no session runs that pid yet");
    hook(&mut st, 1, "SessionStart", json!({"source": "startup"}));
    assert!(session(&st).channel, "the pid arrives after the channel");

    st.sent_reply(SID, "from the phone", 2, &mut Effects::default());
    assert_eq!(session(&st).outbox.len(), 1);
    hook(&mut st, 3, "UserPromptSubmit", json!({"prompt": "typed"}));
    assert_eq!(session(&st).outbox.len(), 1, "a typed prompt is not it");
    let fx = hook(
        &mut st,
        4,
        "UserPromptSubmit",
        json!({"prompt": "<channel source=\"plugin:ccdash:ccdash\">\nfrom the phone\n</channel>"}),
    );
    let s = session(&st);
    assert!(s.outbox.is_empty());
    assert_eq!(s.prompt.as_ref().unwrap().text, "from the phone");
    let prompt = json!({ "text": "from the phone", "via": "ccdash" });
    assert!(events(&fx).contains(&("prompt", prompt)));

    st.sent_reply(SID, "lost", 5, &mut Effects::default());
    let mut fx = Effects::default();
    st.channel(pid, false, &mut fx);
    assert!(fx.touched.contains(SID));
    let s = session(&st);
    assert!(!s.channel && s.outbox.is_empty());
}

#[test]
fn a_resolved_session_wraps_up_then_closes() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(&mut st, 2, "Stop", json!({}));
    let mut fx = Effects::default();
    st.sent_reply(SID, wrap_up::PROMPT, 3, &mut fx);
    st.mark_resolved(SID, 3, &mut fx);
    assert_eq!(kinds(&fx), ["resolved"]);
    assert_eq!(
        session(&st).resolved,
        Some(Resolved {
            at: 3,
            wrapping_up: false
        })
    );
    let relayed = format!(
        "<channel source=\"plugin:ccdash:ccdash\">\n{}\n</channel>",
        wrap_up::PROMPT
    );
    hook(&mut st, 4, "UserPromptSubmit", json!({ "prompt": relayed }));
    assert!(session(&st).resolved.unwrap().wrapping_up);
    let fx = hook(
        &mut st,
        5,
        "Stop",
        json!({"last_assistant_message": "Recorded."}),
    );
    assert_eq!(fx.close, [SID]);
    assert_eq!(
        session(&st).activity,
        Activity::Idle,
        "nobody's turn while it closes"
    );
    agents(&mut st, 30_000, "interactive", "waiting");
    assert_eq!(
        session(&st).activity,
        Activity::Idle,
        "the poll leaves it be"
    );

    let mut fx = Effects::default();
    st.close_failed(SID, "process 1 is no longer Claude Code", 31_000, &mut fx);
    let s = session(&st);
    assert_eq!((s.activity, s.resolved), (Activity::YourTurn, None));
    assert!(
        s.waiting_for
            .as_deref()
            .unwrap()
            .contains("closing it failed")
    );
}

#[test]
fn a_resolved_mark_ends_with_a_typed_prompt_a_failed_turn_or_keep_open() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    st.mark_resolved(SID, 2, &mut Effects::default());
    let fx = hook(&mut st, 3, "Stop", json!({}));
    assert!(
        fx.close.is_empty(),
        "the turn it was resolved in is not the wrap-up"
    );
    assert_eq!(session(&st).activity, Activity::YourTurn);
    hook(
        &mut st,
        4,
        "UserPromptSubmit",
        json!({"prompt": "one more"}),
    );
    assert_eq!(session(&st).resolved, None, "the owner typed on");

    st.mark_resolved(SID, 5, &mut Effects::default());
    let relayed = format!(
        "<channel source=\"ccdash\">\n{}\n</channel>",
        wrap_up::PROMPT
    );
    hook(&mut st, 6, "UserPromptSubmit", json!({ "prompt": relayed }));
    let fx = hook(&mut st, 7, "StopFailure", json!({"error": "overloaded"}));
    assert!(fx.close.is_empty());
    assert_eq!(session(&st).resolved, None, "a failed wrap-up stays open");

    st.mark_resolved(SID, 8, &mut Effects::default());
    let mut fx = Effects::default();
    assert!(st.keep_open(SID, 9, &mut fx));
    assert_eq!(kinds(&fx), ["resolved"]);
    assert_eq!(session(&st).resolved, None);
    assert!(!st.keep_open(SID, 10, &mut Effects::default()));
    st.close_failed(SID, "x", 11, &mut Effects::default());
    assert_eq!(
        session(&st).waiting_for.as_deref(),
        Some("error: overloaded")
    );
}

#[test]
fn asks_close_with_their_prompt() {
    let mut st = state();
    let ask = |id: &str, at: i64, agent: Option<&str>| Ask {
        id: id.into(),
        agent_id: agent.map(str::to_owned),
        at,
        kind: AskKind::Tool {
            tool: "Bash".into(),
            description: None,
            input: vec![("command".into(), "ls".into())],
            always: None,
        },
    };
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    let bash = json!({"tool_name": "Bash", "tool_input": {"command": "ls"}});
    hook(&mut st, 2, "PermissionRequest", bash.clone());
    assert!(st.add_ask(SID, ask("a", 2, None), &mut Effects::default()));
    assert!(st.add_ask(SID, ask("s", 2, Some("sub")), &mut Effects::default()));
    assert!(st.ask(SID, "a").is_some());

    // A different tool's result leaves the prompt open; this one's closes it.
    hook(
        &mut st,
        3,
        "PostToolUse",
        json!({"tool_name": "Read", "tool_input": {}}),
    );
    assert!(st.ask(SID, "a").is_some());
    hook(&mut st, 4, "PostToolUse", bash.clone());
    assert!(st.ask(SID, "a").is_none());
    assert!(st.ask(SID, "s").is_some(), "the subagent's prompt stays");

    // A prompt that arrives after its own answer is not shown.
    assert!(!st.add_ask(SID, ask("late", 3, None), &mut Effects::default()));
    let mut fx = Effects::default();
    hook(&mut st, 5, "PermissionRequest", bash.clone());
    assert!(st.add_ask(SID, ask("b", 5, None), &mut fx));
    st.answered(SID, "b", &Answer::Allow, "web", 6, &mut fx);
    assert!(st.ask(SID, "b").is_none());
    assert!(kinds(&fx).contains(&"answered"));

    // The session moving on clears whatever is left.
    hook(
        &mut st,
        7,
        "Stop",
        json!({"last_assistant_message": "done"}),
    );
    assert!(session(&st).asks.is_empty());
}

#[test]
fn the_poll_leaves_a_held_prompt_alone() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(
        &mut st,
        2,
        "PermissionRequest",
        json!({"tool_name": "Bash", "tool_input": {"command": "ls"}}),
    );
    let held = Ask {
        id: "a".into(),
        agent_id: None,
        at: 2,
        kind: AskKind::Plan { plan: "p".into() },
    };
    assert!(st.add_ask(SID, held, &mut Effects::default()));
    agents(&mut st, 60_000, "interactive", "idle");
    assert_eq!(session(&st).activity, Activity::Permission);
}

#[test]
fn channel_prompts_unwrap_only_when_all_from_ccdash() {
    assert_eq!(
        channel_text("<channel source=\"ccdash\" k=\"v\">\nhi\n</channel>").as_deref(),
        Some("hi")
    );
    assert_eq!(
        channel_text(
            "<channel source=\"ccdash\">\na\n</channel>\n<channel source=\"ccdash\">\nb\n</channel>"
        )
        .as_deref(),
        Some("a\n\nb")
    );
    assert_eq!(
        channel_text("<channel source=\"webhook\">\nx\n</channel>"),
        None
    );
    assert_eq!(channel_text("plain prompt"), None);
    assert_eq!(
        channel_text("<channel source=\"ccdash\">\nunterminated"),
        None
    );
}

#[test]
fn tool_summaries() {
    let cases = [
        ("Bash", json!({"command": "make\nmake test"}), "make"),
        (
            "Edit",
            json!({"file_path": "/work/repo/src/a.rs"}),
            "src/a.rs",
        ),
        (
            "TaskCreate",
            json!({"subject": "Ship", "description": "long"}),
            "Ship",
        ),
        (
            "TaskUpdate",
            json!({"taskId": "2", "status": "in_progress"}),
            "#2 in progress",
        ),
        (
            "Agent",
            json!({"description": "Find callers"}),
            "Find callers",
        ),
        (
            "AskUserQuestion",
            json!({"questions": [{"question": "Which one?"}]}),
            "Which one?",
        ),
        // MCP and unknown tools: the best short argument
        (
            "mcp__plugin_hm_playwright__browser_click",
            json!({"ref": "e12", "element": "Units tab"}),
            "Units tab",
        ),
        (
            "mcp__plugin_hm_playwright__browser_navigate",
            json!({"url": "http://127.0.0.1:7898/machines"}),
            "http://127.0.0.1:7898/machines",
        ),
        (
            "mcp__plugin_ccdash_ccdash__remember",
            json!({"title": "A fact", "body": "long\nbody", "slug": "a-fact"}),
            "A fact",
        ),
        (
            "mcp__plugin_ccdash_ccdash__worktree_new",
            json!({"project": "app", "task": "fix-login"}),
            "fix-login",
        ),
        (
            "mcp__plugin_hm_playwright__browser_evaluate",
            json!({"function": "() => document.title"}),
            "() => document.title",
        ),
        (
            "mcp__plugin_hm_playwright__browser_run_code_unsafe",
            json!({"code": "const a = 1;\nawait a;"}),
            "",
        ),
        (
            "mcp__plugin_hm_playwright__browser_resize",
            json!({"width": 390, "height": 844}),
            "",
        ),
    ];
    for (name, input, want) in cases {
        assert_eq!(tool_summary(name, &input, "/work/repo"), want, "{name}");
    }
    assert_eq!(
        tool_description(
            "Bash",
            &json!({"command": "cargo test", "description": " Run the tests "})
        )
        .as_deref(),
        Some("Run the tests")
    );
    assert_eq!(
        tool_description("Bash", &json!({"command": "ls", "description": ""})),
        None
    );
    assert_eq!(
        tool_description("Agent", &json!({"description": "Find callers"})),
        None,
        "an Agent's description is its summary already"
    );
}

#[test]
fn a_tool_event_carries_the_description_claude_gave() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(
        &mut st,
        2,
        "PreToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "cargo test\necho ok", "description": "Run the tests"}}),
    );
    assert_eq!(
        session(&st).tool.as_ref().unwrap().description.as_deref(),
        Some("Run the tests")
    );
    let fx = hook(
        &mut st,
        3,
        "PostToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "cargo test\necho ok", "description": "Run the tests"}, "tool_response": {"stdout": "ok"}}),
    );
    let (kind, data) = &events(&fx)[0];
    assert_eq!(*kind, "tool");
    assert_eq!(data["summary"], "cargo test");
    assert_eq!(data["description"], "Run the tests");
    let fx = hook(
        &mut st,
        4,
        "PostToolUse",
        json!({"tool_name": "Read", "tool_input": {"file_path": "/work/repo/a.rs"}}),
    );
    let (_, data) = &events(&fx)[0];
    assert!(data.get("description").is_none());
}

/// An Agent call of the main thread, as its two hooks tell it.
fn agent_call(id: &str, name: &str) -> Value {
    json!({
        "tool_name": "Agent",
        "tool_use_id": id,
        "tool_input": {"description": name, "subagent_type": "Explore", "prompt": format!("Do: {name}")},
    })
}

fn with(mut payload: Value, extra: Value) -> Value {
    let Value::Object(extra) = extra else {
        panic!("{extra}")
    };
    payload.as_object_mut().unwrap().extend(extra);
    payload
}

fn message(id: &str, to: &str, text: &str) -> Value {
    json!({"tool_name": "SendMessage", "tool_use_id": id, "tool_input": {"to": to, "message": text}})
}

#[test]
fn a_subagent_is_kept_with_what_it_was_told() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(&mut st, 2, "PreToolUse", agent_call("t1", "Find callers"));
    let start = json!({"agent_id": "a1", "agent_type": "Explore"});
    let fx = hook(&mut st, 3, "SubagentStart", start.clone());
    assert_eq!(
        events(&fx),
        [(
            "agent_start",
            json!({"agent": "a1", "agent_type": "Explore", "description": "Find callers", "text": "Do: Find callers"})
        )]
    );
    let done = with(
        agent_call("t1", "Find callers"),
        json!({"tool_response": {"agentId": "a1"}}),
    );
    let fx = hook(&mut st, 4, "PostToolUse", done);
    assert_eq!(
        kinds(&fx),
        ["tool"],
        "its call was matched: nothing to put right"
    );

    hook(&mut st, 5, "PreToolUse", message("t2", "a1", "Tests too"));
    let sent = with(
        message("t2", "a1", "Tests too"),
        json!({"tool_response": {"success": true}}),
    );
    let fx = hook(&mut st, 6, "PostToolUse", sent);
    assert_eq!(
        events(&fx)[0],
        ("agent_told", json!({"agent": "a1", "text": "Tests too"})),
        "it still runs: no start says so"
    );

    hook(&mut st, 7, "SubagentStop", start.clone());
    hook(&mut st, 8, "UserPromptSubmit", json!({"prompt": "and now"}));
    assert!(session(&st).subagents.is_empty());
    hook(&mut st, 9, "PreToolUse", message("t3", "a1", "Once more"));
    let fx = hook(&mut st, 10, "SubagentStart", start);
    assert_eq!(
        events(&fx),
        [(
            "agent_start",
            json!({"agent": "a1", "agent_type": "Explore", "description": "Find callers", "text": "Once more"})
        )],
        "woken: its name from before"
    );
    let sub = &session(&st).subagents[0];
    assert_eq!(sub.description.as_deref(), Some("Find callers"));
    let sent = with(
        message("t3", "a1", "Once more"),
        json!({"tool_response": {"success": true}}),
    );
    let fx = hook(&mut st, 11, "PostToolUse", sent);
    assert_eq!(kinds(&fx), ["tool"], "told with its start already");
}

#[test]
fn a_message_that_was_not_sent_or_not_to_a_subagent_is_not_kept() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(&mut st, 2, "PreToolUse", agent_call("t1", "Find callers"));
    let start = json!({"agent_id": "a1", "agent_type": "Explore"});
    hook(&mut st, 3, "SubagentStart", start);
    hook(&mut st, 4, "PreToolUse", message("t2", "a1", "lost"));
    let fx = hook(
        &mut st,
        5,
        "PostToolUseFailure",
        message("t2", "a1", "lost"),
    );
    assert_eq!(kinds(&fx), ["tool"]);
    hook(&mut st, 6, "PreToolUse", message("t3", "main", "hello"));
    let fx = hook(&mut st, 7, "PostToolUse", message("t3", "main", "hello"));
    assert_eq!(kinds(&fx), ["tool"]);
}

#[test]
fn subagents_that_started_in_another_order_get_their_own_task() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(&mut st, 2, "PreToolUse", agent_call("t1", "One"));
    hook(&mut st, 3, "PreToolUse", agent_call("t2", "Two"));
    for (ts, agent) in [(4, "a2"), (5, "a1")] {
        let start = json!({"agent_id": agent, "agent_type": "Explore"});
        hook(&mut st, ts, "SubagentStart", start);
    }
    for (ts, call, name, agent) in [(6, "t1", "One", "a1"), (7, "t2", "Two", "a2")] {
        let done = with(
            agent_call(call, name),
            json!({"tool_response": {"agentId": agent}}),
        );
        let fx = hook(&mut st, ts, "PostToolUse", done);
        assert_eq!(
            events(&fx)[0],
            (
                "agent_told",
                json!({"agent": agent, "description": name, "text": format!("Do: {name}"), "first": true})
            )
        );
    }
    let names: Vec<_> = session(&st)
        .subagents
        .iter()
        .map(|a| (a.id.as_str(), a.description.as_deref().unwrap()))
        .collect();
    assert_eq!(names, [("a2", "Two"), ("a1", "One")]);
}

#[test]
fn a_refused_agent_call_names_no_later_subagent() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(&mut st, 2, "PreToolUse", agent_call("t1", "Refused"));
    hook(
        &mut st,
        3,
        "PostToolUseFailure",
        agent_call("t1", "Refused"),
    );
    hook(&mut st, 4, "PreToolUse", agent_call("t2", "Wanted"));
    let start = json!({"agent_id": "a1", "agent_type": "Explore"});
    hook(&mut st, 5, "SubagentStart", start);
    let sub = &session(&st).subagents[0];
    assert_eq!(sub.description.as_deref(), Some("Wanted"));
}

#[test]
fn a_call_denied_or_refused_in_the_terminal_is_what_no_start_is_about() {
    let start = json!({"agent_id": "a1", "agent_type": "Explore"});
    // told: auto mode denied it; not told: a No in the terminal, the turn is over
    for (event, refused) in [
        ("PermissionDenied", agent_call("t1", "Refused")),
        ("Stop", json!({})),
        ("UserPromptSubmit", json!({"prompt": "not that"})),
    ] {
        let mut st = state();
        hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
        hook(&mut st, 2, "PreToolUse", agent_call("t1", "Refused"));
        hook(&mut st, 3, event, refused);
        hook(&mut st, 4, "PreToolUse", agent_call("t2", "Wanted"));
        hook(&mut st, 5, "SubagentStart", start.clone());
        let sub = &session(&st).subagents[0];
        assert_eq!(sub.description.as_deref(), Some("Wanted"), "{event}");

        hook(&mut st, 6, "SubagentStop", start.clone());
        hook(&mut st, 7, "PreToolUse", message("t3", "a1", "Never sent"));
        if event == "PermissionDenied" {
            hook(&mut st, 8, event, message("t3", "a1", "Never sent"));
        }
        hook(&mut st, 9, "PreToolUse", message("t4", "a1", "Sent"));
        let fx = hook(&mut st, 10, "SubagentStart", start.clone());
        assert_eq!(events(&fx)[0].1["text"], "Sent", "{event}");
    }
}

#[test]
fn a_message_to_a_name_is_kept_with_whom_it_went_to() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(&mut st, 2, "PreToolUse", agent_call("t1", "Scout"));
    let start = json!({"agent_id": "a1", "agent_type": "Explore"});
    hook(&mut st, 3, "SubagentStart", start);
    hook(&mut st, 4, "PreToolUse", message("t2", "scout", "Further"));
    let sent = with(
        message("t2", "scout", "Further"),
        json!({"tool_response": {"success": true, "pin": {"id": "a1", "name": "scout"}}}),
    );
    // as it comes over the wire
    let bytes = crate::wire::encode(envelope(Source::Hook, 5, sent)).unwrap();
    let env: Envelope = serde_json::from_slice(&bytes).unwrap();
    let fx = hook(&mut st, 5, "PostToolUse", env.payload);
    assert_eq!(events(&fx)[0].1["text"], "Further");
}

#[test]
fn a_subagent_at_work_is_listed_again_after_a_hub_restart() {
    let mut st = state();
    let mut fx = polled(&mut st, 100, SID, "interactive");
    let called = |id: &str, ended| CalledAgent {
        id: id.into(),
        agent_type: "Explore".into(),
        description: Some(format!("About {id}")),
        started_at: 40,
        tools: 7,
        ended,
        ..CalledAgent::default()
    };
    let saved = Restored {
        called: vec![
            called("done", true),
            called("a1", false),
            CalledAgent {
                by: Some("a1".into()),
                ..called("b1", false)
            },
        ],
        ..Restored::default()
    };
    st.restore(SID, saved, &mut fx);
    assert!(session(&st).subagents.is_empty(), "none is known to work");

    let of = |id: &str| json!({"agent_id": id, "agent_type": "Explore", "tool_name": "Bash", "tool_input": {"command": "ls"}});
    hook(&mut st, 101, "PreToolUse", of("done"));
    assert!(session(&st).subagents.is_empty(), "its end was seen");
    hook(&mut st, 102, "PreToolUse", message("t1", "a1", "Further"));
    let fx = hook(&mut st, 103, "PostToolUse", message("t1", "a1", "Further"));
    assert_eq!(kinds(&fx), ["agent_told", "tool"]);
    hook(&mut st, 104, "PostToolUse", of("a1"));
    let sub = &session(&st).subagents[0];
    assert_eq!((sub.started_at, sub.tools), (40, 8));
    assert_eq!(sub.description.as_deref(), Some("About a1"));

    let fx = hook(&mut st, 105, "SubagentStop", of("b1"));
    let (_, done) = &events(&fx)[0];
    assert_eq!((&done["by"], &done["ms"]), (&json!("a1"), &json!(65)));
    assert_eq!(session(&st).subagents[1].ended_at, Some(105));
    // your next prompt drops the ones that are done: a late word of one brings it not back
    hook(&mut st, 106, "UserPromptSubmit", json!({"prompt": "on"}));
    hook(&mut st, 107, "PostToolUse", of("b1"));
    assert_eq!(session(&st).subagents.len(), 1);
}

#[test]
fn a_subagents_end_that_is_the_first_word_after_a_restart_has_its_name() {
    let mut st = state();
    let stop = json!({"agent_id": "b1", "agent_type": "Explore", "last_assistant_message": "ok"});
    let mut fx = hook(&mut st, 100, "SubagentStop", stop);
    let saved = Restored {
        called: vec![CalledAgent {
            id: "b1".into(),
            description: Some("Deeper".into()),
            by: Some("a1".into()),
            started_at: 40,
            tools: 7,
            ..CalledAgent::default()
        }],
        ..Restored::default()
    };
    st.restore(SID, saved, &mut fx);
    assert_eq!(
        events(&fx),
        [(
            "subagent",
            json!({"agent": "b1", "agent_type": "Explore", "description": "Deeper", "by": "a1", "ms": 60, "tools": 7, "text": "ok"})
        )]
    );
    assert!(session(&st).subagents.is_empty());
}

#[test]
fn a_bare_subagent_stop_is_no_subagent() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    let fx = hook(&mut st, 2, "SubagentStop", json!({}));
    assert!(kinds(&fx).is_empty(), "{:?}", fx.store);
    let fx = hook(
        &mut st,
        3,
        "SubagentStop",
        json!({"agent_type": "Explore", "last_assistant_message": "found it"}),
    );
    assert_eq!(kinds(&fx), ["subagent"]);
}

#[test]
fn an_interrupt_from_the_panel_ends_the_turn() {
    let mut st = state();
    hook(&mut st, 1, "UserPromptSubmit", json!({"prompt": "go"}));
    hook(
        &mut st,
        2,
        "PreToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "sleep 60"}}),
    );
    let mut fx = Effects::default();
    st.interrupting(SID, 3, &mut fx);
    assert_eq!(session(&st).interrupting, Some(3));
    assert_eq!(session(&st).activity, Activity::Working);
    assert!(fx.touched.contains(SID));

    // the PostToolUse hook at 4 answered with the stop: the collector reports it
    let mut fx = Effects::default();
    st.interrupted(SID, 4, &mut fx);
    let s = session(&st);
    assert_eq!(s.activity, Activity::YourTurn);
    assert_eq!(s.interrupting, None);
    assert!(s.tool.is_none());
    assert_eq!(s.turn.as_ref().unwrap().ended_at, Some(4));
    assert_eq!(kinds(&fx), ["interrupted", "activity"]);

    // the hook's own envelopes land after the report: the stopped call
    // is recorded, nothing flips back to working
    hook(
        &mut st,
        4,
        "PreToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "sleep 60"}}),
    );
    assert_eq!(session(&st).activity, Activity::YourTurn);
    assert!(session(&st).tool.is_none());
    let fx = hook(
        &mut st,
        4,
        "PostToolUse",
        json!({"tool_name": "Bash", "tool_input": {"command": "sleep 60"}}),
    );
    assert_eq!(kinds(&fx), ["tool"]);
    assert_eq!(session(&st).activity, Activity::YourTurn);

    // the next turn works as ever
    hook(&mut st, 10, "UserPromptSubmit", json!({"prompt": "again"}));
    hook(
        &mut st,
        11,
        "PreToolUse",
        json!({"tool_name": "Read", "tool_input": {"file_path": "/work/repo/a.rs"}}),
    );
    assert_eq!(session(&st).activity, Activity::Working);
    assert!(session(&st).tool.is_some());

    // a turn that ends by itself takes the mark with it
    let mut fx = Effects::default();
    st.interrupting(SID, 12, &mut fx);
    hook(
        &mut st,
        13,
        "Stop",
        json!({"last_assistant_message": "done anyway"}),
    );
    assert_eq!(session(&st).interrupting, None);
    assert_eq!(session(&st).activity, Activity::YourTurn);
    // and a new prompt too
    hook(&mut st, 14, "UserPromptSubmit", json!({"prompt": "more"}));
    let mut fx = Effects::default();
    st.interrupting(SID, 15, &mut fx);
    hook(
        &mut st,
        16,
        "UserPromptSubmit",
        json!({"prompt": "even more"}),
    );
    assert_eq!(session(&st).interrupting, None);
}

#[test]
fn claude_title_detection() {
    assert_eq!(claude_title("✳ Fix it"), Some("Fix it"));
    assert_eq!(claude_title("◐ Fix it"), Some("Fix it"));
    assert_eq!(claude_title("~/P/repo"), None);
    assert_eq!(claude_title("Čtení"), None);
}

#[test]
fn what_a_session_runs_on_is_stored_when_it_changes() {
    let rows = |fx: &Effects| -> Vec<(Option<String>, Option<String>)> {
        fx.store
            .iter()
            .filter_map(|m| match m {
                StoreMsg::Session { model, effort, .. } => Some((model.clone(), effort.clone())),
                _ => None,
            })
            .collect()
    };
    let on = |model: &str, effort: &str| (Some(model.to_owned()), Some(effort.to_owned()));
    let mut st = state();
    let fx = hook(
        &mut st,
        1,
        "SessionStart",
        json!({"source": "startup", "model": "claude-opus-5-5", "effort": {"level": "high"}}),
    );
    assert_eq!(rows(&fx).last(), Some(&on("claude-opus-5-5", "high")));
    let fx = hook(
        &mut st,
        2,
        "UserPromptSubmit",
        json!({"prompt": "go", "effort": {"level": "high"}}),
    );
    assert!(rows(&fx).is_empty(), "nothing changed");
    let fx = hook(
        &mut st,
        3,
        "PreToolUse",
        json!({"tool_name": "Read", "effort": {"level": "max"}}),
    );
    assert_eq!(rows(&fx), [on("claude-opus-5-5", "max")], "`/effort max`");
    let fx = statusline(&mut st, 4, "T");
    assert_eq!(
        rows(&fx).last(),
        Some(&on("Haiku 5.5", "max")),
        "the statusline's name for the model"
    );

    // a hub restart: as stored, until a hook says otherwise
    let mut st = state();
    hook(&mut st, 20, "PostToolUse", json!({"tool_name": "Read"}));
    assert_eq!(session(&st).model, None);
    st.restore(
        SID,
        Restored {
            ran_on: RanOn {
                model: Some("Haiku 5.5".into()),
                model_id: None,
                effort: Some("max".into()),
            },
            ..Restored::default()
        },
        &mut Effects::default(),
    );
    let s = session(&st);
    assert_eq!(
        (s.model.as_deref(), s.effort.as_deref()),
        (Some("Haiku 5.5"), Some("max"))
    );
}

/// What the store kept of a session handed over at 5 000: its last own
/// event then, and the waiting state it was left in.
fn kept(waiting: Option<Activity>) -> Restored {
    Restored {
        started_at: Some(1_000),
        hooked: true,
        last_event_at: Some(5_000),
        waiting: waiting.map(|activity| (activity, 5_000)),
        ..Restored::default()
    }
}

/// A reducer after a hub restart: the store has the session's job open.
fn restarted() -> State {
    state().with_open_jobs(HashSet::from([SID.to_owned()]))
}

fn activity_events(fx: &Effects) -> usize {
    kinds(fx).iter().filter(|k| **k == "activity").count()
}

#[test]
fn a_session_a_poll_finds_after_a_restart_keeps_its_own_times() {
    const RESTART: i64 = 90_000_000;
    let times = |st: &State| {
        let s = session(st);
        (s.activity, s.activity_since, s.last_event_at)
    };
    // a job found done is parked straight away: from its hand-over, with nothing to store
    for stored in [Activity::Parked, Activity::YourTurn] {
        let mut st = restarted();
        let mut fx = Effects::default();
        st.agents(&[job("done", None)], RESTART, &mut fx);
        assert_eq!(times(&st), (Activity::Parked, RESTART, RESTART));
        assert_eq!(activity_events(&fx), 1);
        st.restore(SID, kept(Some(stored)), &mut fx);
        assert_eq!(times(&st), (stored, 5_000, 5_000));
        assert_eq!(activity_events(&fx), 0, "nothing changed: nothing stored");
        // the parking the hub was down for is written as it would have been
        let mut fx = Effects::default();
        st.tick(RESTART + 1_000, &mut fx);
        assert_eq!(times(&st), (Activity::Parked, 5_000, 5_000));
        assert_eq!(
            activity_events(&fx),
            usize::from(stored == Activity::YourTurn)
        );
    }
    // a terminal's session, waiting or with nothing said of it
    for status in ["waiting", "idle"] {
        let mut st = state();
        let mut fx = agents(&mut st, RESTART, "interactive", status);
        assert_eq!(times(&st).1, RESTART, "the poll alone: since it came back");
        st.restore(SID, kept(Some(Activity::Parked)), &mut fx);
        assert_eq!(times(&st), (Activity::Parked, 5_000, 5_000), "{status}");
        assert_eq!(activity_events(&fx), 0, "{status}");
    }
    // what the poll finds otherwise stands, from when it found it
    let mut st = state();
    let mut fx = agents(&mut st, RESTART, "interactive", "busy");
    st.restore(SID, kept(Some(Activity::Parked)), &mut fx);
    assert_eq!(times(&st), (Activity::Working, RESTART, 5_000));
    assert_eq!(activity_events(&fx), 1);
    // the store last had it working: the poll is the first to see it wait
    let mut st = restarted();
    let mut fx = Effects::default();
    st.agents(&[job("done", None)], RESTART, &mut fx);
    st.restore(SID, kept(None), &mut fx);
    assert_eq!(times(&st), (Activity::Parked, RESTART, 5_000));
    assert_eq!(activity_events(&fx), 1);
    // a session the store never had: when it was found is all that is known
    let mut st = state();
    let mut fx = Effects::default();
    st.agents(&[job("blocked", None)], RESTART, &mut fx);
    st.restore(SID, Restored::default(), &mut fx);
    assert_eq!(times(&st), (Activity::Parked, RESTART, RESTART));
    assert_eq!(activity_events(&fx), 1);
}

#[test]
fn a_hook_after_a_restart_is_the_session_s_own_word() {
    const RESTART: i64 = 90_000_000;
    // a turn that ends now is handed over now
    let mut st = state();
    let mut fx = hook(&mut st, RESTART, "Stop", json!({}));
    st.restore(SID, kept(Some(Activity::Parked)), &mut fx);
    let s = session(&st);
    assert_eq!(
        (s.activity, s.activity_since, s.last_event_at),
        (Activity::YourTurn, RESTART, RESTART)
    );
    assert_eq!(activity_events(&fx), 1);
    // a hook that says nothing of the turn leaves it waiting as it was
    let mut st = state();
    let mut fx = hook(
        &mut st,
        RESTART,
        "SessionStart",
        json!({"source": "resume"}),
    );
    st.restore(SID, kept(Some(Activity::Parked)), &mut fx);
    let s = session(&st);
    assert_eq!(
        (s.activity, s.activity_since, s.last_event_at),
        (Activity::Parked, 5_000, RESTART)
    );
}

#[test]
fn a_finished_job_asleep_for_a_week_is_let_go_across_a_restart_too() {
    let handed_over = 5_000;
    let found = handed_over + ASLEEP_KEEP_MS + 1_000;
    let mut st = restarted();
    let mut fx = Effects::default();
    st.agents(&[job("done", None)], found, &mut fx);
    st.restore(SID, kept(Some(Activity::Parked)), &mut fx);
    assert!(session(&st).asleep);
    st.tick(found + 1_000, &mut fx);
    assert_eq!(session(&st).activity, Activity::Gone);
}

#[test]
fn a_copy_is_linked_to_the_session_it_continues() {
    let mut st = state();
    hook(
        &mut st,
        100,
        "SessionStart",
        // the hook's own shape for the effort
        json!({"source": "resume", "model": "claude-fable-5-2", "effort": {"level": "xhigh"}}),
    );
    let ran_on = RanOn {
        model: Some("Opus 5.5".into()),
        model_id: Some("claude-opus-5-5".into()),
        effort: Some("high".into()),
    };
    let mut fx = Effects::default();
    assert!(st.continues(SID, "old", &ran_on, &mut fx));
    assert_eq!(session(&st).continues.as_deref(), Some("old"));
    let seam = fx.store.iter().find_map(|m| match m {
        StoreMsg::Event {
            ts,
            event: event @ Event::Continues { .. },
            ..
        } => Some((*ts, event.clone())),
        _ => None,
    });
    assert_eq!(
        seam,
        Some((
            100,
            Event::Continues {
                session: "old".into(),
                from_model: Some("Opus 5.5".into()),
                from_effort: Some("high".into()),
                model: Some("claude-fable-5-2".into()),
                effort: Some("xhigh".into()),
            }
        )),
        "at the copy's start, with what each side ran on"
    );
    assert!(
        fx.store
            .iter()
            .any(|m| matches!(m, StoreMsg::Session { continues: Some(from), .. } if from == "old"))
    );
    assert!(fx.touched.contains(SID));

    // one link per copy, and never to itself or for a stranger
    let mut fx = Effects::default();
    assert!(!st.continues(SID, "other", &ran_on, &mut fx));
    assert!(!st.continues("nobody", "old", &ran_on, &mut fx));
    assert!(fx.store.is_empty() && fx.touched.is_empty());
    assert_eq!(session(&st).continues.as_deref(), Some("old"));

    assert!(st.continued_as(SID, "copy", &mut fx));
    assert_eq!(session(&st).continued_as.as_deref(), Some("copy"));
    assert!(fx.touched.contains(SID));
    assert!(!st.continued_as("nobody", "copy", &mut fx));
}

#[test]
fn live_sessions_follow_the_workspaces() {
    use crate::workspace::{Held, Kept, Reach};

    let workspaces = Workspaces::default();
    let mut st = State::new("testhost".into(), Vec::new(), workspaces.clone());
    hook(&mut st, 1, "SessionStart", json!({"source": "startup"}));
    let at = |st: &State| {
        let s = st.session(SID).unwrap();
        (s.workspace.clone(), s.project.clone())
    };
    assert_eq!(at(&st), (None, None), "outside every workspace");

    // another machine's directory of that path is nothing of this one's
    let work = |host: &str| Kept::active("work", "/work", vec![Held::on(host, "/work")]);
    workspaces.set(&[work("other")]);
    let mut fx = Effects::default();
    st.workspaces_changed(&mut fx);
    assert_eq!(at(&st), (None, None));

    // made around it: the session joins
    workspaces.set(&[work("testhost")]);
    st.workspaces_changed(&mut fx);
    assert_eq!(at(&st), (Some("work".into()), Some("repo".into())));
    assert!(fx.touched.contains(SID));

    // the directory is not the workspace's any more, or it is archived: a session stays
    // where it was placed, so a private project's stays hidden
    st.set_project(SID, Some("other".into()), &mut fx);
    let archived = Kept {
        reach: Reach::Archived,
        ..work("testhost")
    };
    for kept in [Kept::active("work", "/work", Vec::new()), archived] {
        let mut fx = Effects::default();
        workspaces.set(&[kept]);
        st.workspaces_changed(&mut fx);
        assert_eq!(at(&st), (Some("work".into()), Some("other".into())));
        assert!(fx.touched.is_empty());
    }

    // deleted: in none
    workspaces.set(&[]);
    st.workspaces_changed(&mut fx);
    assert_eq!(at(&st).0, None);
}
