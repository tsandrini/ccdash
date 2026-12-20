//! Answering Claude Code's prompts from ccdash: tool approvals, questions
//! (`AskUserQuestion`) and plans (`ExitPlanMode`).
//!
//! `ccdash ask` is the PermissionRequest hook. It hands the prompt to the
//! daemon over `api.sock` and holds it open until ccdash answers (the
//! decision goes to stdout) or the daemon lets go because the prompt was
//! answered elsewhere. Claude Code keeps the terminal dialog open meanwhile
//! and applies whichever answer comes first; a late hook answer is ignored.
//! Hook output: code.claude.com/docs/en/hooks (PermissionRequest).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    TS,
    model::{AskKind, Choice, Question},
    util::truncate,
};

const MAX_FIELDS: usize = 12;
const FIELD_LEN: usize = 2000;
const PLAN_LEN: usize = 8000;
const ANSWER_LEN: usize = 2000;
// NOTE: Claude Code's own wording for a rejected call; Claude distrusts other tool-result text
const DENIED: &str = "The user doesn't want to proceed with this tool use. The tool use was \
    rejected. STOP what you are doing and wait for the user to tell you how to proceed.";
const DENIED_SAYING: &str = "The user doesn't want to proceed with this tool use. The tool use \
    was rejected. They answered from ccdash, their session dashboard. To tell you how to \
    proceed, the user said:\n";

/// What ccdash shows for a PermissionRequest payload, plus what answering
/// needs: the tool input and the permission updates "always" applies.
pub fn parse(payload: &Value) -> (AskKind, Value, Vec<Value>) {
    let tool = payload["tool_name"].as_str().unwrap_or("?");
    let input = payload.get("tool_input").cloned().unwrap_or(Value::Null);
    let (kind, updates) = match tool {
        "AskUserQuestion" => (
            AskKind::Question {
                questions: questions(&input),
            },
            Vec::new(),
        ),
        "ExitPlanMode" => (
            AskKind::Plan {
                plan: truncate(input["plan"].as_str().unwrap_or_default(), PLAN_LEN),
            },
            Vec::new(),
        ),
        _ => {
            let (always, updates) = always(&payload["permission_suggestions"]);
            let kind = AskKind::Tool {
                tool: tool.to_owned(),
                description: input["description"].as_str().map(str::to_owned),
                input: fields(&input),
                always,
            };
            (kind, updates)
        }
    };
    (kind, input, updates)
}

fn questions(input: &Value) -> Vec<Question> {
    input["questions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|q| Question {
            question: q["question"].as_str().unwrap_or_default().to_owned(),
            header: q["header"].as_str().unwrap_or_default().to_owned(),
            options: q["options"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|o| Choice {
                    label: o["label"].as_str().unwrap_or_default().to_owned(),
                    description: o["description"].as_str().unwrap_or_default().to_owned(),
                })
                .collect(),
            multi_select: q["multiSelect"].as_bool().unwrap_or(false),
        })
        .collect()
}

/// The tool's arguments as display text, one entry per top-level field.
fn fields(input: &Value) -> Vec<(String, String)> {
    let Some(map) = input.as_object() else {
        return Vec::new();
    };
    map.iter()
        .filter(|(key, _)| *key != "description")
        .take(MAX_FIELDS)
        .map(|(key, value)| {
            let text = match value {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            (key.clone(), truncate(&text, FIELD_LEN))
        })
        .collect()
}

/// What "always allow" allows, and the permission updates it applies: the
/// suggested allow rules (with any suggested directories), else a
/// suggested switch to accepting edits.
fn always(suggestions: &Value) -> (Option<String>, Vec<Value>) {
    let list = suggestions
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let rules: Vec<&Value> = list
        .iter()
        .filter(|s| s["type"] == "addRules" && s["behavior"] == "allow")
        .collect();
    if !rules.is_empty() {
        let label = rules
            .iter()
            .flat_map(|s| s["rules"].as_array().into_iter().flatten())
            .filter_map(|r| {
                let tool = r["toolName"].as_str()?;
                Some(match r["ruleContent"].as_str() {
                    Some(content) => format!("{tool}({content})"),
                    None => tool.to_owned(),
                })
            })
            .collect::<Vec<_>>()
            .join(", ");
        let updates = list
            .iter()
            .filter(|s| s["type"] == "addDirectories" || rules.contains(s))
            .cloned()
            .collect();
        return (Some(label).filter(|l| !l.is_empty()), updates);
    }
    match list
        .iter()
        .find(|s| s["type"] == "setMode" && s["mode"] == "acceptEdits")
    {
        Some(mode) => (Some("all edits this session".into()), vec![mode.clone()]),
        None => (None, Vec::new()),
    }
}

/// An answer from the web UI, the CLI or a notification button.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Answer {
    /// Allows the tool call or approves the plan.
    Allow,
    /// Without a message Claude stops and waits, like the terminal's No;
    /// with one it carries on with that feedback.
    Deny {
        #[serde(default)]
        #[ts(optional)]
        message: Option<String>,
    },
    /// Allows the call and applies the suggested permission updates.
    Always,
    /// Question text → chosen label(s) or free text; multi-select labels
    /// joined with ", ".
    #[serde(rename = "answer")]
    Choose { answers: BTreeMap<String, String> },
    /// The owner's yes to a project a session asked for
    /// ([`AskKind::Project`]); `Allow` is the same with nothing set, `Deny`
    /// refuses.
    Project {
        /// The added project is private from the start.
        #[serde(default)]
        #[ts(optional)]
        private: Option<bool>,
        /// A restored project gets the notes archived at its removal back
        /// (the default) or comes back without them.
        #[serde(default)]
        #[ts(optional)]
        notes: Option<bool>,
    },
}

