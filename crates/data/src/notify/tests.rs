use serde_json::json;

use super::*;

#[test]
fn the_waits_can_change_while_notes_are_published() {
    let delays = Delays::new(3, 15, 120);
    let held = delays.clone();
    let waits = |d: &Delays| {
        [
            d.of(Audience::Desk, false),
            d.of(Audience::Away, false),
            d.of(Audience::Desk, true),
            d.of(Audience::Away, true),
        ]
    };
    assert_eq!(waits(&held), [3, 15, 120, 120]);
    delays.set(0, 5, 30);
    assert_eq!(waits(&held), [0, 5, 30, 30]);
}

/// A finished turn's note opened at `opened_at`.
fn waiting(seq: &str, opened_at: i64, focused: bool) -> Note {
    Note {
        seq: seq.into(),
        opened_at,
        focused,
        place: None,
        private: false,
        content: Content {
            title: "repo: your turn".into(),
            body: "Done.".into(),
            session: SID.into(),
            url: format!("http://x/sessions/{SID}"),
            secret: None,
            buttons: Vec::new(),
            more: false,
            urgent: false,
            category: Category::Turn,
        },
    }
}

#[test]
fn a_device_at_the_desk_is_told_first_and_the_others_after_their_wait() {
    let delays = Delays::new(3, 15, 120);
    let mut stages = Stages::default();
    let notes = [waiting("turn-a", 10_000, false)];
    // nothing before the desk's wait has passed
    let due = stages.step(&notes, &delays, 12_999);
    assert!(due.ended.is_empty() && due.publish.is_empty());
    assert_eq!(due.next, Some(13_000));
    let due = stages.step(&notes, &delays, 13_000);
    assert_eq!(due.publish, [(&notes[0], Audience::Desk)]);
    assert_eq!(due.next, Some(25_000));
    // once for each: the desk is not told again while the others wait
    let due = stages.step(&notes, &delays, 24_999);
    assert!(due.publish.is_empty());
    assert_eq!(due.next, Some(25_000));
    let due = stages.step(&notes, &delays, 25_000);
    assert_eq!(due.publish, [(&notes[0], Audience::Away)]);
    assert_eq!(due.next, None);
    assert_eq!(stages.step(&notes, &delays, 99_000), Due::default());
    // it ends: taken down, once
    let due = stages.step(&[], &delays, 99_500);
    assert_eq!(due.ended, ["turn-a"]);
    assert!(due.publish.is_empty() && due.next.is_none());
    assert_eq!(stages.step(&[], &delays, 99_600), Due::default());
}

#[test]
fn a_note_answered_between_the_two_waits_goes_to_the_others_no_more() {
    let delays = Delays::new(3, 15, 120);
    let mut stages = Stages::default();
    let notes = [
        waiting("ask-a", 10_000, false),
        waiting("ask-b", 12_000, false),
    ];
    let due = stages.step(&notes, &delays, 13_500);
    assert_eq!(due.publish, [(&notes[0], Audience::Desk)]);
    assert_eq!(due.next, Some(15_000), "the second one's desk wait");
    // the first is answered at the desk, the second before anybody was told
    let due = stages.step(&[], &delays, 14_000);
    assert_eq!(due.ended, ["ask-a"], "taken down where it went");
    assert!(due.publish.is_empty() && due.next.is_none());
    // the others' wait passes: nothing is left to send or to take down
    assert_eq!(stages.step(&[], &delays, 25_000), Due::default());
    assert_eq!(stages.step(&[], &delays, 27_000), Due::default());
}

#[test]
fn while_the_window_has_focus_every_device_waits_the_longer_time() {
    let delays = Delays::new(3, 15, 120);
    let mut stages = Stages::default();
    let focused = [waiting("ask-a", 10_000, true)];
    let due = stages.step(&focused, &delays, 26_000);
    assert!(
        due.publish.is_empty(),
        "past both waits of a window without focus"
    );
    assert_eq!(due.next, Some(130_000));
    let due = stages.step(&focused, &delays, 130_000);
    assert_eq!(
        due.publish,
        [(&focused[0], Audience::Desk), (&focused[0], Audience::Away)]
    );
    assert_eq!(due.next, None);

    // the focus moves away after 5 s: the desk at once, the others at their own time
    let mut stages = Stages::default();
    let due = stages.step(&focused, &delays, 15_000);
    assert!(due.publish.is_empty());
    let left = [waiting("ask-a", 10_000, false)];
    let due = stages.step(&left, &delays, 15_000);
    assert_eq!(due.publish, [(&left[0], Audience::Desk)]);
    assert_eq!(due.next, Some(25_000));
    // and comes back: the others wait the longer time, the desk is not told twice
    let due = stages.step(&focused, &delays, 25_000);
    assert!(due.publish.is_empty() && due.ended.is_empty());
    assert_eq!(due.next, Some(130_000));
    let due = stages.step(&focused, &delays, 130_000);
    assert_eq!(due.publish, [(&focused[0], Audience::Away)]);
}

