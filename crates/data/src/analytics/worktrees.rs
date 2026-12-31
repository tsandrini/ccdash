//! Worktrees over the range, from the hub's log of them
//! (`crate::worktrees::log`): how many were made, how they ended, how
//! long they lived, and where.
//!
//! A worktree that travels has a copy on every machine; the copies of one
//! name in one repository whose lives overlap are counted as one worktree.
//! How one ended is read off the last thing a machine said of it: nothing
//! uncommitted and nothing the base checkout lacks is taken as landed.

use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;

use super::{Clock, DAY_MS, HOUR_MS};
use crate::{TS, workspace::Scope};

/// Upper bounds of the bins of a worktree's life; the last bin is open.
const LIFE_BOUNDS_MS: [i64; 5] = [HOUR_MS, 6 * HOUR_MS, DAY_MS, 3 * DAY_MS, 7 * DAY_MS];
/// How many of the longest-open worktrees are listed.
const OLDEST: usize = 10;

#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorktreeStats {
    /// When the hub began to log worktrees: before it nothing is known.
    /// None while no machine has reported any.
    #[ts(type = "number | null")]
    pub since: Option<i64>,
    /// One per bucket of the range, in step with `Analytics::buckets`.
    pub series: Vec<WorktreeBucket>,
    pub made: u32,
    /// Ended with nothing uncommitted and nothing the base checkout
    /// lacked.
    pub landed: u32,
    /// Ended while it still held uncommitted files or commits of its own.
    pub dropped: u32,
    /// Ended without ever having held either.
    pub unused: u32,
    /// Open at the range's end.
    pub open: u32,
    /// Sessions seen working in one of them.
    pub sessions: u32,
    #[ts(type = "Array<number>")]
    pub life_bounds_ms: [i64; 5],
    /// How long the ones that ended in the range lived, binned by
    /// `life_bounds_ms`; those made before the log began are left out.
    pub lives: [u32; 6],
    #[ts(type = "number | null")]
    pub median_life_ms: Option<i64>,
    /// Per repository, most made first.
    pub repos: Vec<RepoWorktrees>,
    /// Per machine: where they were made, and how many copies are open.
    pub hosts: Vec<HostWorktreeUse>,
    /// The open ones, the longest open first.
    pub oldest: Vec<OpenWorktree>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct WorktreeBucket {
    pub made: u32,
    pub landed: u32,
    pub dropped: u32,
    pub unused: u32,
    /// Open at the bucket's end.
    pub open: u32,
}

#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct RepoWorktrees {
    pub workspace: String,
    pub project: Option<String>,
    pub made: u32,
    pub landed: u32,
    pub dropped: u32,
    pub unused: u32,
    pub open: u32,
    #[ts(type = "number | null")]
    pub median_life_ms: Option<i64>,
    /// The most files each held at once, summed.
    pub files: u32,
}

#[derive(Debug, Default, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct HostWorktreeUse {
    pub host: String,
    /// Worktrees first seen on this machine.
    pub made: u32,
    /// Copies open on it at the range's end.
    pub open: u32,
}

#[derive(Debug, Serialize, TS)]
#[ts(export_to = "types.ts")]
pub struct OpenWorktree {
    pub name: String,
    pub workspace: String,
    pub project: Option<String>,
    /// The machine it was first seen on, and where it is there.
    pub host: String,
    pub path: String,
    /// Every machine that has a copy.
    pub hosts: Vec<String>,
    #[ts(type = "number")]
    pub since: i64,
    /// False for one that was there when the log began: `since` is then
    /// when it was first seen.
    pub known_start: bool,
    pub files: u32,
    pub ahead: u32,
}

/// A row of the log.
struct Row {
    host: String,
    path: String,
    workspace: String,
    project: Option<String>,
    name: String,
    first_at: i64,
    known_start: bool,
    gone_at: Option<i64>,
    peak_files: u32,
    peak_ahead: u32,
    last_files: u32,
    last_ahead: u32,
    sessions: Vec<String>,
}

/// A worktree: its copies on the machines as one.
struct Task {
    workspace: String,
    project: Option<String>,
    name: String,
    /// Its first copy's machine and path.
    host: String,
    path: String,
    first_at: i64,
    known_start: bool,
    /// When its last copy went; None while one is open.
    end: Option<i64>,
    peak_files: u32,
    peak_ahead: u32,
    /// What the open copies hold now.
    files: u32,
    ahead: u32,
    /// A copy ended with nothing left in it.
    clean_end: bool,
    sessions: BTreeSet<String>,
    /// Each copy's machine with when it went.
    copies: Vec<(String, Option<i64>)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Landed,
    Dropped,
    Unused,
}

