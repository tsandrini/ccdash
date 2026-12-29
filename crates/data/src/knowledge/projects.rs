//! What the Projects pages show: a workspace's live notes grouped by
//! project, each open issue with its derived state (in progress when a
//! live session's claim names it, or it got a progress entry or a comment
//! in the last day) and the session working on it; and the note graph.
//! The views are observational: nothing here is set by hand.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, named_params, params};
use serde::{Deserialize, Serialize};

use super::{COLUMNS, Card, LinkKind, LinkRef, Note, NoteKind, Status, row_note};
use crate::{
    TS,
    hub::projects::{self as registry, ProjectRequest, Tombstone},
    model::{Activity, Session},
    visibility::{SQL_NOTE_SEEN, SQL_SESSION_SEEN, Sight},
};

const DAY_MS: i64 = 86_400_000;
/// Closed issues stay on the board this long.
pub const DONE_MS: i64 = 7 * DAY_MS;
/// A document is hot when it was written or recalled within this.
const HOT_MS: i64 = 7 * DAY_MS;

/// `GET /projects`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Projects {
    pub workspaces: Vec<WorkspaceProjects>,
    /// What sessions asked of the owner and wait for: a project added, a
    /// removed one restored.
    pub requests: Vec<ProjectRequest>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorkspaceProjects {
    pub name: String,
    /// Every project of the workspace by name, one without notes too; the
    /// workspace-wide notes come first (`project` None) when there are any.
    pub projects: Vec<Project>,
    /// The projects removed, the latest first: each can be restored.
    pub removed: Vec<Tombstone>,
    /// Notes the lifecycle pass flagged stale, any project.
    pub flagged: Vec<Card>,
    /// Live notes in the workspace.
    pub total: usize,
}

