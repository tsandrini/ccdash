use super::*;

fn who() -> Who {
    Who {
        session: Some("s".into()),
        pid: Some(1),
        cwd: Some("/w".into()),
    }
}

#[test]
fn definitions_cover_every_tool_with_schemas() {
    let defs = definitions();
    let names: Vec<&str> = defs.iter().map(|d| d["name"].as_str().unwrap()).collect();
    assert_eq!(names, NAMES);
    for d in &defs {
        assert_eq!(d["inputSchema"]["type"], "object", "{}", d["name"]);
        assert!(d["description"].as_str().unwrap().len() > 40);
    }
}

#[test]
fn arguments_become_calls() {
    let made = call(
        "remember",
        &json!({"title": " T ", "body": "b", "priority": "ignored"}),
        who(),
    )
    .unwrap();
    assert!(
        matches!(made, Call::Note { op: NoteOp::Remember { ref title, .. }, .. } if title == "T")
    );
    assert!(is_write(&made));
    assert!(
        call("remember", &json!({"title": "T"}), who()).is_err(),
        "body required"
    );
    let recall = call(
        "recall",
        &json!({"query": "x", "kinds": ["issue"], "limit": 3}),
        who(),
    )
    .unwrap();
    assert!(!is_write(&recall));
    assert!(
        matches!(recall, Call::Recall { query: Query { kinds, limit: Some(3), .. }, .. } if kinds == [NoteKind::Issue])
    );
    assert!(call("recall", &json!({}), who()).is_err());
    assert!(call("recall", &json!({"kinds": ["nope"]}), who()).is_err());
    assert!(
        call(
            "issue_add",
            &json!({"title": "x", "priority": "urgent"}),
            who()
        )
        .is_err()
    );
    let doc = call(
        "doc_write",
        &json!({"slug": "p", "body": "b", "base_version": 2}),
        who(),
    )
    .unwrap();
    assert!(matches!(
        doc,
        Call::Note {
            op: NoteOp::DocWrite {
                base_version: Some(2),
                ..
            },
            ..
        }
    ));
    assert!(matches!(
        call(
            "tell_session",
            &json!({"session": "abc", "text": "hi"}),
            who()
        )
        .unwrap(),
        Call::Tell { .. }
    ));
    let claim = call(
        "claim",
        &json!({"what": "the hub", "paths": [" src/hub ", "web/app.js"], "until": 30, "issue": "hub--x", "project": " ccdash "}),
        who(),
    )
    .unwrap();
    assert!(is_write(&claim));
    assert!(matches!(
        claim,
        Call::Claim { ref paths, until: Some(30), issue: Some(ref i), project: Some(ref p), .. }
            if paths == &["src/hub", "web/app.js"] && i == "hub--x" && p == "ccdash"
    ));
    assert!(call("claim", &json!({"paths": ["x"]}), who()).is_err());
    assert!(call("claim", &json!({"what": "x", "paths": [1]}), who()).is_err());
    assert!(matches!(
        call("release", &json!({}), who()).unwrap(),
        Call::Release { .. }
    ));
    assert!(call("nope", &json!({}), who()).is_err());
}

#[test]
fn hooks_map_to_injections() {
    assert_eq!(
        injection_of(&json!({"hook_event_name": "SessionStart", "source": "startup"})),
        Some(Injection::SessionStart)
    );
    assert_eq!(
        injection_of(
            &json!({"hook_event_name": "PreToolUse", "tool_name": "Write", "tool_input": {"file_path": "/a"}})
        ),
        Some(Injection::Edit { path: "/a".into() })
    );
    assert_eq!(
        injection_of(
            &json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "ls"}})
        ),
        None
    );
    assert_eq!(injection_of(&json!({"hook_event_name": "Stop"})), None);
}

#[test]
fn replies_read_well() {
    let w = Written {
        slug: "a".into(),
        kind: NoteKind::Issue,
        title: "A".into(),
        status: Status::Archived,
        version: 3,
        created: false,
        changed: true,
        kept: false,
    };
    assert_eq!(
        text_of(&Reply::Written(w), ""),
        "updated: issue `a` (version 3, closed)"
    );
    assert!(text_of(&Reply::Hits(vec![]), "").starts_with("no matching"));
    let hit = |missing: &[&str]| {
        let hit = json!({
            "workspace": "w", "slug": "auto-mode", "kind": "memory", "project": "shop", "title": "Auto mode",
            "status": "active", "version": 1, "updated_at": 0, "recalls": 0, "priority": "normal",
            "excerpt": "", "snippet": "it [blocked] a write", "missing": missing,
        });
        text_of(&Reply::Hits(vec![serde_json::from_value(hit).unwrap()]), "")
    };
    let line = |text: String| text.lines().nth(1).unwrap().to_owned();
    assert_eq!(
        line(hit(&["remote", "classifier"])),
        "- **Auto mode** `auto-mode` memory (shop), 1970-01-01; lacks remote, classifier: it [blocked] a write"
    );
    assert_eq!(
        line(hit(&[])),
        "- **Auto mode** `auto-mode` memory (shop), 1970-01-01: it [blocked] a write"
    );
    assert_eq!(text_of(&Reply::Context(None), ""), "nothing to add");
    let claim = crate::model::Claim {
        what: "docs".into(),
        paths: vec!["/w/repo/docs".into()],
        issue: None,
        since: 0,
        until: None,
    };
    assert_eq!(
        text_of(&Reply::Claimed(Some(claim)), "/w"),
        "claimed: \"docs\" (repo/docs); other sessions of the project see it with their prompts"
    );
}
