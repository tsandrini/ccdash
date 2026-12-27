//! Merges a version's files with a later version's: what two makers
//! changed from the same version, in one.
//!
//! By file first, then by line where both changed one file. It merges
//! only what lies apart: changes to the same lines, or to lines next to
//! each other, are a clash, also where a looser tool would find an order
//! for them. What comes out is a draft that is read again, and one that
//! was not merged says why.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use super::File;

/// The most cells of the tables that compare the texts of one merge, all
/// files together: 1400 changed lines against 1400, once. What takes more
/// is not merged: a publish waits for it, and so does every other write.
const MAX_CELLS: usize = 2_000_000;

/// The files of a version that holds what `ours` changed from `base` and
/// what `theirs` did, by path.
///
/// # Errors
///
/// The paths where the two clash: the same or neighbouring lines were
/// changed in two ways, a file one of them changed was taken out by the
/// other, or a file that is no text was changed by both.
///
/// # Examples
///
/// ```
/// use ccdash_core::harness::{File, merge};
/// let version = |text| [File::text("SKILL.md", text)];
/// let merged = merge(
///     &version("a\nb\nc\n"),
///     &version("A\nb\nc\n"),
///     &version("a\nb\nC\n"),
/// );
/// assert_eq!(merged.unwrap(), version("A\nb\nC\n"));
/// ```
pub fn merge(base: &[File], ours: &[File], theirs: &[File]) -> Result<Vec<File>, Vec<String>> {
    let (base, ours, theirs) = (by_path(base), by_path(ours), by_path(theirs));
    let paths: BTreeSet<&str> = ours.keys().chain(theirs.keys()).copied().collect();
    let (mut merged, mut clashes) = (Vec::new(), Vec::new());
    let mut cells = MAX_CELLS;
    for path in paths {
        match one(
            base.get(path).copied(),
            ours.get(path).copied(),
            theirs.get(path).copied(),
            &mut cells,
        ) {
            Ok(file) => merged.extend(file),
            Err(()) => clashes.push(path.to_owned()),
        }
    }
    if clashes.is_empty() {
        Ok(merged)
    } else {
        Err(clashes)
    }
}

fn by_path(files: &[File]) -> BTreeMap<&str, &File> {
    let named = files.iter().map(|file| (file.path.as_str(), file));
    named.collect()
}

/// One path of [`merge`]: its file, or none where it is taken out.
fn one(
    base: Option<&File>,
    ours: Option<&File>,
    theirs: Option<&File>,
    cells: &mut usize,
) -> Result<Option<File>, ()> {
    if theirs == base || ours == theirs {
        return Ok(ours.cloned());
    }
    if ours == base {
        return Ok(theirs.cloned());
    }
    let (Some(ours), Some(theirs)) = (ours, theirs) else {
        return Err(());
    };
    let content = if ours.content == theirs.content {
        ours.content.clone()
    } else {
        let base = base.ok_or(())?;
        match (&base.content, &ours.content, &theirs.content) {
            (b, o, t) if t == b => o.clone(),
            (b, o, t) if o == b => t.clone(),
            (b, o, t) => lines(text(b)?, text(o)?, text(t)?, cells)?.into_bytes(),
        }
    };
    // NOTE: of two values one is the base's, so the other is the change
    let was = base.is_some_and(|base| base.executable);
    let executable = if ours.executable == was {
        theirs.executable
    } else {
        ours.executable
    };
    Ok(Some(File {
        path: ours.path.clone(),
        content,
        executable,
    }))
}

/// `content` as a text, as far as it is one.
fn text(content: &[u8]) -> Result<&str, ()> {
    let text = std::str::from_utf8(content).map_err(|_| ())?;
    if text.contains('\0') {
        Err(())
    } else {
        Ok(text)
    }
}

/// The lines `was` of a text are the lines `now` of the other.
struct Hunk {
    was: Range<usize>,
    now: Range<usize>,
}

