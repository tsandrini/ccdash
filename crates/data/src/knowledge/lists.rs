//! The notes as the API's lists: any of them (`GET /notes`) and the
//! progress entries as the timeline shows them (`GET /progress`).
//! Searched, filtered, sorted and paged here ([`crate::list`]).

use anyhow::Result;
use rusqlite::Connection;

use super::{Hit, Note, NoteKind, Status, WIDTH, columns, projects::Entry, row_note};
use crate::{
    list::{self, List, Order, Page, Spec, Where, fts_words},
    model::Session,
    time_range::Range,
    visibility::{SQL_NOTE_SEEN, Sight},
};

/// A note's project as a filter's choices name it: `workspace/project`,
/// `workspace/` for the notes of the whole workspace.
pub const PROJECT_KEY: &str = "n.workspace || '/' || coalesce(n.project, '')";

/// How well a note matches, the title above the summary above the body,
/// and a live one always above a retired one.
const BEST: Order = Order::desc(
    "relevance",
    "(n.status NOT IN ('archived', 'superseded')) * 1e6 - bm25(notes_fts, 5.0, 3.0, 1.0, 5.0)",
);

/// What `GET /notes` can be asked.
pub static NOTES: Spec = Spec {
    orders: &[
        Order::desc("updated", "n.updated_at"),
        Order::desc("created", "n.created_at"),
        Order::desc("recalls", "n.recalls"),
        Order::asc("title", "n.title COLLATE NOCASE"),
    ],
    best: Some(&BEST),
    id: "n.id",
    search: true,
    turns: true,
};

/// What `GET /progress` can be asked.
pub static PROGRESS: Spec = Spec {
    orders: &[
        Order::desc("logged", "n.created_at"),
        Order::desc("updated", "n.updated_at"),
    ],
    best: None,
    id: "n.id",
    search: true,
    turns: true,
};

/// Which notes a list covers. An empty filter is any.
#[derive(Debug, Default)]
pub struct Covers {
    /// The workspaces the caller may ask about: no note of another is in a
    /// page or among a filter's choices. None of them is no note at all.
    pub among: Vec<String>,
    pub workspaces: Vec<String>,
    /// As [`PROJECT_KEY`] writes them, or a name alone: that project of any
    /// workspace.
    pub projects: Vec<String>,
    pub kinds: Vec<NoteKind>,
    pub statuses: Vec<Status>,
}

impl Covers {
    /// The table to read and its condition, in the caller's `sight`, with
    /// the search of `list` when it has one.
    pub fn rows(&self, list: &List, sight: &Sight) -> (&'static str, Where) {
        let among = serde_json::json!(self.among).to_string();
        let kinds: Vec<&str> = self.kinds.iter().map(|k| k.name()).collect();
        let statuses: Vec<&str> = self.statuses.iter().map(|s| s.name()).collect();
        let rows = Where::default()
            .always(SQL_NOTE_SEEN)
            .bind(":sight", sight.sql())
            .always("n.workspace IN (SELECT value FROM json_each(:among))")
            .bind(":among", among)
            .one_of("workspace", "n.workspace", ":workspaces", &self.workspaces)
            .one_of("kind", "n.kind", ":kinds", &kinds)
            .one_of("status", "n.status", ":statuses", &statuses);
        let rows = if self.projects.is_empty() {
            rows
        } else {
            rows.when(
                "project",
                format!(
                    "{PROJECT_KEY} IN (SELECT value FROM json_each(:projects))
                        OR n.project IN (SELECT value FROM json_each(:projects))"
                ),
            )
            .bind(":projects", serde_json::json!(self.projects).to_string())
        };
        match &list.q {
            None => ("notes_named n", rows),
            Some(q) => (
                "notes_fts JOIN notes_named n ON n.id = notes_fts.rowid",
                rows.always("notes_fts MATCH :q")
                    // NOTE: nothing to look for (only signs) is nothing found, not everything
                    .bind(":q", fts_words(q).unwrap_or_else(|| "\"\"".to_owned())),
            ),
        }
    }
}

/// `rows` narrowed to the span `range` of the moment `at` (SQL, ms).
pub fn within(mut rows: Where, at: &str, range: &Range) -> Where {
    if let Some(from) = range.from {
        rows = rows
            .when("range", format!("{at} >= :from"))
            .bind(":from", from);
    }
    if let Some(to) = range.to {
        rows = rows.when("range", format!("{at} < :to")).bind(":to", to);
    }
    rows
}

/// The column with the passage of the body the search of `list` found, its
/// words in `[…]`; NULL without a search.
pub fn passage(list: &List) -> &'static str {
    match list.q {
        Some(_) => "snippet(notes_fts, 2, '[', ']', '…', 20)",
        None => "NULL",
    }
}

/// A passage in one line; None when there is none.
pub fn one_line(passage: Option<String>) -> Option<String> {
    passage
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|s| !s.is_empty())
}

/// A page of notes, each with the passage that matched, or its first
/// lines without a search.
pub fn notes(
    conn: &Connection,
    covers: &Covers,
    range: &Range,
    list: &List,
    sight: &Sight,
) -> Result<Page<Hit>> {
    let (from, rows) = covers.rows(list, sight);
    let rows = within(rows, "n.updated_at", range);
    let passage = passage(list);
    list::page(
        conn,
        &format!("{}, {passage}", columns("n")),
        from,
        &rows,
        &NOTES,
        list,
        |r| {
            let card = row_note(r)?.card();
            let snippet = one_line(r.get(WIDTH)?).unwrap_or_else(|| card.excerpt.clone());
            Ok(Hit {
                card,
                snippet,
                // the list has what holds every word
                missing: Vec::new(),
            })
        },
    )
}

/// A page of the progress entries as the timeline shows them; `issue`
/// keeps those on one issue. `sessions` are the live ones the caller sees.
pub fn progress(
    conn: &Connection,
    covers: &Covers,
    issue: Option<&str>,
    range: &Range,
    list: &List,
    sessions: &[Session],
    sight: &Sight,
) -> Result<Page<Entry>> {
    let (from, rows) = covers.rows(list, sight);
    let mut rows = within(rows, "n.created_at", range).always("n.kind = 'progress'");
    if let Some(issue) = issue {
        rows = rows
            .when("issue", "n.issue = :issue")
            .bind(":issue", issue.to_owned());
    }
    let page: Page<Note> = list::page(conn, &columns("n"), from, &rows, &PROGRESS, list, row_note)?;
    let items = page
        .items
        .iter()
        .map(|note| Entry::of(conn, note, sessions, sight))
        .collect::<Result<_>>()?;
    Ok(Page {
        items,
        total: page.total,
        limit: page.limit,
        offset: page.offset,
    })
}

#[cfg(test)]
mod tests;
