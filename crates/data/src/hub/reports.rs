//! What the data layer names of the hub's reports: the event a publish
//! leaves, a report's file for `ccdash export`, and the reports as the
//! panel lists them.

use std::{fs, path::Path};

use anyhow::Result;
use jiff::tz::TimeZone;
use rusqlite::{Connection, functions::FunctionFlags};
use serde::Serialize;

use crate::{
    TS,
    knowledge::{
        Card, Note, columns,
        lists::{Covers, PROJECT_KEY, within},
        row_note, valid_slug,
    },
    list::{self, Choice, List, Order, Page, Spec},
    time_range::{Range, day_of, day_start},
    visibility::Sight,
};

/// The conversation event a session's publish leaves (`conversation::Item::Report`).
pub const EVENT: &str = "report";

/// A workspace name as a directory name: nothing that walks.
pub fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && !name.contains(['/', '\\', '\0'])
        && name.len() <= 200
}

/// `ccdash export`: the HTML next to the note's markdown, when it exists.
pub fn export_file(dir: &Path, workspace: &str, slug: &str) -> Option<Vec<u8>> {
    if !plain(workspace) || !valid_slug(slug) {
        return None;
    }
    fs::read(dir.join(workspace).join(format!("{slug}.html"))).ok()
}

/// A report as the panel lists it: its note's card and what the hub keeps
/// of its file (the note's `extra`, written at each publish).
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ReportCard {
    #[serde(flatten)]
    pub card: Card,
    /// The day it was made (`YYYY-MM-DD`) when its publisher said so, as
    /// an import of an older file does; None: the day it was published.
    pub date: Option<String>,
    /// When the file was last published (ms).
    pub published_at: Option<i64>,
    /// The file's size in bytes.
    pub bytes: Option<u64>,
    /// The machine it was published from.
    pub host: Option<String>,
    /// When it was made (ms), in the caller's zone ([`made_at`]).
    pub made_at: i64,
    /// The stretch of the abstract (markdown) the search matched; None
    /// without a search, or when only the title or the summary did.
    pub passage: Option<String>,
}

/// What `GET /reports` answers.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct ReportList {
    #[serde(flatten)]
    pub page: Page<ReportCard>,
    pub workspaces: Vec<Choice>,
    /// `workspace/project`, `workspace/` for a report of the whole workspace.
    pub projects: Vec<Choice>,
    pub statuses: Vec<Choice>,
}

/// When its file was last published (ms), else when its note changed.
const PUBLISHED: &str = "CASE WHEN json_type(notes.extra, '$.published_at') = 'integer' \
    AND typeof(notes.extra ->> '$.published_at') = 'integer' \
    THEN notes.extra ->> '$.published_at' ELSE notes.updated_at END";

/// When it was made (ms): [`made_at`] in SQL, over the caller's zone.
const MADE: &str = "report_made(notes.extra ->> '$.date', \
    CASE WHEN json_type(notes.extra, '$.published_at') = 'integer' \
    AND typeof(notes.extra ->> '$.published_at') = 'integer' \
    THEN notes.extra ->> '$.published_at' ELSE notes.updated_at END)";

/// What `GET /reports` can be asked.
pub static REPORTS: Spec = Spec {
    orders: &[
        Order::desc("made", MADE),
        Order::desc("published", PUBLISHED),
        Order::asc("title", "notes.title COLLATE NOCASE"),
        Order::asc(
            "project",
            "(notes.workspace || '/' || coalesce(notes.project, '')) COLLATE NOCASE",
        ),
        Order::desc("recalls", "notes.recalls"),
        Order::desc(
            "bytes",
            "CASE json_type(notes.extra, '$.bytes') WHEN 'integer' \
                THEN notes.extra ->> '$.bytes' END",
        ),
        Order::asc("host", "nullif(notes.extra ->> '$.host', '')"),
        Order::desc("version", "notes.version"),
    ],
    best: None,
    id: "notes.id",
    search: true,
    turns: true,
};

/// When a report was made: the start in `zone` of the day its publisher
/// named (`YYYY-MM-DD`, an import of an older file), never later than it
/// was `published` (ms); the moment it was published when it named none,
/// that same day (there or in UTC, as the hub writes a file's day), or a
/// day no calendar has.
pub fn made_at(date: Option<&str>, published: i64, zone: &TimeZone) -> i64 {
    let Some(date) = date else { return published };
    let same = |zone: &TimeZone| day_of(published, zone).as_deref() == Some(date);
    if same(zone) || same(&TimeZone::UTC) {
        return published;
    }
    day_start(date, zone).map_or(published, |made| made.min(published))
}

impl ReportCard {
    /// The card of a `report` note; a fact its `extra` lacks or holds in
    /// another shape (a note written by hand) is None.
    fn of(note: &Note, passage: Option<String>, zone: &TimeZone) -> Self {
        let text = |key: &str| {
            note.extra[key]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let date = text("date");
        let published_at = note.extra["published_at"].as_i64();
        Self {
            card: note.card(),
            made_at: made_at(
                date.as_deref(),
                published_at.unwrap_or(note.updated_at),
                zone,
            ),
            date,
            published_at,
            bytes: note.extra["bytes"].as_u64(),
            host: text("host"),
            passage,
        }
    }
}

/// A page of the reports `covers` names that were made in `range`, with
/// the choices of its filters. What `sight` hides is in no page and no
/// count.
pub fn list(
    conn: &Connection,
    covers: &Covers,
    range: &Range,
    list: &List,
    sight: &Sight,
) -> Result<ReportList> {
    let zone = range.zone.clone();
    conn.create_scalar_function(
        "report_made",
        2,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        move |ctx| {
            // NOTE: a date of another shape (a note written by hand) is none
            let date = ctx.get_raw(0).as_str().ok();
            Ok(made_at(date, ctx.get(1)?, &zone))
        },
    )?;
    let (from, rows) = covers.rows(list, sight);
    let rows = within(rows, MADE, range).always("notes.kind = 'report'");
    let passage = match list.q {
        Some(_) => "snippet(notes_fts, 2, char(2), char(3), '…', 24)",
        None => "NULL",
    };
    let page = list::page(
        conn,
        &format!("{}, {passage}", columns("notes")),
        from,
        &rows,
        &REPORTS,
        list,
        |r| {
            let passage = r
                .get::<_, Option<String>>(19)?
                // NOTE: without a match in the abstract the snippet is just its start
                .filter(|s| s.contains('\u{2}'))
                .map(|s| s.replace(['\u{2}', '\u{3}'], ""));
            Ok(ReportCard::of(&row_note(r)?, passage, &range.zone))
        },
    )?;
    let facet = |filter, expr| list::facet(conn, from, &rows, filter, expr);
    Ok(ReportList {
        page,
        workspaces: facet("workspace", "notes.workspace")?,
        projects: facet("project", PROJECT_KEY)?,
        statuses: facet("status", "notes.status")?,
    })
}

#[cfg(test)]
mod tests;
