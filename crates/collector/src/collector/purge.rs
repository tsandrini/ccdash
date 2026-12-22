//! Deleting a private chat from its machine once it ended: what Claude
//! Code wrote of it under its config dir, and the collector's own copies.
//!
//! Claude Code writes a transcript for every interactive session (there is
//! no switch for that outside `--print`), so a private chat is written like
//! any other while it runs and deleted here at its end. What stays is
//! Claude Code's own config file (`~/.claude.json` keeps the last session's
//! id and counters), the files the chat changed, and what Anthropic keeps.
//!
//! The ids of private chats not purged yet are kept (ids only) in
//! `private-chats.json`, so a chat whose machine went down mid-chat is
//! purged at the collector's next start.

use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use tracing::warn;

use crate::{fsx, paths};

/// What a purge removed.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Purged {
    /// Files and directories deleted.
    pub removed: usize,
    /// Lines taken out of the prompt history.
    pub history_lines: usize,
}

/// Deletes what Claude Code (under `claude`, its config dir) and the
/// collector (under `state`, its state dir) keep of the session `id`, a
/// background job `short` too. Safe to repeat: what is gone is skipped.
pub fn purge(claude: &Path, state: &Path, id: &str, short: Option<&str>) -> Result<Purged> {
    anyhow::ensure!(paths::plain_session_id(id), "not a session id: {id:?}");
    let mut purged = Purged {
        removed: crate::media::drop_session(state, id),
        ..Purged::default()
    };
    let mut gone = |path: PathBuf| {
        let result = if path.is_dir() {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
        match result {
            Ok(()) => purged.removed += 1,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => warn!("purging {}: {e}", path.display()),
        }
    };
    let mut plans = BTreeSet::new();
    if let Ok(dirs) = fs::read_dir(claude.join("projects")) {
        for dir in dirs.flatten() {
            let transcript = dir.path().join(format!("{id}.jsonl"));
            if let Ok(text) = fs::read_to_string(&transcript) {
                plans.extend(plans_in(&text));
            }
            gone(transcript);
            gone(dir.path().join(id));
        }
    }
    for plan in plans {
        gone(claude.join("plans").join(plan));
    }
    for dir in ["file-history", "tasks", "session-env", "todos"] {
        gone(claude.join(dir).join(id));
    }
    if let Ok(files) = fs::read_dir(claude.join("telemetry")) {
        for file in files.flatten() {
            if file.file_name().to_string_lossy().contains(id) {
                gone(file.path());
            }
        }
    }
    if let Some(short) = short.filter(|s| paths::plain_session_id(s)) {
        gone(claude.join("jobs").join(short));
        let job = state.join("launch").join(format!("{short}.job"));
        if let Ok(nonce) = fs::read_to_string(&job) {
            let nonce = nonce.trim();
            if paths::plain_session_id(nonce) {
                gone(state.join("launch").join(format!("{nonce}.json")));
            }
        }
        gone(job);
    }
    let (lines, pastes) = drop_history(&claude.join("history.jsonl"), id)?;
    purged.history_lines = lines;
    for hash in pastes {
        gone(claude.join("paste-cache").join(format!("{hash}.txt")));
    }
    Ok(purged)
}

/// The plan files a transcript names (`…/.claude/plans/<name>.md`).
fn plans_in(text: &str) -> BTreeSet<String> {
    let mut plans = BTreeSet::new();
    for (at, _) in text.match_indices("/plans/") {
        let name: String = text[at + "/plans/".len()..]
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .collect();
        if name.ends_with(".md") && !name.starts_with('.') {
            plans.insert(name);
        }
    }
    plans
}

/// Takes the session's lines out of the prompt history, rewriting it in
/// place of itself; how many went, and the pasted contents they named.
fn drop_history(path: &Path, id: &str) -> Result<(usize, Vec<String>)> {
    let Ok(text) = fs::read_to_string(path) else {
        return Ok((0, Vec::new()));
    };
    let mut kept = String::with_capacity(text.len());
    let (mut dropped, mut pastes) = (0, Vec::new());
    for line in text.split_inclusive('\n') {
        let entry: Option<serde_json::Value> = serde_json::from_str(line.trim_end()).ok();
        if let Some(entry) = entry.filter(|e| e["sessionId"] == id) {
            dropped += 1;
            if let Some(pasted) = entry["pastedContents"].as_object() {
                pastes.extend(
                    pasted
                        .values()
                        .filter_map(|p| p["contentHash"].as_str())
                        .filter(|h| h.chars().all(|c| c.is_ascii_hexdigit()))
                        .map(str::to_owned),
                );
            }
        } else {
            kept.push_str(line);
        }
    }
    if dropped == 0 {
        return Ok((0, pastes));
    }
    // NOTE: Claude Code appends to it while it runs: what came since the read is kept
    let now = fs::read_to_string(path)?;
    if let Some(after) = now.get(text.len()..) {
        kept.push_str(after);
    }
    let tmp = path.with_extension("jsonl.ccdash-purge");
    {
        let mut file = fs::File::create(&tmp).with_context(|| format!("{}", tmp.display()))?;
        file.write_all(kept.as_bytes())?;
        file.sync_all()?;
    }
    #[cfg(unix)]
    if let Ok(meta) = fs::metadata(path) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fsx::set_mode(&tmp, meta.permissions().mode() & 0o777);
    }
    fs::rename(&tmp, path)?;
    Ok((dropped, pastes))
}