#[test]
fn each_audience_has_its_own_wait_measured_anew_when_it_changes() {
    // a desk that waits longer than the others: the others first
    let delays = Delays::new(30, 15, 120);
    let mut stages = Stages::default();
    let notes = [waiting("turn-a", 10_000, false)];
    let due = stages.step(&notes, &delays, 25_000);
    assert_eq!(due.publish, [(&notes[0], Audience::Away)]);
    assert_eq!(due.next, Some(40_000));
    // the desk's wait is set to nothing while the note waits for it
    delays.set(0, 15, 120);
    let due = stages.step(&notes, &delays, 25_001);
    assert_eq!(due.publish, [(&notes[0], Audience::Desk)]);
    assert_eq!(due.next, None);
    // no wait at all: both in the step the note appears in
    let delays = Delays::new(0, 0, 0);
    let mut stages = Stages::default();
    let due = stages.step(&notes, &delays, 10_000);
    assert_eq!(due.publish.len(), 2);
    // a wait beyond what a clock holds is never due and overflows nothing
    let delays = Delays::new(u64::MAX, u64::MAX, 0);
    let due = Stages::default().step(&notes, &delays, i64::MAX - 1);
    assert!(due.publish.is_empty());
    assert_eq!(due.next, Some(i64::MAX));
}
use crate::{
    model::{Choice, Question},
    state::Effects,
    wire::{Envelope, Source},
    workspace::Workspaces,
};

const SID: &str = "11111111-2222-3333-4444-555555555555";

fn state_with_prompt(ts: i64) -> State {
    let mut st = State::new("h".into(), Vec::new(), Workspaces::default());
    let mut fx = Effects::default();
    for (event, extra) in [
        ("UserPromptSubmit", json!({"prompt": "go"})),
        (
            "PermissionRequest",
            json!({"tool_name": "Bash", "tool_input": {"command": "ls"}}),
        ),
    ] {
        let mut payload = json!({"session_id": SID, "cwd": "/w/repo", "hook_event_name": event});
        payload
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let env = Envelope {
            v: 1,
            source: Source::Hook,
            ts,
            pid: None,
            remote_id: None,
            applied_title: None,
            launch: None,
            project: None,
            started_by: None,
            branch: None,
            private: false,
            payload,
        };
        st.apply(&env, &mut fx);
    }
    st
}

fn tool_ask(at: i64) -> Ask {
    Ask {
        id: "a1".into(),
        agent_id: None,
        at,
        kind: AskKind::Tool {
            tool: "Bash".into(),
            description: Some("List files".into()),
            input: vec![("command".into(), "ls".into())],
            always: Some("Bash(ls *)".into()),
        },
    }
}

const WEB: &str = "http://10.0.0.2:7837/";

fn composer() -> Composer {
    Composer::new(WEB.into(), 1_000)
}

/// A composer under the given settings, each set everywhere.
fn preferring(values: &[(&str, serde_json::Value)], started_at: i64) -> Composer {
    let values: Vec<_> = values
        .iter()
        .map(|(key, value)| (*key, Scope::everywhere(), value.clone()))
        .collect();
    let mut composer = Composer::new("http://x".into(), started_at);
    composer.prefer(Arc::new(Effective::of(&values)));
    composer
}

