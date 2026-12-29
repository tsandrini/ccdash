use serde_json::json;

use super::*;
use crate::{db::Id, events::Happened};

fn ev(at: i64, kind: &str, fields: serde_json::Value) -> Happened {
    Happened {
        id: Id::new(at),
        at,
        event: serde_json::from_value(json!({ kind: fields })).unwrap(),
    }
}

#[test]
fn rules_follow_claude_code_syntax() {
    assert_eq!(rule("Bash", "git push origin main"), "Bash(git push *)");
    assert_eq!(rule("Write", "src/api/http.rs"), "Edit(src/api/**)");
    assert_eq!(rule("Edit", "/tmp/scratch/a.txt"), "Edit(//tmp/scratch/**)");
    assert_eq!(rule("Edit", "README.md"), "Edit(README.md)");
    assert_eq!(
        rule("WebFetch", "https://docs.rs/axum/latest"),
        "WebFetch(domain:docs.rs)"
    );
    assert_eq!(rule("mcp__hm__fetch", ""), "mcp__hm__fetch");
}

#[test]
fn answers_are_inferred_from_what_follows() {
    let perm = |ts, tool: &str, summary: &str| {
        ev(ts, "permission", json!({"tool": tool, "summary": summary}))
    };
    let left = |ts| {
        ev(
            ts,
            "activity",
            json!({"from": "permission", "state": "working"}),
        )
    };
    let session = SessionEvents {
        id: "a".into(),
        host: "h".into(),
        cwd: "/w".into(),
        label: "a".into(),
        events: vec![
            perm(0, "Bash", "git push origin main"),
            left(4_000),
            ev(
                5_000,
                "tool",
                json!({"tool": "Bash", "summary": "", "ok": true}),
            ),
            perm(10_000, "Bash", "git push --force"),
            left(12_000),
            ev(13_000, "reply", json!({})),
            perm(20_000, "AskUserQuestion", ""),
            left(50_000),
            ev(60_000, "denied", json!({"tool": "Bash", "summary": ""})),
            perm(70_000, "Bash", "rm -rf /"),
        ],
    };
    let p = permissions(&[session]);
    assert_eq!((p.asks, p.allowed, p.denied), (2, 1, 1));
    assert_eq!((p.questions, p.median_question_ms), (1, Some(30_000)));
    assert_eq!(p.rules[0].rule, "Bash(git push *)");
    assert_eq!(p.rules[0].median_answer_ms, Some(4_000));
    assert_eq!(p.rules[0].example, "git push --force");
    assert_eq!(p.blocked, [("Bash".to_owned(), 1)]);
}
