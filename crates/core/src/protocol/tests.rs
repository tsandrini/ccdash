use super::*;
use serde_json::json;

#[test]
fn messages_round_trip_through_json() {
    let hello = ToHub::Hello {
        v: VERSION,
        host: "navi".into(),
        terminals: vec!["ghostty".into()],
        features: HostFeatures {
            edit: true,
            ..HostFeatures::default()
        },
        place: Place {
            home: Some("/home/me".into()),
            root: None,
        },
        unknown_keys: Vec::new(),
    };
    let text = serde_json::to_string(&hello).unwrap();
    assert!(text.starts_with(r#"{"type":"hello""#), "{text}");
    assert!(matches!(
        serde_json::from_str(&text).unwrap(),
        ToHub::Hello { v: VERSION, .. }
    ));
    let skills = ToHub::Skills {
        skills: vec![Skill {
            command: "ccdash:wrap-up".into(),
            description: "wrap a session up".into(),
            scope: crate::model::SkillScope::Plugin,
            workspace: None,
        }],
    };
    let text = serde_json::to_string(&skills).unwrap();
    assert!(text.contains(r#""scope":"plugin""#), "{text}");
    assert!(matches!(
        serde_json::from_str(&text).unwrap(),
        ToHub::Skills { ref skills } if skills.len() == 1
    ));
    // NOTE: a model is its name; what else is said of it may be missing
    let bare = r#"{"type":"models","models":[{"value":"opus","label":"Opus"}]}"#;
    assert!(matches!(
        serde_json::from_str(bare).unwrap(),
        ToHub::Models { ref models } if models[0].efforts.is_empty()
    ));
    let call = ToHub::Call {
        id: 3,
        call: Call::Answer {
            session: "s".into(),
            ask: "a".into(),
            answer: Answer::Deny {
                message: Some("no".into()),
            },
        },
    };
    let back: ToHub = serde_json::from_str(&serde_json::to_string(&call).unwrap()).unwrap();
    assert!(matches!(
        back,
        ToHub::Call {
            id: 3,
            call: Call::Answer { .. }
        }
    ));
    assert!(!hello.durable());
    assert!(
        ToHub::Telemetry {
            records: vec![TelemetryRecord {
                ts: 1,
                session: "s".into(),
                name: "api_request".into(),
                data: json!({}),
            }],
        }
        .durable()
    );
    let windows = ToHub::Niri {
        event: NiriEvent::Windows(vec![Window {
            id: 1,
            app_id: "ghostty".into(),
            title: "✳ x".into(),
            focused: true,
        }]),
    };
    let back: ToHub = serde_json::from_str(&serde_json::to_string(&windows).unwrap()).unwrap();
    assert!(matches!(back, ToHub::Niri { event: NiriEvent::Windows(w) } if w.len() == 1));
    let result = ToCollector::Result {
        id: 3,
        result: Err("gone".into()),
    };
    assert_eq!(
        serde_json::to_value(&result).unwrap(),
        json!({"type": "result", "id": 3, "result": {"Err": "gone"}})
    );
    let sent = ToCollector::Result {
        id: 4,
        result: Ok(Reply::Sent),
    };
    assert_eq!(
        serde_json::to_value(&sent).unwrap(),
        json!({"type": "result", "id": 4, "result": {"Ok": {"reply": "sent"}}})
    );
    let queued = ToHub::Queued {
        call: Call::Note {
            who: Who {
                session: None,
                pid: Some(7),
                cwd: Some("/w".into()),
            },
            op: NoteOp::Verify { slug: "a".into() },
        },
        at: 9,
    };
    assert!(queued.durable());
    let text = serde_json::to_string(&queued).unwrap();
    assert!(
        text.contains(r#""call":"note""#) && text.contains(r#""op":"verify""#),
        "{text}"
    );
    let back: ToHub = serde_json::from_str(&text).unwrap();
    assert!(matches!(back, ToHub::Queued { at: 9, .. }));
    let claim = ToHub::Queued {
        call: Call::Claim {
            who: Who {
                session: Some("s".into()),
                pid: None,
                cwd: None,
            },
            what: "w".into(),
            paths: vec!["src".into()],
            until: None,
            issue: Some("i".into()),
            project: None,
        },
        at: 1,
    };
    assert!(claim.durable());
    let back: ToHub = serde_json::from_str(&serde_json::to_string(&claim).unwrap()).unwrap();
    assert!(
        matches!(back, ToHub::Queued { call: Call::Claim { ref paths, .. }, .. } if paths == &["src"])
    );
    let launched: ToHub =
        serde_json::from_str(r#"{"type":"launched","launch":"l","session":"9c4719e5"}"#).unwrap();
    assert!(
        matches!(launched, ToHub::Launched { ref session, error: None, .. } if session.as_deref() == Some("9c4719e5"))
    );
    assert!(!launched.durable());
    let launch = ToCollector::Launch {
        launch: "l".into(),
        cwd: "/w/p".into(),
        prompt: "hi".into(),
        model: None,
        permission_mode: Some("plan".into()),
        effort: None,
        resume: None,
        private: false,
        name: None,
        was: Was::default(),
    };
    let text = serde_json::to_string(&launch).unwrap();
    assert!(text.starts_with(r#"{"type":"launch""#), "{text}");
    let stop: ToCollector =
        serde_json::from_str(r#"{"type":"stop","session":"s","pid":7,"kind":"background"}"#)
            .unwrap();
    assert!(matches!(
        stop,
        ToCollector::Stop {
            pid: Some(7),
            kind: Kind::Background,
            ..
        }
    ));
    let interrupt: ToCollector =
        serde_json::from_str(r#"{"type":"interrupt","session":"s","at":5}"#).unwrap();
    assert!(matches!(interrupt, ToCollector::Interrupt { at: 5, .. }));
    let interrupted = ToHub::Interrupted {
        session: "s".into(),
        at: 6,
    };
    assert!(interrupted.durable(), "a turn's end is history");
    assert_eq!(
        serde_json::to_string(&interrupted).unwrap(),
        r#"{"type":"interrupted","session":"s","at":6}"#
    );
    let dirs = ToHub::Dirs {
        dirs: BTreeMap::from([("w".to_owned(), vec!["ccdash".to_owned()])]),
    };
    let text = serde_json::to_string(&dirs).unwrap();
    assert_eq!(text, r#"{"type":"dirs","dirs":{"w":["ccdash"]}}"#);
    assert!(!dirs.durable());
    let sync = ToHub::Sync {
        status: SyncStatus::default(),
    };
    assert!(!sync.durable());
    assert!(
        serde_json::to_string(&sync)
            .unwrap()
            .starts_with(r#"{"type":"sync""#)
    );
    let changed: ToCollector = serde_json::from_str(r#"{"type":"sync_changed","seq":3}"#).unwrap();
    assert!(matches!(changed, ToCollector::SyncChanged { seq: 3 }));
    let setup: ToCollector = serde_json::from_str(
        r#"{"type":"workspace_setup","setup":{"version":3,"config":{"include":["a/*"]},"units":{"a/b":"git"}}}"#,
    )
    .unwrap();
    assert!(
        matches!(setup, ToCollector::WorkspaceSetup { ref setup } if setup.version == 3 && setup.config.depth == 2)
    );
    assert!(
        matches!(setup, ToCollector::WorkspaceSetup { ref setup } if setup.removed.is_empty()),
        "a setup without removed worktrees still reads"
    );
    let removed: ToCollector = serde_json::from_str(
        r#"{"type":"workspace_setup","setup":{"version":4,"config":{},"units":{},"removed":{"a/b/.claude/worktrees/fix":{"by":"navi","at":5,"holders":{"flat":null,"krup":"it holds 1 changed file(s)"}}}}}"#,
    )
    .unwrap();
    let ToCollector::WorkspaceSetup { setup } = removed else {
        panic!("not a setup");
    };
    let gone = &setup.removed["a/b/.claude/worktrees/fix"];
    assert_eq!((gone.by.as_str(), gone.at), ("navi", 5));
    assert_eq!(gone.holders["flat"], None);
    assert!(gone.holders["krup"].is_some());
    assert_eq!(
        serde_json::to_string(&[
            crate::workspace::UnitState::Removed,
            crate::workspace::UnitState::Kept
        ])
        .unwrap(),
        r#"["removed","kept"]"#
    );
    let changed: ToCollector = serde_json::from_str(
        r#"{"type":"workspace_changed","unit":"a/b","host":"navi","version":7}"#,
    )
    .unwrap();
    assert!(matches!(
        changed,
        ToCollector::WorkspaceChanged { version: 7, .. }
    ));
    let held: ToCollector =
        serde_json::from_str(r#"{"type":"workspace_held","unit":"a/b","action":"drop"}"#).unwrap();
    assert!(matches!(
        held,
        ToCollector::WorkspaceHeld {
            action: HeldAction::Drop,
            commit: None,
            ..
        }
    ));
    let ws = ToHub::Workspace {
        status: WorkspaceStatus::default(),
        units: Vec::new(),
        full: true,
    };
    assert!(!ws.durable());
    assert!(
        serde_json::to_string(&ws)
            .unwrap()
            .starts_with(r#"{"type":"workspace""#)
    );
    let injected: ToHub = serde_json::from_str(r#"{"type":"injected","session":"s"}"#).unwrap();
    assert!(matches!(injected, ToHub::Injected { ref session } if session == "s"));
    assert!(!injected.durable());
    for reply in [
        Reply::Hits(Vec::new()),
        Reply::Context(None),
        Reply::Context(Some("x".into())),
        Reply::Claimed(None),
        Reply::Claimed(Some(Claim {
            what: "w".into(),
            paths: vec!["/a".into()],
            issue: None,
            since: 1,
            until: Some(2),
        })),
        Reply::Imported {
            added: 1,
            updated: 0,
            unchanged: 2,
            kept: 1,
        },
        Reply::Guard(None),
        Reply::Guard(Some("open on navi".into())),
    ] {
        let text = serde_json::to_string(&reply).unwrap();
        let back: Reply = serde_json::from_str(&text).unwrap();
        assert_eq!(back, reply, "{text}");
    }
}

#[test]
fn a_collector_is_sent_only_the_prompts_it_can_read() {
    let project = |request| AskKind::Project {
        workspace: "w".into(),
        name: "cv".into(),
        request,
        why: None,
        removed_at: None,
        notes: 0,
    };
    let plan = AskKind::Plan { plan: "p".into() };
    for (protocol, kind, reads) in [
        (HUB_ASKS - 1, plan.clone(), true),
        (HUB_ASKS - 1, project(ProjectAsk::Add), false),
        (HUB_ASKS, project(ProjectAsk::Add), true),
        (HUB_ASKS, project(ProjectAsk::Restore), true),
        (CREATE_ASKS - 1, project(ProjectAsk::Create), false),
        (CREATE_ASKS, project(ProjectAsk::Create), true),
        (VERSION, project(ProjectAsk::Create), true),
    ] {
        assert_eq!(reads_ask(protocol, &kind), reads, "{protocol} {kind:?}");
    }
    // NOTE: the name an older collector fails on, which is why it is kept from it
    assert_eq!(
        serde_json::to_value(ProjectAsk::Create).unwrap(),
        json!("create")
    );
    assert_eq!(ProjectAsk::parse("create"), Some(ProjectAsk::Create));
}
