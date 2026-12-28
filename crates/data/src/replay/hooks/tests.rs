use super::*;

const SID: &str = "11111111-2222-3333-4444-555555555555";

fn at(second: i64) -> String {
    format!("2026-07-01T10:{:02}:{:02}.000Z", second / 60, second % 60)
}

fn base() -> i64 {
    parse_rfc3339(&at(0)).unwrap()
}

/// A line of `kind` written at `second`, with `more` over the usual fields.
fn line(second: i64, kind: &str, more: Value) -> Value {
    let mut line = json!({
        "type": kind,
        "uuid": format!("{kind}-{second}-{}", more["n"]),
        "timestamp": at(second),
        "cwd": "/work/repo",
        "gitBranch": "main",
        "isSidechain": false,
    });
    let Value::Object(more) = more else { panic!() };
    line.as_object_mut().unwrap().extend(more);
    line
}

fn user(second: i64, text: &str) -> Value {
    line(
        second,
        "user",
        json!({ "message": { "role": "user", "content": text } }),
    )
}

fn result(second: i64, id: &str, more: Value) -> Value {
    let block = json!({ "type": "tool_result", "tool_use_id": id, "content": "said" });
    let mut line = line(second, "user", json!({ "message": { "content": [block] } }));
    let Value::Object(more) = more else { panic!() };
    line.as_object_mut().unwrap().extend(more);
    line
}

fn claude(second: i64, id: &str, stop: Option<&str>, block: Value) -> Value {
    line(
        second,
        "assistant",
        json!({ "n": block["type"], "message": {
            "id": id, "model": "claude-opus-5-5", "stop_reason": stop, "content": [block],
            "usage": { "input_tokens": 1, "output_tokens": second },
        } }),
    )
}

fn text(text: &str) -> Value {
    json!({ "type": "text", "text": text })
}

fn call(id: &str, name: &str, input: Value) -> Value {
    json!({ "type": "tool_use", "id": id, "name": name, "input": input })
}

fn read_as(lines: &[Value], agent: Option<(&str, &str)>) -> Vec<Told> {
    read_until(lines, agent, i64::MAX)
}

fn read_until(lines: &[Value], agent: Option<(&str, &str)>, until: i64) -> Vec<Told> {
    let skip = HashSet::new();
    let mut reader = Reader::new(Read {
        session: SID,
        agent,
        skip: &skip,
        until,
        title: Some("A title"),
        spent_before: None,
    });
    for line in lines {
        reader.line(line);
    }
    reader.end()
}

/// Each thing told as (second, event, the word that matters).
fn outline(told: &[Told]) -> Vec<(i64, String, String)> {
    told.iter()
        .map(|t| {
            let second = (t.at - base()) / 1000;
            let (event, word) = match &t.what {
                What::Interrupted => ("interrupted".to_owned(), String::new()),
                What::Tokens(used) => ("tokens".to_owned(), used["output"].to_string()),
                What::Cost(cost) => ("cost".to_owned(), cost.usd.to_string()),
                What::Said(env) => {
                    let p = &env.payload;
                    let event = p["hook_event_name"].as_str().unwrap_or("status");
                    let keys = [
                        "prompt",
                        "delta",
                        "last_assistant_message",
                        "tool_name",
                        "compact_summary",
                        "error",
                        "session_name",
                    ];
                    let word = keys.iter().find_map(|k| p[*k].as_str());
                    (event.to_owned(), word.unwrap_or_default().to_owned())
                }
            };
            (second, event, word)
        })
        .collect()
}

fn as_str(rows: &[(i64, String, String)]) -> Vec<(i64, &str, &str)> {
    rows.iter()
        .map(|(s, e, w)| (*s, e.as_str(), w.as_str()))
        .collect()
}

