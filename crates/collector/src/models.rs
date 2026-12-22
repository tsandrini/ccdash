//! Asks this machine's Claude Code which models a session can run on, for
//! the start sheet: the list follows the installed version, the account and
//! the user's `availableModels`. The question is the `initialize` request
//! the Agent SDK opens a session with, whose answer carries what its
//! `supportedModels()` returns (code.claude.com/docs/en/agent-sdk/typescript).
//! No prompt follows, so no model request is made; safe mode keeps hooks,
//! plugins and memory out, and nothing is saved.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::Value;
use tokio::{process::Command, sync::mpsc};
use tracing::warn;

use crate::{
    actions::{EFFORTS, valid_model},
    collector::LocalCmd,
    model::HostModel,
};

/// How often Claude Code is asked again: an update or another account
/// changes the answer under a running collector.
pub const EVERY: Duration = Duration::from_secs(600);

/// The most models taken of an answer.
const MOST: usize = 64;

const ARGS: [&str; 8] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--strict-mcp-config",
    "--no-session-persistence",
];

const ASK: &str = concat!(
    r#"{"type":"control_request","request_id":"models","request":{"subtype":"initialize"}}"#,
    "\n"
);

/// Asks `command` (`[launch] command`, what sessions are started with) now
/// and then `every` so often. A failure is logged once and leaves the hub
/// with the last answer.
pub async fn run(command: Vec<String>, every: Duration, tx: mpsc::Sender<LocalCmd>) {
    let mut ticker = tokio::time::interval(every);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_error = None;
    loop {
        ticker.tick().await;
        match poll(&command).await {
            Ok(models) => {
                last_error = None;
                if tx.send(LocalCmd::Models(models)).await.is_err() {
                    return;
                }
            }
            Err(e) => {
                let message = format!("{e:#}");
                if last_error.as_ref() != Some(&message) {
                    warn!("claude models: {message}");
                    last_error = Some(message);
                }
            }
        }
    }
}

