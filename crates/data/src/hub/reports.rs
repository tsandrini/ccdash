//! What the data layer names of the hub's reports: the event a publish
//! leaves, a report's file for `ccdash export`, and the reports as the
//! panel lists them.

use std::{fs, path::Path};

use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;

use crate::{
    TS,
    knowledge::{self, Card, Filter, Note, NoteKind, Status, valid_slug},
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
    /// The abstract (the note's body, markdown): what the panel's search
    /// reads besides the title and the summary.
    pub body: String,
}

impl ReportCard {
    /// The card of a `report` note; a fact its `extra` lacks or holds in
    /// another shape (a note written by hand) is None.
    pub fn of(note: &Note) -> Self {
        let text = |key: &str| {
            note.extra[key]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        Self {
            card: note.card(),
            date: text("date"),
            published_at: note.extra["published_at"].as_i64(),
            bytes: note.extra["bytes"].as_u64(),
            host: text("host"),
            body: note.body.clone(),
        }
    }
}

/// Every report of `workspace` in `statuses` (of one project when given),
/// the note changed last first: no limit short of [`Filter`]'s 10 000, since the panel
/// searches, sorts and pages them itself. What `sight` hides is left out.
pub fn list(
    conn: &Connection,
    workspace: &str,
    statuses: &[Status],
    project: Option<&str>,
    sight: &Sight,
) -> Result<Vec<ReportCard>> {
    Ok(knowledge::list_notes(
        conn,
        workspace,
        &Filter {
            kinds: &[NoteKind::Report],
            statuses,
            project,
            limit: 0,
            sight,
        },
    )?
    .iter()
    .map(ReportCard::of)
    .collect())
}

#[cfg(test)]
mod tests;