#[test]
fn a_transcript_is_read_as_the_hooks_that_ran() {
    let told = read_as(
        &[
            user(1, "Fix it"),
            claude(2, "m1", None, text("I look.")),
            claude(
                3,
                "m1",
                Some("tool_use"),
                call("t1", "Bash", json!({ "command": "ls" })),
            ),
            result(
                7,
                "t1",
                json!({ "toolUseResult": { "stdout": "a", "stderr": "" } }),
            ),
            // the last message has a line for each part, all with its end
            claude(
                8,
                "m2",
                Some("end_turn"),
                json!({ "type": "thinking", "thinking": "" }),
            ),
            claude(9, "m2", Some("end_turn"), text("Done.")),
            line(9, "system", json!({ "subtype": "turn_duration" })),
        ],
        None,
    );
    assert_eq!(
        as_str(&outline(&told)),
        [
            (1, "SessionStart", ""),
            (1, "status", "A title"),
            (1, "UserPromptSubmit", "Fix it"),
            (2, "status", "A title"),
            (2, "MessageDisplay", "I look."),
            (3, "PreToolUse", "Bash"),
            (7, "PostToolUse", "Bash"),
            (9, "MessageDisplay", "Done."),
            (9, "Stop", "Done."),
            (3, "tokens", "3"),
            (9, "tokens", "9"),
        ]
    );
    let What::Said(done) = &told[6].what else {
        panic!()
    };
    assert_eq!(done.payload["duration_ms"], 4000);
    assert_eq!(done.payload["tool_response"]["stdout"], "a");
    assert_eq!(done.payload["session_id"], SID);
    let What::Said(status) = &told[3].what else {
        panic!()
    };
    assert_eq!(status.payload["model"]["display_name"], "Opus 5.5");
    assert_eq!(status.branch.as_deref(), Some("main"));
}

#[test]
fn only_what_was_told_to_claude_is_a_prompt() {
    let meta = |second, kind: &str, said: &str| {
        let mut line = user(second, said);
        line["isMeta"] = true.into();
        line["origin"] = json!({ "kind": kind });
        line
    };
    let command = |second, name: &str| {
        user(
            second,
            &format!("<command-name>{name}</command-name><command-args>now</command-args>"),
        )
    };
    let queued = json!({ "attachment": { "type": "queued_command", "prompt": "And this" } });
    let told = read_as(
        &[
            // Claude Code ran it by itself, and told no hook
            command(1, "/model"),
            user(
                2,
                "<local-command-stdout>Set to Opus</local-command-stdout>",
            ),
            // a skill: Claude got it, with the skill's text as a line of Claude Code's own
            command(3, "/deploy"),
            meta(4, "", "Base directory for this skill"),
            line(5, "attachment", queued),
            meta(
                6,
                "channel",
                "<channel source=\"ccdash\">From the phone</channel>",
            ),
            meta(
                7,
                "peer",
                "Another session sent:\n<agent-message from=\"a1\">Hi</agent-message>",
            ),
            user(8, "[Request interrupted by user]"),
            user(9, "<system-reminder>No</system-reminder>"),
        ],
        None,
    );
    let rows = outline(&told);
    let rows: Vec<_> = as_str(&rows).into_iter().skip(2).collect();
    assert_eq!(
        rows,
        [
            (3, "UserPromptSubmit", "/deploy now"),
            (5, "UserPromptSubmit", "And this"),
            (
                6,
                "UserPromptSubmit",
                "<channel source=\"ccdash\">From the phone</channel>"
            ),
            (
                7,
                "UserPromptSubmit",
                "<agent-message from=\"a1\">Hi</agent-message>"
            ),
            (8, "interrupted", ""),
        ]
    );
}

