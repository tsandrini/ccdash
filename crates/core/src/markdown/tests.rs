use super::*;

#[test]
fn escapes_raw_html() {
    let out = render("hi <script>alert(1)</script> <b>x</b>");
    assert!(!out.contains("<script>"));
    assert!(out.contains("&lt;script&gt;"));
    assert!(!out.contains("<b>"));
}

#[test]
fn keeps_only_safe_links() {
    let out = render("[ok](https://example.com) [bad](javascript:alert(1)) [rel](src/main.rs)");
    assert!(out.contains(r#"<a href="https://example.com">ok</a>"#));
    assert!(!out.contains("javascript:"));
    assert!(out.contains("bad") && out.contains("rel"));
    assert_eq!(out.matches("<a ").count(), 1);
}

#[test]
fn note_links_only_where_asked() {
    let text = "[a](note:a-b) [bad](note:Nope)";
    assert_eq!(render(text).matches("<a ").count(), 0);
    let out = render_notes(text);
    assert!(out.contains(r#"<a href="note:a-b">a</a>"#), "{out}");
    assert_eq!(out.matches("<a ").count(), 1);
}

#[test]
fn images_become_alt_text() {
    let out = render("![a chart](https://tracker.example/x.png)");
    assert!(!out.contains("<img"));
    assert!(out.contains("a chart"));
}

#[test]
fn renders_lists_code_and_tables() {
    let out = render("- one\n- `two`\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
    assert!(out.contains("<li>one</li>"));
    assert!(out.contains("<code>two</code>"));
    assert!(out.contains("<table>"));
}
