//! Claims: what a session says it is working on, as a short `what` and
//! the paths it covers, so other sessions keep clear. One per session; it
//! ends on `release`, when `until` passes, or with the session. Kept in
//! the hub's state and, to survive a restart, in the database.

pub use ccdash_core::claims::*;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{
    knowledge::valid_slug,
    model::Claim,
    workspace::{windows_path, windows_root},
};

// NOTE: `issue` is added to older databases by `store::ADDED_COLUMNS`
pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS claims (
    session TEXT PRIMARY KEY,
    what TEXT NOT NULL,
    paths TEXT NOT NULL,
    since INTEGER NOT NULL,
    until INTEGER,
    issue TEXT
);
";

const MAX_PATHS: usize = 20;
const MAX_WHAT: usize = 200;
const MAX_PATH: usize = 500;
/// A claim lapses after at most a day, whatever `until` asked for.
pub const MAX_UNTIL_MIN: i64 = 24 * 60;

/// A claim made at `now` by a session running in `cwd`: `paths` resolve
/// against `cwd` and must stay under `root` (the project, else the
/// workspace); `until_min` is minutes from now; `issue` names the issue
/// the work is on (a slug; whether it exists is not checked here).
pub fn new(
    what: &str,
    paths: &[String],
    until_min: Option<i64>,
    issue: Option<&str>,
    cwd: &str,
    root: &str,
    now: i64,
) -> Result<Claim, String> {
    let what = what.split_whitespace().collect::<Vec<_>>().join(" ");
    if what.is_empty() {
        return Err("say what you are working on".into());
    }
    if what.chars().count() > MAX_WHAT {
        return Err(format!("`what` is at most {MAX_WHAT} characters"));
    }
    if paths.len() > MAX_PATHS {
        return Err(format!(
            "at most {MAX_PATHS} paths; claim a directory instead"
        ));
    }
    let mut absolute: Vec<String> = Vec::new();
    for path in paths {
        let path = normalize(path, cwd)?;
        if !within(&path, root) {
            return Err(format!("{path} is outside {root}"));
        }
        if !absolute.contains(&path) {
            absolute.push(path);
        }
    }
    let until = match until_min {
        Some(min) if min <= 0 => return Err("`until` is minutes from now".into()),
        Some(min) => Some(now + min.min(MAX_UNTIL_MIN) * MINUTE_MS),
        None => None,
    };
    let issue = match issue.map(str::trim).filter(|i| !i.is_empty()) {
        Some(i) if valid_slug(i) => Some(i.to_owned()),
        Some(i) => return Err(format!("{i:?} is not an issue slug")),
        None => None,
    };
    Ok(Claim {
        what,
        paths: absolute,
        issue,
        since: now,
        until,
    })
}

/// `path` made absolute against `cwd`, without `.` parts, repeated or
/// trailing slashes; `..` is refused. A Windows session (its cwd says so)
/// takes `/` separators (`C:/…`, `//server/share/…`), as its workspace
/// directories do, and Git Bash's `/c/…` for `C:/…`.
pub fn normalize(path: &str, cwd: &str) -> Result<String, String> {
    let path = path.trim();
    if path.is_empty() {
        return Err("a path is empty".into());
    }
    if path.len() > MAX_PATH {
        return Err("a path is too long".into());
    }
    let windows = windows_path(cwd);
    let (path, cwd) = if windows {
        (git_bash(&path.replace('\\', "/")), cwd.replace('\\', "/"))
    } else {
        (path.to_owned(), cwd.to_owned())
    };
    let cwd_root = root_len(&cwd, windows).unwrap_or(0);
    let (root, base, rest) = match root_len(&path, windows) {
        Some(n) => (&path[..n], "", &path[n..]),
        // NOTE: `\x` on Windows is under the root of the cwd's drive or share
        None if windows && path.starts_with('/') => (&cwd[..cwd_root], "", &path[1..]),
        None => (&cwd[..cwd_root], &cwd[cwd_root..], path.as_str()),
    };
    let mut parts: Vec<&str> = base.split('/').filter(|p| !p.is_empty()).collect();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(format!("{path}: `..` is not allowed")),
            part => parts.push(part),
        }
    }
    let root = match root {
        "" if !windows => "/".to_owned(),
        // NOTE: a share named without a trailing slash (`//nas/p`)
        root if !root.is_empty() && !root.ends_with('/') => format!("{root}/"),
        root => root.to_owned(),
    };
    Ok(format!("{root}{}", parts.join("/")))
}

/// A Git Bash path (`/c/Users/…`, `/cygdrive/c/…`) as Windows writes it
/// (`C:/Users/…`); any other path as it is.
fn git_bash(path: &str) -> String {
    let rest = path.strip_prefix("/cygdrive").unwrap_or(path);
    let b = rest.as_bytes();
    if b.len() >= 2
        && b[0] == b'/'
        && b[1].is_ascii_alphabetic()
        && b.get(2).is_none_or(|c| *c == b'/')
    {
        let drive = char::from(b[1]).to_ascii_uppercase();
        format!("{drive}:/{}", rest.get(3..).unwrap_or(""))
    } else {
        path.to_owned()
    }
}

/// The length of `path`'s root: `/`; on Windows `C:/` or `//server/share/`.
fn root_len(path: &str, windows: bool) -> Option<usize> {
    if windows {
        windows_root(path)
    } else {
        path.starts_with('/').then_some(1)
    }
}

/// Whether the claim covers `path` (absolute).
pub fn covers(claim: &Claim, path: &str) -> bool {
    claim.paths.iter().any(|p| within(path, p))
}

/// Stores the claim of `session`, or removes it.
pub fn save(conn: &Connection, session: &str, claim: Option<&Claim>) -> Result<()> {
    match claim {
        Some(c) => {
            conn.execute(
                "INSERT INTO claims (session, what, paths, since, until, issue)
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                    ON CONFLICT (session) DO UPDATE SET what = excluded.what,
                    paths = excluded.paths, since = excluded.since, until = excluded.until,
                    issue = excluded.issue",
                params![
                    session,
                    c.what,
                    serde_json::to_string(&c.paths)?,
                    c.since,
                    c.until,
                    c.issue
                ],
            )?;
        }
        None => {
            conn.execute("DELETE FROM claims WHERE session = ?1", [session])?;
        }
    }
    Ok(())
}

/// The stored claim of `session`, unless it has lapsed.
pub fn load(conn: &Connection, session: &str, now: i64) -> Result<Option<Claim>> {
    let claim = conn
        .query_row(
            "SELECT what, paths, since, until, issue FROM claims WHERE session = ?1",
            [session],
            |r| {
                Ok(Claim {
                    what: r.get(0)?,
                    paths: serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default(),
                    since: r.get(2)?,
                    until: r.get(3)?,
                    issue: r.get(4)?,
                })
            },
        )
        .optional()?;
    Ok(claim.filter(|c| c.until.is_none_or(|u| u > now)))
}

/// Drops lapsed claims and those of sessions that ended.
pub fn prune(conn: &Connection, now: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM claims WHERE until < ?1
            OR session IN (SELECT id FROM sessions WHERE ended_at IS NOT NULL)",
        [now],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