/// Where the ids of private chats not purged yet are kept.
pub fn pending_file() -> PathBuf {
    paths::state_dir().join("private-chats.json")
}

/// The ids kept in `file`.
pub fn pending(file: &Path) -> BTreeSet<String> {
    fs::read(file)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Keeps `ids` in `file`, owner-only.
pub fn keep_pending(file: &Path, ids: &BTreeSet<String>) {
    let write = || -> Result<()> {
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(file, serde_json::to_vec(ids)?)?;
        fsx::set_mode(file, 0o600)?;
        Ok(())
    };
    if let Err(e) = write() {
        warn!("keeping the private chats' ids: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ID: &str = "7c1f2a90-1111-4c2e-9b1a-0123456789ab";
    const OTHER: &str = "0e4d6c21-2222-4c2e-9b1a-0123456789ab";

    #[test]
    fn a_private_chat_leaves_nothing_named_by_it() {
        let root = std::env::temp_dir().join(format!("ccdash-purge-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (claude, state) = (root.join("claude"), root.join("state"));
        let project = claude.join("projects/-home-me-work-secret");
        for dir in [
            project.join(ID).join("subagents"),
            claude.join("file-history").join(ID),
            claude.join("tasks").join(ID),
            claude.join("plans"),
            claude.join("paste-cache"),
            claude.join("jobs/7c1f2a90"),
            state.join("launch"),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(
            project.join(format!("{ID}.jsonl")),
            r#"{"plan":"/home/me/.claude/plans/quiet-river.md"}"#,
        )
        .unwrap();
        fs::write(project.join(format!("{OTHER}.jsonl")), "{}\n").unwrap();
        fs::write(project.join(ID).join("subagents/a.jsonl"), "{}").unwrap();
        fs::write(claude.join("plans/quiet-river.md"), "plan").unwrap();
        fs::write(claude.join("plans/other.md"), "plan").unwrap();
        fs::write(claude.join("paste-cache/abc123.txt"), "pasted").unwrap();
        fs::write(claude.join("paste-cache/ffff00.txt"), "kept").unwrap();
        fs::write(state.join("launch/7c1f2a90.job"), "deadbeef").unwrap();
        fs::write(state.join("launch/deadbeef.json"), "{}").unwrap();
        let history = [
            json!({"display": "keep me", "sessionId": OTHER, "pastedContents": {}}),
            json!({"display": "salary?", "sessionId": ID,
                "pastedContents": {"1": {"id": 1, "type": "text", "contentHash": "abc123"}}}),
            json!({"display": "also kept", "sessionId": OTHER}),
        ]
        .iter()
        .map(|l| format!("{l}\n"))
        .collect::<String>();
        fs::write(claude.join("history.jsonl"), history).unwrap();

        let purged = purge(&claude, &state, ID, Some("7c1f2a90")).unwrap();
        assert_eq!(purged.history_lines, 1);
        assert!(!project.join(format!("{ID}.jsonl")).exists());
        assert!(!project.join(ID).exists());
        assert!(!claude.join("file-history").join(ID).exists());
        assert!(!claude.join("tasks").join(ID).exists());
        assert!(!claude.join("plans/quiet-river.md").exists());
        assert!(!claude.join("paste-cache/abc123.txt").exists());
        assert!(!claude.join("jobs/7c1f2a90").exists());
        assert!(!state.join("launch/deadbeef.json").exists());
        assert!(!state.join("launch/7c1f2a90.job").exists());
        // NOTE: everything else stays as it was
        assert!(project.join(format!("{OTHER}.jsonl")).exists());
        assert!(claude.join("plans/other.md").exists());
        assert!(claude.join("paste-cache/ffff00.txt").exists());
        let left = fs::read_to_string(claude.join("history.jsonl")).unwrap();
        assert!(!left.contains(ID) && left.contains("keep me") && left.contains("also kept"));
        assert_eq!(left.lines().count(), 2);

        let again = purge(&claude, &state, ID, Some("7c1f2a90")).unwrap();
        assert_eq!(again, Purged::default(), "a second purge finds nothing");
        assert!(purge(&claude, &state, "../etc", None).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pending_ids_survive_a_restart() {
        let file = std::env::temp_dir().join(format!("ccdash-pending-{}.json", std::process::id()));
        let ids: BTreeSet<String> = [ID.to_owned()].into();
        keep_pending(&file, &ids);
        assert_eq!(pending(&file), ids);
        let _ = fs::remove_file(&file);
        assert!(pending(&file).is_empty());
    }
}
