//! Reading the catalog: the list of past sessions with its filters, facet
//! counts and full-text search; one session's overview; its conversation.

use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::{
    TS,
    list::{List, Order, Page, Spec, slice, words},
    markdown,
    util::truncate,
    visibility::Sight,
    workspace::Workspaces,
};

/// Bytes of the first prompt, the last prompt and the last reply on a card.
const CARD_TEXT: usize = 400;
/// Bytes of each prompt in the overview's outline.
const OUTLINE_TEXT: usize = 600;
/// Prompts the outline lists at most.
const MAX_OUTLINE: usize = 500;
/// Matches shown per card.
const SNIPPETS: usize = 2;
/// Matches listed in the overview.
const DETAIL_MATCHES: usize = 40;
/// Files listed in the overview.
const FILES: usize = 12;
/// Tokens around a match in a snippet.
const SNIPPET_TOKENS: i64 = 18;
/// Facet key of the sessions outside every workspace.
pub const OUTSIDE: &str = "-";

/// What `GET /past` can be asked: the best match first with a search, else
/// the last active.
pub static PAST: Spec = Spec {
    orders: &[
        Order::desc("recent", ""),
        Order::desc("prompted", ""),
        Order::desc("started", ""),
        Order::desc("prompts", ""),
        Order::desc("size", ""),
        Order::desc("cost", ""),
    ],
    best: Some(&Order::desc("relevance", "")),
    id: "",
    search: true,
    turns: true,
};

/// What `GET /past/{id}/conversation` can be asked.
pub static CONVERSATION: Spec = Spec {
    orders: &[Order::asc("at", "")],
    best: None,
    id: "",
    search: false,
    turns: false,
};

/// The filters of the list.
#[derive(Debug, Default)]
pub struct Query {
    /// Sessions any of these machines wrote to; empty is every machine.
    pub hosts: Vec<String>,
    /// The scope's workspaces; empty is every session, outside ones too.
    pub workspaces: Vec<String>,
    /// [`ProjectCount::key`]s; empty is every project.
    pub projects: Vec<String>,
    /// Sessions that ran at some time from then on (ms).
    pub from: Option<i64>,
    /// Sessions that ran at some time until then (ms).
    pub to: Option<i64>,
    /// Only the conversations to go on with: none that a script ran
    /// (`claude -p`, the SDK), none that goes on in a copy listed too.
    pub own: bool,
}

/// A past session as the list shows it.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct PastSession {
    pub id: String,
    pub cwd: String,
    pub workspace: Option<String>,
    pub project: Option<String>,
    /// The machine that wrote to it last: where it last ran.
    pub host: String,
    /// Every machine that wrote to it.
    pub hosts: Vec<String>,
    /// Its title: renamed, else Claude Code's, else an older summary.
    pub title: Option<String>,
    /// Claude Code's recap ("We're … Next: …"), when it wrote one.
    pub recap: Option<String>,
    pub first_prompt: Option<String>,
    pub last_prompt: Option<String>,
    pub last_reply: Option<String>,
    pub first_at: i64,
    pub last_at: i64,
    /// When you last wrote in it.
    pub prompted_at: i64,
    /// Bytes of the transcript.
    pub size: i64,
    pub prompts: i64,
    pub replies: i64,
    pub tools: i64,
    /// Time Claude worked on its turns, where Claude Code recorded it.
    pub active_ms: i64,
    pub compactions: i64,
    /// The model most of its replies came from.
    pub model: Option<String>,
    pub branch: Option<String>,
    pub version: Option<String>,
    /// `cli`, `sdk-cli` (headless), …
    pub entrypoint: Option<String>,
    pub cost_usd: Option<f64>,
    pub lines_added: Option<i64>,
    pub lines_removed: Option<i64>,
    /// The session it was continued in (a copy under a new id): Claude
    /// Code's mark in the transcript, else the link the hub made when one
    /// of its resumes came back as a copy.
    pub continued_in: Option<String>,
    /// It runs now: go to it rather than resume it.
    pub open: bool,
    /// The store has it, so its page has the whole chat.
    pub known: bool,
    /// Where the search matched, best first.
    pub snippets: Vec<Snippet>,
}