/// Merges two texts made from `base`, by line; each keeps its line ends.
fn lines(base: &str, ours: &str, theirs: &str, cells: &mut usize) -> Result<String, ()> {
    let split = |text| -> Vec<&str> { str::split_inclusive(text, '\n').collect() };
    let (base, ours, theirs) = (split(base), split(ours), split(theirs));
    let (left, right) = (hunks(&base, &ours, cells)?, hunks(&base, &theirs, cells)?);
    let (mut left, mut right) = (left.iter().peekable(), right.iter().peekable());
    let mut out = String::new();
    let mut at = 0;
    loop {
        let start = match (left.peek(), right.peek()) {
            (Some(l), Some(r)) => l.was.start.min(r.was.start),
            (Some(one), None) | (None, Some(one)) => one.was.start,
            (None, None) => break,
        };
        // the changes of both that touch each other, one after the other
        let mut end = start;
        let (mut from_left, mut from_right) = (Vec::new(), Vec::new());
        loop {
            if let Some(hunk) = left.next_if(|hunk| hunk.was.start <= end) {
                end = end.max(hunk.was.end);
                from_left.push(hunk);
            } else if let Some(hunk) = right.next_if(|hunk| hunk.was.start <= end) {
                end = end.max(hunk.was.end);
                from_right.push(hunk);
            } else {
                break;
            }
        }
        let l = side(&base, &ours, &from_left, start..end);
        let r = side(&base, &theirs, &from_right, start..end);
        out.extend(base[at..start].iter().copied());
        match (from_left.is_empty(), from_right.is_empty()) {
            (_, true) => out.push_str(&l),
            (true, false) => out.push_str(&r),
            (false, false) if l == r => out.push_str(&l),
            (false, false) => return Err(()),
        }
        at = end;
    }
    out.extend(base[at..].iter().copied());
    Ok(out)
}

/// What the lines `over` of the base are in the text `side` with `hunks`.
fn side(base: &[&str], side: &[&str], hunks: &[&Hunk], over: Range<usize>) -> String {
    let mut out = String::new();
    let mut at = over.start;
    for hunk in hunks {
        out.extend(base[at..hunk.was.start].iter().copied());
        out.extend(side[hunk.now.clone()].iter().copied());
        at = hunk.was.end;
    }
    out.extend(base[at..over.end].iter().copied());
    out
}

/// Where `new` differs from `old`, by their longest common lines. An error
/// where that takes more than the `cells` that are left ([`MAX_CELLS`]).
fn hunks(old: &[&str], new: &[&str], cells: &mut usize) -> Result<Vec<Hunk>, ()> {
    let alike =
        |pairs: &mut dyn Iterator<Item = (&&str, &&str)>| pairs.take_while(|(a, b)| a == b).count();
    let head = alike(&mut old.iter().zip(new));
    let (old_rest, new_rest) = (&old[head..], &new[head..]);
    let tail = alike(&mut old_rest.iter().rev().zip(new_rest.iter().rev()));
    let (a, b) = (
        &old_rest[..old_rest.len() - tail],
        &new_rest[..new_rest.len() - tail],
    );
    let width = b.len() + 1;
    let takes = (a.len() + 1).saturating_mul(width);
    *cells = cells.checked_sub(takes).ok_or(())?;
    // how many lines a[i..] and b[j..] have in common
    let mut common = vec![0_u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i * width + j] = if a[i] == b[j] {
                common[(i + 1) * width + j + 1] + 1
            } else {
                common[(i + 1) * width + j].max(common[i * width + j + 1])
            };
        }
    }
    let mut hunks: Vec<Hunk> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
            continue;
        }
        let (was, now) = (i, j);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                break;
            }
            let down = i < a.len()
                && (j == b.len() || common[(i + 1) * width + j] >= common[i * width + j + 1]);
            if down { i += 1 } else { j += 1 }
        }
        hunks.push(Hunk {
            was: head + was..head + i,
            now: head + now..head + j,
        });
    }
    Ok(hunks)
}

#[cfg(test)]
mod tests;
