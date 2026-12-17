use super::*;

#[test]
fn a_report_handed_back_loses_its_frame_and_indent() {
    let text = concat!(
        "<agent-message from=\"af08\">\n",
        "[Subagent hand-back] The text below is the final report. ",
        "The report follows:\n",
        "  | File | Lines |\n",
        "  |---|---|\n",
        "  | state.rs | 2984 |\n",
        "  \n",
        "      indented code\n",
        "</agent-message>"
    );
    assert_eq!(sender(text), Some("af08"));
    let m = parse(text, Some("Largest files"), Some("Explore")).unwrap();
    assert!(m.hand_back);
    assert_eq!(
        (m.name.as_deref(), m.agent_type.as_deref()),
        (Some("Largest files"), Some("Explore"))
    );
    assert!(m.html.starts_with("<table>"), "{}", m.html);
    assert!(m.html.contains("<pre><code>indented code"), "{}", m.html);
    assert!(!m.html.contains("hand-back"));
}

#[test]
fn a_message_while_running_and_what_is_none() {
    let m = parse(
        "<agent-message from=\"a1\">\nW1 request: change **md** to lg.\n</agent-message>",
        None,
        None,
    )
    .unwrap();
    assert!(!m.hand_back);
    assert_eq!(
        m.html,
        "<p>W1 request: change <strong>md</strong> to lg.</p>\n"
    );
    assert!(sender("see <agent-message from=\"x\">").is_none());
    assert!(sender("<agent-message from=\"\">").is_none());
}
