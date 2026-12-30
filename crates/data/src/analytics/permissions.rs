//! What asks you for permission, grouped by the allow rule that would cover
//! it, and how you answered. Hooks don't report the answer: a call of the
//! asked tool right after counts as allowed, anything else as denied.
//! Questions (`AskUserQuestion`) and plan approvals are counted apart.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;

use super::{SessionEvents, percentile};
use crate::{TS, command, event::Event, model::Activity};

const TOP_RULES: usize = 20;

#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Permissions {
    pub asks: u32,
    pub allowed: u32,
    pub denied: u32,
    pub median_answer_ms: Option<i64>,
    pub questions: u32,
    pub median_question_ms: Option<i64>,
    pub plans: u32,
    pub plans_approved: u32,
    /// Tool calls auto mode refused, by tool.
    pub blocked: Vec<(String, u32)>,
    /// Most asked first.
    pub rules: Vec<RuleStat>,
}

#[derive(Debug, Default, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct RuleStat {
    /// An allow rule in settings.json syntax.
    pub rule: String,
    pub tool: String,
    pub asks: u32,
    pub allowed: u32,
    pub denied: u32,
    pub median_answer_ms: Option<i64>,
    pub last_at: i64,
    /// What the last ask was about.
    pub example: String,
}

struct Ask {
    at: i64,
    tool: String,
    summary: String,
    answered_at: Option<i64>,
}

#[derive(Default)]
struct Tally {
    out: Permissions,
    answers: Vec<i64>,
    question_answers: Vec<i64>,
    rules: BTreeMap<String, (RuleStat, Vec<i64>)>,
    blocked: HashMap<String, u32>,
}

pub fn permissions(sessions: &[SessionEvents]) -> Permissions {
    let mut tally = Tally::default();
    for session in sessions {
        let mut pending: Option<Ask> = None;
        for ev in &session.events {
            match &ev.event {
                Event::Permission { tool, summary } => {
                    if let Some(ask) = pending.take() {
                        tally.finish(ask, false);
                    }
                    pending = Some(Ask {
                        at: ev.at,
                        tool: tool.clone(),
                        summary: summary.clone(),
                        answered_at: None,
                    });
                }
                Event::Activity {
                    from: Activity::Permission,
                    ..
                } => {
                    if let Some(ask) = &mut pending {
                        ask.answered_at.get_or_insert(ev.at);
                    }
                }
                Event::Tool(call) => {
                    if let Some(ask) = pending.take_if(|ask| ask.tool == call.tool) {
                        tally.finish(ask, true);
                    }
                }
                Event::Prompt { .. } | Event::Reply { .. } | Event::Error { .. } => {
                    if let Some(ask) = pending.take() {
                        tally.finish(ask, false);
                    }
                }
                Event::Denied { tool, .. } => {
                    *tally.blocked.entry(tool.clone()).or_default() += 1;
                }
                _ => {}
            }
        }
        // NOTE: an ask nobody answered yet may still be open
        if let Some(ask) = pending.filter(|a| a.answered_at.is_some()) {
            tally.finish(ask, false);
        }
    }
    tally.done()
}

impl Tally {
    fn finish(&mut self, ask: Ask, allowed: bool) {
        let answer = ask.answered_at.map(|at| at - ask.at);
        match ask.tool.as_str() {
            "AskUserQuestion" => {
                self.out.questions += 1;
                self.question_answers.extend(answer);
            }
            "ExitPlanMode" => {
                self.out.plans += 1;
                self.out.plans_approved += u32::from(allowed);
            }
            tool => {
                self.out.asks += 1;
                if allowed {
                    self.out.allowed += 1;
                } else {
                    self.out.denied += 1;
                }
                self.answers.extend(answer);
                let rule = rule(tool, &ask.summary);
                let (stat, answers) = self.rules.entry(rule.clone()).or_insert_with(|| {
                    (
                        RuleStat {
                            rule,
                            tool: tool.to_owned(),
                            ..RuleStat::default()
                        },
                        Vec::new(),
                    )
                });
                stat.asks += 1;
                if allowed {
                    stat.allowed += 1;
                } else {
                    stat.denied += 1;
                }
                if ask.at >= stat.last_at {
                    stat.last_at = ask.at;
                    stat.example = ask.summary;
                }
                answers.extend(answer);
            }
        }
    }

    fn done(mut self) -> Permissions {
        self.answers.sort_unstable();
        self.question_answers.sort_unstable();
        self.out.median_answer_ms = percentile(&self.answers, 50);
        self.out.median_question_ms = percentile(&self.question_answers, 50);
        let mut rules: Vec<RuleStat> = self
            .rules
            .into_values()
            .map(|(mut stat, mut answers)| {
                answers.sort_unstable();
                stat.median_answer_ms = percentile(&answers, 50);
                stat
            })
            .collect();
        rules.sort_by(|a, b| b.asks.cmp(&a.asks).then_with(|| b.last_at.cmp(&a.last_at)));
        rules.truncate(TOP_RULES);
        self.out.rules = rules;
        let mut blocked: Vec<(String, u32)> = self.blocked.into_iter().collect();
        blocked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.out.blocked = blocked;
        self.out
    }
}

/// The allow rule covering `tool` called on `summary`
/// (code.claude.com/docs/en/permissions).
fn rule(tool: &str, summary: &str) -> String {
    match tool {
        "Bash" => {
            let command = command::parse(summary);
            if command.prefix.is_empty() {
                "Bash".to_owned()
            } else {
                command.rule()
            }
        }
        // NOTE: Write and NotebookEdit are checked against Edit rules
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => format!("Edit({})", path_rule(summary)),
        "Read" => format!("Read({})", path_rule(summary)),
        "WebFetch" => host(summary).map_or_else(
            || "WebFetch".to_owned(),
            |host| format!("WebFetch(domain:{host})"),
        ),
        tool => tool.to_owned(),
    }
}

/// Files under the path's directory: relative paths anchor at the working
/// directory, absolute ones take a leading `//`.
fn path_rule(path: &str) -> String {
    let dir = path.rsplit_once('/').map(|(dir, _)| dir);
    match (path.starts_with('/'), dir) {
        (true, Some(dir)) => format!("/{dir}/**"),
        (false, Some(dir)) => format!("{dir}/**"),
        (_, None) => path.to_owned(),
    }
}

fn host(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.split(':').next()?;
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests;