async fn poll(command: &[String]) -> Result<Vec<HostModel>> {
    let (program, args) = command.split_first().context("empty launch command")?;
    let output = crate::util::answer_within(
        Command::new(crate::util::program(program))
            .args(args)
            .args(ARGS)
            .current_dir(std::env::temp_dir())
            .env("CLAUDE_CODE_SAFE_MODE", "1")
            .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1")
            .env_remove("CLAUDECODE"),
        ASK.as_bytes(),
        Duration::from_secs(60),
    )
    .await
    .context("timed out")?
    .with_context(|| format!("running {program}"))?;
    if !output.status.success() {
        bail!(
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    parse(&output.stdout)
}

/// The models in Claude Code's answer, in its order. Left out: `default`,
/// which names the account's default and not what a session without
/// `--model` runs on (the settings' `model` goes first), and any name a
/// launch would refuse.
///
/// # Errors
///
/// `stdout` has no answer, the answer is an error, or it lists no models.
pub fn parse(stdout: &[u8]) -> Result<Vec<HostModel>> {
    let answer = stdout
        .split(|b| *b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find(|message| message["type"] == "control_response")
        .context("no answer in the output")?;
    let response = &answer["response"];
    if response["subtype"] == "error" {
        bail!(
            "refused: {}",
            response["error"].as_str().unwrap_or("no reason given")
        );
    }
    let models: Vec<HostModel> = response
        .pointer("/response/models")
        .and_then(Value::as_array)
        .context("no models in the answer")?
        .iter()
        .filter_map(model)
        .take(MOST)
        .collect();
    if models.is_empty() {
        bail!("the answer lists no model a session can start on");
    }
    Ok(models)
}

fn model(row: &Value) -> Option<HostModel> {
    let text = |key: &str| row[key].as_str().filter(|s| !s.is_empty());
    let value = text("value").filter(|v| *v != "default" && valid_model(v))?;
    let offered = row["supportedEffortLevels"].as_array();
    Some(HostModel {
        value: value.to_owned(),
        resolved: text("resolvedModel")
            .filter(|name| valid_model(name))
            .map(str::to_owned),
        label: text("displayName").unwrap_or(value).to_owned(),
        description: text("description").unwrap_or_default().to_owned(),
        efforts: offered
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|level| EFFORTS.contains(level))
            .map(str::to_owned)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Claude Code's answer (2.1.354) with `models`, after a line of another
    /// kind.
    fn answer(models: Value) -> String {
        let answer = json!({"type": "control_response", "response": {
            "subtype": "success", "request_id": "models",
            "response": {"commands": [], "models": models},
        }});
        format!(
            "{}\n{answer}\n",
            json!({"type": "system", "subtype": "ui_invalidate"})
        )
    }

    #[test]
    fn takes_the_aliases_and_the_versions_in_order() {
        let models = parse(
            answer(json!([
                {
                    "value": "default", "resolvedModel": "claude-opus-5-5",
                    "displayName": "Default (recommended)", "description": "Opus 5.5",
                },
                {
                    "value": "opus", "resolvedModel": "claude-opus-5-6",
                    "displayName": "Opus 5.6", "description": "For complex work",
                    "supportsEffort": true, "supportedEffortLevels": ["low", "max", "ultra"],
                },
                {
                    "value": "claude-haiku-4-5-20251001",
                    "resolvedModel": "claude-haiku-4-5-20251001",
                    "displayName": "Haiku 4.5", "description": "Fastest", "overflow": true,
                },
            ]))
            .as_bytes(),
        )
        .unwrap();
        assert_eq!(
            models,
            [
                HostModel {
                    value: "opus".into(),
                    resolved: Some("claude-opus-5-6".into()),
                    label: "Opus 5.6".into(),
                    description: "For complex work".into(),
                    // NOTE: a level the hub refuses is not offered
                    efforts: vec!["low".into(), "max".into()],
                },
                HostModel {
                    value: "claude-haiku-4-5-20251001".into(),
                    resolved: Some("claude-haiku-4-5-20251001".into()),
                    label: "Haiku 4.5".into(),
                    description: "Fastest".into(),
                    efforts: Vec::new(),
                },
            ]
        );
    }

    #[test]
    fn a_bare_row_is_a_model_and_a_name_no_launch_takes_is_none() {
        let rows = json!([{"value": "sonnet"}, {"value": "--help"}, {"value": "arn:aws:x"}, {}]);
        let models = parse(answer(rows).as_bytes()).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(
            (&*models[0].value, &*models[0].label, &models[0].resolved),
            ("sonnet", "sonnet", &None)
        );
    }

    #[test]
    fn no_list_is_an_error_that_says_why() {
        let why = |stdout: &str| parse(stdout.as_bytes()).unwrap_err().to_string();
        assert_eq!(why(""), "no answer in the output");
        assert_eq!(
            why(
                r#"{"type":"control_response","response":{"subtype":"error","error":"not logged in"}}"#
            ),
            "refused: not logged in"
        );
        assert_eq!(
            why(r#"{"type":"control_response","response":{"subtype":"success","response":{}}}"#),
            "no models in the answer"
        );
        assert_eq!(
            why(&answer(json!([{"value": "default"}]))),
            "the answer lists no model a session can start on"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_question_reaches_the_command_and_a_failure_its_reason() {
        let sh = |script: &str| ["sh", "-c", script].map(String::from).to_vec();
        // the stand-in answers only what it was asked
        let list = answer(json!([{"value": "opus"}]));
        let asked = sh(&format!(
            "read -r ask; case $ask in *'\"subtype\":\"initialize\"'*) printf '%s' '{list}';; esac"
        ));
        assert_eq!(poll(&asked).await.unwrap()[0].value, "opus");

        let failed = poll(&sh("echo 'no login' >&2; exit 3")).await.unwrap_err();
        assert_eq!(failed.to_string(), "exit status: 3: no login");
        let missing = poll(&["/nonexistent/claude".to_owned()]).await;
        let why = missing.unwrap_err().to_string();
        assert_eq!(why, "running /nonexistent/claude");
    }
}