#[test]
fn a_call_that_failed_or_was_refused_and_a_turn_that_broke_say_so() {
    let mut failed = result(3, "t1", json!({ "toolUseResult": "Error: no" }));
    failed["message"]["content"][0]["is_error"] = true.into();
    let mut summary = user(8, "What was before");
    summary["isCompactSummary"] = true.into();
    let boundary =
        json!({ "subtype": "compact_boundary", "compactMetadata": { "trigger": "manual" } });
    let told = read_as(
        &[
            user(1, "Go"),
            claude(2, "m1", Some("tool_use"), call("t1", "Read", json!({}))),
            failed,
            claude(4, "m2", Some("tool_use"), call("t2", "Bash", json!({}))),
            result(5, "t2", json!({ "toolDenialKind": "user-rejected" })),
            line(
                6,
                "assistant",
                json!({ "isApiErrorMessage": true, "message": {
                "model": "<synthetic>", "content": [text("API Error: overloaded")] } }),
            ),
            line(7, "system", boundary),
            summary,
        ],
        None,
    );
    let rows = outline(&told);
    let rows: Vec<_> = as_str(&rows)
        .into_iter()
        .filter(|r| r.0 > 2 && r.1 != "tokens")
        .collect();
    assert_eq!(
        rows,
        [
            (3, "PostToolUseFailure", "Read"),
            (4, "PreToolUse", "Bash"),
            (5, "PermissionDenied", "Bash"),
            (6, "StopFailure", "API Error: overloaded"),
            (8, "PostCompact", "What was before"),
        ]
    );
    let said = |second: i64, key: &str| {
        told.iter()
            .find_map(|t| match &t.what {
                What::Said(env) if t.at == base() + second * 1000 => env.payload[key].as_str(),
                _ => None,
            })
            .map(str::to_owned)
    };
    assert_eq!(said(3, "error").as_deref(), Some("said"));
    assert_eq!(said(5, "reason").as_deref(), Some("user-rejected"));
    assert_eq!(said(8, "trigger").as_deref(), Some("manual"));
}

#[test]
fn a_subagent_comes_back_with_a_text_or_its_report_and_may_be_told_again() {
    let report = json!({ "message": "Found it" });
    let told = read_as(
        &[
            user(1, "Look for it"),
            claude(2, "m1", Some("tool_use"), call("t1", "Grep", json!({}))),
            result(3, "t1", json!({})),
            claude(4, "m2", Some("end_turn"), text("It is there.")),
            user(20, "And the other one?"),
            claude(21, "m3", None, call("t2", HAND_BACK, report)),
            result(22, "t2", json!({})),
        ],
        Some(("a1", "Explore")),
    );
    let rows = outline(&told);
    let rows: Vec<_> = as_str(&rows)
        .into_iter()
        .filter(|r| r.1 != "tokens")
        .collect();
    assert_eq!(
        rows,
        [
            (1, "SubagentStart", ""),
            (2, "PreToolUse", "Grep"),
            (3, "PostToolUse", "Grep"),
            (4, "SubagentStop", "It is there."),
            (20, "SubagentStart", ""),
            (21, "PreToolUse", HAND_BACK),
            (22, "PostToolUse", HAND_BACK),
            (22, "SubagentStop", "Found it"),
        ]
    );
    let What::Said(env) = &told[1].what else {
        panic!()
    };
    assert_eq!(
        (&env.payload["agent_id"], &env.payload["agent_type"]),
        (&json!("a1"), &json!("Explore"))
    );
    // one that was stopped in the middle never comes back
    let told = read_as(
        &[
            user(1, "Look for it"),
            claude(2, "m1", Some("tool_use"), call("t1", "Grep", json!({}))),
        ],
        Some(("a1", "Explore")),
    );
    let last = outline(&told);
    assert!(last.iter().all(|r| r.1 != "SubagentStop"), "{last:?}");
}

#[test]
fn a_line_written_out_of_turn_stays_where_it_stands() {
    let told = read_as(
        &[
            user(10, "Go"),
            claude(12, "m1", Some("tool_use"), call("t1", "Bash", json!({}))),
            result(11, "t1", json!({})),
        ],
        None,
    );
    let done = outline(&told);
    assert!(
        done.contains(&(12, "PostToolUse".into(), "Bash".into())),
        "{done:?}"
    );
}

