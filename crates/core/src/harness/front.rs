//! The frontmatter of an instruction or a skill, read no further than is
//! sure.
//!
//! Claude Code finds the block with `^---\s*\n([\s\S]*?)---\s*\n?` and
//! reads it as YAML; a block YAML does not parse is ignored whole. This is
//! no YAML parser. It reads the few forms whose meaning is beyond doubt (a
//! key with a plain or a quoted value on its line, a list written in one
//! line, a list of `- item` lines, empty lines and comments) and says of
//! any other line that it was not read ([`Unread`]). Of a plain value it
//! says when YAML reads something else than the text that stands there
//! ([`Text::Doubt`]). So nothing is refused upon a guess.

/// Where the frontmatter of a text is, as Claude Code finds it.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Fence<'a> {
    /// The text opens with none.
    Absent,
    /// One is opened and nowhere closed: the whole is text.
    Open,
    Found {
        /// What stands between the opening line and the next `---`.
        block: &'a str,
        /// The line of the text the block starts on, counted from 1.
        line: usize,
        /// The text after the closing `---`.
        body: &'a str,
    },
}

/// What JavaScript's `\s` matches.
fn space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

/// Finds the frontmatter of `text` as `^---\s*\n([\s\S]*?)---\s*\n?`
/// does: the opening line may end in blanks, and the block ends at the
/// first `---` after it, wherever on a line that stands.
pub(super) fn fence(text: &str) -> Fence<'_> {
    let Some(rest) = text.strip_prefix("---") else {
        return Fence::Absent;
    };
    let run = rest.len() - rest.trim_start_matches(space).len();
    // NOTE: `\s*` gives back what follows its last line break
    let Some(newline) = rest[..run].rfind('\n') else {
        return Fence::Absent;
    };
    let after = &rest[newline + 1..];
    let Some(end) = after.find("---") else {
        return Fence::Open;
    };
    Fence::Found {
        block: &after[..end],
        line: 1 + text[..text.len() - after.len()].matches('\n').count(),
        body: after[end + 3..].trim_start_matches(space),
    }
}

/// One top-level key of a block.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Field<'a> {
    pub key: &'a str,
    pub value: Value<'a>,
}

/// What a key holds.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Value<'a> {
    /// Nothing after the colon, and no list under it.
    Empty,
    One(Scalar<'a>),
    /// `[a, b]` after the colon, or a `- item` line for each.
    List(Vec<Scalar<'a>>),
}

/// One value or one item of a list.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Scalar<'a> {
    /// As it stands in the block, quotes and all.
    pub written: &'a str,
    /// Its line in the text, counted from 1.
    pub line: usize,
    pub text: Text,
}

/// What a scalar is read as.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Text {
    /// That text, beyond doubt: a quoted value, or a plain one YAML reads
    /// as it stands.
    Sure(String),
    /// A plain value YAML reads as something that is no text (`true`,
    /// `12`, `null`, a date): what Claude Code makes of it is not known.
    Typed,
    /// A plain value YAML does not read as the text that stands there:
    /// why, as the end of a sentence.
    Doubt(&'static str),
}

/// A line of a block that is in none of the forms this reads.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Unread<'a> {
    /// Its line in the text, counted from 1.
    pub line: usize,
    /// The key it stands under, when that key has nothing after its colon.
    pub under: Option<&'a str>,
    /// Whether it is the first line under that key and a `key: value`
    /// itself: the key holds a table.
    pub table: bool,
}

