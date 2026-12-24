//! The knowledge model: memories, issues, progress and documents as notes,
//! linked org-roam style (`[[slug]]`). This half is the note types and
//! what needs no database (slugs, links, dates, the scoring of a search
//! over notes already at hand); the half that runs on a database
//! connection is the data layer's `knowledge`. `tools` turns tool calls
//! into operations and results into text.

pub mod tools;

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{TS, util::truncate};

pub const MAX_SLUG: usize = 80;
pub const MAX_TITLE: usize = 200;
pub const MAX_BODY: usize = 256 * 1024;
const EXCERPT_LEN: usize = 240;
pub const DAY_MS: i64 = 86_400_000;
/// Claude Code caps `additionalContext` at 10,000 characters.
const MAX_CONTEXT: usize = 9_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    Memory,
    Issue,
    Progress,
    Doc,
    /// An HTML report the hub keeps as a file (`hub::reports`); the note
    /// holds its abstract.
    Report,
}

impl NoteKind {
    pub const ALL: [Self; 5] = [
        Self::Memory,
        Self::Issue,
        Self::Progress,
        Self::Doc,
        Self::Report,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Issue => "issue",
            Self::Progress => "progress",
            Self::Doc => "doc",
            Self::Report => "report",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == s)
    }
}

impl fmt::Display for NoteKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Active,
    Stale,
    Superseded,
    Archived,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Stale => "stale",
            Self::Superseded => "superseded",
            Self::Archived => "archived",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [Self::Active, Self::Stale, Self::Superseded, Self::Archived]
            .into_iter()
            .find(|k| k.name() == s)
    }

    /// Open issue, live memory: shown to sessions.
    pub fn live(self) -> bool {
        matches!(self, Self::Active)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Mentions,
    Supersedes,
    Relates,
    Blocks,
}

impl LinkKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Mentions => "mentions",
            Self::Supersedes => "supersedes",
            Self::Relates => "relates",
            Self::Blocks => "blocks",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "supersedes" => Self::Supersedes,
            "relates" => Self::Relates,
            "blocks" => Self::Blocks,
            _ => Self::Mentions,
        }
    }
}

/// A note as stored, body included.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Note {
    pub workspace: String,
    pub slug: String,
    pub kind: NoteKind,
    pub project: Option<String>,
    pub title: String,
    /// One line for indexes and injections.
    pub summary: Option<String>,
    pub status: Status,
    pub stale_reason: Option<String>,
    pub version: u32,
    pub created_at: i64,
    pub updated_at: i64,
    pub created_by: Option<String>,
    pub updated_by: Option<String>,
    pub verified_at: Option<i64>,
    pub expires_at: Option<i64>,
    pub recalls: u32,
    pub recalled_at: Option<i64>,
    /// Kind-specific fields: issues carry `priority`, `closed_at`,
    /// `closed_by`; progress carries `issue`; imports carry `source`.
    #[ts(type = "Record<string, unknown>")]
    pub extra: Value,
    pub body: String,
}

impl Note {
    pub fn card(&self) -> Card {
        Card {
            workspace: self.workspace.clone(),
            slug: self.slug.clone(),
            kind: self.kind,
            project: self.project.clone(),
            title: self.title.clone(),
            summary: self.summary.clone(),
            status: self.status,
            stale_reason: self.stale_reason.clone(),
            version: self.version,
            updated_at: self.updated_at,
            verified_at: self.verified_at,
            recalls: self.recalls,
            priority: priority_of(&self.extra),
            issue: self.extra["issue"].as_str().map(str::to_owned),
            excerpt: excerpt(&self.body),
        }
    }

    pub fn priority(&self) -> Priority {
        priority_of(&self.extra)
    }
}

/// A note in a list: everything but the body, plus its first lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Card {
    pub workspace: String,
    pub slug: String,
    pub kind: NoteKind,
    pub project: Option<String>,
    pub title: String,
    pub summary: Option<String>,
    pub status: Status,
    pub stale_reason: Option<String>,
    pub version: u32,
    pub updated_at: i64,
    pub verified_at: Option<i64>,
    pub recalls: u32,
    pub priority: Priority,
    /// The issue a progress entry is on.
    pub issue: Option<String>,
    pub excerpt: String,
}

impl Card {
    /// The one line shown in indexes and injections.
    pub fn line(&self) -> &str {
        self.summary
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.excerpt)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Low,
    Normal,
    High,
}

impl Priority {
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "low" => Some(Self::Low),
            "normal" | "" => Some(Self::Normal),
            "high" => Some(Self::High),
            _ => None,
        }
    }
}