impl Answer {
    /// The notification button `action` on an ask: `allow`, `deny`,
    /// `always`, or `o<N>` for option N of a single question.
    pub fn from_button(kind: &AskKind, action: &str) -> Option<Self> {
        match action {
            "allow" => Some(Self::Allow),
            "deny" => Some(Self::Deny { message: None }),
            "always" => Some(Self::Always),
            _ => {
                let n: usize = action.strip_prefix('o')?.parse().ok()?;
                let AskKind::Question { questions } = kind else {
                    return None;
                };
                let [q] = questions.as_slice() else {
                    return None;
                };
                let label = &q.options.get(n)?.label;
                Some(Self::Choose {
                    answers: BTreeMap::from([(q.question.clone(), label.clone())]),
                })
            }
        }
    }

    /// A denial without feedback stops Claude: the turn ends.
    pub fn interrupts(&self) -> bool {
        matches!(self, Self::Deny { message } if message.as_deref().is_none_or(|m| m.trim().is_empty()))
    }

    /// Short name for the stored `answered` event.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Deny { .. } => "deny",
            Self::Always => "always",
            Self::Choose { .. } => "answer",
            Self::Project { .. } => "project",
        }
    }
}

/// The PermissionRequest `decision` for `answer`, or why it doesn't fit
/// the ask.
pub fn decision(
    kind: &AskKind,
    input: &Value,
    updates: &[Value],
    answer: &Answer,
) -> Result<Value, String> {
    if let Answer::Deny { message } = answer {
        return Ok(match message.as_deref().map(str::trim) {
            Some(m) if !m.is_empty() => json!({
                "behavior": "deny",
                "message": format!("{DENIED_SAYING}{}", truncate(m, ANSWER_LEN)),
            }),
            _ => json!({ "behavior": "deny", "message": DENIED, "interrupt": true }),
        });
    }
    match (kind, answer) {
        (AskKind::Tool { .. }, Answer::Allow) => Ok(json!({ "behavior": "allow" })),
        (AskKind::Tool { .. }, Answer::Always) if !updates.is_empty() => {
            Ok(json!({ "behavior": "allow", "updatedPermissions": updates }))
        }
        (AskKind::Tool { .. }, Answer::Always) => Err("this prompt offers no always-allow".into()),
        // NOTE: ExitPlanMode needs updatedInput paired with allow
        (AskKind::Plan { .. }, Answer::Allow) => {
            Ok(json!({ "behavior": "allow", "updatedInput": input }))
        }
        (AskKind::Question { questions }, Answer::Choose { answers }) => {
            check_answers(questions, answers)?;
            let mut updated = input.clone();
            updated["answers"] = json!(answers);
            Ok(json!({ "behavior": "allow", "updatedInput": updated }))
        }
        (AskKind::Question { .. }, _) => Err("answer the questions".into()),
        _ => Err("that answer doesn't fit this prompt".into()),
    }
}

fn check_answers(questions: &[Question], answers: &BTreeMap<String, String>) -> Result<(), String> {
    if let Some(extra) = answers
        .keys()
        .find(|k| !questions.iter().any(|q| &q.question == *k))
    {
        return Err(format!("no question {extra:?}"));
    }
    for q in questions {
        match answers.get(&q.question).map(|a| a.trim()) {
            None | Some("") => return Err(format!("{:?} has no answer", q.question)),
            Some(a) if a.len() > ANSWER_LEN => {
                return Err(format!("answers are at most {ANSWER_LEN} bytes"));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
