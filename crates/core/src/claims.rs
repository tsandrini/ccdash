//! What a claim reads as, and whether a path lies under it: the half of
//! `claims` the collector's tools share with the hub. Making, keeping and
//! ending a claim is the data layer's `claims`.

use crate::{
    model::Claim,
    workspace::{after_key, path_key},
};

pub const MINUTE_MS: i64 = 60_000;

/// `path` relative to `base` when it lies under it; unchanged for an
/// empty base.
pub fn relative<'a>(path: &'a str, base: &str) -> &'a str {
    let base = path_key(base);
    let base = base.trim_end_matches('/');
    if base.is_empty() {
        return path;
    }
    let under = path_key(path)
        .strip_prefix(base)
        .and_then(|rest| rest.strip_prefix('/'))
        .is_some_and(|rest| !rest.is_empty());
    // NOTE: cut from `path` itself, which keeps its case
    under
        .then(|| after_key(path, base.len() + 1))
        .flatten()
        .unwrap_or(path)
}

/// `"what" (a, b; on issue x; lapses in 42 min)`, paths relative to `base`.
pub fn describe(claim: &Claim, base: &str, now: i64) -> String {
    let mut details: Vec<String> = Vec::new();
    if !claim.paths.is_empty() {
        let paths: Vec<&str> = claim.paths.iter().map(|p| relative(p, base)).collect();
        details.push(paths.join(", "));
    }
    if let Some(issue) = &claim.issue {
        details.push(format!("on issue {issue}"));
    }
    if let Some(until) = claim.until {
        let left = (until - now).max(0) / MINUTE_MS;
        details.push(format!("lapses in {left} min"));
    }
    if details.is_empty() {
        format!("\"{}\"", claim.what)
    } else {
        format!("\"{}\" ({})", claim.what, details.join("; "))
    }
}

/// Whether `path` is `root` or below it; Windows paths in any case and
/// with either separator.
pub fn within(path: &str, root: &str) -> bool {
    let (path, root) = (path_key(path), path_key(root));
    let root = root.trim_end_matches('/');
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with('/'))
}