fn payload_category(c: &Content) -> String {
    serde_json::to_value(c).unwrap()["category"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn prompts_get_buttons_with_their_key() {
    let mut st = state_with_prompt(2_000);
    assert!(st.add_ask(SID, tool_ask(2_000), &mut Effects::default()));
    let keys = HashMap::from([("a1", "k3y")]);
    let notes = composer().notes(&st, &keys, 3_000);
    let [note] = notes.as_slice() else {
        panic!("{notes:?}")
    };
    assert_eq!((note.seq.as_str(), note.opened_at), ("ask-a1", 2_000));
    let c = &note.content;
    assert_eq!(c.title, "repo: allow Bash?");
    assert_eq!(c.body, "List files\nls");
    assert_eq!(c.url, format!("http://10.0.0.2:7837/sessions/{SID}"));
    assert_eq!(
        (c.session.as_str(), c.secret.as_deref()),
        (SID, Some("k3y"))
    );
    assert_eq!(note.place, None, "a session in no workspace");
    assert!(c.urgent && !c.more);
    assert_eq!(c.category, Category::Permission);
    assert_eq!(payload_category(c), "permission");
    let actions: Vec<&str> = c.buttons.iter().map(|b| b.action.as_str()).collect();
    assert_eq!(actions, ["allow", "deny", "always"]);

    // The push payload carries them for the service worker to lay out, and never
    // the ask's own secret: the sink puts each device's link there.
    let payload = serde_json::to_value(c).unwrap();
    assert_eq!(payload.get("key"), None);
    assert_eq!(payload.get("secret"), None);
    assert!(!payload.to_string().contains("k3y"));
    assert_eq!(
        payload["buttons"][1],
        json!({"label": "Deny", "action": "deny"})
    );

    // Without a secret there is nothing to press.
    let notes = composer().notes(&st, &HashMap::new(), 3_000);
    assert!(notes[0].content.buttons.is_empty() && notes[0].content.secret.is_none());

    // Nothing from before the daemon started; nothing for turned-off kinds.
    let late = Composer::new("http://x".into(), 5_000);
    assert!(late.notes(&st, &keys, 6_000).is_empty());
    let quiet = preferring(&[("notify.permissions", json!(false))], 0);
    assert!(quiet.notes(&st, &keys, 3_000).is_empty());

    // Turned off in the panel while the hub runs, and on again.
    let mut live = composer();
    let off = [("notify.permissions", Scope::everywhere(), json!(false))];
    live.prefer(Arc::new(Effective::of(&off)));
    assert!(live.notes(&st, &keys, 3_000).is_empty());
    live.prefer(Arc::default());
    assert_eq!(live.notes(&st, &keys, 3_000).len(), 1);
}

#[test]
fn a_device_gets_the_buttons_its_token_may_press() {
    use crate::permissions::Preset;

    let mut st = state_with_prompt(2_000);
    assert!(st.add_ask(SID, tool_ask(2_000), &mut Effects::default()));
    let notes = composer().notes(&st, &HashMap::from([("a1", "k3y")]), 3_000);
    let full = &notes[0].content;
    let actions =
        |c: &Content| -> Vec<String> { c.buttons.iter().map(|b| b.action.clone()).collect() };
    // an owner's device: as composed
    assert_eq!(&full.granted(&Grant::OWNER), full);
    // one that answers nothing: the notice without a button and without the secret
    for grant in [
        Grant::Preset(Preset::ReadOnly),
        Grant::of([Permission::SessionsRead, Permission::PushManage]),
        Grant::of([Permission::SessionsReply, Permission::SessionsStop]),
    ] {
        let seen = full.granted(&grant);
        assert!(
            actions(&seen).is_empty() && seen.secret.is_none(),
            "{grant:?}"
        );
        assert_eq!(
            (&seen.title, &seen.body, &seen.url),
            (&full.title, &full.body, &full.url)
        );
    }
    let answers = Grant::of([Permission::SessionsAnswer]);
    assert_eq!(
        actions(&full.granted(&answers)),
        ["allow", "deny", "always"]
    );
    assert_eq!(full.granted(&answers).secret.as_deref(), Some("k3y"));
    // "Answer" (open the panel for the rest) only where the device may answer there
    let mut more = full.clone();
    more.more = true;
    assert!(more.granted(&answers).more);
    assert!(!more.granted(&Grant::Preset(Preset::ReadOnly)).more);

    for action in ["allow", "deny", "always", "o0", "o12"] {
        assert_eq!(
            button_codes(action),
            Some(&[Permission::SessionsAnswer][..]),
            "{action}"
        );
    }
    // a project a session asks for: the device answers prompts and manages projects
    for action in [PROJECT_ALLOW, PROJECT_DENY] {
        assert_eq!(
            button_codes(action),
            Some(&[Permission::SessionsAnswer, Permission::ProjectsManage][..]),
            "{action}"
        );
    }
    for action in ["", "o", "ox", "o-1", "open", "stop", "reply", "Allow"] {
        assert_eq!(button_codes(action), None, "{action}");
    }
    assert_eq!(Category::Permission.reads(), Permission::SessionsRead);
    assert_eq!(Category::Turn.reads(), Permission::SessionsRead);
    assert_eq!(Category::WsHeld.reads(), Permission::WorkspaceRead);
}

#[test]
fn questions_fit_their_options_into_three_buttons() {
    let session = |options: usize, multi: bool| {
        let mut s = state_with_prompt(2_000);
        let ask = Ask {
            id: "q".into(),
            agent_id: None,
            at: 2_000,
            kind: AskKind::Question {
                questions: vec![Question {
                    question: "Which?".into(),
                    header: "Pick".into(),
                    options: (0..options)
                        .map(|i| Choice {
                            label: format!("opt{i}"),
                            description: String::new(),
                        })
                        .collect(),
                    multi_select: multi,
                }],
            },
        };
        assert!(s.add_ask(SID, ask, &mut Effects::default()));
        s
    };
    let labels = |options, multi| -> (Vec<String>, bool) {
        let st = session(options, multi);
        let notes = composer().notes(&st, &HashMap::from([("q", "k")]), 3_000);
        let c = &notes[0].content;
        (c.buttons.iter().map(|b| b.label.clone()).collect(), c.more)
    };
    assert_eq!(
        labels(3, false),
        (vec!["opt0".into(), "opt1".into(), "opt2".into()], false)
    );
    assert_eq!(labels(4, false), (vec!["opt0".into(), "opt1".into()], true));
    assert_eq!(labels(2, true), (Vec::new(), true));
}

#[test]
fn finished_turns_notify_with_the_reply() {
    let mut st = state_with_prompt(2_000);
    let mut fx = Effects::default();
    let env = Envelope {
        v: 1,
        source: Source::Hook,
        ts: 4_000,
        pid: None,
        remote_id: None,
        applied_title: None,
        launch: None,
        project: None,
        started_by: None,
        branch: None,
        private: false,
        payload: json!({"session_id": SID, "hook_event_name": "Stop",
            "last_assistant_message": "All done."}),
    };
    st.apply(&env, &mut fx);
    let notes = composer().notes(&st, &HashMap::new(), 5_000);
    assert_eq!(notes[0].seq, format!("turn-{SID}-4000"));
    assert_eq!(notes[0].content.body, "All done.");
    assert_eq!(notes[0].content.category, Category::Turn);
    assert_eq!(Category::parse("ws_held"), Some(Category::WsHeld));
    assert!(
        Category::ALL
            .iter()
            .all(|c| Category::parse(c.name()) == Some(*c))
    );
    assert!(!notes[0].content.urgent && notes[0].content.buttons.is_empty());

    let elsewhere = preferring(&[("notify.workspaces", json!(["work"]))], 0);
    assert!(elsewhere.notes(&st, &HashMap::new(), 5_000).is_empty());
    let no_turns = preferring(&[("notify.turns", json!(false))], 0);
    assert!(no_turns.notes(&st, &HashMap::new(), 5_000).is_empty());
}

#[test]
fn a_workspace_and_a_project_notify_as_they_set_it() {
    // a session in the project `repo` of the workspace `w`, waiting on a permission
    let mut st = State::new(
        "h".into(),
        Vec::new(),
        Workspaces::new(&["/w".into()], "/home"),
    );
    let mut fx = Effects::default();
    for event in ["UserPromptSubmit", "PermissionRequest"] {
        let env = Envelope {
            v: 1,
            source: Source::Hook,
            ts: 2_000,
            pid: None,
            remote_id: None,
            applied_title: None,
            launch: None,
            project: None,
            started_by: None,
            branch: None,
            private: false,
            payload: json!({"session_id": SID, "cwd": "/w/repo", "hook_event_name": event,
                "prompt": "go", "tool_name": "Bash", "tool_input": {"command": "ls"}}),
        };
        st.apply(&env, &mut fx);
    }
    assert!(st.add_ask(SID, tool_ask(2_000), &mut Effects::default()));
    let session = st.session(SID).unwrap();
    assert_eq!(
        (session.workspace.as_deref(), session.project.as_deref()),
        (Some("w"), Some("repo"))
    );
    // a note says where what it is about stands: a device held to other workspaces is not sent it
    let placed = Composer::new("http://x".into(), 0).notes(&st, &HashMap::new(), 3_000);
    assert_eq!(placed[0].place, Some(("w".into(), Some("repo".into()))));
    let notes = |values: &[(&str, Scope, serde_json::Value)]| {
        let mut composer = Composer::new("http://x".into(), 0);
        composer.prefer(Arc::new(Effective::of(values)));
        composer.notes(&st, &HashMap::new(), 3_000).len()
    };
    let key = "notify.permissions";
    assert_eq!(notes(&[]), 1, "the default");
    // off everywhere, on for the workspace, off again for the project
    assert_eq!(notes(&[(key, Scope::everywhere(), json!(false))]), 0);
    let workspace = [
        (key, Scope::everywhere(), json!(false)),
        (key, Scope::workspace("w"), json!(true)),
    ];
    assert_eq!(notes(&workspace), 1);
    let project = [
        (key, Scope::workspace("w"), json!(true)),
        (key, Scope::project("w", "repo"), json!(false)),
    ];
    assert_eq!(notes(&project), 0);
    // another project's setting is nothing to this session
    assert_eq!(
        notes(&[(key, Scope::project("w", "other"), json!(false))]),
        1
    );
}

#[test]
fn background_sessions_notify_unless_claude_started_them() {
    let mut st = state_with_prompt(2_000);
    let mut fx = Effects::default();
    let poll = |st: &mut State, fx: &mut Effects| {
        st.agents(
            &[crate::state::AgentEntry {
                session_id: SID.into(),
                kind: Some("background".into()),
                ..Default::default()
            }],
            3_000,
            fx,
        );
    };
    poll(&mut st, &mut fx);
    let stop = Envelope {
        v: 1,
        source: Source::Hook,
        ts: 4_000,
        pid: None,
        remote_id: None,
        applied_title: None,
        launch: None,
        project: None,
        started_by: None,
        branch: None,
        private: false,
        payload: json!({"session_id": SID, "hook_event_name": "Stop",
            "last_assistant_message": "Done."}),
    };
    st.apply(&stop, &mut fx);
    // the owner's, started in a terminal
    let notes = composer().notes(&st, &HashMap::new(), 5_000);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].content.title.ends_with(": your turn"));
    assert!(st.set_launched(SID, None, &mut fx));
    let notes = composer().notes(&st, &HashMap::new(), 5_000);
    assert_eq!(notes.len(), 1);
    assert!(notes[0].content.title.starts_with("Finished: "));
    assert_eq!(notes[0].content.body, "Done.");
    // an agent answers to the session that started it
    let mut agent = state_with_prompt(2_000);
    let mut fx = Effects::default();
    let parent = Envelope {
        ts: 2_100,
        private: false,
        payload: json!({"session_id": "other", "hook_event_name": "PreToolUse",
            "tool_name": "Bash", "tool_input": {"command": "claude --bg go"}}),
        ..stop.clone()
    };
    agent.apply(&parent, &mut fx);
    let start = Envelope {
        ts: 2_200,
        private: false,
        payload: json!({"session_id": "child", "hook_event_name": "SessionStart",
            "source": "startup"}),
        ..stop.clone()
    };
    agent.apply(&start, &mut fx);
    let done = Envelope {
        private: false,
        payload: json!({"session_id": "child", "hook_event_name": "Stop",
            "last_assistant_message": "Done."}),
        ..stop
    };
    agent.apply(&done, &mut fx);
    agent.agents(
        &[crate::state::AgentEntry {
            session_id: "child".into(),
            kind: Some("background".into()),
            pid: Some(1),
            ..Default::default()
        }],
        4_500,
        &mut fx,
    );
    assert!(agent.session("child").is_some_and(Session::is_agent));
    assert!(
        composer()
            .notes(&agent, &HashMap::new(), 5_000)
            .iter()
            .all(|n| n.content.session != "child")
    );
}