/// A match: the text around it with `\u{2}` before and `\u{3}` after each
/// matched word.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Snippet {
    /// The text's id, for [`conversation`]'s `around`.
    pub text: i64,
    pub at: i64,
    /// `you` or `claude`; `title` for the title.
    pub role: String,
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HostCount {
    pub host: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ProjectCount {
    /// `workspace/project`, `workspace/` for the workspace itself, `-` for
    /// sessions outside every workspace.
    pub key: String,
    pub workspace: Option<String>,
    pub project: Option<String>,
    pub count: usize,
    /// When you last wrote in one of them.
    pub prompted_at: i64,
}

/// Counts for the filters, each under every other filter.
#[derive(Debug, Clone, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Facets {
    pub hosts: Vec<HostCount>,
    pub projects: Vec<ProjectCount>,
}

/// What `GET /past` answers.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct PastPage {
    #[serde(flatten)]
    pub page: Page<PastSession>,
    /// `all` when every word matched, `any` when no session had all of
    /// them and some had some; none without a search.
    pub matched: Option<String>,
    pub facets: Facets,
    /// Sessions in the catalog.
    pub indexed: usize,
    /// Transcripts the indexer has still to read.
    pub pending: u64,
    /// The indexer finished a pass since the hub started.
    pub ready: bool,
}

/// A prompt or a reply.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct PastText {
    pub id: i64,
    pub at: i64,
    pub text: String,
}

/// One session's overview.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct PastDetail {
    pub session: PastSession,
    /// The first prompt in full.
    pub first_prompt: Option<PastText>,
    /// The last prompt in full, when it is not the first.
    pub last_prompt: Option<PastText>,
    /// Claude's last text, rendered.
    pub last_reply_html: Option<String>,
    pub last_reply_at: Option<i64>,
    /// Every prompt, cut to a few lines each.
    pub prompts: Vec<PastText>,
    /// Prompts left out of `prompts`.
    pub more_prompts: i64,
    /// The files it edited most, with how often.
    pub files: Vec<(String, i64)>,
    /// Models and how many of its replies each wrote.
    pub models: Vec<(String, i64)>,
    /// Where the search matched in this session.
    pub matches: Vec<Snippet>,
    /// Matches left out of `matches`.
    pub more_matches: i64,
}

/// A prompt or a stretch of Claude's text in a session's conversation.
#[derive(Debug, Clone, Serialize, TS)]
#[ts(export_to = "types.ts", rename = "PastItem")]
pub struct ConversationItem {
    pub id: i64,
    pub at: i64,
    pub role: String,
    pub html: String,
}

/// What a row of the list needs before it is filtered.
#[derive(Debug)]
struct Light {
    n: i64,
    id: String,
    first_at: i64,
    last_at: i64,
    prompted_at: i64,
    size: i64,
    prompts: i64,
    cost: Option<f64>,
    hosts: Vec<String>,
    workspace: Option<String>,
    project: Option<String>,
    key: String,
    /// Claude Code ran without a terminal, or another session started it.
    scripted: bool,
    continued_in: Option<String>,
}

fn key_of(workspace: Option<&str>, project: Option<&str>) -> String {
    match (workspace, project) {
        (Some(ws), Some(p)) => format!("{ws}/{p}"),
        (Some(ws), None) => format!("{ws}/"),
        (None, _) => OUTSIDE.to_owned(),
    }
}

/// Where the store has a session: its workspace (none before it was placed,
/// empty outside every one), its place there, and the project it was given.
#[derive(Debug, Default)]
struct Recorded {
    workspace: Option<String>,
    place: Option<String>,
    label: Option<String>,
}

/// The session's workspace and project: where the store has it, wherever
/// the workspace's directory is now. One the store does not have is placed
/// by whose `cwd` was on `host` when it began.
fn place(
    workspaces: &Workspaces,
    (host, cwd, at): (&str, &str, i64),
    recorded: Recorded,
    aliases: &Aliases,
) -> (Option<String>, Option<String>) {
    let Recorded {
        workspace,
        place,
        label,
    } = recorded;
    let found = match workspace {
        Some(ws) => (!ws.is_empty()).then_some((ws, place)),
        None => workspaces.locate_at(host, cwd, at),
    };
    match found {
        Some((ws, dir)) => {
            // NOTE: a dot directory (`.claude/worktrees/…`) is the workspace itself
            let dir = dir.filter(|d| !d.starts_with('.'));
            // NOTE: a renamed project's old sessions are placed by their old directory
            let project = label
                .or(dir)
                .map(|p| aliases.get(&(ws.clone(), p.clone())).cloned().unwrap_or(p));
            (Some(ws), project)
        }
        None => (None, None),
    }
}