#[test]
fn models_are_named_as_the_status_line_does() {
    for (id, name) in [
        ("claude-opus-5-5", "Opus 5.5"),
        ("claude-fable-5", "Fable 5"),
        ("claude-haiku-4-5-20251001", "Haiku 4.5"),
        ("claude-opus-5-5[1m]", "Opus 5.5 (1M context)"),
        ("claude-3-5-sonnet-20241022", "claude-3-5-sonnet-20241022"),
        ("something-else", "something-else"),
    ] {
        assert_eq!(model_name(id), name);
    }
}

fn cost(usd: f64) -> Value {
    json!({ "type": "cost-state", "totalCostUSD": usd, "totalLinesAdded": 7 })
}

#[test]
fn what_it_cost_stands_at_its_end_and_not_where_the_hub_goes_on() {
    let lines = [
        user(1, "Go"),
        cost(2.0),
        claude(4, "m1", Some("end_turn"), text("Done.")),
        cost(3.0),
        // Claude Code writes on when the session is only looked at again
        user(900, "<local-command-stdout>Bye</local-command-stdout>"),
    ];
    let told = outline(&read_as(&lines, None));
    assert!(told.contains(&(4, "cost".into(), "3".into())), "{told:?}");
    let told = outline(&read_until(&lines, None, base() + 100_000));
    assert!(told.iter().all(|r| r.1 != "cost"), "{told:?}");
    assert!(
        told.contains(&(4, "Stop".into(), "Done.".into())),
        "{told:?}"
    );

    let (all, before) = (
        Cost {
            usd: 5.0,
            added: 9,
            removed: 1,
        },
        Cost {
            usd: 2.0,
            added: 4,
            removed: 3,
        },
    );
    assert_eq!(
        all.since(before),
        Cost {
            usd: 3.0,
            added: 5,
            removed: 0
        }
    );
    assert_eq!(before.since(all), before, "it began anew");
}

#[test]
fn a_cut_in_the_middle_of_a_message_or_a_command_ends_neither() {
    let think = json!({ "type": "thinking", "thinking": "" });
    let lines = [
        user(1, "Go"),
        claude(2, "m1", Some("end_turn"), think),
        claude(5, "m1", Some("end_turn"), text("Done.")),
    ];
    let told = outline(&read_until(&lines, None, base() + 4_000));
    let whole = |r: &(i64, String, String)| r.1 != "Stop" && r.1 != "tokens";
    assert!(told.iter().all(whole), "{told:?}");
    let lines = [
        user(1, "<command-name>/model</command-name>"),
        user(5, "<local-command-stdout>Set</local-command-stdout>"),
    ];
    let told = outline(&read_until(&lines, None, base() + 4_000));
    assert!(told.iter().all(|r| r.1 != "UserPromptSubmit"), "{told:?}");
}

#[test]
fn a_question_waits_for_the_owner_and_a_limit_has_its_name() {
    let told = read_as(
        &[
            user(1, "Go"),
            claude(
                2,
                "m1",
                Some("tool_use"),
                call("t1", "AskUserQuestion", json!({})),
            ),
            result(9, "t1", json!({})),
            line(
                10,
                "assistant",
                json!({ "isApiErrorMessage": true, "error": "rate_limit",
                "message": { "model": "<synthetic>", "content": [text("You have hit it")] } }),
            ),
        ],
        None,
    );
    let rows = outline(&told);
    let rows: Vec<_> = as_str(&rows)
        .into_iter()
        .filter(|r| r.0 > 1 && !matches!(r.1, "tokens" | "status"))
        .collect();
    assert_eq!(
        rows,
        [
            (2, "PreToolUse", "AskUserQuestion"),
            (2, "PermissionRequest", "AskUserQuestion"),
            (9, "PostToolUse", "AskUserQuestion"),
            (10, "StopFailure", "rate_limit"),
        ]
    );
}