fn priority_of(extra: &Value) -> Priority {
    extra["priority"]
        .as_str()
        .and_then(Priority::parse)
        .unwrap_or(Priority::Normal)
}

/// A link as the panel shows it: the other end, resolved when it exists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct LinkRef {
    pub slug: String,
    pub kind: LinkKind,
    /// None for a `[[slug]]` that names no note yet.
    pub title: Option<String>,
    pub note_kind: Option<NoteKind>,
    pub status: Option<Status>,
}

/// A note with its neighbourhood.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct NoteView {
    #[serde(flatten)]
    pub note: Note,
    pub links: Vec<LinkRef>,
    pub backlinks: Vec<LinkRef>,
}

/// A search hit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Hit {
    #[serde(flatten)]
    pub card: Card,
    /// Matching passage with `[`…`]` around the terms (FTS) or the excerpt.
    pub snippet: String,
}

/// What a write did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Written {
    pub slug: String,
    pub kind: NoteKind,
    pub title: String,
    pub status: Status,
    pub version: u32,
    pub created: bool,
    /// False when the content was already there (an idempotent rerun).
    pub changed: bool,
    /// True when the hub kept its own, later version: the write carried an
    /// older `updated_at` (an import of a file the hub has moved past).
    #[serde(default)]
    pub kept: bool,
}

/// A full write of one note, as the importer and the tools produce it;
/// `upsert` keeps or replaces what is stored under the slug.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Upsert {
    pub slug: String,
    pub kind: NoteKind,
    #[serde(default)]
    pub project: Option<String>,
    pub title: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default = "default_status")]
    pub status: Status,
    #[serde(default = "empty_object")]
    #[ts(type = "Record<string, unknown>")]
    pub extra: Value,
    pub body: String,
    /// Explicit links besides the `[[slug]]`s in the body.
    #[serde(default)]
    pub links: Vec<(String, LinkKind)>,
    /// Timestamps for imported notes; now when None.
    #[serde(default)]
    pub created_at: Option<i64>,
    #[serde(default)]
    pub updated_at: Option<i64>,
    /// Imported notes count as verified at import time.
    #[serde(default)]
    pub verified: bool,
}

fn default_status() -> Status {
    Status::Active
}

fn empty_object() -> Value {
    json!({})
}

/// What a session asks of the knowledge layer; the write half is durable
/// (queued while the hub is unreachable).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum NoteOp {
    Remember {
        title: String,
        body: String,
        #[serde(default)]
        slug: Option<String>,
        #[serde(default)]
        project: Option<String>,
        #[serde(default)]
        summary: Option<String>,
        /// Retires that note with a `supersedes` link.
        #[serde(default)]
        supersedes: Option<String>,
        #[serde(default)]
        status: Option<Status>,
    },
    Verify {
        slug: String,
    },
    IssueAdd {
        title: String,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        project: Option<String>,
        #[serde(default)]
        priority: Option<Priority>,
    },
    IssueUpdate {
        slug: String,
        /// `open` or `closed`.
        #[serde(default)]
        status: Option<String>,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        priority: Option<Priority>,
        /// Appended to the body with a date.
        #[serde(default)]
        comment: Option<String>,
        /// Moves it to this project; empty makes it workspace-wide.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        project: Option<String>,
    },
    Progress {
        text: String,
        #[serde(default)]
        issue: Option<String>,
        #[serde(default)]
        project: Option<String>,
    },
    DocWrite {
        slug: String,
        #[serde(default)]
        title: Option<String>,
        body: String,
        /// The version the edit was based on; required for an existing
        /// document, refused when it moved on.
        #[serde(default)]
        base_version: Option<u32>,
    },
}

/// A read: by slug, or a search.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Query {
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub kinds: Vec<NoteKind>,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
}

impl NoteOp {
    /// The project the call names, when it does.
    pub fn project(&self) -> Option<&str> {
        match self {
            NoteOp::Remember { project, .. }
            | NoteOp::IssueAdd { project, .. }
            | NoteOp::IssueUpdate { project, .. }
            | NoteOp::Progress { project, .. } => project.as_deref().filter(|p| !p.is_empty()),
            _ => None,
        }
    }
}

/// What happens to a project's notes when the project is removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ProjectNotes {
    /// They stay under the project's name, retired: searchable, never
    /// injected, off the board.
    Archive,
    /// They move to another project, or (`to` none) become workspace-wide.
    Move {
        #[serde(default)]
        to: Option<String>,
    },
    /// They are deleted.
    Delete,
}