/// Renamed projects: `(workspace, old name)` → the name now.
type Aliases = HashMap<(String, String), String>;

/// The store's renamed projects; none where the store has no such table.
fn aliases(conn: &Connection) -> Aliases {
    conn.prepare_cached("SELECT workspace, old, new FROM store.project_aliases")
        .and_then(|mut stmt| {
            stmt.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()
        })
        .unwrap_or_default()
}

/// What Claude Code calls itself where a person sits in front of it.
const TERMINAL: [&str; 2] = ["cli", "claude-desktop"];

/// The copies the hub's resumes made: the session → the newest that
/// continues it.
fn copies(conn: &Connection) -> Result<HashMap<String, String>> {
    // NOTE: one scan; asked per row of the catalog it is quadratic, there is no index on it
    let mut stmt = conn.prepare_cached(
        // one that was asked something after its copy began went on by itself
        "SELECT s.continues, s.id FROM store.sessions s WHERE s.continues IS NOT NULL
            AND NOT EXISTS (SELECT 1 FROM store.event_facts f WHERE f.session = s.continues
                AND f.kind = 'prompt' AND f.ts > s.started_at)
        ORDER BY s.started_at, s.id DESC",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Leaves only the conversations to go on with ([`Query::own`]).
fn keep_own(conn: &Connection, all: &mut Vec<Light>) -> Result<()> {
    all.retain(|l| !l.scripted);
    let copies = copies(conn)?;
    let listed: HashSet<String> = all.iter().map(|l| l.id.clone()).collect();
    all.retain(|l| {
        let copy = l.continued_in.as_ref().or_else(|| copies.get(&l.id));
        copy.is_none_or(|id| !listed.contains(id))
    });
    Ok(())
}

fn lights(conn: &Connection, workspaces: &Workspaces) -> Result<Vec<Light>> {
    let mut stmt = conn.prepare_cached(
        "SELECT c.n, c.id, COALESCE(c.cwd, ''), COALESCE(c.first_at, 0), COALESCE(c.last_at, 0),
            c.size, c.prompts, c.cost_usd, c.host, s.project,
            (SELECT group_concat(h.host, char(31)) FROM catalog_hosts h WHERE h.session = c.n),
            s.workspace, s.place, c.entrypoint, c.continued_in,
            (SELECT MAX(t.at) FROM catalog_texts t WHERE t.session = c.n AND t.role = 'you'),
            s.parent IS NOT NULL AND COALESCE(s.launched, 0) = 0
        FROM catalog c LEFT JOIN store.sessions s ON s.id = c.id
        WHERE c.prompts > 0
        ORDER BY c.last_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, Option<f64>>(7)?,
            r.get::<_, Option<String>>(8)?,
            r.get::<_, Option<String>>(10)?,
            Recorded {
                label: r.get(9)?,
                workspace: r.get(11)?,
                place: r.get(12)?,
            },
            r.get::<_, Option<String>>(13)?,
            r.get::<_, Option<String>>(14)?,
            r.get::<_, Option<i64>>(15)?,
            r.get::<_, bool>(16)?,
        ))
    })?;
    let aliases = aliases(conn);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for row in rows {
        let (
            n,
            id,
            cwd,
            first_at,
            last_at,
            size,
            prompts,
            cost,
            host,
            hosts,
            recorded,
            entrypoint,
            continued_in,
            prompted_at,
            started,
        ) = row?;
        // NOTE: a copy of a transcript in another directory (same id) is one session: the newest row wins (ordered by last_at)
        if !seen.insert(id.clone()) {
            continue;
        }
        let mut hosts: Vec<String> = hosts
            .map(|h| h.split('\u{1f}').map(str::to_owned).collect())
            .unwrap_or_default();
        let ran = (host.as_deref().unwrap_or_default(), cwd.as_str(), first_at);
        let (workspace, project) = place(workspaces, ran, recorded, &aliases);
        if hosts.is_empty() {
            hosts.extend(host);
        }
        let key = key_of(workspace.as_deref(), project.as_deref());
        out.push(Light {
            n,
            id,
            first_at,
            last_at,
            prompted_at: prompted_at.unwrap_or(last_at),
            size,
            prompts,
            cost,
            hosts,
            workspace,
            project,
            key,
            scripted: started || entrypoint.is_some_and(|e| !TERMINAL.contains(&e.as_str())),
            continued_in,
        });
    }
    Ok(out)
}

