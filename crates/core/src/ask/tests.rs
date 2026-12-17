use super::*;

fn bash_payload() -> Value {
    json!({
        "tool_name": "Bash",
        "tool_input": {"command": "git push origin main", "description": "Push the branch"},
        "permission_suggestions": [
            {
                "type": "addRules",
                "rules": [{"toolName": "Bash", "ruleContent": "git push *"}],
                "behavior": "allow",
                "destination": "localSettings"
            },
            {"type": "addDirectories", "directories": ["/w"], "destination": "session"},
            {"type": "setMode", "mode": "acceptEdits", "destination": "session"}
        ]
    })
}

#[test]
fn tool_asks_offer_the_suggested_rules() {
    let (kind, input, updates) = parse(&bash_payload());
    assert_eq!(
        kind,
        AskKind::Tool {
            tool: "Bash".into(),
            description: Some("Push the branch".into()),
            input: vec![("command".into(), "git push origin main".into())],
            always: Some("Bash(git push *)".into()),
        }
    );
    assert_eq!(updates.len(), 2, "rules and directories, not the mode");
    assert_eq!(
        decision(&kind, &input, &updates, &Answer::Always).unwrap(),
        json!({"behavior": "allow", "updatedPermissions": updates})
    );
    assert_eq!(
        decision(&kind, &input, &updates, &Answer::Allow).unwrap(),
        json!({"behavior": "allow"})
    );
}

#[test]
fn edits_fall_back_to_accepting_edits() {
    let payload = json!({
        "tool_name": "Edit",
        "tool_input": {"file_path": "/w/a.rs"},
        "permission_suggestions": [{"type": "setMode", "mode": "acceptEdits", "destination": "session"}]
    });
    let (kind, input, updates) = parse(&payload);
    assert!(
        matches!(&kind, AskKind::Tool { always: Some(a), .. } if a == "all edits this session")
    );
    assert!(decision(&kind, &input, &updates, &Answer::Always).is_ok());

    let bare = json!({"tool_name": "WebFetch", "tool_input": {"url": "https://x"}});
    let (kind, input, updates) = parse(&bare);
    assert!(decision(&kind, &input, &updates, &Answer::Always).is_err());
}

#[test]
fn denials_stop_claude_unless_they_carry_feedback() {
    let (kind, input, updates) = parse(&bash_payload());
    let plain = decision(&kind, &input, &updates, &Answer::Deny { message: None }).unwrap();
    assert_eq!(plain["interrupt"], true);
    let told = Answer::Deny {
        message: Some(" push to a branch instead ".into()),
    };
    let d = decision(&kind, &input, &updates, &told).unwrap();
    assert!(d.get("interrupt").is_none());
    assert!(
        d["message"]
            .as_str()
            .unwrap()
            .ends_with("the user said:\npush to a branch instead")
    );
}

#[test]
fn questions_need_every_answer() {
    let payload = json!({
        "tool_name": "AskUserQuestion",
        "tool_input": {"questions": [
            {
                "question": "Which colors?",
                "header": "Colors",
                "multiSelect": true,
                "options": [{"label": "Red", "description": "r"}, {"label": "Blue", "description": "b"}]
            },
            {
                "question": "Which shape?",
                "header": "Shape",
                "options": [{"label": "Circle", "description": "c"}]
            }
        ]}
    });
    let (kind, input, updates) = parse(&payload);
    let AskKind::Question { questions } = &kind else {
        panic!("{kind:?}")
    };
    assert!(questions[0].multi_select && !questions[1].multi_select);
    let answers = |pairs: &[(&str, &str)]| Answer::Choose {
        answers: pairs
            .iter()
            .map(|(q, a)| ((*q).to_owned(), (*a).to_owned()))
            .collect(),
    };
    assert!(
        decision(
            &kind,
            &input,
            &updates,
            &answers(&[("Which colors?", "Red")])
        )
        .is_err()
    );
    assert!(decision(&kind, &input, &updates, &Answer::Allow).is_err());
    let full = answers(&[
        ("Which colors?", "Red, Blue"),
        ("Which shape?", "a hexagon"),
    ]);
    let d = decision(&kind, &input, &updates, &full).unwrap();
    assert_eq!(d["behavior"], "allow");
    assert_eq!(d["updatedInput"]["answers"]["Which shape?"], "a hexagon");
    assert_eq!(d["updatedInput"]["questions"], input["questions"]);
    // Buttons only answer a lone question.
    assert_eq!(Answer::from_button(&kind, "o0"), None);
}

#[test]
fn buttons_pick_options_and_plans_need_their_input() {
    let one = AskKind::Question {
        questions: vec![Question {
            question: "Which color?".into(),
            header: "Color".into(),
            options: vec![
                Choice {
                    label: "Red".into(),
                    description: String::new(),
                },
                Choice {
                    label: "Blue".into(),
                    description: String::new(),
                },
            ],
            multi_select: false,
        }],
    };
    assert_eq!(
        Answer::from_button(&one, "o1"),
        Some(Answer::Choose {
            answers: BTreeMap::from([("Which color?".into(), "Blue".into())])
        })
    );
    assert_eq!(Answer::from_button(&one, "o2"), None);
    assert_eq!(Answer::from_button(&one, "nope"), None);

    let (plan, input, updates) =
        parse(&json!({"tool_name": "ExitPlanMode", "tool_input": {"plan": "1. do it"}}));
    assert_eq!(
        plan,
        AskKind::Plan {
            plan: "1. do it".into()
        }
    );
    assert_eq!(
        decision(&plan, &input, &updates, &Answer::Allow).unwrap(),
        json!({"behavior": "allow", "updatedInput": {"plan": "1. do it"}})
    );
}
