//! Claude Code as ccdash runs it for a question of its own (`usage`,
//! `models`): no session anyone works in, so nothing of it may show up as
//! one.

use anyhow::{Context, Result};
use tokio::process::Command;

/// Keeps the process out of the telemetry, which would count it as time
/// Claude worked. NOTE: the owner's settings turn the export on in `env`,
/// which wins over the variables of the process but not over `--settings`.
const SILENT: [&str; 2] = [
    "--settings",
    r#"{"env":{"CLAUDE_CODE_ENABLE_TELEMETRY":"0"}}"#,
];

/// `command` (the program and its first arguments) with `args`, in safe
/// mode: no hooks, plugins or memory.
///
/// # Errors
///
/// `command` is empty.
pub fn question(command: &[String], args: &[&str]) -> Result<Command> {
    let (program, first) = command.split_first().context("empty command")?;
    let mut question = Command::new(crate::util::program(program));
    question
        .args(first)
        .args(args)
        .args(SILENT)
        .current_dir(std::env::temp_dir())
        .env("CLAUDE_CODE_SAFE_MODE", "1")
        .env("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1")
        .env_remove("CLAUDECODE");
    Ok(question)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_keeps_out_of_the_telemetry() {
        let command = ["claude".to_owned(), "--debug".to_owned()];
        let question = question(&command, &["-p", "/usage"]).unwrap();
        let args: Vec<_> = question
            .as_std()
            .get_args()
            .map(|a| a.to_str().unwrap())
            .collect();
        assert_eq!(args[..4], ["--debug", "-p", "/usage", "--settings"]);
        let settings: serde_json::Value = serde_json::from_str(args[4]).unwrap();
        assert_eq!(settings["env"]["CLAUDE_CODE_ENABLE_TELEMETRY"], "0");
        assert!(super::question(&[], &[]).is_err());
    }
}
