use super::*;

fn lines(lines: &[serde_json::Value]) -> Vec<u8> {
    let mut out = Vec::new();
    for line in lines {
        out.extend(serde_json::to_vec(line).unwrap());
        out.push(b'\n');
    }
    out
}

fn user(content: serde_json::Value, extra: serde_json::Value) -> serde_json::Value {
    let mut line = serde_json::json!({
        "type": "user",
        "timestamp": "2026-10-22T10:00:00Z",
        "cwd": "/home/me/w",
        "gitBranch": "main",
        "version": "2.1.312",
        "entrypoint": "cli",
        "isSidechain": false,
        "message": { "role": "user", "content": content },
    });
    line.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    line
}

fn texts(c: &Chunk) -> Vec<(Role, &str)> {
    c.texts.iter().map(|t| (t.role, t.text.as_str())).collect()
}

#[test]
fn prompts_and_what_is_not_one() {
    let bytes = lines(&[
        user("Find me a webcam".into(), serde_json::json!({"promptSource": "typed"})),
        user(
            serde_json::json!([{"type": "tool_result", "tool_use_id": "x", "content": "ok"}]),
            serde_json::json!({}),
        ),
        user(
            "<task-notification>done</task-notification>".into(),
            serde_json::json!({"promptSource": "system"}),
        ),
        user("caveat".into(), serde_json::json!({"isMeta": true})),
        user(
            "<command-name>/review</command-name>\n<command-message>review</command-message>\n<command-args>src/</command-args>"
                .into(),
            serde_json::json!({}),
        ),
        user(
            "<local-command-stdout>output</local-command-stdout>".into(),
            serde_json::json!({}),
        ),
        user("summary of before".into(), serde_json::json!({"isCompactSummary": true})),
        user(
            serde_json::json!([{"type": "text", "text": "look at this"}, {"type": "image"}]),
            serde_json::json!({}),
        ),
        user("[Request interrupted by user]".into(), serde_json::json!({})),
        user("side".into(), serde_json::json!({"isSidechain": true})),
    ]);
    let (c, used) = chunk(&bytes);
    assert_eq!(used, bytes.len());
    assert_eq!(
        texts(&c),
        [
            (Role::You, "Find me a webcam"),
            (Role::You, "/review src/"),
            (Role::You, "look at this"),
        ]
    );
    assert_eq!(c.cwd.as_deref(), Some("/home/me/w"));
    assert_eq!(c.branch.as_deref(), Some("main"));
    assert_eq!(c.entrypoint.as_deref(), Some("cli"));
}

#[test]
fn replies_tools_titles_and_numbers() {
    let bytes = lines(&[
        user("go".into(), serde_json::json!({})),
        serde_json::json!({
            "type": "assistant", "timestamp": "2026-10-22T10:00:05Z",
            "message": {"model": "claude-opus-5-5", "content": [
                {"type": "thinking", "thinking": "hm"},
                {"type": "text", "text": "  On it.  "},
                {"type": "tool_use", "name": "Edit", "input": {"file_path": "/w/a.rs", "old_string": "x"}},
                {"type": "tool_use", "name": "Bash", "input": {"command": "ls", "file_path": "/nope"}},
            ]},
        }),
        serde_json::json!({
            "type": "assistant", "timestamp": "2026-10-22T10:00:06Z", "isSidechain": true,
            "message": {"model": "claude-haiku-5-5", "content": [{"type": "text", "text": "sub"}]},
        }),
        serde_json::json!({"type": "assistant", "timestamp": "2026-10-22T10:00:07Z",
            "message": {"model": "<synthetic>", "content": [{"type": "tool_use", "name": "Write", "input": {"file_path": "/w/a.rs"}}]}}),
        serde_json::json!({"type": "system", "subtype": "turn_duration", "durationMs": 1500, "timestamp": "2026-10-22T10:01:00Z"}),
        serde_json::json!({"type": "system", "subtype": "compact_boundary", "timestamp": "2026-10-22T10:02:00Z"}),
        serde_json::json!({"type": "system", "subtype": "away_summary", "content": "We fixed it. Next: ship. (disable recaps in /config)"}),
        serde_json::json!({"type": "ai-title", "aiTitle": "First"}),
        serde_json::json!({"type": "ai-title", "aiTitle": "Webcam search"}),
        serde_json::json!({"type": "custom-title", "customTitle": " "}),
        serde_json::json!({"type": "cost-state", "totalCostUSD": 1.5, "totalLinesAdded": 10, "totalLinesRemoved": 2}),
        serde_json::json!({"type": "continued-in", "continuedInSessionId": "abc"}),
        serde_json::json!({"type": "api-request-blob", "message": {"huge": true}}),
    ]);
    let (c, _) = chunk(&bytes);
    assert_eq!(texts(&c), [(Role::You, "go"), (Role::Claude, "On it.")]);
    assert_eq!(c.tools, 3);
    assert_eq!(c.files.get("/w/a.rs"), Some(&2));
    assert_eq!(c.files.len(), 1);
    assert_eq!(c.models.get("claude-opus-5-5"), Some(&1));
    assert_eq!(c.models.len(), 1);
    assert_eq!(c.active_ms, 1500);
    assert_eq!(c.compactions, 1);
    assert_eq!(c.recap.as_deref(), Some("We fixed it. Next: ship."));
    assert_eq!(c.ai_title.as_deref(), Some("Webcam search"));
    assert_eq!(c.custom_title, None);
    assert_eq!(c.cost.map(|c| c.usd), Some(1.5));
    assert_eq!(c.continued_in.as_deref(), Some("abc"));
    assert_eq!(c.first_at, parse_rfc3339("2026-10-22T10:00:00Z"));
    assert_eq!(c.last_at, parse_rfc3339("2026-10-22T10:02:00Z"));
}

#[test]
fn partial_and_broken_lines() {
    let mut bytes = lines(&[user("one".into(), serde_json::json!({}))]);
    bytes.extend(b"not json\n");
    let whole = bytes.len();
    bytes.extend(br#"{"type":"user","message":{"content":"two"#);
    let (c, used) = chunk(&bytes);
    assert_eq!(used, whole);
    assert_eq!(texts(&c), [(Role::You, "one")]);
    assert_eq!(chunk(b"no newline yet").1, 0);
}

#[test]
fn long_texts_are_cut() {
    let long = "x".repeat(MAX_TEXT * 2);
    let (c, _) = chunk(&lines(&[user(long.into(), serde_json::json!({}))]));
    assert!(c.texts[0].text.len() <= MAX_TEXT);
    assert!(c.texts[0].text.ends_with('…'));
}

#[test]
fn shell_escapes_read_as_commands() {
    assert_eq!(
        prompt_text("<bash-input>ls -la</bash-input>").as_deref(),
        Some("! ls -la")
    );
    assert_eq!(prompt_text("<bash-stdout>x</bash-stdout>"), None);
}
