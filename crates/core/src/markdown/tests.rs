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

fn link(url: &str) -> String {
    format!(r#"<a href="{url}">{url}</a>"#)
}

/// The addresses `render` made links of, in order.
fn linked(text: &str) -> Vec<String> {
    render(text)
        .split(r#"<a href=""#)
        .skip(1)
        .map(|rest| rest[..rest.find('"').unwrap()].to_owned())
        .collect()
}

#[test]
fn a_bare_address_is_a_link() {
    assert_eq!(
        render("see https://example.com/a?b=1#c now"),
        format!("<p>see {} now</p>\n", link("https://example.com/a?b=1#c"))
    );
    assert_eq!(linked("HTTP://localhost:5173"), ["HTTP://localhost:5173"]);
    assert_eq!(
        linked(
            "- https://a.example\n- **https://b.example**\n\n| x |\n|---|\n|https://c.example|\n"
        ),
        [
            "https://a.example",
            "https://b.example",
            "https://c.example"
        ]
    );
    assert_eq!(linked("# https://a.example\nhttps://b.example").len(), 2);
}

#[test]
fn emphasis_does_not_cut_an_address() {
    let url = "https://example.com/pkg/__init__.py/_a_/*b*/~c~d";
    assert_eq!(render(url), format!("<p>{}</p>\n", link(url)));
}

#[test]
fn an_address_ends_before_the_sentence_does() {
    for (text, url) in [
        ("(see https://a.example/x).", "https://a.example/x"),
        ("https://a.example/x_(y)", "https://a.example/x_(y)"),
        ("(https://a.example/x_(y))", "https://a.example/x_(y)"),
        ("[https://a.example]", "https://a.example"),
        ("https://a.example, and", "https://a.example"),
        ("\"https://a.example/\"", "https://a.example/"),
        ("*https://a.example/*!", "https://a.example/"),
        ("&lt;https://a.example&gt;", "https://a.example"),
        ("https://a.example/x; y", "https://a.example/x"),
        ("„https://a.example/x…”", "https://a.example/x"),
    ] {
        assert_eq!(linked(text), [url], "{text}");
    }
}

#[test]
fn what_is_no_address_stays_text() {
    for text in [
        "https://",
        "https:// x",
        "https://.",
        "xhttps://a.example",
        "ftp://a.example",
        "javascript://a.example",
        "://a.example",
        "éhttps://",
        "https://<host>/x",
        // its brackets would be escaped, and lead nowhere
        "http://[::1]:80/x",
    ] {
        assert!(linked(text).is_empty(), "{text}: {}", render(text));
    }
}

#[test]
fn code_and_links_are_left_as_they_are() {
    assert!(linked("```sh\ncurl https://a.example\n```").is_empty());
    assert!(linked("    https://a.example").is_empty());
    assert!(linked("`curl https://a.example`").is_empty());
    assert!(linked("![https://a.example](https://b.example/x.png)").is_empty());
    for text in [
        "<https://a.example>",
        "[https://b.example](https://a.example)",
        "[`https://b.example`](https://a.example)",
        "[b]\n\n[b]: https://a.example",
        r#"<a href="https://b.example">https://a.example</a>"#,
    ] {
        assert_eq!(linked(text), ["https://a.example"], "{text}");
    }
    assert_eq!(
        linked("[a](https://a.example)https://b.example`c`https://d.example[e](note:e)"),
        [
            "https://a.example",
            "https://b.example",
            "https://d.example"
        ]
    );
}

#[test]
fn a_code_span_of_one_address_is_a_link() {
    assert_eq!(
        render("`http://localhost:5173/`"),
        "<p><a href=\"http://localhost:5173/\"><code>http://localhost:5173/</code></a></p>\n"
    );
}

#[test]
fn a_linked_address_brings_no_markup() {
    assert_eq!(
        render("https://a.example/\"onclick=alert(1)"),
        "<p><a href=\"https://a.example/\">https://a.example/</a>\"onclick=alert(1)</p>\n"
    );
    assert_eq!(
        render("https://a.example/'x'&y=<b>"),
        "<p><a href=\"https://a.example/&#x27;x&#x27;&amp;y=\">https://a.example/'x'&amp;y=</a>&lt;b&gt;</p>\n"
    );
}