/// Reads a block that starts on the line `first` of its text.
///
/// # Errors
///
/// The first line that is in none of the forms read: an indented line
/// that is no item of a list, a tab, a carriage return that ends no
/// line, a key in quotes or twice, a value
/// that goes on in the next line or is a table, an anchor, a list in one
/// line that is not closed on it, a quoted value with an escape other than
/// `\\` and `\"`.
pub(super) fn read(block: &str, first: usize) -> Result<Vec<Field<'_>>, Unread<'_>> {
    let mut fields: Vec<Field<'_>> = Vec::new();
    // whether the last key takes `- item` lines, and how far its items are indented
    let (mut open, mut items_at) = (false, None);
    for (n, raw) in block.split('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let content = line.trim_matches(' ');
        let under = fields.last().filter(|_| open).map(|field| field.key);
        let unread = |table| Unread {
            line: first + n,
            under,
            table,
        };
        // NOTE: YAML ends a line at a lone carriage return too, so a comment could hide a key
        if line.contains(['\t', '\r']) {
            return Err(unread(false));
        }
        if content.is_empty() || content.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        if content == "-" || content.starts_with("- ") {
            let Some(field) = fields.last_mut().filter(|_| open) else {
                return Err(unread(false));
            };
            if *items_at.get_or_insert(indent) != indent {
                return Err(unread(false));
            }
            let Some(item) = scalar(content[1..].trim_matches(' '), first + n, false) else {
                return Err(unread(false));
            };
            match &mut field.value {
                Value::List(items) => items.push(item),
                value => *value = Value::List(vec![item]),
            }
            continue;
        }
        if indent > 0 {
            let table = fields
                .last()
                .is_some_and(|field| open && field.value == Value::Empty)
                && key_of(content).is_some();
            return Err(unread(table));
        }
        let Some((key, rest)) = key_of(content) else {
            return Err(unread(false));
        };
        if fields.iter().any(|field| field.key == key) {
            return Err(unread(false));
        }
        let rest = rest.trim_matches(' ');
        open = rest.is_empty() || rest.starts_with('#');
        items_at = None;
        let value = if open {
            Value::Empty
        } else {
            match inline(rest, first + n) {
                Some(value) => value,
                None => return Err(unread(false)),
            }
        };
        fields.push(Field { key, value });
    }
    Ok(fields)
}

/// The key a line starts with and what follows its colon: letters,
/// digits, `_` and `-`, the colon right after, then a space or the end.
fn key_of(content: &str) -> Option<(&str, &str)> {
    let end = content.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-')))?;
    let rest = content[end..].strip_prefix(':')?;
    (end > 0 && (rest.is_empty() || rest.starts_with(' '))).then_some((&content[..end], rest))
}

/// Whether nothing but a comment follows.
fn ends(tail: &str) -> bool {
    let rest = tail.trim_matches(' ');
    rest.is_empty() || (tail.starts_with(' ') && rest.starts_with('#'))
}

/// What stands after a key's colon on its line: a list written in one
/// line, or one scalar. None for what is not read.
fn inline(rest: &str, line: usize) -> Option<Value<'_>> {
    // NOTE: `flow` reads from behind a `[`
    let list = rest.starts_with('[').then(|| flow(rest)).flatten();
    let Some((items, _)) = list.filter(|(_, tail)| ends(tail)) else {
        return scalar(rest, line, false).map(Value::One);
    };
    items
        .into_iter()
        .map(|item| scalar(item, line, true))
        .collect::<Option<_>>()
        .map(Value::List)
}

/// The items of a list written in one line (`[a, "b"]`), as they stand,
/// and what follows its `]`. None for one that is not closed, holds a
/// list itself, or has nothing between two commas.
fn flow(rest: &str) -> Option<(Vec<&str>, &str)> {
    let mut items = Vec::new();
    let mut at = 1;
    loop {
        let start = at + rest[at..].len() - rest[at..].trim_start_matches(' ').len();
        let quote = rest[start..]
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''));
        // NOTE: a comma or a bracket inside the quotes is the item's own
        let from = match quote {
            Some(quote) => start + closing(&rest[start..], quote)? + 1,
            None => start,
        };
        let end = from + rest[from..].find([',', ']', '['])?;
        let item = rest[start..end].trim_matches(' ');
        match rest.as_bytes()[end] {
            b'[' => return None,
            b']' if item.is_empty() => return Some((items, &rest[end + 1..])),
            _ if item.is_empty() => return None,
            b']' => {
                items.push(item);
                return Some((items, &rest[end + 1..]));
            }
            _ => items.push(item),
        }
        at = end + 1;
    }
}

/// Where the quote that closes a quoted `text` stands: one not escaped
/// (`\"` in double quotes, `''` in single ones).
fn closing(text: &str, quote: char) -> Option<usize> {
    let mut chars = text.char_indices().skip(1).peekable();
    while let Some((at, c)) = chars.next() {
        if c == '\\' && quote == '"' {
            chars.next();
        } else if c == quote {
            if quote == '\'' && chars.next_if(|(_, next)| *next == '\'').is_some() {
                continue;
            }
            return Some(at);
        }
    }
    None
}