/// FTS5 terms of a search: quoted phrases as written, other words as
/// prefixes (a single character exactly). None when there is no word.
fn terms(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut parts = text.split('"');
    let mut quoted = false;
    for part in parts.by_ref() {
        if quoted {
            let words: Vec<&str> = words(part).collect();
            if !words.is_empty() {
                out.push(format!("\"{}\"", words.join(" ")));
            }
        } else {
            for word in words(part) {
                if word.chars().count() > 1 {
                    out.push(format!("\"{word}\"*"));
                } else {
                    out.push(format!("\"{word}\""));
                }
            }
        }
        quoted = !quoted;
    }
    out
}

/// A session's best match, its number of matches, whether the title matched.
#[derive(Debug, Default, Clone, Copy)]
struct Score {
    best: f64,
    hits: i64,
    title: bool,
}

fn scores(conn: &Connection, expr: &str) -> Result<HashMap<i64, Score>> {
    let mut out: HashMap<i64, Score> = HashMap::new();
    let mut stmt = conn.prepare_cached(
        "WITH hits AS MATERIALIZED (
            SELECT t.session AS session, bm25(catalog_fts) AS rank
            FROM catalog_fts JOIN catalog_texts t ON t.id = catalog_fts.rowid
            WHERE catalog_fts MATCH ?1
        )
        SELECT session, MIN(rank), COUNT(*) FROM hits GROUP BY session",
    )?;
    for row in stmt.query_map([expr], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, f64>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })? {
        let (n, best, hits) = row?;
        out.insert(
            n,
            Score {
                best: -best,
                hits,
                title: false,
            },
        );
    }
    let mut stmt =
        conn.prepare_cached("SELECT rowid FROM catalog_titles WHERE catalog_titles MATCH ?1")?;
    for row in stmt.query_map([expr], |r| r.get::<_, i64>(0))? {
        out.entry(row?).or_default().title = true;
    }
    Ok(out)
}

/// How a match ranks: bm25 of its best text, more matches and a matched
/// title help, and so does being recent.
fn rank(score: Score, last_at: i64, now: i64) -> f64 {
    let days = (now - last_at).max(0) as f64 / 86_400_000.0;
    score.best
        + 0.5 * (score.hits as f64).ln_1p()
        + if score.title { 4.0 } else { 0.0 }
        + 1.5 * 0.5f64.powf(days / 14.0)
}

