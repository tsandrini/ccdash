//! Completing a path in the panel's composer: what the hub asks a machine
//! for (`ToCollector::PathAsk`, `ToHub::PathAnswer`) and how the names of a
//! directory are picked for what was typed. The hub makes an absolute path
//! of what was typed and decides who may see it, the machine reads the one
//! directory it is named.

use serde::{Deserialize, Serialize};

use crate::TS;

/// The most names one answer holds. A directory with more is asked again
/// with more of the name typed.
pub const MAX_ENTRIES: usize = 200;

/// The longest directory or name that is looked up, in bytes.
pub const MAX_TYPED: usize = 4096;

/// A name in a directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts")]
pub struct PathEntry {
    pub name: String,
    /// A directory, or a link to one.
    pub dir: bool,
}

/// What a machine found in the directory it was asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    /// The directory once its links are followed; below a workspace's
    /// directory it is named by that one, as the hub knows it.
    pub real: String,
    pub entries: Vec<PathEntry>,
    /// Names that match were left out ([`MAX_ENTRIES`]).
    pub more: bool,
}

/// Picks a directory's names for what was typed of one: those that hold it
/// in any case, the ones that start with it first.
///
/// # Examples
///
/// ```ignore
/// let mut pick = Pick::new("re");
/// for (name, dir) in [("src", true), ("README.md", false)] {
///     if pick.wants(name) {
///         pick.add(name.to_owned(), dir);
///     }
/// }
/// assert_eq!(pick.done().0[0].name, "README.md");
/// ```
#[derive(Debug)]
pub struct Pick {
    typed: String,
    found: Vec<PathEntry>,
}

impl Pick {
    pub fn new(typed: &str) -> Self {
        Self {
            typed: typed.to_lowercase(),
            found: Vec::new(),
        }
    }

    /// Whether `name` is one to offer: it holds what was typed, and nothing
    /// that cannot stand in a line of text.
    pub fn wants(&self, name: &str) -> bool {
        !name.chars().any(char::is_control) && name.to_lowercase().contains(&self.typed)
    }

    /// Takes a name [`Pick::wants`] agreed to.
    pub fn add(&mut self, name: String, dir: bool) {
        self.found.push(PathEntry { name, dir });
    }

    /// The first [`MAX_ENTRIES`] in order, and whether there were more:
    /// what starts with the typed name, then what is not hidden, then the
    /// directories, by name.
    // NOTE: the panel narrows a whole answer in the same order (`rank` in `web/src/lib/paths.ts`)
    pub fn done(self) -> (Vec<PathEntry>, bool) {
        let Self { typed, mut found } = self;
        found.sort_by_cached_key(|e| {
            let name = e.name.to_lowercase();
            (
                !name.starts_with(&typed),
                name.starts_with('.'),
                !e.dir,
                name,
                e.name.clone(),
            )
        });
        let more = found.len() > MAX_ENTRIES;
        found.truncate(MAX_ENTRIES);
        (found, more)
    }
}

#[cfg(test)]
mod tests;
