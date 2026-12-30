//! The knowledge tools a session calls through `ccdash channel`: their MCP
//! definitions, the turning of arguments into hub calls, and the text a
//! tool answers with.

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::{Hit, NoteKind, NoteOp, NoteView, Priority, Query, Status, Written, ymd};
use crate::{
    harness::Proposal,
    protocol::{Call, Injection, Reply, Who},
    util::truncate,
};

/// Tool names, in the order `tools/list` shows them.
#[cfg(any(test, feature = "testing"))]
pub const NAMES: [&str; 17] = [
    "recall",
    "remember",
    "verify",
    "issue_add",
    "issue_update",
    "progress",
    "doc_write",
    "report_publish",
    "file_show",
    "tell_session",
    "claim",
    "release",
    "harness_propose",
    "project_request",
    "worktree_new",
    "worktree_list",
    "worktree_remove",
];

/// A request's reason is cut to this.
const MAX_WHY: usize = 300;

/// Whether `name` is a tool that waits for the owner, so for minutes
/// ([`crate::protocol::REQUEST_BUDGET_MS`]) and not for the hub alone.
pub fn waits_for_owner(name: &str) -> bool {
    name == "project_request"
}

/// Whether `name` is a tool that sends a file to the hub, a video perhaps:
/// it takes as long as the upload does.
pub fn sends_a_file(name: &str) -> bool {
    name == "file_show"
}

/// Whether `name` is a tool the channel runs itself, on this machine,
/// instead of handing it to the hub.
pub fn is_local(name: &str) -> bool {
    name.starts_with("worktree_")
}