/// The page `list` asks for: filtered, counted per machine and project,
/// searched and sorted. `open` holds the ids of the sessions running now.
pub fn list(
    conn: &Connection,
    workspaces: &Workspaces,
    open: &HashSet<String>,
    q: &Query,
    list: &List,
    sight: &Sight,
    now: i64,
) -> Result<PastPage> {
    let mut all = lights(conn, workspaces)?;
    // NOTE: out of sight is out of every count and facet too
    all.retain(|l| {
        let placed = l.workspace.as_deref().map(|ws| (ws, l.project.as_deref()));
        sight.sees_placed(placed)
    });
    let indexed = all.len();
    if q.own {
        keep_own(conn, &mut all)?;
    }
    let terms = list.q.as_deref().map(terms).unwrap_or_default();
    let (scores, matched) = if terms.is_empty() {
        (None, None)
    } else {
        let mut every = scores(conn, &terms.join(" AND "))?;
        // NOTE: a session out of sight must not decide between "all" and "any"
        let seen: HashSet<i64> = all.iter().map(|l| l.n).collect();
        every.retain(|n, _| seen.contains(n));
        if every.is_empty() && terms.len() > 1 {
            (Some(scores(conn, &terms.join(" OR "))?), Some("any"))
        } else {
            (Some(every), Some("all"))
        }
    };
    let in_scope = |l: &Light| {
        (q.workspaces.is_empty()
            || l.workspace
                .as_ref()
                .is_some_and(|w| q.workspaces.contains(w)))
            && q.from.is_none_or(|from| l.last_at >= from)
            && q.to.is_none_or(|to| l.first_at < to)
            && scores.as_ref().is_none_or(|s| s.contains_key(&l.n))
    };
    let host_ok = |l: &Light| q.hosts.is_empty() || l.hosts.iter().any(|h| q.hosts.contains(h));
    let project_ok = |l: &Light| q.projects.is_empty() || q.projects.contains(&l.key);
    let mut facets = Facets::default();
    let mut hosts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut projects: BTreeMap<&str, (&Light, usize, i64)> = BTreeMap::new();
    let mut shown: Vec<&Light> = Vec::new();
    for l in all.iter().filter(|l| in_scope(l)) {
        let (h, p) = (host_ok(l), project_ok(l));
        if p {
            for host in &l.hosts {
                *hosts.entry(host).or_default() += 1;
            }
        }
        if h {
            let (_, count, prompted_at) = projects.entry(&l.key).or_insert((l, 0, 0));
            *count += 1;
            *prompted_at = l.prompted_at.max(*prompted_at);
        }
        if h && p {
            shown.push(l);
        }
    }
    facets.hosts = hosts
        .into_iter()
        .map(|(host, count)| HostCount {
            host: host.to_owned(),
            count,
        })
        .collect();
    facets.projects = projects
        .into_iter()
        .map(|(key, (l, count, prompted_at))| ProjectCount {
            key: key.to_owned(),
            workspace: l.workspace.clone(),
            project: l.project.clone(),
            count,
            prompted_at,
        })
        .collect();
    let rank_of = |l: &Light| {
        scores
            .as_ref()
            .and_then(|s| s.get(&l.n))
            .map_or(0.0, |s| rank(*s, l.last_at, now))
    };
    shown.sort_by(|a, b| {
        let by = match list.order.name {
            "relevance" if scores.is_some() => rank_of(a).total_cmp(&rank_of(b)),
            "started" => a.first_at.cmp(&b.first_at),
            "prompted" => a.prompted_at.cmp(&b.prompted_at),
            "prompts" => a.prompts.cmp(&b.prompts),
            "size" => a.size.cmp(&b.size),
            "cost" => a.cost.unwrap_or(0.0).total_cmp(&b.cost.unwrap_or(0.0)),
            _ => a.last_at.cmp(&b.last_at),
        };
        // NOTE: a session without a known cost is last in either direction
        let unknown = |l: &Light| list.order.name == "cost" && l.cost.is_none();
        unknown(a)
            .cmp(&unknown(b))
            .then_with(|| list.turn(by))
            .then_with(|| b.last_at.cmp(&a.last_at))
            .then_with(|| a.id.cmp(&b.id))
    });
    let page = slice(shown.into_iter(), list);
    let expr = matched.map(|m| terms.join(if m == "any" { " OR " } else { " AND " }));
    let mut snippets = match &expr {
        Some(expr) => card_snippets(conn, expr, &page.items)?,
        None => HashMap::new(),
    };
    let mut items = Vec::with_capacity(page.items.len());
    for l in page.items {
        if let Some(mut s) = session(conn, workspaces, open, l.n)? {
            s.snippets = snippets.remove(&l.n).unwrap_or_default();
            items.push(s);
        }
    }
    Ok(PastPage {
        page: Page {
            items,
            total: page.total,
            limit: page.limit,
            offset: page.offset,
        },
        matched: matched.map(str::to_owned),
        facets,
        indexed,
        pending: 0,
        ready: true,
    })
}

