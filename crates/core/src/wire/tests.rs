use super::*;
use serde_json::json;

fn envelope(payload: Value) -> Envelope {
    Envelope {
        v: VERSION,
        source: Source::Hook,
        ts: 0,
        pid: None,
        remote_id: None,
        applied_title: None,
        launch: None,
        project: None,
        started_by: None,
        branch: None,
        private: false,
        payload,
    }
}

#[test]
fn drops_tool_response_and_clamps_strings() {
    let bytes = encode(envelope(json!({
        "tool_response": {"stdout": "x".repeat(100)},
        "tool_input": {"command": "y".repeat(10_000)},
        "last_assistant_message": "z".repeat(10_000),
    })))
    .unwrap();
    let back: Envelope = serde_json::from_slice(&bytes).unwrap();
    assert!(back.payload.get("tool_response").is_none());
    assert!(
        back.payload["tool_input"]["command"]
            .as_str()
            .unwrap()
            .len()
            <= DEFAULT_LIMIT
    );
    assert_eq!(
        back.payload["last_assistant_message"]
            .as_str()
            .unwrap()
            .len(),
        10_000
    );
}

#[test]
fn keeps_bash_output_text_only() {
    let bytes = encode(envelope(json!({
        "tool_name": "Bash",
        "tool_response": {"stdout": "x".repeat(20_000), "stderr": "", "interrupted": false,
            "isImage": false, "bashEditDiff": {"big": "y".repeat(50_000)}},
    })))
    .unwrap();
    let back: Envelope = serde_json::from_slice(&bytes).unwrap();
    let response = &back.payload["tool_response"];
    assert_eq!(response["stdout"].as_str().unwrap().len(), 8 * 1024);
    assert_eq!(response["interrupted"], false);
    assert!(response.get("bashEditDiff").is_none());
    assert!(response.get("isImage").is_none());

    let bytes = encode(envelope(json!({
        "tool_name": "Bash",
        "hook_event_name": "PostToolUseFailure",
        "error": "e".repeat(20_000),
    })))
    .unwrap();
    let back: Envelope = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(back.payload["error"].as_str().unwrap().len(), 8 * 1024);
}

#[test]
fn keeps_task_create_response() {
    let bytes = encode(envelope(json!({
        "tool_name": "TaskCreate",
        "tool_response": {"task": {"id": "3", "subject": "Ship it"}},
    })))
    .unwrap();
    let back: Envelope = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(back.payload["tool_response"]["task"]["id"], "3");
}

#[test]
fn oversized_payloads_still_fit() {
    let many: Vec<String> = (0..200).map(|_| "w".repeat(4096)).collect();
    let bytes = encode(envelope(json!({ "list": many }))).unwrap();
    assert!(bytes.len() <= MAX_DATAGRAM);
}
