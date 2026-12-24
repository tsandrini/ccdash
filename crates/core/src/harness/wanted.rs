//! What a machine is to have on its disk of the hub's instructions and
//! skills, and what it says of it.
//!
//! The hub names every published entry that reaches the machine with the
//! digests of its files ([`Wanted`], `ToCollector::HarnessWanted`). The
//! collector asks for the files of those it lacks (`ToHub::HarnessNeed`,
//! answered with a [`Body`]), writes them, and says how each entry stands
//! ([`On`], `ToHub::HarnessOn`). A file it wrote that somebody changed
//! since goes up as a proposal ([`Body`], `ToHub::HarnessChanged`): the
//! machine decides nothing. Nothing here reads a disk or a database.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{
    File, FoundFile, FoundKind, Kind, Scope, check_found_files, check_name, check_path, digest,
};
use crate::TS;

/// The protocol both sides speak this from: an older peer is sent none of
/// it.
pub const WANTED_SINCE: u32 = 35;
/// The longest reason a machine gives for how an entry stands, in
/// characters.
pub const MAX_ON_WHY: usize = 300;
/// The most entries one machine's answer names.
pub const MAX_ON: usize = 4096;

/// One file of a wanted entry, by the digest of its content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WantedFile {
    /// Relative to the entry's own place, with `/`.
    pub path: String,
    /// The SHA-256 of the content, in hex ([`digest`]).
    pub digest: String,
    /// Written with the bit that lets it run.
    #[serde(default)]
    pub executable: bool,
}

/// A published entry a machine is to have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    pub id: i64,
    pub kind: Kind,
    pub scope: Scope,
    pub name: String,
    pub version: u32,
    pub files: Vec<WantedFile>,
    /// What the owner turned down since that version was published, and the
    /// machines' own changes other versions came after ([`tree`]): a copy
    /// that reads like one of these is written over.
    #[serde(default)]
    pub refused: Vec<String>,
}

impl Wanted {
    /// Checks what a machine is about to write by: names that stay in the
    /// entry's place, and an instruction of its one file.
    ///
    /// # Errors
    ///
    /// What is wrong, in a sentence.
    pub fn check(&self) -> Result<(), String> {
        check_name(&self.name)?;
        self.scope.check()?;
        for file in &self.files {
            check_path(&file.path)?;
        }
        let main = self.kind.main_file(&self.name);
        let has_main = self.files.iter().any(|file| file.path == main);
        match self.kind {
            _ if !has_main => Err(format!("`{}` has no `{main}`", self.name)),
            Kind::Instruction if self.files.len() != 1 => {
                Err(format!("the instruction `{}` is not one file", self.name))
            }
            _ => Ok(()),
        }
    }
}

/// An entry the owner removed: a machine takes its copy away. Only what is
/// named here is taken away, never what the hub merely does not name: a
/// hub that lost its entries leaves the files where they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gone {
    pub kind: Kind,
    pub scope: Scope,
    pub name: String,
}

/// The files of one version of an entry, on the link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Body {
    pub id: i64,
    /// Down: the version they are of. Up: the version that was changed.
    pub version: u32,
    #[serde(deserialize_with = "super::found::found_files")]
    pub files: Vec<FoundFile>,
}

impl Body {
    /// The files as they are to be written or proposed.
    ///
    /// # Errors
    ///
    /// A content said to be base64 that is none, or files over a version's
    /// limits.
    pub fn read(self, kind: Kind) -> Result<Vec<File>, String> {
        let files = self
            .files
            .into_iter()
            .map(FoundFile::file)
            .collect::<Result<Vec<_>, _>>()?;
        let found = match kind {
            Kind::Instruction => FoundKind::Rule,
            Kind::Skill => FoundKind::Skill,
        };
        check_found_files(found, &files)?;
        Ok(files)
    }
}

/// How an entry stands on a machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export_to = "types.ts", rename = "HarnessOnState")]
#[serde(rename_all = "snake_case")]
pub enum OnState {
    /// ccdash wrote it, and it is as it was written.
    Written,
    /// Another file has its name, one ccdash did not write: left alone.
    Taken,
    /// What ccdash wrote was changed on the machine since: left alone
    /// until the owner decides on the change.
    Changed,
    /// It could not be written.
    Failed,
}

impl OnState {
    pub const ALL: [Self; 4] = [Self::Written, Self::Taken, Self::Changed, Self::Failed];

    /// The name the store and the API use.
    pub fn name(self) -> &'static str {
        match self {
            Self::Written => "written",
            Self::Taken => "taken",
            Self::Changed => "changed",
            Self::Failed => "failed",
        }
    }

    /// The state `name` names.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.name() == name)
    }
}