/// Up to `SNIPPETS` matches per session of the page, best first.
fn card_snippets(
    conn: &Connection,
    expr: &str,
    page: &[&Light],
) -> Result<HashMap<i64, Vec<Snippet>>> {
    let ids: Vec<i64> = page.iter().map(|l| l.n).collect();
    let mut best: HashMap<i64, Vec<i64>> = HashMap::new();
    let mut stmt = conn.prepare_cached(
        "SELECT t.session, t.id FROM catalog_fts JOIN catalog_texts t ON t.id = catalog_fts.rowid
        WHERE catalog_fts MATCH ?1 AND t.session IN (SELECT value FROM json_each(?2))
        ORDER BY bm25(catalog_fts)",
    )?;
    for row in stmt.query_map(params![expr, serde_json::to_string(&ids)?], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
    })? {
        let (n, text) = row?;
        let picked = best.entry(n).or_default();
        if picked.len() < SNIPPETS {
            picked.push(text);
        }
    }
    let texts: Vec<i64> = best.values().flatten().copied().collect();
    let mut found = snippets_of(conn, expr, &texts)?;
    let mut out: HashMap<i64, Vec<Snippet>> = HashMap::new();
    for (n, texts) in best {
        let list = out.entry(n).or_default();
        for text in texts {
            if let Some(s) = found.remove(&text) {
                list.push(s);
            }
        }
    }
    let mut stmt = conn.prepare_cached(
        "SELECT rowid, highlight(catalog_titles, 0, char(2), char(3)) FROM catalog_titles
        WHERE catalog_titles MATCH ?1 AND rowid IN (SELECT value FROM json_each(?2))",
    )?;
    for row in stmt.query_map(params![expr, serde_json::to_string(&ids)?], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
    })? {
        let (n, title) = row?;
        let list = out.entry(n).or_default();
        if list.is_empty() {
            list.push(Snippet {
                text: 0,
                at: 0,
                role: "title".into(),
                snippet: title,
            });
        }
    }
    Ok(out)
}

/// The snippets of texts `ids` for `expr`.
fn snippets_of(conn: &Connection, expr: &str, ids: &[i64]) -> Result<HashMap<i64, Snippet>> {
    let mut stmt = conn.prepare_cached(
        "SELECT t.id, t.at, t.role, snippet(catalog_fts, 0, char(2), char(3), '…', ?3)
        FROM catalog_fts JOIN catalog_texts t ON t.id = catalog_fts.rowid
        WHERE catalog_fts MATCH ?1 AND catalog_fts.rowid IN (SELECT value FROM json_each(?2))",
    )?;
    let rows = stmt.query_map(
        params![expr, serde_json::to_string(ids)?, SNIPPET_TOKENS],
        |r| {
            Ok(Snippet {
                text: r.get(0)?,
                at: r.get(1)?,
                role: r.get(2)?,
                snippet: r.get(3)?,
            })
        },
    )?;
    let mut out = HashMap::new();
    for row in rows {
        let s = row?;
        out.insert(s.text, s);
    }
    Ok(out)
}

const SESSION: &str = "SELECT c.n, c.id, COALESCE(c.cwd, ''), COALESCE(c.first_at, 0),
    COALESCE(c.last_at, 0), c.size, c.custom_title, c.ai_title, c.summary, c.recap,
    c.first_prompt, c.last_prompt, c.last_reply, c.prompts, c.replies, c.tools, c.active_ms,
    c.compactions, c.models, c.branch, c.version, c.entrypoint, c.cost_usd, c.lines_added,
    c.lines_removed,
    COALESCE(c.continued_in, (SELECT k.id FROM store.sessions k WHERE k.continues = c.id
        ORDER BY k.started_at DESC, k.id LIMIT 1)),
    COALESCE(c.host, ''), s.project, s.title, s.id IS NOT NULL,
    (SELECT group_concat(h.host, char(31)) FROM catalog_hosts h WHERE h.session = c.n),
    s.workspace, s.place,
    (SELECT MAX(t.at) FROM catalog_texts t WHERE t.session = c.n AND t.role = 'you')
    FROM catalog c LEFT JOIN store.sessions s ON s.id = c.id";

