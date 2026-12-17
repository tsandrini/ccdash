//! Markdown to HTML for prompts and replies. Raw HTML is escaped, images are
//! reduced to their alt text and only http(s)/mailto links survive, so the
//! output can be inserted as markup.

use std::collections::HashMap;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd, html};

pub fn render(text: &str) -> String {
    render_with(text, false)
}

/// `render`, also keeping `note:<slug>` links, which the panel turns into
/// note views.
pub fn render_notes(text: &str) -> String {
    render_with(text, true)
}

fn render_with(text: &str, notes: bool) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut in_unsafe_link = false;
    let events = Parser::new_ext(text, options).filter_map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Some(Event::Text(raw)),
        Event::Start(Tag::Image { .. }) | Event::End(TagEnd::Image) => None,
        Event::Start(Tag::Link { ref dest_url, .. })
            if !(safe_url(dest_url) || (notes && note_url(dest_url))) =>
        {
            in_unsafe_link = true;
            None
        }
        Event::End(TagEnd::Link) if in_unsafe_link => {
            in_unsafe_link = false;
            None
        }
        other => Some(other),
    });
    let mut out = String::with_capacity(text.len() * 3 / 2);
    html::push_html(&mut out, events);
    out
}

fn note_url(url: &str) -> bool {
    url.strip_prefix("note:")
        .is_some_and(crate::knowledge::valid_slug)
}

fn safe_url(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
}

/// A `---` frontmatter block as flat `key` / `parent.key` pairs, and the
/// body after it. Values are unquoted; nesting is one level (what the
/// memory files use).
pub fn frontmatter(text: &str) -> (HashMap<String, String>, &str) {
    let mut map = HashMap::new();
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return (map, text);
    };
    let Some(end) = rest.find("\n---") else {
        return (map, text);
    };
    let block = &rest[..end];
    let body = rest[end + 4..]
        .trim_start_matches(['-'])
        .trim_start_matches(['\r', '\n']);
    let mut parent: Option<String> = None;
    for line in block.lines() {
        let indented = line.starts_with(' ') || line.starts_with('\t');
        let Some((key, value)) = line.trim().split_once(':') else {
            continue;
        };
        let value = unquote(value.trim());
        let key = key.trim();
        if indented && let Some(p) = &parent {
            map.insert(format!("{p}.{key}"), value);
        } else if value.is_empty() {
            parent = Some(key.to_owned());
        } else {
            parent = None;
            map.insert(key.to_owned(), value);
        }
    }
    (map, body)
}

fn unquote(value: &str) -> String {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        serde_json::from_str::<String>(value)
            .unwrap_or_else(|_| value[1..value.len() - 1].to_owned())
    } else {
        value.to_owned()
    }
}

#[cfg(test)]
mod tests {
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
}