/// How one entry stands on a machine, as the machine says it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct On {
    pub id: i64,
    /// The version that lies there; none where ccdash wrote none.
    #[serde(default)]
    pub version: Option<u32>,
    pub state: OnState,
    /// Why it is not written, in a sentence.
    #[serde(default)]
    pub why: Option<String>,
}

/// One digest for a whole entry, by the path and the digest of each file:
/// what tells one state of it from another, whatever order they come in.
pub fn tree<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let files: BTreeMap<&str, &str> = files.into_iter().collect();
    let mut text = String::new();
    for (path, digest) in files {
        text.push_str(path);
        text.push('\n');
        text.push_str(digest);
        text.push('\n');
    }
    digest(text.as_bytes())
}

/// [`tree`] of files with their contents.
pub fn tree_of(files: &[File]) -> String {
    let digests: Vec<String> = files.iter().map(|file| digest(&file.content)).collect();
    tree(
        files
            .iter()
            .zip(&digests)
            .map(|(file, digest)| (file.path.as_str(), digest.as_str())),
    )
}

/// One edit of a text file in a proposal: `old` stands in the file exactly
/// once and becomes `new`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    /// Within the entry; none: its main file.
    #[serde(default)]
    pub path: Option<String>,
    pub old: String,
    pub new: String,
}

/// One whole file in a proposal, new or in the place of the one there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewFile {
    /// Within the entry; none: its main file.
    #[serde(default)]
    pub path: Option<String>,
    pub content: String,
    #[serde(default)]
    pub executable: bool,
}

/// What a session proposes (`Call::HarnessPropose`): a new entry, or a
/// change to one, made of the version it has and what is different.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub kind: Kind,
    pub name: String,
    /// For every machine and workspace; else for the session's workspace.
    #[serde(default)]
    pub everywhere: bool,
    /// Why, in one line: the owner reads it beside the difference.
    pub why: String,
    #[serde(default)]
    pub edits: Vec<Edit>,
    #[serde(default)]
    pub files: Vec<NewFile>,
    /// Files to take out, by path.
    #[serde(default)]
    pub remove: Vec<String>,
}

impl Proposal {
    /// The files that come of applying it to `files`: what is removed
    /// first, then whole files, then the edits in their order.
    ///
    /// # Errors
    ///
    /// What does not fit, in a sentence the session can act on: a file to
    /// remove or edit that is not there, a text that stands there never or
    /// more than once, nothing that differs.
    pub fn apply(&self, files: &[File]) -> Result<Vec<File>, String> {
        let main = self.kind.main_file(&self.name);
        let path_of = |path: &Option<String>| path.clone().unwrap_or_else(|| main.clone());
        let mut made: BTreeMap<String, File> = files
            .iter()
            .map(|file| (file.path.clone(), file.clone()))
            .collect();
        for path in &self.remove {
            if made.remove(path).is_none() {
                return Err(format!("`{path}` is not one of its files"));
            }
        }
        for file in &self.files {
            let path = path_of(&file.path);
            let file = File {
                path: path.clone(),
                content: file.content.clone().into_bytes(),
                executable: file.executable,
            };
            made.insert(path, file);
        }
        for edit in &self.edits {
            let path = path_of(&edit.path);
            let file = made
                .get_mut(&path)
                .ok_or_else(|| format!("`{path}` is not one of its files"))?;
            let text = std::str::from_utf8(&file.content)
                .map_err(|_| format!("`{path}` is no text: send it whole"))?;
            if edit.old.is_empty() {
                return Err(format!("an edit of `{path}` has an empty `old`"));
            }
            let there = match text.matches(edit.old.as_str()).count() {
                1 => text.replacen(edit.old.as_str(), &edit.new, 1),
                0 => {
                    return Err(format!(
                        "the `old` text of an edit is not in `{path}` as the hub has it: \
                        read the file again and copy the text exactly"
                    ));
                }
                many => {
                    return Err(format!(
                        "the `old` text of an edit is {many} times in `{path}`: take more of \
                        the lines around it"
                    ));
                }
            };
            file.content = there.into_bytes();
        }
        let made: Vec<File> = made.into_values().collect();
        let mut before = files.to_vec();
        before.sort_by(|a, b| a.path.cmp(&b.path));
        if made == before {
            return Err("nothing in it differs from what is there".into());
        }
        Ok(made)
    }
}

#[cfg(test)]
mod tests;