impl Task {
    fn starting(row: Row) -> Self {
        let mut task = Self {
            workspace: row.workspace.clone(),
            project: row.project.clone(),
            name: row.name.clone(),
            host: row.host.clone(),
            path: row.path.clone(),
            first_at: row.first_at,
            known_start: row.known_start,
            end: Some(i64::MIN),
            peak_files: 0,
            peak_ahead: 0,
            files: 0,
            ahead: 0,
            clean_end: false,
            sessions: BTreeSet::new(),
            copies: Vec::new(),
        };
        task.join(row);
        task
    }

    /// Whether `row` is another copy of this worktree: its life touches
    /// this one's.
    fn takes(&self, row: &Row) -> bool {
        self.end.is_none_or(|end| row.first_at <= end)
    }

    fn join(&mut self, row: Row) {
        self.known_start |= row.known_start;
        self.end = match (self.end, row.gone_at) {
            (Some(end), Some(gone)) => Some(end.max(gone)),
            _ => None,
        };
        self.peak_files = self.peak_files.max(row.peak_files);
        self.peak_ahead = self.peak_ahead.max(row.peak_ahead);
        match row.gone_at {
            Some(_) => self.clean_end |= row.last_files == 0 && row.last_ahead == 0,
            None => {
                self.files = self.files.max(row.last_files);
                self.ahead = self.ahead.max(row.last_ahead);
            }
        }
        self.sessions.extend(row.sessions);
        self.copies.push((row.host, row.gone_at));
    }

    /// How it ended; None while a copy is open.
    fn outcome(&self) -> Option<Outcome> {
        self.end?;
        Some(if self.peak_files == 0 && self.peak_ahead == 0 {
            Outcome::Unused
        } else if self.clean_end {
            Outcome::Landed
        } else {
            Outcome::Dropped
        })
    }

    fn open_at(&self, at: i64) -> bool {
        self.first_at < at && self.end.is_none_or(|end| end >= at)
    }
}

/// The log's rows in scope that began before the range ends, as
/// worktrees, oldest first.
fn tasks(conn: &Connection, scope: &Scope) -> Result<Vec<Task>> {
    let mut stmt = conn.prepare_cached(
        "SELECT m.name, l.path, w.identifier, coalesce(p.name, l.directory), l.name, l.first_at,
                l.known_start, l.gone_at, l.peak_files, l.peak_ahead, l.last_files, l.last_ahead,
                l.sessions
            FROM worktree_log l JOIN machines m ON m.id = l.machine_id
                JOIN workspaces w ON w.id = l.workspace_id
                LEFT JOIN projects p ON p.id = l.project_id
            WHERE l.first_at < ?1 ORDER BY l.first_at, l.id",
    )?;
    let rows = stmt.query_map([scope.until], |r| {
        Ok(Row {
            host: r.get(0)?,
            path: r.get(1)?,
            workspace: r.get(2)?,
            project: r.get(3)?,
            name: r.get(4)?,
            first_at: r.get(5)?,
            known_start: r.get(6)?,
            gone_at: r.get(7)?,
            peak_files: r.get(8)?,
            peak_ahead: r.get(9)?,
            last_files: r.get(10)?,
            last_ahead: r.get(11)?,
            sessions: serde_json::from_str(&r.get::<_, String>(12)?).unwrap_or_default(),
        })
    })?;
    // NOTE: the newest worktree of a name is the only one a new copy can belong to
    let mut newest: BTreeMap<(String, Option<String>, String), usize> = BTreeMap::new();
    let mut tasks: Vec<Task> = Vec::new();
    for row in rows {
        let row = row?;
        if !scope.covers(&row.host, Some(&row.workspace)) {
            continue;
        }
        let key = (row.workspace.clone(), row.project.clone(), row.name.clone());
        match newest.get(&key).copied().filter(|&i| tasks[i].takes(&row)) {
            Some(i) => tasks[i].join(row),
            None => {
                newest.insert(key, tasks.len());
                tasks.push(Task::starting(row));
            }
        }
    }
    Ok(tasks)
}

fn median(mut values: Vec<i64>) -> Option<i64> {
    values.sort_unstable();
    values.get(values.len() / 2).copied()
}

