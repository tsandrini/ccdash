//! Markdown to HTML for prompts and replies. Raw HTML is escaped, images are
//! reduced to their alt text and only http(s)/mailto links survive, so the
//! output can be inserted as markup. A bare web address is a link too, as on
//! GitHub, and so is a code span that holds nothing but one.

use std::{borrow::Cow, collections::HashMap, ops::Range};

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd, html};

const OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS);

pub fn render(text: &str) -> String {
    render_with(text, false)
}

/// `render`, also keeping `note:<slug>` links, which the panel turns into
/// note views.
pub fn render_notes(text: &str) -> String {
    render_with(text, true)
}

fn render_with(text: &str, notes: bool) -> String {
    let text = link_addresses(text);
    let mut in_link = false;
    let mut in_unsafe_link = false;
    let mut events = Vec::new();
    for event in Parser::new_ext(&text, OPTIONS) {
        match event {
            Event::Html(raw) | Event::InlineHtml(raw) => events.push(Event::Text(raw)),
            Event::Start(Tag::Image { .. }) | Event::End(TagEnd::Image) => {}
            Event::Start(Tag::Link { ref dest_url, .. })
                if !(safe_url(dest_url) || (notes && note_url(dest_url))) =>
            {
                in_unsafe_link = true;
            }
            Event::End(TagEnd::Link) if in_unsafe_link => in_unsafe_link = false,
            Event::Code(ref code) if !in_link && is_address(code) => {
                let link = Tag::Link {
                    link_type: LinkType::Autolink,
                    dest_url: code.clone(),
                    title: "".into(),
                    id: "".into(),
                };
                events.extend([Event::Start(link), event, Event::End(TagEnd::Link)]);
            }
            other => {
                match other {
                    Event::Start(Tag::Link { .. }) => in_link = true,
                    Event::End(TagEnd::Link) => in_link = false,
                    _ => {}
                }
                events.push(other);
            }
        }
    }
    let mut out = String::with_capacity(text.len() * 3 / 2);
    html::push_html(&mut out, events.into_iter());
    out
}

/// `text` with its bare web addresses in angle brackets, which markdown
/// reads as links. Done on the source, before the text is rendered, since
/// emphasis would take the underscores of `…/pkg/__init__.py` first. Code,
/// links, pictures and raw HTML stay as they are.
fn link_addresses(text: &str) -> Cow<'_, str> {
    if !text.contains("://") {
        return Cow::Borrowed(text);
    }
    let mut words: Vec<Range<usize>> = Vec::new();
    let mut kept: Vec<Range<usize>> = Vec::new();
    for (event, range) in Parser::new_ext(text, OPTIONS).into_offset_iter() {
        match event {
            Event::Text(_) => words.push(range),
            Event::Start(Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_))
            | Event::Code(_)
            | Event::Html(_)
            | Event::InlineHtml(_) => kept.push(range),
            _ => {}
        }
    }
    let mut words = words.into_iter().peekable();
    let mut kept = kept.into_iter().peekable();
    let mut out = String::with_capacity(text.len() + 16);
    let mut done = 0;
    let mut from = 0;
    while let Some((start, host)) = address_start(text, from) {
        while kept.next_if(|k| k.end <= start).is_some() {}
        while words.next_if(|w| w.end <= start).is_some() {}
        let limit = match kept.peek() {
            Some(k) if k.start <= start => {
                from = k.end;
                continue;
            }
            Some(k) => k.start,
            None => text.len(),
        };
        from = host;
        // NOTE: what is no text here is markdown's own, such as `[name]: https://…`
        if words.peek().is_none_or(|w| w.start > start) {
            continue;
        }
        let end = address_end(&text[..limit], host);
        if end == host {
            continue;
        }
        out.push_str(&text[done..start]);
        out.push('<');
        out.push_str(&text[start..end]);
        out.push('>');
        (done, from) = (end, end);
    }
    out.push_str(&text[done..]);
    Cow::Owned(out)
}

/// Whether `text` is one web address and nothing else.
fn is_address(text: &str) -> bool {
    address_start(text, 0)
        .is_some_and(|(start, host)| start == 0 && address_end(text, host) == text.len())
}

/// Where the first `http(s)://` address of `text` at or after `from`
/// starts, and where its host does. The panel finds the addresses of a
/// prompt, which is no markdown, by the same rules: `web/src/lib/addresses.ts`.
fn address_start(text: &str, mut from: usize) -> Option<(usize, usize)> {
    while let Some(at) = text[from..].find("://").map(|i| from + i) {
        let host = at + 3;
        let start = ["https", "http"].into_iter().find_map(|scheme| {
            let start = at.checked_sub(scheme.len()).filter(|s| *s >= from)?;
            let written = text.get(start..at)?;
            written.eq_ignore_ascii_case(scheme).then_some(start)
        });
        if let Some(start) = start
            && !text[..start].ends_with(char::is_alphanumeric)
            && text[host..].starts_with(char::is_alphanumeric)
        {
            return Some((start, host));
        }
        from = host;
    }
    None
}

/// Where the address whose host starts at `host` ends, the punctuation of
/// the sentence around it left out.
fn address_end(text: &str, host: usize) -> usize {
    let rest = &text[host..];
    let end = rest
        .find(|c: char| c.is_whitespace() || c.is_control() || "<>\"`|".contains(c))
        .unwrap_or(rest.len());
    host + trimmed(&rest[..end]).len()
}

/// `rest` of an address without what ends the sentence: punctuation, an
/// HTML entity, a bracket that was opened before the address.
fn trimmed(mut rest: &str) -> &str {
    let count = |c: char| rest.matches(c).count();
    // NOTE: counted once, or a tail of brackets costs its square
    let mut round = (count('('), count(')'));
    let mut square = (count('['), count(']'));
    while let Some(last) = rest.chars().next_back() {
        let cut = match last {
            ')' if round.1 > round.0 => {
                round.1 -= 1;
                1
            }
            ']' if square.1 > square.0 => {
                square.1 -= 1;
                1
            }
            ';' => entity(rest),
            _ if "?!.,:*_~'…”’»".contains(last) => last.len_utf8(),
            _ => break,
        };
        rest = &rest[..rest.len() - cut];
    }
    rest
}

/// The length of the HTML entity `text` ends with, else of its `;` alone.
fn entity(text: &str) -> usize {
    let name = text[..text.len() - 1]
        .bytes()
        .rev()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'#')
        .take(32)
        .count();
    let start = text.len() - 1 - name;
    if name > 0 && text[..start].ends_with('&') {
        name + 2
    } else {
        1
    }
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
mod tests;
