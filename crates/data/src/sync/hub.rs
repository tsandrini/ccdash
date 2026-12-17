//! The tables of the state sync's hub side (`sync::hub` in the hub's
//! crate): the store creates them.

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS sync_files (
    path TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    version INTEGER NOT NULL,
    base INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT,
    at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS sync_files_version ON sync_files (version);
CREATE INDEX IF NOT EXISTS sync_files_session ON sync_files (session);
CREATE TABLE IF NOT EXISTS sync_history (
    id INTEGER PRIMARY KEY,
    host TEXT NOT NULL,
    digest BLOB NOT NULL UNIQUE,
    line TEXT NOT NULL,
    at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS sync_conflicts (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL,
    host TEXT NOT NULL,
    size INTEGER NOT NULL,
    copy TEXT NOT NULL,
    at INTEGER NOT NULL,
    dismissed_at INTEGER,
    details TEXT,
    former_hub INTEGER,
    pending TEXT,
    error TEXT,
    resolved_at INTEGER,
    resolution TEXT
);
CREATE TABLE IF NOT EXISTS sync_growth (
    day TEXT NOT NULL,
    grp TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    files INTEGER NOT NULL,
    PRIMARY KEY (day, grp)
);
";

/// Columns `sync_conflicts` gained after its first release (see
/// `store::ADDED_COLUMNS`).
pub const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("sync_conflicts", "details", "TEXT"),
    ("sync_conflicts", "former_hub", "INTEGER"),
    ("sync_conflicts", "pending", "TEXT"),
    ("sync_conflicts", "error", "TEXT"),
    ("sync_conflicts", "resolved_at", "INTEGER"),
    ("sync_conflicts", "resolution", "TEXT"),
];
