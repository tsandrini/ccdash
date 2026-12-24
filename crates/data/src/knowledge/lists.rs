//! The notes as the API's lists: any of them (`GET /notes`) and the
//! progress entries as the timeline shows them (`GET /progress`).
//! Searched, filtered, sorted and paged here ([`crate::list`]).

use anyhow::Result;
use rusqlite::Connection;

use super::{Hit, Note, NoteKind, Status, columns, projects::Entry, row_note};
use crate::{
    list::{self, List, Order, Page, Spec, Where, fts_words},
    model::Session,
    time_range::Range,
    visibility::{SQL_NOTE_SEEN, Sight},
};

/// A note's project as a filter's choices name it: `workspace/project`,
/// `workspace/` for the notes of the whole workspace.
pub const PROJECT_KEY: &str = "notes.workspace || '/' || coalesce(notes.project, '')";

/// How well a note matches, the title above the summary above the body,
/// and a live one always above a retired one.
const BEST: Order = Order::desc(
    "relevance",
    "(notes.status NOT IN ('archived', 'superseded')) * 1e6 - bm25(notes_fts, 5.0, 3.0, 1.0)",
);

/// What `GET /notes` can be asked.
pub static NOTES: Spec = Spec {
    orders: &[
        Order::desc("updated", "notes.updated_at"),
        Order::desc("created", "notes.created_at"),
        Order::desc("recalls", "notes.recalls"),
        Order::asc("title", "notes.title COLLATE NOCASE"),
    ],
    best: Some(&BEST),
    id: "notes.id",
    search: true,
    turns: true,
};

/// What `GET /progress` can be asked.
pub static PROGRESS: Spec = Spec {
    orders: &[
        Order::desc("logged", "notes.created_at"),
        Order::desc("updated", "notes.updated_at"),
    ],
    best: None,
    id: "notes.id",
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
            .always("notes.workspace IN (SELECT value FROM json_each(:among))")
            .bind(":among", among)
            .one_of(
                "workspace",
                "notes.workspace",
                ":workspaces",
                &self.workspaces,
            )
            .one_of("kind", "notes.kind", ":kinds", &kinds)
            .one_of("status", "notes.status", ":statuses", &statuses);
        let rows = if self.projects.is_empty() {
            rows
        } else {
            rows.when(
                "project",
                format!(
                    "{PROJECT_KEY} IN (SELECT value FROM json_each(:projects))
                        OR notes.project IN (SELECT value FROM json_each(:projects))"
                ),
            )
            .bind(":projects", serde_json::json!(self.projects).to_string())
        };
        match &list.q {
            None => ("notes", rows),
            Some(q) => (
                "notes_fts JOIN notes ON notes.id = notes_fts.rowid",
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
    let rows = within(rows, "notes.updated_at", range);
    let passage = passage(list);
    list::page(
        conn,
        &format!("{}, {passage}", columns("notes")),
        from,
        &rows,
        &NOTES,
        list,
        |r| {
            let card = row_note(r)?.card();
            let snippet = one_line(r.get(19)?).unwrap_or_else(|| card.excerpt.clone());
            Ok(Hit { card, snippet })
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
    let mut rows = within(rows, "notes.created_at", range).always("notes.kind = 'progress'");
    if let Some(issue) = issue {
        rows = rows
            .when("issue", "notes.extra ->> '$.issue' = :issue")
            .bind(":issue", issue.to_owned());
    }
    let page: Page<Note> = list::page(
        conn,
        &columns("notes"),
        from,
        &rows,
        &PROGRESS,
        list,
        row_note,
    )?;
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
