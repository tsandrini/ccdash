//! Every shared setting, defined once. A new setting is a new entry here,
//! in the section it is named for (`<section>.<name>`); the panel draws
//! its control from the entry, and `cargo test api` hands the entry to it.
//!
//! Words: a `label` names the setting in a few words, no full stop. `help`
//! says in a sentence what changing it does, where the label leaves that
//! open; it is empty otherwise.

use serde::Deserialize;
use serde_json::{Value, json};

use super::{Choice, Definition, Kind, ScopeKind};

/// Set once for all of the owner's devices; nothing narrower.
const EVERYWHERE: &[ScopeKind] = &[ScopeKind::Everywhere];

/// What the composer's vim starts with: the habits of a Neovim user, as
/// far as the panel's emulation follows.
const VIMRC: &str = "\" The panel's vim, set up like your Neovim: one ex command per line.
imap jk <Esc>
imap kj <Esc>
vmap jk <Esc>
vmap kj <Esc>
nmap <Space>w :w<CR>
nmap <Space>q :q<CR>
nmap <Space>r :noh<CR>";

fn choice(options: &[(Value, &str)]) -> Kind {
    Kind::Choice {
        options: options
            .iter()
            .map(|(value, label)| Choice {
                value: value.clone(),
                label: (*label).to_owned(),
            })
            .collect(),
    }
}

fn setting(key: &'static str, label: &'static str, help: &'static str, kind: Kind) -> Definition {
    Definition {
        key,
        section: key.split('.').next().unwrap_or(key),
        label,
        help,
        kind,
        default: Value::Null,
        scopes: EVERYWHERE,
        check: None,
    }
}

impl Definition {
    fn with_default(mut self, value: Value) -> Self {
        self.default = value;
        self
    }

    fn with_check(mut self, check: fn(Value) -> Result<Value, String>) -> Self {
        self.check = Some(check);
        self
    }
}

/// A text kept for the composer, under a name.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Template {
    name: String,
    text: String,
}

const TEMPLATES_MAX: usize = 50;
const TEMPLATE_NAME_MAX: usize = 60;
const TEMPLATE_TEXT_MAX: usize = 20_000;

/// The templates as kept: each a name and a text, the empty ones dropped.
fn templates(value: Value) -> Result<Value, String> {
    let list: Vec<Template> = serde_json::from_value(value)
        .map_err(|_| "Templates are a list of a name and a text each.".to_owned())?;
    let mut kept = Vec::new();
    for template in list {
        let name = template.name.trim();
        if name.is_empty() && template.text.trim().is_empty() {
            continue;
        }
        if name.chars().count() > TEMPLATE_NAME_MAX {
            return Err(format!(
                "A template's name is at most {TEMPLATE_NAME_MAX} characters."
            ));
        }
        if template.text.chars().count() > TEMPLATE_TEXT_MAX {
            return Err(format!(
                "A template's text is at most {TEMPLATE_TEXT_MAX} characters."
            ));
        }
        kept.push(json!({ "name": name, "text": template.text }));
    }
    if kept.len() > TEMPLATES_MAX {
        return Err(format!("At most {TEMPLATES_MAX} templates are kept."));
    }
    Ok(Value::Array(kept))
}

/// The keys that label a jump: each once, no blanks, two at least.
fn hop_keys(value: Value) -> Result<Value, String> {
    let mut keys = String::new();
    for c in value.as_str().unwrap_or_default().chars() {
        if !c.is_whitespace() && !keys.contains(c) {
            keys.push(c);
        }
    }
    if keys.chars().count() < 2 {
        return Err("A jump needs at least two label keys.".into());
    }
    Ok(Value::String(keys))
}