/// The `tools/list` entries.
pub fn definitions() -> Vec<Value> {
    let string = |desc: &str| json!({ "type": "string", "description": desc });
    let slug = |desc: &str| json!({ "type": "string", "description": format!("{desc} Lowercase words joined with '-'."), "pattern": "^[a-z0-9][a-z0-9._-]*$" });
    vec![
        json!({
            "name": "recall",
            "description": "Search this workspace's knowledge in ccdash (memories, issues, progress, docs), \
                or read one note in full by slug (with its links and backlinks). Use it before asking \
                the user about past decisions, quirks or ongoing work. A hit says which of the words it \
                lacks: one that lacks most of them is likely about something else. Reads count as \
                recalls, which keep a memory alive.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": string("Free text to search for: notes with any of its words, or a word that begins so, in the title, slug, summary or body; best first."),
                    "slug": slug("Read this note in full instead of searching."),
                    "kinds": {
                        "type": "array",
                        "items": { "type": "string", "enum": ["memory", "issue", "progress", "doc"] },
                        "description": "Restrict a search to these kinds."
                    },
                    "project": string("Restrict a search to notes of this project (repo directory name)."),
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "Hits to return (default 10)." }
                }
            }
        }),
        json!({
            "name": "remember",
            "description": "Store a durable, non-obvious fact for future sessions in this workspace: dev-env \
                quirks, debugging discoveries, decisions and their reasons, user preferences. Not for \
                anything derivable from the code or specific to this conversation. Writing to an \
                existing slug replaces that memory (last write wins).",
            "inputSchema": {
                "type": "object",
                "required": ["title", "body"],
                "properties": {
                    "title": string("Short title (what it is about)."),
                    "body": string("Markdown. Say what is true, why it matters and how to apply it. Link other notes as [[slug]]."),
                    "summary": string("One line used in indexes and session-start injections; when to recall this."),
                    "slug": slug("Identifier; derived from the title when omitted. Convention: <scope>--<topic>."),
                    "project": string("Repo directory name this applies to; omit for workspace-wide facts (default: the current project). An empty string makes an existing memory workspace-wide."),
                    "supersedes": slug("A memory this one replaces; it is retired with a supersedes link."),
                    "status": { "type": "string", "enum": ["active", "archived"], "description": "Use archived to retire a memory that turned out wrong." }
                }
            }
        }),
        json!({
            "name": "verify",
            "description": "Confirm that a memory is still true (it was checked against reality this session). \
                Resets its stale flag and the 90-day verification clock. Call it when a recalled or \
                injected memory proved right.",
            "inputSchema": {
                "type": "object",
                "required": ["slug"],
                "properties": { "slug": slug("The note.") }
            }
        }),
        json!({
            "name": "issue_add",
            "description": "File an issue for this workspace: a bug, a TODO the user agreed on, a follow-up, \
                a question to settle. Open issues are injected into every new session of the project.",
            "inputSchema": {
                "type": "object",
                "required": ["title"],
                "properties": {
                    "title": string("One line."),
                    "body": string("Markdown details: what, where, how to reproduce or decide. Link notes as [[slug]]."),
                    "project": string("Repo directory name (default: the current project); an empty string files it workspace-wide."),
                    "priority": { "type": "string", "enum": ["low", "normal", "high"] }
                }
            }
        }),
        json!({
            "name": "issue_update",
            "description": "Update an issue: close or reopen it, change its title, body, priority or project, or add a dated comment.",
            "inputSchema": {
                "type": "object",
                "required": ["slug"],
                "properties": {
                    "slug": slug("The issue."),
                    "status": { "type": "string", "enum": ["open", "closed"] },
                    "title": string("New title."),
                    "body": string("Replacement body (markdown)."),
                    "priority": { "type": "string", "enum": ["low", "normal", "high"] },
                    "comment": string("Appended to the body with today's date, e.g. what was done or found."),
                    "project": string("Moves it to this project (a repo directory name); an empty string makes it workspace-wide.")
                }
            }
        }),
        json!({
            "name": "progress",
            "description": "Log progress for this workspace: what landed, what was decided, what is next. \
                A dated entry other sessions and the user see; link it to an issue when it is about one.",
            "inputSchema": {
                "type": "object",
                "required": ["text"],
                "properties": {
                    "text": string("Markdown; the first line becomes the title."),
                    "issue": slug("The issue this progress is on."),
                    "project": string("Repo directory name (default: the current project, or the issue's); an empty string logs it workspace-wide.")
                }
            }
        }),
        json!({
            "name": "doc_write",
            "description": "Create or update a document (a plan, a spec, a runbook) shared by sessions. Updating \
                needs base_version, the version you read (recall returns it); a stale version is refused \
                so nobody's edit is lost silently: re-read, merge, retry.",
            "inputSchema": {
                "type": "object",
                "required": ["slug", "body"],
                "properties": {
                    "slug": slug("The document."),
                    "title": string("Title (default: the first # heading, or the slug)."),
                    "body": string("The whole document, markdown."),
                    "base_version": { "type": "integer", "minimum": 1, "description": "The version this edit is based on; omit only when creating." }
                }
            }
        }),
        json!({
            "name": "report_publish",
            "description": "Publish an HTML report (a page-shaped deliverable: research, a comparison, an \
                audit, a dashboard) to ccdash: the file goes to the hub, where the panel shows it, \
                lists it and downloads it, and a `report` note with your abstract joins the knowledge \
                base. Build the file first with the ccdash:report skill (`ccdash report build`): one \
                self-contained HTML file that fetches nothing from the network. Publishing to an \
                existing slug replaces that report.",
            "inputSchema": {
                "type": "object",
                "required": ["path", "body"],
                "properties": {
                    "path": string("The HTML file on this machine, absolute or relative to the session's directory."),
                    "title": string("The report's title (default: the file's <title>)."),
                    "slug": slug("The report (default: from the title)."),
                    "summary": string("One line for lists and the session-start context: what the report is about, and when it was made."),
                    "body": string("The abstract, markdown: the question the report answers, the key findings and numbers, what the reader should do; what `recall` shows without the HTML. Link notes as [[slug]]."),
                    "project": string("Repo directory name the report belongs to (default: the session's project)."),
                    "date": string("When the report was made, YYYY-MM-DD, for an older file (default: today).")
                }
            }
        }),
        json!({
            "name": "file_show",
            "description": "Show the user a file in ccdash, in this session's chat: a picture large, a sound \
                or a video with a player, a text file as a preview, anything else to download. Use it for \
                what the user should look at, listen to or read: a recording or a video you made or found, \
                a chart, a log worth seeing. A picture you Read is in the chat already: show it only when \
                it is a result. An HTML page is a report (`report_publish`). You get no content back.",
            "inputSchema": {
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": string("The file on this machine, absolute or relative to the session's directory."),
                    "caption": string("One line under it: what it is, or what to look for.")
                }
            }
        }),
        json!({
            "name": "tell_session",
            "description": "Send a message to another running Claude Code session of this workspace. It is \
                handed to that session as context with its next prompt (it never starts a turn there), \
                so use it to hand over a finding, warn about a file you are about to change, or answer \
                a message you got. Name the session by its id (the prefix shown next to it).",
            "inputSchema": {
                "type": "object",
                "required": ["session", "text"],
                "properties": {
                    "session": string("Session id (or unique prefix) of the recipient."),
                    "text": string("The message.")
                }
            }
        }),
        json!({
            "name": "claim",
            "description": "Say what this session is working on so other sessions of the project keep clear: \
                a short description and, when it helps, the files or directories it covers. The other \
                sessions see it with their prompts and get a warning before editing a claimed file. \
                Calling it again replaces the claim; it ends with release, after `until`, or when the \
                session ends.",
            "inputSchema": {
                "type": "object",
                "required": ["what"],
                "properties": {
                    "what": string("What you are working on, in a few words."),
                    "paths": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Files or directories the work touches, relative to the project (a directory covers everything under it); at most 20."
                    },
                    "until": { "type": "integer", "minimum": 1, "maximum": 1440, "description": "Minutes until the claim lapses by itself (default: until released or the session ends)." },
                    "issue": slug("The open issue this work is on (as `recall` lists them); the Projects board shows it in progress with this session."),
                    "project": string("The project this session works on (a repo directory name under the workspace): a session in no project yet is placed there, so its notes default to the project and the project's other sessions are the ones it hears about. A session that is in one stays: only the user moves it. Unknown names are refused.")
                }
            }
        }),
        json!({
            "name": "release",
            "description": "Drop this session's claim once the work it covered is done or handed over.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "harness_propose",
            "description": "Propose a change to one of Claude Code's instructions (rules) or skills that \
                ccdash keeps, or a new one. ccdash writes those files to every machine (`~/.claude` \
                and `<workspace>/.claude`, under `rules/` and `skills/`): never edit them on disk, \
                propose here. The proposal is a draft: the owner reads the difference and publishes or \
                rejects it, and the session hears of it with a later prompt. For a change send `edits` \
                (exact text, as in the file on disk), not whole files; further changes to a proposal \
                that still waits build on it. For a new one send its main file in `files`.",
            "inputSchema": {
                "type": "object",
                "required": ["kind", "name", "why"],
                "properties": {
                    "kind": { "type": "string", "enum": ["instruction", "skill"], "description": "`instruction`: `rules/<name>.md`. `skill`: `skills/<name>/`." },
                    "name": { "type": "string", "description": "The rule's file name without `.md`, or the skill's directory.", "pattern": "^[a-z0-9][a-z0-9._-]*$" },
                    "everywhere": { "type": "boolean", "description": "It is one for every workspace (`~/.claude`), not this workspace's (default: this workspace's)." },
                    "why": string("What changes and why, in one line: the owner reads it with the difference."),
                    "edits": {
                        "type": "array",
                        "description": "Replacements in text files, applied in order.",
                        "items": {
                            "type": "object",
                            "required": ["old", "new"],
                            "properties": {
                                "path": string("Within the skill, `references/api.md` (default: the main file)."),
                                "old": string("The text to replace; it must be in the file exactly once."),
                                "new": string("What takes its place.")
                            }
                        }
                    },
                    "files": {
                        "type": "array",
                        "description": "Whole files, new or in the place of one that is there.",
                        "items": {
                            "type": "object",
                            "required": ["content"],
                            "properties": {
                                "path": string("Within the skill (default: the main file, `SKILL.md` or `<name>.md`)."),
                                "content": string("The file's text."),
                                "executable": { "type": "boolean", "description": "A script that is run." }
                            }
                        }
                    },
                    "remove": { "type": "array", "items": { "type": "string" }, "description": "Files of the skill to take out, by path." }
                }
            }
        }),
        json!({
            "name": "project_request",
            "description": "Ask the owner for a project in ccdash: to add a directory of this workspace as \
                one, to bring back one they removed, or to make a new one (a name that nothing has \
                yet: on the owner's yes this machine makes its directory with an empty git \
                repository, and it is a project). Use it when a write was refused because its \
                project is not one in ccdash and the note belongs there and not to the workspace as \
                a whole, or when the user asks for a new project; never make a project's directory \
                yourself to get it listed. The owner answers in ccdash; this call waits for the \
                answer, up to ten minutes, and a later answer reaches the session with a prompt. \
                After a refusal, do not ask again: write the note workspace-wide or leave it.",
            "inputSchema": {
                "type": "object",
                "required": ["project"],
                "properties": {
                    "project": string("The project's name: a directory under the workspace, or the name of the one to make (letters, digits, '.', '_', '-')."),
                    "why": string("One line the owner reads with the request: what the project is for, or what you want to keep under it.")
                }
            }
        }),
        json!({
            "name": "worktree_new",
            "description": "Make a git worktree to change a repository in, instead of its base checkout: \
                `<project>/.claude/worktrees/<task>` on a branch named after the task (a new one from \
                the repository's HEAD; an existing branch of that name is checked out as it is). The \
                ignored files it needs to run are copied in and direnv is allowed where the base \
                checkout allows it. Use one task name for a piece of work in every repository it \
                touches. A worktree that exists is returned as it is.",
            "inputSchema": {
                "type": "object",
                "required": ["task"],
                "properties": {
                    "task": { "type": "string", "description": "Names the directory and the branch: letters, digits, `-`, `_`, `.`.", "pattern": "^[A-Za-z0-9][A-Za-z0-9._-]*$" },
                    "project": string("The repository's directory name under the session's directory (default: the session's directory itself)."),
                    "base": string("What a new branch starts from: a branch, tag or commit (default: the repository's HEAD).")
                }
            }
        }),
        json!({
            "name": "worktree_list",
            "description": "The git worktrees of the repositories at and directly under this session's directory: \
                branch, uncommitted files, distance from the base checkout, which session had it made.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "worktree_remove",
            "description": "Remove a task's worktree and its branch once its work has landed. One that still \
                holds uncommitted files, or commits the base checkout lacks, is refused: say so to the user \
                instead of discarding anything. So is one that processes run in, which the refusal \
                names: end those this session started, by pid, and leave any other to the user.",
            "inputSchema": {
                "type": "object",
                "required": ["task"],
                "properties": {
                    "task": string("The task whose worktree goes."),
                    "project": string("The repository's directory name under the session's directory (default: the session's directory itself).")
                }
            }
        }),
    ]
}