fn session(
    conn: &Connection,
    workspaces: &Workspaces,
    open: &HashSet<String>,
    n: i64,
) -> Result<Option<PastSession>> {
    let aliases = aliases(conn);
    Ok(conn
        .prepare_cached(&format!("{SESSION} WHERE c.n = ?1"))?
        .query_row([n], |r| {
            let cwd: String = r.get(2)?;
            let id: String = r.get(1)?;
            let models: BTreeMap<String, i64> =
                serde_json::from_str(&r.get::<_, String>(18)?).unwrap_or_default();
            let host: String = r.get(26)?;
            let mut hosts: Vec<String> = r
                .get::<_, Option<String>>(30)?
                .map(|h| h.split('\u{1f}').map(str::to_owned).collect())
                .unwrap_or_default();
            if hosts.is_empty() && !host.is_empty() {
                hosts.push(host.clone());
            }
            let recorded = Recorded {
                label: r.get(27)?,
                workspace: r.get(31)?,
                place: r.get(32)?,
            };
            let ran = (host.as_str(), cwd.as_str(), r.get(3)?);
            let (workspace, project) = place(workspaces, ran, recorded, &aliases);
            let card = |i: usize| -> rusqlite::Result<Option<String>> {
                Ok(r.get::<_, Option<String>>(i)?
                    .map(|t| truncate(&t, CARD_TEXT)))
            };
            Ok(PastSession {
                open: open.contains(&id),
                id,
                workspace,
                project,
                host,
                hosts,
                title: r
                    .get::<_, Option<String>>(6)?
                    .or(r.get(7)?)
                    .or(r.get(28)?)
                    .or(r.get(8)?),
                recap: r.get(9)?,
                first_prompt: card(10)?,
                last_prompt: card(11)?,
                last_reply: card(12)?,
                first_at: r.get(3)?,
                last_at: r.get(4)?,
                prompted_at: r.get::<_, Option<i64>>(33)?.map_or_else(|| r.get(4), Ok)?,
                size: r.get(5)?,
                prompts: r.get(13)?,
                replies: r.get(14)?,
                tools: r.get(15)?,
                active_ms: r.get(16)?,
                compactions: r.get(17)?,
                model: models
                    .into_iter()
                    .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                    .map(|(m, _)| m),
                branch: r.get(19)?,
                version: r.get(20)?,
                entrypoint: r.get(21)?,
                cost_usd: r.get(22)?,
                lines_added: r.get(23)?,
                lines_removed: r.get(24)?,
                continued_in: r.get(25)?,
                known: r.get(29)?,
                snippets: Vec::new(),
                cwd,
            })
        })
        .optional()?)
}

/// The catalog's row for session `id`: the newest when two directories
/// hold a transcript of that id.
fn n_of(conn: &Connection, id: &str) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached("SELECT n FROM catalog WHERE id = ?1 ORDER BY last_at DESC LIMIT 1")?
        .query_row([id], |r| r.get(0))
        .optional()?)
}

/// Session `id` as the list shows it, without snippets.
///
/// # Errors
///
/// The catalog cannot be read.
pub fn find(
    conn: &Connection,
    workspaces: &Workspaces,
    open: &HashSet<String>,
    id: &str,
) -> Result<Option<PastSession>> {
    match n_of(conn, id)? {
        Some(n) => session(conn, workspaces, open, n),
        None => Ok(None),
    }
}

/// Session `id`'s overview; with `text`, where it matched.
///
/// # Errors
///
/// The catalog cannot be read.
pub fn detail(
    conn: &Connection,
    workspaces: &Workspaces,
    open: &HashSet<String>,
    id: &str,
    text: Option<&str>,
) -> Result<Option<PastDetail>> {
    let Some(n) = n_of(conn, id)? else {
        return Ok(None);
    };
    let Some(session) = session(conn, workspaces, open, n)? else {
        return Ok(None);
    };
    let row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<PastText> {
        Ok(PastText {
            id: r.get(0)?,
            at: r.get(1)?,
            text: r.get(2)?,
        })
    };
    let first_prompt = conn
        .prepare_cached(
            "SELECT id, at, text FROM catalog_texts WHERE session = ?1 AND role = 'you'
            ORDER BY id",
        )?
        .query_map([n], row)?
        .find(|t| {
            t.as_ref()
                .map_or(true, |t| !super::parse::bare_command(&t.text))
        })
        .transpose()?;
    let last_prompt = conn
        .prepare_cached(
            "SELECT id, at, text FROM catalog_texts WHERE session = ?1 AND role = 'you'
            ORDER BY id DESC LIMIT 1",
        )?
        .query_row([n], row)
        .optional()?
        .filter(|last| {
            first_prompt
                .as_ref()
                .is_none_or(|first| first.id != last.id)
        });
    let last_reply = conn
        .prepare_cached(
            "SELECT id, at, text FROM catalog_texts WHERE session = ?1 AND role = 'claude'
            ORDER BY id DESC LIMIT 1",
        )?
        .query_row([n], row)
        .optional()?;
    let mut prompts: Vec<PastText> = conn
        .prepare_cached(
            "SELECT id, at, text FROM catalog_texts WHERE session = ?1 AND role = 'you'
            ORDER BY id LIMIT ?2",
        )?
        .query_map(params![n, MAX_OUTLINE as i64], row)?
        .collect::<rusqlite::Result<_>>()?;
    for p in &mut prompts {
        p.text = truncate(&p.text, OUTLINE_TEXT);
    }
    let more_prompts = (session.prompts - prompts.len() as i64).max(0);
    let (files, models): (BTreeMap<String, i64>, BTreeMap<String, i64>) =
        conn.query_row("SELECT files, models FROM catalog WHERE n = ?1", [n], |r| {
            Ok((
                serde_json::from_str(&r.get::<_, String>(0)?).unwrap_or_default(),
                serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default(),
            ))
        })?;
    let by_count = |m: BTreeMap<String, i64>| {
        let mut v: Vec<(String, i64)> = m.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    };
    let mut files = by_count(files);
    files.truncate(FILES);
    for (path, _) in &mut files {
        if let Some(rest) = path
            .strip_prefix(&session.cwd)
            .and_then(|r| r.strip_prefix('/'))
        {
            *path = rest.to_owned();
        }
    }
    let (matches, more_matches) = match text.map(terms).filter(|t| !t.is_empty()) {
        Some(terms) => {
            let mut found = matches_in(conn, n, &terms.join(" AND "))?;
            if found.0.is_empty() && terms.len() > 1 {
                found = matches_in(conn, n, &terms.join(" OR "))?;
            }
            found
        }
        None => (Vec::new(), 0),
    };
    Ok(Some(PastDetail {
        first_prompt,
        last_prompt,
        last_reply_html: last_reply.as_ref().map(|r| markdown::render(&r.text)),
        last_reply_at: last_reply.map(|r| r.at),
        prompts,
        more_prompts,
        files,
        models: by_count(models),
        matches,
        more_matches,
        session,
    }))
}