/// Every setting, in the order the panel lists a section's.
pub fn all() -> Vec<Definition> {
    vec![
        // --- The composer: the field prompts and replies are written in.
        setting(
            "composer.vim",
            "Vim keys",
            "Auto is on with a mouse or trackpad and off on a touch screen.",
            choice(&[
                (json!("auto"), "Auto"),
                (json!("on"), "On"),
                (json!("off"), "Off"),
            ]),
        )
        .with_default(json!("off")),
        setting(
            "composer.numbers",
            "Line numbers",
            "Auto shows relative numbers with vim keys, and none without.",
            choice(&[
                (json!("auto"), "Auto"),
                (json!("off"), "None"),
                (json!("absolute"), "Absolute"),
                (json!("relative"), "Relative"),
            ]),
        )
        .with_default(json!("auto")),
        setting(
            "composer.markdown",
            "Markdown set apart as you type",
            "Headings, emphasis, code and links.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "composer.wrap",
            "Wrap long lines",
            "Off, they scroll sideways.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "composer.clipboard",
            "The system clipboard is the unnamed register",
            "Yanks and deletes go to it, and the browser's paste keys paste as p does.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "composer.paste",
            "A bare p pastes",
            "Reading the clipboard is a permission the browser may ask for; the register never asks.",
            choice(&[
                (json!("clipboard"), "The system clipboard"),
                (json!("register"), "The register"),
            ]),
        )
        .with_default(json!("clipboard")),
        setting(
            "composer.hop",
            "Hop",
            "A comma and two characters label every match in view; a label jumps there.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "composer.hop_keys",
            "Hop's label keys",
            "The nearest match gets the first key.",
            Kind::Text {
                max: 40,
                multiline: false,
                code: true,
            },
        )
        .with_default(json!("asdfghjkl"))
        .with_check(hop_keys),
        setting(
            "composer.vimrc",
            "Vimrc",
            "Ex commands the field's vim starts with, one per line, as far as it follows Neovim.",
            Kind::Text {
                max: 20_000,
                multiline: true,
                code: true,
            },
        )
        .with_default(json!(VIMRC)),
        setting(
            "composer.quick_replies",
            "Quick replies",
            "Ctrl Shift 1 to 9 sends the first nine.",
            Kind::List {
                max_items: 20,
                max: 200,
            },
        )
        .with_default(json!([
            "Continue",
            "Yes",
            "No",
            "Explain what you did",
            "Run the tests and report"
        ])),
        setting(
            "composer.templates",
            "Templates",
            "Texts kept under a name, put into the field from its menu.",
            Kind::Custom {
                editor: "templates".into(),
            },
        )
        .with_default(json!([]))
        .with_check(templates),
        // --- Attachments: what goes with a prompt.
        setting(
            "attachments.resize",
            "Make photos smaller before they are uploaded",
            "Nothing Claude would have seen is lost, and the upload is a fraction of the size.",
            Kind::Switch,
        )
        .with_default(json!(true)),
        setting(
            "attachments.edge",
            "A photo's longest side",
            "Newer Claude models see up to 2576 pixels, older ones 1568.",
            choice(&[
                (json!(2576), "2576 px"),
                (json!(1568), "1568 px, a third of the upload"),
            ]),
        )
        .with_default(json!(2576)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::definition;

    #[test]
    fn templates_are_a_name_and_a_text_each() {
        let take = |value: Value| definition("composer.templates").unwrap().take(value);
        assert_eq!(
            take(
                json!([{"name": " Review ", "text": "Look at\nthe diff."}, {"name": "", "text": " "}])
            ),
            Ok(json!([{"name": "Review", "text": "Look at\nthe diff."}]))
        );
        for bad in [
            json!("x"),
            json!([{"name": "a"}]),
            json!([{"name": "a", "text": "b", "more": 1}]),
            json!([{"name": "n".repeat(61), "text": "b"}]),
        ] {
            assert!(take(bad).is_err());
        }
        let many: Vec<Value> = (0..51)
            .map(|i| json!({"name": i.to_string(), "text": "t"}))
            .collect();
        assert!(take(Value::Array(many)).unwrap_err().contains("most 50"));
    }

    #[test]
    fn hop_keys_are_each_once_and_two_at_least() {
        let take = |value: Value| definition("composer.hop_keys").unwrap().take(value);
        assert_eq!(take(json!("as df a")), Ok(json!("asdf")));
        assert!(take(json!("a")).is_err() && take(json!("aa")).is_err());
    }
}