/// Lowercase ASCII words joined with `-`, at most `MAX_SLUG` bytes.
pub fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut dash = true;
    for c in text.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash && (c.is_whitespace() || c.is_ascii_punctuation() || !c.is_ascii()) {
            out.push('-');
            dash = true;
        }
        if out.len() >= MAX_SLUG {
            break;
        }
    }
    out.trim_end_matches('-').to_owned()
}

pub fn valid_slug(slug: &str) -> bool {
    !slug.is_empty()
        && slug.len() <= MAX_SLUG
        && slug
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
        && !slug.starts_with('.')
}

/// `[[slug]]` and `[[slug|label]]` targets in `body`, with their offsets.
pub fn wiki_links(body: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut rest = body;
    let mut base = 0;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        let inner = &after[..end];
        let target = inner.split('|').next().unwrap_or_default().trim();
        if !inner.contains('\n') && valid_slug(target) {
            out.push((target.to_owned(), base + start));
        }
        rest = &after[end + 2..];
        base += start + 2 + end + 2;
    }
    out
}

fn excerpt(body: &str) -> String {
    let text: String = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join(" ");
    truncate(&text, EXCERPT_LEN)
}

/// `YYYY-MM-DD` of a Unix millisecond timestamp (UTC).
pub fn ymd(ms: i64) -> String {
    let (y, m, d) = civil(ms.div_euclid(DAY_MS));
    format!("{y:04}-{m:02}-{d:02}")
}