/// One value as it stands (`written`, no blank around it) on `line`. None
/// for what is not read: a quoted value that is not closed on its line or
/// has something after it, an escape other than `\\` and `\"`, and the
/// plain forms that are YAML's own ([`plain`]).
fn scalar(written: &str, line: usize, in_flow: bool) -> Option<Scalar<'_>> {
    let quote = written.chars().next().filter(|c| matches!(c, '"' | '\''));
    let text = match quote {
        Some(quote) => {
            let end = closing(written, quote)?;
            if !ends(&written[end + 1..]) {
                return None;
            }
            Text::Sure(unescaped(&written[1..end], quote)?)
        }
        None => plain(written, in_flow)?,
    };
    Some(Scalar {
        written,
        line,
        text,
    })
}

/// What stands between a pair of quotes, without its escapes; None for a
/// double-quoted text with an escape other than `\\` and `\"`.
fn unescaped(inner: &str, quote: char) -> Option<String> {
    if quote == '\'' {
        return Some(inner.replace("''", "'"));
    }
    let mut text = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => text.push(chars.next().filter(|c| matches!(c, '\\' | '"'))?),
            c => text.push(c),
        }
    }
    Some(text)
}

/// What a plain (unquoted) value is read as. None for the forms that are
/// YAML's own and not read here: nothing at all, a table in braces, a
/// list in brackets where one item stands, the mark of a text that
/// follows on the next lines (`|`, `>`).
fn plain(text: &str, in_flow: bool) -> Option<Text> {
    let first = text.chars().next()?;
    // NOTE: a list closed with more after it is a glob (`[a-z]*.md`), not a list
    let list = first == '[' && !flow(text).is_some_and(|(_, tail)| !ends(tail));
    if list || first == '#' || (first == '{' && text.ends_with('}')) || follows(text) {
        return None;
    }
    let doubt = if matches!(
        first,
        '*' | '&' | '!' | '{' | '}' | '[' | ']' | ',' | '|' | '>' | '%' | '@' | '`'
    ) {
        Some("YAML keeps its first character for itself")
    } else if matches!(text, "-" | "?") || ["- ", "? ", ": "].iter().any(|m| text.starts_with(m)) {
        Some("YAML reads its first character as a mark of its own")
    } else if text.contains(": ") || text.ends_with(':') {
        Some("YAML reads what stands before `: ` as a key")
    } else if text.contains(" #") {
        Some("YAML reads what follows ` #` as a comment")
    } else if in_flow && text.contains(['{', '}', '[', ']']) {
        Some("in a list written in one line, braces and brackets are YAML's own")
    } else {
        None
    };
    Some(match doubt {
        Some(why) => Text::Doubt(why),
        None if typed(text) => Text::Typed,
        None => Text::Sure(text.to_owned()),
    })
}

/// Whether a value is the mark of a text that follows on the next lines:
/// `|` or `>`, with at most how its end is kept and how far it is
/// indented (`|-`, `>2`).
fn follows(text: &str) -> bool {
    let Some(marks) = text.strip_prefix(['|', '>']) else {
        return false;
    };
    let marks = marks.split(" #").next().unwrap_or_default();
    let marks = marks.trim_matches(' ');
    marks.len() <= 2 && marks.chars().all(|c| matches!(c, '+' | '-' | '1'..='9'))
}

/// Whether YAML reads a plain value as something that is no text: a
/// truth value, nothing, a number, a date.
fn typed(text: &str) -> bool {
    let word = text.to_ascii_lowercase();
    let digits = |from: usize, to: usize| {
        text.get(from..to)
            .is_some_and(|part| part.bytes().all(|b| b.is_ascii_digit()))
    };
    matches!(
        word.as_str(),
        "true" | "false" | "null" | "~" | "yes" | "no" | "on" | "off" | "y" | "n"
    ) || word.replace('_', "").parse::<f64>().is_ok()
        || word.starts_with("0x")
        || word.starts_with("0o")
        || word.starts_with(".inf")
        || word.starts_with(".nan")
        || (digits(0, 4) && text.get(4..5) == Some("-") && digits(5, 7))
}