impl WorkspaceProjects {
    /// Leaves out what the sessions' own records say, for a viewer that
    /// reads notes and not sessions: which session works on an issue, and
    /// of the one that logged an entry its machine, its title and whether
    /// it still runs. Its id stays: the note itself says who wrote it.
    pub fn leave_out_sessions(&mut self) {
        for project in &mut self.projects {
            for issue in project.issues.iter_mut().chain(&mut project.closed) {
                issue.working = None;
            }
            if let Some(entry) = &mut project.latest {
                entry.leave_out_session();
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Project {
    pub project: Option<String>,
    /// Open issues, highest priority first.
    pub issues: Vec<Issue>,
    /// Issues closed in the last 7 days, newest first.
    pub closed: Vec<Issue>,
    /// Hot documents first, then by update.
    pub docs: Vec<Doc>,
    /// Reports, newest first (`hot` as for documents).
    pub reports: Vec<Doc>,
    /// The progress entry logged last; the others are `GET /progress`'s
    /// ([`super::lists::progress`]).
    pub latest: Option<Entry>,
    /// Active memories first, then the flagged ones; by recalls within.
    pub memories: Vec<Card>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Issue {
    #[serde(flatten)]
    pub card: Card,
    pub in_progress: bool,
    /// The live session working on it: by claim, else the one that last
    /// logged progress or commented today.
    pub working: Option<Working>,
    pub last_progress: Option<Card>,
    pub closed_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Working {
    pub session: String,
    pub host: String,
    pub label: String,
    /// The session's claim names the issue (else it is inferred from
    /// what it wrote).
    pub claimed: bool,
}

/// A progress entry with what the timeline shows around it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Entry {
    #[serde(flatten)]
    pub card: Card,
    /// When it was logged (an edit moves `updated_at`, not this).
    pub logged_at: i64,
    /// The issue it is on: its title and status while the note exists.
    pub on: Option<LinkRef>,
    /// The session that logged it; none when the owner did, or an import.
    pub by: Option<Author>,
}

impl Entry {
    /// The entry of a progress note, with its issue as far as `sight` goes.
    pub(super) fn of(
        conn: &Connection,
        note: &Note,
        sessions: &[Session],
        sight: &Sight,
    ) -> Result<Self> {
        let on = match note.extra["issue"].as_str() {
            None => None,
            Some(slug) => {
                let issue = super::get(conn, &note.workspace, slug)?
                    .filter(|i| sight.sees(&i.workspace, i.project.as_deref()));
                Some(LinkRef {
                    slug: slug.to_owned(),
                    kind: LinkKind::Relates,
                    title: issue.as_ref().map(|i| i.title.clone()),
                    note_kind: issue.as_ref().map(|i| i.kind),
                    status: issue.as_ref().map(|i| i.status),
                })
            }
        };
        let by = match by_session(note.created_by.as_deref()) {
            None => None,
            Some(id) => Some(author(conn, id, sessions, sight)?),
        };
        Ok(Self {
            card: note.card(),
            logged_at: note.created_at,
            on,
            by,
        })
    }

    /// Leaves out what the session's own record says of the one that
    /// logged it: its machine, its title, whether it still runs. Its id
    /// stays: the note itself says who wrote it.
    pub fn leave_out_session(&mut self) {
        if let Some(by) = &mut self.by {
            by.host = None;
            by.label = by.session.chars().take(8).collect();
            by.live = false;
        }
    }
}

/// A session that wrote a note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Author {
    pub session: String,
    /// Unknown when the hub never saw the session.
    pub host: Option<String>,
    /// Its title, else its name or id prefix.
    pub label: String,
    /// The session still runs.
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Doc {
    #[serde(flatten)]
    pub card: Card,
    pub hot: bool,
}

/// What the board has a card for: the workspace-wide notes first (None)
/// when there are any, then every project in sight, with notes or without.
fn project_names(
    conn: &Connection,
    workspace: &str,
    sight: &Sight,
    live: &[Note],
    closed: &[Note],
) -> Result<Vec<Option<String>>> {
    let wide = live.iter().chain(closed).any(|n| n.project.is_none());
    Ok(wide
        .then_some(None)
        .into_iter()
        .chain(names(conn, workspace, sight)?.into_iter().map(Some))
        .collect())
}

/// The projects of `workspace` the caller sees: the listed rows of the
/// registry ([`crate::hub::projects`]), by name. What `GET /projects`
/// lists, where a session can start, where a note or a claim may go.
pub fn names(conn: &Connection, workspace: &str, sight: &Sight) -> Result<Vec<String>> {
    Ok(registry::listed(conn, workspace)?
        .into_iter()
        .filter(|p| sight.sees(workspace, Some(p)))
        .collect())
}

/// The workspace's Projects view; `sessions` are the live ones the hub
/// sees (any workspace: they are filtered here).
pub fn build(
    conn: &Connection,
    workspace: &str,
    sessions: &[Session],
    sight: &Sight,
    now: i64,
) -> Result<WorkspaceProjects> {
    let live = notes(conn, workspace, &[Status::Active, Status::Stale], sight)?;
    let archived = notes(conn, workspace, &[Status::Archived], sight)?;
    let closed: Vec<Note> = archived
        .iter()
        .filter(|n| n.kind == NoteKind::Issue && closed_at(n) >= now - DONE_MS)
        .cloned()
        .collect();
    let every = sessions;
    let sessions: Vec<&Session> = sessions
        .iter()
        .filter(|s| s.activity != Activity::Gone && s.workspace.as_deref() == Some(workspace))
        .collect();
    let by_id: HashMap<&str, &Session> = sessions.iter().map(|s| (s.id.as_str(), *s)).collect();
    let claimed: HashMap<&str, &Session> = sessions
        .iter()
        .filter_map(|s| Some((s.claim.as_ref()?.issue.as_deref()?, *s)))
        .collect();
    let mut progress_of: HashMap<&str, Vec<&Note>> = HashMap::new();
    for n in live.iter().filter(|n| n.kind == NoteKind::Progress) {
        if let Some(issue) = n.extra["issue"].as_str() {
            progress_of.entry(issue).or_default().push(n);
        }
    }
    for list in progress_of.values_mut() {
        list.sort_by_key(|n| std::cmp::Reverse(n.created_at));
    }

    let issue = |n: &Note| -> Issue {
        let last = progress_of
            .get(n.slug.as_str())
            .and_then(|list| list.first().copied());
        let claim = claimed.get(n.slug.as_str()).copied();
        let recent_progress = last.filter(|p| p.created_at >= now - DAY_MS);
        let commented = n.version > 1
            && n.updated_at >= now - DAY_MS
            && by_session(n.updated_by.as_deref()).is_some();
        let open = n.status != Status::Archived;
        let in_progress = open && (claim.is_some() || recent_progress.is_some() || commented);
        let working = if !open {
            None
        } else if let Some(s) = claim {
            Some(working(s, true))
        } else {
            recent_progress
                .and_then(|p| by_session(p.created_by.as_deref()))
                .or_else(|| {
                    commented
                        .then(|| by_session(n.updated_by.as_deref()))
                        .flatten()
                })
                .and_then(|id| by_id.get(id))
                .map(|s| working(s, false))
        };
        Issue {
            card: n.card(),
            in_progress,
            working,
            last_progress: last.map(Note::card),
            closed_at: (!open).then(|| closed_at(n)),
        }
    };

    let flagged: Vec<Card> = live
        .iter()
        .filter(|n| n.status == Status::Stale)
        .map(Note::card)
        .collect();
    let projects = project_names(conn, workspace, sight, &live, &closed)?
        .into_iter()
        .map(|project| {
            let of = |kind: NoteKind| -> Vec<&Note> {
                live.iter()
                    .filter(|n| n.project == project && n.kind == kind)
                    .collect()
            };
            let mut issues: Vec<Issue> = of(NoteKind::Issue)
                .into_iter()
                .filter(|n| n.status == Status::Active)
                .map(issue)
                .collect();
            issues.sort_by(|a, b| {
                b.card
                    .priority
                    .cmp(&a.card.priority)
                    .then(b.card.updated_at.cmp(&a.card.updated_at))
            });
            let mut done: Vec<Issue> = closed
                .iter()
                .filter(|n| n.project == project)
                .map(issue)
                .collect();
            done.sort_by_key(|i| std::cmp::Reverse(i.closed_at));
            let mut docs: Vec<Doc> = of(NoteKind::Doc)
                .into_iter()
                .map(|n| Doc {
                    hot: n.updated_at >= now - HOT_MS
                        || n.recalled_at.is_some_and(|t| t >= now - HOT_MS),
                    card: n.card(),
                })
                .collect();
            docs.sort_by(|a, b| {
                b.hot
                    .cmp(&a.hot)
                    .then(b.card.updated_at.cmp(&a.card.updated_at))
            });
            let mut reports: Vec<Doc> = of(NoteKind::Report)
                .into_iter()
                .map(|n| Doc {
                    hot: n.updated_at >= now - HOT_MS
                        || n.recalled_at.is_some_and(|t| t >= now - HOT_MS),
                    card: n.card(),
                })
                .collect();
            reports.sort_by_key(|d| std::cmp::Reverse(d.card.updated_at));
            let latest = of(NoteKind::Progress)
                .into_iter()
                .max_by_key(|n| n.created_at)
                .map(|n| Entry::of(conn, n, every, sight))
                .transpose()?;
            let mut memories: Vec<&Note> = of(NoteKind::Memory);
            memories.sort_by(|a, b| {
                (a.status == Status::Stale)
                    .cmp(&(b.status == Status::Stale))
                    .then(b.recalls.cmp(&a.recalls))
                    .then(b.updated_at.cmp(&a.updated_at))
            });
            Ok(Project {
                project,
                issues,
                closed: done,
                docs,
                reports,
                latest,
                memories: memories.into_iter().map(Note::card).collect(),
            })
        })
        .collect::<Result<_>>()?;
    let removed = registry::removed(conn, workspace)?
        .into_iter()
        .filter(|t| sight.sees(workspace, Some(&t.name)))
        .collect();
    Ok(WorkspaceProjects {
        name: workspace.to_owned(),
        projects,
        removed,
        flagged,
        total: live.len(),
    })
}

/// The session `id`: from `sessions`, else from the sessions table as far
/// as `sight` goes; no more than its id for one out of sight.
fn author(conn: &Connection, id: &str, sessions: &[Session], sight: &Sight) -> Result<Author> {
    if let Some(s) = sessions.iter().find(|s| s.id == id) {
        return Ok(Author {
            session: s.id.clone(),
            host: Some(s.host.clone()),
            label: working(s, false).label,
            live: s.activity != Activity::Gone,
        });
    }
    let known: Option<(String, Option<String>)> = conn
        .prepare_cached(&format!(
            "SELECT x.host, COALESCE(x.title, x.name) FROM sessions_named x
                WHERE x.uuid = :id AND {SQL_SESSION_SEEN}"
        ))?
        .query_row(named_params! { ":id": id, ":sight": sight.sql() }, |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    let (host, label) = known.map_or((None, None), |(host, label)| (Some(host), label));
    Ok(Author {
        session: id.to_owned(),
        host,
        label: label.unwrap_or_else(|| id.chars().take(8).collect()),
        live: false,
    })
}

/// Who signed a write, unless it was the owner (`panel`) or an import.
fn by_session(by: Option<&str>) -> Option<&str> {
    by.filter(|b| !matches!(*b, "panel" | "import"))
}

fn working(s: &Session, claimed: bool) -> Working {
    Working {
        session: s.id.clone(),
        host: s.host.clone(),
        label: s
            .title
            .clone()
            .or_else(|| s.name.clone())
            .unwrap_or_else(|| s.id.chars().take(8).collect()),
        claimed,
    }
}

/// When an issue was closed: `issue_update` records it; an archive from
/// the editor leaves the update time. A box first imported as already
/// ticked has no such moment: its update time is the plan file's, which
/// would fill the board's Done column.
fn closed_at(n: &Note) -> i64 {
    let imported_closed = n.version == 1 && n.updated_by.as_deref() == Some("import");
    n.extra["closed_at"]
        .as_i64()
        .unwrap_or(if imported_closed { 0 } else { n.updated_at })
}

fn notes(
    conn: &Connection,
    workspace: &str,
    statuses: &[Status],
    sight: &Sight,
) -> Result<Vec<Note>> {
    let statuses = serde_json::to_string(&statuses.iter().map(|s| s.name()).collect::<Vec<_>>())?;
    Ok(conn
        .prepare_cached(&format!(
            "SELECT {COLUMNS} FROM notes_named n WHERE workspace = :ws
                AND status IN (SELECT value FROM json_each(:statuses)) AND {SQL_NOTE_SEEN}
                ORDER BY updated_at DESC"
        ))?
        .query_map(
            rusqlite::named_params! {
                ":ws": workspace,
                ":statuses": statuses,
                ":sight": sight.sql(),
            },
            row_note,
        )?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

// --- graph -------------------------------------------------------------------

/// `GET /graph`: the workspace's notes and the links between them
/// (backlinks are the same edges seen from the other end).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct GraphNode {
    pub id: i64,
    pub slug: String,
    pub kind: NoteKind,
    pub title: String,
    pub project: Option<String>,
    pub status: Status,
    pub created_at: i64,
    pub updated_at: i64,
    pub recalls: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct GraphEdge {
    pub src: i64,
    pub dst: i64,
    pub kind: LinkKind,
}

/// The graph over the notes in `statuses`; links to notes outside it or
/// to slugs no note has are left out.
pub fn graph(
    conn: &Connection,
    workspace: &str,
    statuses: &[Status],
    sight: &Sight,
) -> Result<Graph> {
    let statuses = serde_json::to_string(&statuses.iter().map(|s| s.name()).collect::<Vec<_>>())?;
    let nodes: Vec<GraphNode> = conn
        .prepare_cached(
            "SELECT id, slug, kind, title, project, status, created_at, updated_at, recalls
                FROM notes_named WHERE workspace = ?1
                AND status IN (SELECT value FROM json_each(?2)) ORDER BY created_at",
        )?
        .query_map(params![workspace, statuses], |r| {
            let kind: String = r.get(2)?;
            let status: String = r.get(5)?;
            Ok(GraphNode {
                id: r.get(0)?,
                slug: r.get(1)?,
                kind: NoteKind::parse(&kind).unwrap_or(NoteKind::Memory),
                title: r.get(3)?,
                project: r.get(4)?,
                status: Status::parse(&status).unwrap_or(Status::Active),
                created_at: r.get(6)?,
                updated_at: r.get(7)?,
                recalls: r.get::<_, i64>(8)? as u32,
            })
        })?
        .collect::<rusqlite::Result<Vec<GraphNode>>>()?
        .into_iter()
        .filter(|n| sight.sees(workspace, n.project.as_deref()))
        .collect();
    let ids: std::collections::HashSet<i64> = nodes.iter().map(|n| n.id).collect();
    let edges: Vec<GraphEdge> = conn
        .prepare_cached(
            "SELECT l.src, n.id, l.kind FROM links l
                JOIN notes_named s ON s.id = l.src
                JOIN notes n ON n.workspace_id = s.workspace_id AND n.slug = l.dst
                WHERE s.workspace = ?1 ORDER BY l.src, l.pos",
        )?
        .query_map([workspace], |r| {
            let kind: String = r.get(2)?;
            Ok(GraphEdge {
                src: r.get(0)?,
                dst: r.get(1)?,
                kind: LinkKind::parse(&kind),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|e| ids.contains(&e.src) && ids.contains(&e.dst))
        .collect();
    Ok(Graph { nodes, edges })
}

#[cfg(test)]
mod tests;