/// The hub call for a tool invocation.
pub fn call(name: &str, args: &Value, who: Who) -> Result<Call> {
    let text = |key: &str| -> Option<String> {
        args.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    // NOTE: an empty project is an answer, not a missing one: it clears it
    let clearable = |key: &str| -> Option<String> {
        args.get(key)
            .and_then(Value::as_str)
            .map(|s| s.trim().to_owned())
    };
    let need = |key: &str| text(key).ok_or_else(|| anyhow::anyhow!("{key} is required"));
    let priority = |key: &str| -> Result<Option<Priority>> {
        match text(key) {
            None => Ok(None),
            Some(p) => Priority::parse(&p)
                .map(Some)
                .ok_or_else(|| anyhow::anyhow!("priority is low, normal or high, not {p:?}")),
        }
    };
    let op = match name {
        "recall" => {
            let kinds = args["kinds"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|k| NoteKind::parse(k).ok_or_else(|| anyhow::anyhow!("unknown kind {k:?}")))
                .collect::<Result<Vec<_>>>()?;
            let query = Query {
                slug: text("slug"),
                text: text("query"),
                kinds,
                project: text("project"),
                limit: args["limit"].as_u64().map(|l| l as usize),
            };
            if query.slug.is_none() && query.text.is_none() && query.kinds.is_empty() {
                bail!("give a query, a slug or kinds");
            }
            return Ok(Call::Recall { who, query });
        }
        "remember" => NoteOp::Remember {
            title: need("title")?,
            body: need("body")?,
            slug: text("slug"),
            project: clearable("project"),
            summary: text("summary"),
            supersedes: text("supersedes"),
            status: match text("status") {
                None => None,
                Some(s) => Some(
                    Status::parse(&s)
                        .filter(|s| matches!(s, Status::Active | Status::Archived))
                        .ok_or_else(|| anyhow::anyhow!("status is active or archived"))?,
                ),
            },
        },
        "verify" => NoteOp::Verify {
            slug: need("slug")?,
        },
        "issue_add" => NoteOp::IssueAdd {
            title: need("title")?,
            body: text("body"),
            project: clearable("project"),
            priority: priority("priority")?,
        },
        "issue_update" => NoteOp::IssueUpdate {
            slug: need("slug")?,
            status: text("status"),
            title: text("title"),
            body: text("body"),
            priority: priority("priority")?,
            comment: text("comment"),
            project: clearable("project"),
        },
        "progress" => NoteOp::Progress {
            text: need("text")?,
            issue: text("issue"),
            project: clearable("project"),
        },
        "doc_write" => NoteOp::DocWrite {
            slug: need("slug")?,
            title: text("title"),
            body: need("body")?,
            base_version: args["base_version"].as_u64().map(|v| v as u32),
        },
        "tell_session" => {
            return Ok(Call::Tell {
                who,
                to: need("session")?,
                text: need("text")?,
            });
        }
        "claim" => {
            let paths = args["paths"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|p| {
                    p.as_str()
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .map(str::to_owned)
                        .ok_or_else(|| anyhow::anyhow!("paths are non-empty strings"))
                })
                .collect::<Result<Vec<_>>>()?;
            return Ok(Call::Claim {
                who,
                what: need("what")?,
                paths,
                until: args["until"].as_i64(),
                issue: text("issue"),
                project: text("project"),
            });
        }
        "release" => return Ok(Call::Release { who }),
        "harness_propose" => {
            // NOTE: the arguments are the proposal's own fields, texts untouched
            let proposal: Proposal = serde_json::from_value(args.clone())
                .map_err(|e| anyhow::anyhow!("the proposal does not read: {e}"))?;
            if proposal.edits.is_empty() && proposal.files.is_empty() && proposal.remove.is_empty()
            {
                bail!("give edits, files or remove");
            }
            return Ok(Call::HarnessPropose {
                who,
                proposal: Box::new(proposal),
            });
        }
        "project_request" => {
            return Ok(Call::ProjectRequest {
                who,
                project: need("project")?,
                why: text("why").map(|w| truncate(&w, MAX_WHY)),
            });
        }
        _ => bail!("unknown tool {name}"),
    };
    Ok(Call::Note { who, op })
}

/// Whether a call changes something (and so is queued while the hub is
/// unreachable) rather than reads.
pub fn is_write(call: &Call) -> bool {
    matches!(
        call,
        Call::Note { .. } | Call::Tell { .. } | Call::Claim { .. } | Call::Release { .. }
    )
}

/// What the tool answers for a hub reply.
pub fn text_of(reply: &Reply, cwd: &str) -> String {
    match reply {
        Reply::Written(w) => written(w),
        Reply::Hits(hits) => hits_text(hits, "the hub"),
        Reply::Note(view) => note_text(view),
        Reply::Sent => "sent; the session gets it as context with its next prompt".into(),
        Reply::Claimed(Some(c)) => format!(
            "claimed: {}; other sessions of the project see it with their prompts",
            crate::claims::describe(c, cwd, crate::util::now_ms())
        ),
        Reply::Claimed(None) => "released".into(),
        Reply::Imported {
            added,
            updated,
            unchanged,
            kept,
        } => {
            let mut text =
                format!("imported: {added} added, {updated} updated, {unchanged} unchanged");
            if *kept > 0 {
                text.push_str(&format!(
                    ", {kept} kept (the hub changed them after the file)"
                ));
            }
            text
        }
        Reply::Context(Some(text)) => text.clone(),
        Reply::Context(None) => "nothing to add".into(),
        Reply::Session(_) | Reply::Guard(None) => "ok".into(),
        Reply::Guard(Some(reason)) => reason.clone(),
        Reply::Said(text) => text.clone(),
    }
}

fn written(w: &Written) -> String {
    let what = match (w.created, w.changed) {
        (true, _) => "created",
        (false, true) => "updated",
        (false, false) => "unchanged (already stored)",
    };
    let status = match w.status {
        Status::Active if w.kind == NoteKind::Issue => "open",
        Status::Archived if w.kind == NoteKind::Issue => "closed",
        other => other.name(),
    };
    format!(
        "{what}: {} `{}` (version {}, {status})",
        w.kind, w.slug, w.version
    )
}

/// Search hits as a markdown list; `source` says where they came from.
pub fn hits_text(hits: &[Hit], source: &str) -> String {
    if hits.is_empty() {
        return format!("no matching notes in this workspace (searched {source})");
    }
    let mut out = format!(
        "{} notes (from {source}); `recall` a slug for the full text:\n",
        hits.len()
    );
    for h in hits {
        let c = &h.card;
        let status = match c.status {
            Status::Active => String::new(),
            other => format!(" [{}]", other.name()),
        };
        let project = c
            .project
            .as_deref()
            .map_or(String::new(), |p| format!(" ({p})"));
        let lacks = if h.missing.is_empty() {
            String::new()
        } else {
            format!("; lacks {}", h.missing.join(", "))
        };
        out.push_str(&format!(
            "- **{}** `{}` {}{status}{project}, {}{lacks}: {}\n",
            c.title,
            c.slug,
            c.kind,
            ymd(c.updated_at),
            truncate(&h.snippet, 300)
        ));
    }
    out
}

/// A full note as markdown with its metadata and neighbours.
pub fn note_text(v: &NoteView) -> String {
    let n = &v.note;
    let mut out = format!("# {} (`{}`)\n", n.title, n.slug);
    let mut meta = vec![
        n.kind.to_string(),
        format!("status {}", n.status.name()),
        format!("version {}", n.version),
        format!("updated {}", ymd(n.updated_at)),
    ];
    if let Some(p) = &n.project {
        meta.push(format!("project {p}"));
    }
    if let Some(r) = &n.stale_reason {
        meta.push(format!("stale: {r}"));
    }
    if let Some(v) = n.verified_at {
        meta.push(format!("verified {}", ymd(v)));
    }
    if n.kind == NoteKind::Issue {
        meta.push(format!("priority {}", n.priority().name()));
    }
    out.push_str(&format!("{}\n", meta.join(" · ")));
    if let Some(s) = &n.summary {
        out.push_str(&format!("\n> {s}\n"));
    }
    out.push_str(&format!("\n{}\n", n.body.trim_end()));
    let refs = |title: &str, list: &[super::LinkRef]| -> String {
        if list.is_empty() {
            return String::new();
        }
        let items: Vec<String> = list
            .iter()
            .map(|l| match &l.title {
                Some(t) => format!("`{}` ({t}, {})", l.slug, l.kind.name()),
                None => format!("`{}` (no such note yet)", l.slug),
            })
            .collect();
        format!("\n{title}: {}\n", items.join(", "))
    };
    out.push_str(&refs("Links", &v.links));
    out.push_str(&refs("Backlinks", &v.backlinks));
    out
}

/// The injection for a hook, or None when there is nothing to say.
pub fn injection_of(payload: &Value) -> Option<Injection> {
    let event = payload.get("hook_event_name")?.as_str()?;
    match event {
        "SessionStart" => Some(Injection::SessionStart),
        "UserPromptSubmit" => Some(Injection::Prompt { since: None }),
        "PreToolUse" => {
            let tool = payload.get("tool_name")?.as_str()?;
            if !matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit") {
                return None;
            }
            let input = payload.get("tool_input")?;
            let path = input
                .get("file_path")
                .or_else(|| input.get("notebook_path"))?
                .as_str()?;
            Some(Injection::Edit {
                path: path.to_owned(),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