/// The first matches of `expr` in session `n`, in the order they were said,
/// and how many more there are.
fn matches_in(conn: &Connection, n: i64, expr: &str) -> Result<(Vec<Snippet>, i64)> {
    let ids: Vec<i64> = conn
        .prepare_cached(
            "SELECT t.id FROM catalog_fts JOIN catalog_texts t ON t.id = catalog_fts.rowid
            WHERE catalog_fts MATCH ?1 AND t.session = ?2 ORDER BY t.id LIMIT ?3",
        )?
        .query_map(params![expr, n, DETAIL_MATCHES as i64], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let all: i64 = if ids.len() < DETAIL_MATCHES {
        ids.len() as i64
    } else {
        conn.prepare_cached(
            "SELECT COUNT(*) FROM catalog_fts JOIN catalog_texts t ON t.id = catalog_fts.rowid
            WHERE catalog_fts MATCH ?1 AND t.session = ?2",
        )?
        .query_row(params![expr, n], |r| r.get(0))?
    };
    let mut found = snippets_of(conn, expr, &ids)?;
    let found = ids.iter().filter_map(|id| found.remove(id)).collect();
    Ok((found, all - ids.len() as i64))
}

/// A page of session `id`'s texts, from a few before the text `around`
/// when one is named, else from the offset `list` asks for. None for a
/// session the catalog does not have.
///
/// # Errors
///
/// The catalog cannot be read.
pub fn conversation(
    conn: &Connection,
    id: &str,
    around: Option<i64>,
    list: &List,
) -> Result<Option<Page<ConversationItem>>> {
    let Some(n) = n_of(conn, id)? else {
        return Ok(None);
    };
    let count = |until: i64| -> Result<usize> {
        let count: i64 = conn
            .prepare_cached("SELECT COUNT(*) FROM catalog_texts WHERE session = ?1 AND id < ?2")?
            .query_row(params![n, until], |r| r.get(0))?;
        Ok(usize::try_from(count)?)
    };
    let offset = match around {
        Some(text) => count(text)?.saturating_sub(3),
        None => list.offset,
    };
    let items = conn
        .prepare_cached(
            "SELECT id, at, role, text FROM catalog_texts WHERE session = ?1
            ORDER BY id LIMIT ?2 OFFSET ?3",
        )?
        .query_map(
            params![n, i64::try_from(list.limit)?, i64::try_from(offset)?],
            |r| {
                Ok(ConversationItem {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    role: r.get(2)?,
                    html: markdown::render(&r.get::<_, String>(3)?),
                })
            },
        )?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Some(Page {
        items,
        total: count(i64::MAX)?,
        limit: list.limit,
        offset,
    }))
}

#[cfg(test)]
mod tests;
