//! The tables of the workspace sync's hub side (`workspace::hub` in the
//! hub's crate): the store creates them.

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS workspace_units (
    unit TEXT PRIMARY KEY,
    workspace TEXT NOT NULL,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    size INTEGER NOT NULL DEFAULT 0,
    version INTEGER NOT NULL DEFAULT 0,
    at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS workspace_refs (
    unit TEXT NOT NULL,
    host TEXT NOT NULL,
    ref TEXT NOT NULL,
    commit_id TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (unit, host, ref)
);
CREATE TABLE IF NOT EXISTS workspace_conflicts (
    id INTEGER PRIMARY KEY,
    unit TEXT NOT NULL,
    host TEXT NOT NULL,
    path TEXT NOT NULL,
    kind TEXT NOT NULL,
    ours TEXT NOT NULL,
    theirs TEXT NOT NULL,
    other_host TEXT NOT NULL,
    at INTEGER NOT NULL,
    resolved_at INTEGER,
    how TEXT,
    pending TEXT,
    error TEXT
);
CREATE INDEX IF NOT EXISTS workspace_conflicts_open ON workspace_conflicts (unit, host)
    WHERE resolved_at IS NULL;
CREATE TABLE IF NOT EXISTS workspace_events (
    id INTEGER PRIMARY KEY,
    unit TEXT NOT NULL,
    host TEXT NOT NULL,
    kind TEXT NOT NULL,
    files INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS workspace_events_at ON workspace_events (at);
CREATE TABLE IF NOT EXISTS workspace_config (
    scope TEXT PRIMARY KEY,
    json TEXT NOT NULL,
    version INTEGER NOT NULL,
    at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS workspace_seen (
    host TEXT NOT NULL,
    unit TEXT NOT NULL,
    kind TEXT NOT NULL,
    size INTEGER NOT NULL,
    selected INTEGER NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (host, unit)
);
CREATE TABLE IF NOT EXISTS workspace_traffic (
    host TEXT NOT NULL,
    hour INTEGER NOT NULL,
    kind TEXT NOT NULL,
    requests INTEGER NOT NULL DEFAULT 0,
    bytes_in INTEGER NOT NULL DEFAULT 0,
    bytes_out INTEGER NOT NULL DEFAULT 0,
    ms INTEGER NOT NULL DEFAULT 0,
    failures INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (host, hour, kind)
);
CREATE TABLE IF NOT EXISTS workspace_cost (
    host TEXT NOT NULL,
    hour INTEGER NOT NULL,
    cpu_ms INTEGER NOT NULL DEFAULT 0,
    git_cpu_ms INTEGER NOT NULL DEFAULT 0,
    git_calls INTEGER NOT NULL DEFAULT 0,
    git_wall_ms INTEGER NOT NULL DEFAULT 0,
    io_read INTEGER NOT NULL DEFAULT 0,
    io_write INTEGER NOT NULL DEFAULT 0,
    passes INTEGER NOT NULL DEFAULT 0,
    snapshots INTEGER NOT NULL DEFAULT 0,
    pushes INTEGER NOT NULL DEFAULT 0,
    fetches INTEGER NOT NULL DEFAULT 0,
    push_ms INTEGER NOT NULL DEFAULT 0,
    fetch_ms INTEGER NOT NULL DEFAULT 0,
    failures INTEGER NOT NULL DEFAULT 0,
    rss_kb INTEGER NOT NULL DEFAULT 0,
    watches INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (host, hour)
);
CREATE TABLE IF NOT EXISTS workspace_transfers (
    id INTEGER PRIMARY KEY,
    host TEXT NOT NULL,
    unit TEXT NOT NULL,
    kind TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    ms INTEGER NOT NULL,
    at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS workspace_removed (
    unit TEXT NOT NULL,
    host TEXT NOT NULL,
    why TEXT,
    at INTEGER NOT NULL,
    PRIMARY KEY (unit, host)
);
";

/// Columns added after the tables' first release.
pub const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("workspace_seen", "excluded", "TEXT"),
    ("workspace_seen", "unsyncable", "TEXT"),
    ("workspace_units", "removed_by", "TEXT"),
    ("workspace_units", "removed_at", "INTEGER"),
];
