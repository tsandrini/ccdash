//! What the data layer names of the hub's reports: the event a publish
//! leaves, and a report's file for `ccdash export`.

use std::{fs, path::Path};

use crate::knowledge::valid_slug;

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
