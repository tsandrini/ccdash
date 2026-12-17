//! The tables of the hub's `removals` (a project's removal or rename a
//! machine still has to carry out): the store creates them.

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS project_removals (
    workspace TEXT NOT NULL,
    project TEXT NOT NULL,
    host TEXT NOT NULL,
    force INTEGER NOT NULL,
    at INTEGER NOT NULL,
    error TEXT,
    PRIMARY KEY (workspace, project, host)
);
CREATE TABLE IF NOT EXISTS project_renames (
    workspace TEXT NOT NULL,
    old TEXT NOT NULL,
    new TEXT NOT NULL,
    host TEXT NOT NULL,
    at INTEGER NOT NULL,
    error TEXT,
    PRIMARY KEY (workspace, old, host)
);
CREATE TABLE IF NOT EXISTS project_aliases (
    workspace TEXT NOT NULL,
    old TEXT NOT NULL,
    new TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (workspace, old)
);
";