/// The section for `scope`, its series in the buckets of `clock`.
pub(super) fn worktrees(conn: &Connection, scope: &Scope, clock: &Clock) -> Result<WorktreeStats> {
    let since: Option<i64> = conn.query_row(
        "SELECT min(worktrees_since) FROM machines
            WHERE ?1 IS NULL OR name IN (SELECT value FROM json_each(?1))",
        [scope.hosts_param()],
        |r| r.get(0),
    )?;
    let mut out = WorktreeStats {
        since,
        series: vec![WorktreeBucket::default(); clock.count],
        life_bounds_ms: LIFE_BOUNDS_MS,
        ..WorktreeStats::default()
    };
    let in_range = |at: i64| (scope.since..scope.until).contains(&at);
    let mut lives = Vec::new();
    let mut repos: BTreeMap<(String, Option<String>), (RepoWorktrees, Vec<i64>)> = BTreeMap::new();
    let mut hosts: BTreeMap<String, HostWorktreeUse> = BTreeMap::new();
    let mut sessions: BTreeSet<String> = BTreeSet::new();
    let mut open: Vec<&Task> = Vec::new();
    let tasks = tasks(conn, scope)?;
    for task in &tasks {
        // NOTE: one that ended before the range is no part of it
        if task.end.is_some_and(|end| end < scope.since) {
            continue;
        }
        let (repo, repo_lives) = repos
            .entry((task.workspace.clone(), task.project.clone()))
            .or_insert_with(|| {
                (
                    RepoWorktrees {
                        workspace: task.workspace.clone(),
                        project: task.project.clone(),
                        ..RepoWorktrees::default()
                    },
                    Vec::new(),
                )
            });
        repo.files += task.peak_files;
        sessions.extend(task.sessions.iter().cloned());
        if task.known_start && in_range(task.first_at) {
            out.made += 1;
            repo.made += 1;
            out.series[clock.index(task.first_at)].made += 1;
            hosts
                .entry(task.host.clone())
                .or_insert_with(|| HostWorktreeUse {
                    host: task.host.clone(),
                    ..HostWorktreeUse::default()
                })
                .made += 1;
        }
        if let (Some(end), Some(outcome)) = (task.end.filter(|&end| in_range(end)), task.outcome())
        {
            let bucket = &mut out.series[clock.index(end)];
            let (total, of_repo, of_bucket) = match outcome {
                Outcome::Landed => (&mut out.landed, &mut repo.landed, &mut bucket.landed),
                Outcome::Dropped => (&mut out.dropped, &mut repo.dropped, &mut bucket.dropped),
                Outcome::Unused => (&mut out.unused, &mut repo.unused, &mut bucket.unused),
            };
            *total += 1;
            *of_repo += 1;
            *of_bucket += 1;
            if task.known_start {
                lives.push(end - task.first_at);
                repo_lives.push(end - task.first_at);
            }
        }
        if task.open_at(scope.until) {
            out.open += 1;
            repo.open += 1;
            open.push(task);
        }
        for (host, gone) in &task.copies {
            if task.first_at < scope.until && gone.is_none_or(|gone| gone >= scope.until) {
                hosts
                    .entry(host.clone())
                    .or_insert_with(|| HostWorktreeUse {
                        host: host.clone(),
                        ..HostWorktreeUse::default()
                    })
                    .open += 1;
            }
        }
        for (i, bucket) in out.series.iter_mut().enumerate() {
            let end = clock.start(clock.first + i as i64 + 1).min(scope.until);
            // NOTE: before the log began nothing is known, not "none were open"
            if since.is_some_and(|since| end > since) && task.open_at(end) {
                bucket.open += 1;
            }
        }
    }
    out.sessions = u32::try_from(sessions.len()).unwrap_or(u32::MAX);
    for life in &lives {
        out.lives[LIFE_BOUNDS_MS.iter().take_while(|b| life >= b).count()] += 1;
    }
    out.median_life_ms = median(lives);
    out.repos = repos
        .into_values()
        .map(|(mut repo, lives)| {
            repo.median_life_ms = median(lives);
            repo
        })
        .collect();
    out.repos.sort_by(|a, b| {
        (b.made + b.open)
            .cmp(&(a.made + a.open))
            .then_with(|| (&a.workspace, &a.project).cmp(&(&b.workspace, &b.project)))
    });
    out.hosts = hosts.into_values().collect();
    open.sort_by_key(|task| task.first_at);
    out.oldest = open
        .into_iter()
        .take(OLDEST)
        .map(|task| {
            let mut hosts: Vec<String> = task
                .copies
                .iter()
                .filter(|(_, gone)| gone.is_none())
                .map(|(host, _)| host.clone())
                .collect();
            hosts.sort();
            hosts.dedup();
            OpenWorktree {
                name: task.name.clone(),
                workspace: task.workspace.clone(),
                project: task.project.clone(),
                host: task.host.clone(),
                path: task.path.clone(),
                hosts,
                since: task.first_at,
                known_start: task.known_start,
                files: task.files,
                ahead: task.ahead,
            }
        })
        .collect();
    Ok(out)
}

#[cfg(test)]
mod tests;