/// `YYYYMMDD-HHMMSS` (UTC), for slugs.
pub fn stamp(ms: i64) -> String {
    let days = ms.div_euclid(DAY_MS);
    let secs = ms.rem_euclid(DAY_MS) / 1000;
    let (y, m, d) = civil(days);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

// NOTE: civil_from_days, http://howardhinnant.github.io/date_algorithms.html
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Scores a note against free text for the offline cache: words found in
/// the title weigh most, then the summary, then the body.
pub fn score(card: &Card, body: &str, text: &str) -> u32 {
    let words: Vec<String> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .filter(|w| w.len() > 1)
        .map(|w| w.to_lowercase())
        .collect();
    if words.is_empty() {
        return 0;
    }
    let (title, summary, body) = (
        card.title.to_lowercase(),
        card.summary.clone().unwrap_or_default().to_lowercase(),
        body.to_lowercase(),
    );
    let mut score = 0;
    for w in &words {
        if title.contains(w.as_str()) || card.slug.contains(w.as_str()) {
            score += 5;
        }
        if summary.contains(w.as_str()) {
            score += 3;
        }
        if body.contains(w.as_str()) {
            score += 1;
        }
    }
    score
}

/// Picks from the cached notes what `search` would find.
pub fn search_cached(notes: &[Note], query: &Query) -> Vec<Hit> {
    let limit = query.limit.unwrap_or(10).clamp(1, 50);
    let mut scored: Vec<(u32, &Note)> = notes
        .iter()
        .filter(|n| matches!(n.status, Status::Active | Status::Stale))
        .filter(|n| query.kinds.is_empty() || query.kinds.contains(&n.kind))
        .filter(|n| {
            query
                .project
                .as_deref()
                .is_none_or(|p| n.project.as_deref() == Some(p))
        })
        .filter_map(|n| match &query.text {
            Some(text) => {
                let s = score(&n.card(), &n.body, text);
                (s > 0).then_some((s, n))
            }
            None => Some((0, n)),
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.updated_at.cmp(&a.1.updated_at)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, n)| {
            let card = n.card();
            Hit {
                snippet: card.excerpt.clone(),
                card,
            }
        })
        .collect()
}

/// What a session gets at its start: open issues, the memories that fit
/// the project, documents and recent progress. None when the workspace
/// holds nothing live.
pub fn session_start(
    cards: &[Card],
    workspace: &str,
    project: Option<&str>,
    now: i64,
) -> Option<String> {
    let live: Vec<&Card> = cards.iter().filter(|c| c.status.live()).collect();
    if live.is_empty() {
        return None;
    }
    let fits = |c: &Card| c.project.is_none() || c.project.as_deref() == project;
    let mut issues: Vec<&Card> = live
        .iter()
        .copied()
        .filter(|c| c.kind == NoteKind::Issue && fits(c))
        .collect();
    issues.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then((b.project.is_some()).cmp(&a.project.is_some()))
            .then(b.updated_at.cmp(&a.updated_at))
    });
    let mut memories: Vec<&Card> = live
        .iter()
        .copied()
        .filter(|c| c.kind == NoteKind::Memory && fits(c))
        .collect();
    memories.sort_by(|a, b| {
        (b.project.is_some())
            .cmp(&a.project.is_some())
            .then(b.recalls.cmp(&a.recalls))
            .then(b.updated_at.cmp(&a.updated_at))
    });
    let mut docs: Vec<&Card> = live
        .iter()
        .copied()
        .filter(|c| c.kind == NoteKind::Doc && fits(c))
        .collect();
    docs.sort_by(|a, b| {
        (b.project.is_some())
            .cmp(&a.project.is_some())
            .then(b.updated_at.cmp(&a.updated_at))
    });
    let mut reports: Vec<&Card> = live
        .iter()
        .copied()
        .filter(|c| c.kind == NoteKind::Report && fits(c))
        .collect();
    reports.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    let mut progress: Vec<&Card> = live
        .iter()
        .copied()
        .filter(|c| c.kind == NoteKind::Progress && fits(c) && now - c.updated_at < 14 * DAY_MS)
        .collect();
    progress.sort_by_key(|a| std::cmp::Reverse(a.updated_at));

    let scope = match project {
        Some(p) => format!("{workspace} / {p}"),
        None => workspace.to_owned(),
    };
    let mut out = format!(
        "## ccdash knowledge: {scope}\n\
            The hub holds this workspace's memories, issues, progress and docs. Tools: \
            `recall` (a slug for the full note, or a search), `remember`, `verify`, \
            `issue_add`, `issue_update`, `progress`, `doc_write`, `report_publish` (an HTML \
            report, made with the `ccdash:report` skill); between sessions \
            `claim` / `release` (what you are working on, so others keep clear) and \
            `tell_session` (a message handed to another session at its next prompt); \
            `project_request` asks the owner for a project (a new one, a directory that is \
            none yet, a removed one) and waits for the answer. \
            Knowledge lives only here, never in files: remember through the tool, verify memories you \
            confirm, file issues and log progress as you go.\n"
    );
    if project.is_none() {
        out.push_str(
            "This session runs at the workspace root, so its notes are workspace-wide. When \
                the work belongs to a project, `claim` it with `project` (a repo directory name) \
                first: notes then land there and the project's sessions and issues are the ones \
                you hear about.\n",
        );
    }
    let section = |title: &str, items: &[&Card], max: usize, out: &mut String| {
        if items.is_empty() {
            return;
        }
        let shown = items.len().min(max);
        let more = items.len() - shown;
        out.push_str(&format!("\n### {title} ({})\n", items.len()));
        for c in &items[..shown] {
            let tag = match c.kind {
                NoteKind::Issue if c.priority != Priority::Normal => {
                    format!("[{}] ", c.priority.name())
                }
                NoteKind::Progress => format!("{} ", ymd(c.updated_at)),
                _ => String::new(),
            };
            // NOTE: without a summary an issue's excerpt repeats its title
            let line = match c.kind {
                NoteKind::Memory | NoteKind::Doc | NoteKind::Report => c.line(),
                _ => c.summary.as_deref().unwrap_or_default(),
            };
            let line = if line.is_empty() {
                String::new()
            } else {
                format!(" — {}", truncate(line, 200))
            };
            out.push_str(&format!("- {tag}{} (`{}`){line}\n", c.title, c.slug));
        }
        if more > 0 {
            out.push_str(&format!("- …and {more} more; `recall` lists them\n"));
        }
    };
    section("Open issues", &issues, 15, &mut out);
    section("Memories", &memories, 12, &mut out);
    section("Documents", &docs, 10, &mut out);
    section("Reports", &reports, 5, &mut out);
    section("Recent progress", &progress, 5, &mut out);
    Some(truncate(&out, MAX_CONTEXT))
}

/// Notes changed since `since`, for a session that missed them.
pub fn changed_since<'a>(cards: &'a [Card], project: Option<&str>, since: i64) -> Vec<&'a Card> {
    let mut changed: Vec<&Card> = cards
        .iter()
        .filter(|c| c.updated_at > since)
        .filter(|c| c.project.is_none() || c.project.as_deref() == project)
        .collect();
    changed.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    changed
}

/// `slug` cut to at most `max` characters, without a trailing `-`.
pub fn cut_slug(slug: &str, max: usize) -> &str {
    slug.char_indices()
        .nth(max)
        .map_or(slug, |(at, _)| &slug[..at])
        .trim_end_matches('-')
}
