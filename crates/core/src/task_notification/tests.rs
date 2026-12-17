use super::*;

fn note(inner: &str) -> String {
    format!("<task-notification>\n{inner}\n</task-notification>")
}

#[test]
fn subagent_with_report_and_usage() {
    let n = parse(&note(concat!(
        "<task-id>a1</task-id>\n<status>completed</status>\n",
        "<summary>Agent \"Survey the claude files\" finished</summary>\n",
        "<note>internal</note>\n<result>**Found** 3 files</result>\n",
        "<usage><subagent_tokens>9</subagent_tokens><tool_uses>31</tool_uses>",
        "<duration_ms>195897</duration_ms></usage>",
    )))
    .unwrap();
    assert_eq!(
        n,
        TaskNotification {
            source: "agent".into(),
            name: Some("Survey the claude files".into()),
            status: Some("completed".into()),
            summary: "finished".into(),
            html: Some("<p><strong>Found</strong> 3 files</p>\n".into()),
            event: None,
            tools: Some(31),
            ms: Some(195_897),
        }
    );
}

#[test]
fn summaries_of_every_source() {
    let read = |summary: &str| {
        let n = parse(&note(&format!("<summary>{summary}</summary>"))).unwrap();
        (n.source, n.name, n.summary)
    };
    let named = |source: &str, name: &str, summary: &str| {
        (source.to_owned(), Some(name.to_owned()), summary.to_owned())
    };
    assert_eq!(
        read("Background command \"Run the \"slow\" tests\" completed (exit code 0)"),
        named("shell", "Run the \"slow\" tests", "completed (exit code 0)")
    );
    assert_eq!(
        read("Agent \"Write pages\" failed: API error \"x\" was raised"),
        named("agent", "Write pages", "failed: API error \"x\" was raised")
    );
    assert_eq!(
        read("Monitor event: \"new lines in requests.md\""),
        named("monitor", "new lines in requests.md", "")
    );
    assert_eq!(
        read("Monitor \"DNS switch\" stream ended"),
        named("monitor", "DNS switch", "stream ended")
    );
    assert_eq!(
        read("MCP task k1 (plugin:hm:playwright/browser_run_code) completed."),
        named("mcp", "playwright/browser_run_code", "completed")
    );
    let orphan =
        "3 background shell command tasks didn't finish before the previous session ended.";
    assert_eq!(read(orphan), ("shell".to_owned(), None, orphan.to_owned()));
}

#[test]
fn notifications_appended_to_claudes_text_are_stripped() {
    let block = note("<status>completed</status>");
    assert_eq!(
        strip_trailing(&format!("Both are running.\n\n{block}\n{block}\n")),
        "Both are running."
    );
    let prose = "It arrives as `<task-notification>…</task-notification>`";
    assert_eq!(strip_trailing(prose), prose);
    assert_eq!(strip_trailing(&block), "");
}

#[test]
fn a_result_quoting_the_tags_and_a_cut_text() {
    let n = parse(&note(concat!(
        "<status>completed</status>\n<summary>MCP task k (t) completed.</summary>\n",
        "<result>says </result> and <usage> inside</result>",
    )))
    .unwrap();
    assert_eq!(
        n.html.as_deref(),
        Some("<p>says &lt;/result&gt; and &lt;usage&gt; inside</p>\n")
    );
    assert_eq!(n.tools, None);

    let cut = parse(
        "<task-notification>\n<summary>Monitor event: \"log\"</summary>\n<event>line one\nline tw",
    )
    .unwrap();
    assert_eq!(cut.event.as_deref(), Some("line one\nline tw"));
    assert!(parse("please read <task-notification>").is_none());
    assert!(is("\n<task-notification>\n") && !is("hi"));
}
