//! The transcripts of the demo's ended sessions, as Claude Code would have
//! written them and the machines sent them in: what the earlier sessions
//! and the search over them are read from.

use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::Connection;
use serde_json::{Value, json};

use super::{
    script::HISTORY,
    timeline::{self, cwd},
};
use crate::sync::hub::{Put, Tree, put};

/// Writes one file per session of the history into `dir` (the hub's
/// `sync.dir`) and its index into `store`.
///
/// # Errors
///
/// A file or the index cannot be written.
pub fn write(store: &Path, dir: &Path, now: i64) -> Result<()> {
    let mut conn = crate::store::open_writer(store)?;
    let tree = Tree::open(dir)?;
    for s in HISTORY {
        let built = timeline::build(s, now - s.ago_min * 60_000, None);
        let mut lines = vec![json!({"type": "ai-title", "aiTitle": s.title})];
        for e in &built.envelopes {
            lines.extend(lines_of(s.model.0, &cwd(s), e.ts, &e.payload)?);
        }
        send(&mut conn, &tree, s.host, s.id, &cwd(s), &lines, built.end)?;
    }
    Ok(())
}

/// The transcript's lines for what a hook told at `ts`.
fn lines_of(model: &str, cwd: &str, ts: i64, told: &Value) -> Result<Vec<Value>> {
    let at = jiff::Timestamp::from_millisecond(ts)
        .context("a time of the demo's")?
        .to_string();
    let line = |kind: &str, message: Value| {
        json!({"type": kind, "timestamp": at, "cwd": cwd, "gitBranch": "main",
            "version": "2.1.312", "entrypoint": "cli", "message": message})
    };
    let says = |block: Value| {
        line(
            "assistant",
            json!({"role": "assistant", "model": model, "content": [block]}),
        )
    };
    let text = |of: &Value| json!({"type": "text", "text": of});
    Ok(match told["hook_event_name"].as_str().unwrap_or_default() {
        "UserPromptSubmit" => {
            let mut prompt = line("user", json!({"role": "user", "content": told["prompt"]}));
            prompt["promptSource"] = json!("typed");
            vec![prompt]
        }
        "MessageDisplay" => vec![says(text(&told["delta"]))],
        "Stop" => vec![says(text(&told["last_assistant_message"]))],
        "PostToolUse" => {
            let id = format!("toolu_{ts}");
            let output = told["tool_response"]["stdout"].as_str().unwrap_or("");
            vec![
                says(
                    json!({"type": "tool_use", "id": id, "name": told["tool_name"],
                    "input": told["tool_input"]}),
                ),
                line(
                    "user",
                    json!({"role": "user", "content": [
                        {"type": "tool_result", "tool_use_id": id, "content": output}]}),
                ),
            ]
        }
        _ => Vec::new(),
    })
}

fn send(
    conn: &mut Connection,
    tree: &Tree,
    host: &str,
    id: &str,
    cwd: &str,
    lines: &[Value],
    at: i64,
) -> Result<()> {
    let mut data = Vec::new();
    for line in lines {
        serde_json::to_writer(&mut data, line)?;
        data.push(b'\n');
    }
    let path = format!("projects/{}/{id}.jsonl", cwd.replace('/', "-"));
    match put(conn, tree, host, &path, 0, 0, &data, Some(at), at)? {
        Put::Done(_) => Ok(()),
        Put::Refused(_) => bail!("{path} was there already"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::{
        catalog::{Catalog, PAST, Query, list},
        demo::script::{ROOT, WORKSPACES},
        list::List,
        util::now_ms,
        visibility::Sight,
        workspace::Workspaces,
    };

    #[test]
    fn every_ended_session_is_an_earlier_one_with_its_chat() {
        let dir = std::env::temp_dir().join(format!("ccdash-demo-past-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = dir.join("ccdash.db");
        let now = now_ms();
        write(&store, &dir.join("claude"), now).unwrap();
        let catalog = Catalog::open(&dir.join("catalog.db"), &store).unwrap();
        catalog.pass_now(&dir.join("claude"));
        let dirs: Vec<String> = WORKSPACES.iter().map(|w| format!("{ROOT}/{w}")).collect();
        let own = Query {
            own: true,
            ..Query::default()
        };
        let found = |text: &str| {
            list(
                &catalog.reader().unwrap(),
                &Workspaces::new(&dirs, ""),
                &HashSet::new(),
                &own,
                &List::asked(&PAST, &[("q", text), ("limit", "100")]),
                &Sight::everything(),
                now,
            )
            .unwrap()
            .page
        };
        let all = found("");
        assert_eq!(all.total, HISTORY.len());
        let first = &HISTORY[0];
        let listed = all.items.iter().find(|s| s.id == first.id).unwrap();
        assert_eq!(listed.title.as_deref(), Some(first.title));
        assert_eq!(listed.prompts as usize, first.turns.len());
        assert!(listed.workspace.is_some() && listed.project.is_some());
        // a word of a reply finds its session
        let reply = first.turns[0].reply.split_whitespace().next().unwrap();
        assert!(found(reply).items.iter().any(|s| s.id == first.id));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
