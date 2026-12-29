-- Machines are told by their ids, in the tables about what is on them. What happened on one
-- (sessions, events, samples) and the two syncs follow when those tables are made anew.

-- machines: one that is none any more, or never reported, keeps its row for what names it

CREATE TABLE machines (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    status TEXT CHECK (json_valid(status)),
    worktrees_since INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    removed_at INTEGER,
    metadata TEXT NOT NULL DEFAULT '{}'
) STRICT;
INSERT INTO machines (name, status, worktrees_since, created_at, updated_at, removed_at)
    SELECT n.name, CASE WHEN json_valid(h.status) THEN h.status END, l.since,
            min(now, coalesce((SELECT min(started_at) FROM sessions WHERE host = n.name), now), coalesce(l.since, now)),
            now, CASE WHEN h.name IS NULL THEN now END
        FROM (
            SELECT name FROM hosts
            UNION SELECT host FROM workspace_dirs
            UNION SELECT host FROM project_removals
            UNION SELECT host FROM project_renames
            UNION SELECT host FROM project_requests
            UNION SELECT host FROM worktree_log
            UNION SELECT host FROM worktree_log_hosts
            UNION SELECT host FROM harness_on
            UNION SELECT host FROM harness_found_on
        ) n
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        LEFT JOIN hosts h ON h.name = n.name
        LEFT JOIN worktree_log_hosts l ON l.host = n.name
        ORDER BY h.rowid IS NULL, h.rowid, n.name;
DROP TABLE hosts;
DROP TABLE worktree_log_hosts;

-- where the workspaces are

CREATE TABLE workspace_dirs_new (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    state TEXT NOT NULL CHECK (state IN ('used', 'to_make', 'left_out', 'left')),
    path TEXT,
    real_path TEXT,
    since INTEGER NOT NULL,
    until INTEGER,
    seen_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO workspace_dirs_new (id, workspace_id, machine_id, state, path, real_path, since, until, seen_at,
        created_at, updated_at)
    SELECT d.id, d.workspace_id, m.id, d.state, d.path, d.real_path, d.since, d.until, d.seen_at, d.since,
            max(d.since, coalesce(d.until, 0), coalesce(d.seen_at, 0))
        FROM workspace_dirs d JOIN machines m ON m.name = d.host;
DROP TABLE workspace_dirs;
ALTER TABLE workspace_dirs_new RENAME TO workspace_dirs;
CREATE UNIQUE INDEX workspace_dirs_now ON workspace_dirs (workspace_id, machine_id) WHERE until IS NULL;

-- what of a project waits for a machine

CREATE TABLE project_removals_new (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    force INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    error TEXT,
    UNIQUE (project_id, machine_id)
) STRICT;
INSERT INTO project_removals_new (id, project_id, machine_id, force, created_at, updated_at, error)
    SELECT r.id, r.project_id, m.id, r.force, r.created_at, r.updated_at, r.error
        FROM project_removals r JOIN machines m ON m.name = r.host;
DROP TABLE project_removals;
ALTER TABLE project_removals_new RENAME TO project_removals;

CREATE TABLE project_renames_new (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    old TEXT NOT NULL,
    new TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    error TEXT,
    UNIQUE (project_id, old, machine_id)
) STRICT;
INSERT INTO project_renames_new (id, project_id, machine_id, old, new, created_at, updated_at, error)
    SELECT r.id, r.project_id, m.id, r.old, r.new, r.created_at, r.updated_at, r.error
        FROM project_renames r JOIN machines m ON m.name = r.host;
DROP TABLE project_renames;
ALTER TABLE project_renames_new RENAME TO project_renames;

CREATE TABLE project_requests_new (
    id TEXT PRIMARY KEY NOT NULL,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    session TEXT NOT NULL,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    also TEXT NOT NULL DEFAULT '[]',
    why TEXT,
    at INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('pending', 'approved', 'refused', 'withdrawn')),
    answered_by TEXT,
    answered_at INTEGER
) STRICT;
INSERT INTO project_requests_new (id, workspace_id, name, kind, session, machine_id, also, why, at, state,
        answered_by, answered_at)
    SELECT r.id, r.workspace_id, r.name, r.kind, r.session, m.id, r.also, r.why, r.at, r.state,
            r.answered_by, r.answered_at
        FROM project_requests r JOIN machines m ON m.name = r.host ORDER BY r.rowid;
DROP TABLE project_requests;
ALTER TABLE project_requests_new RENAME TO project_requests;
CREATE UNIQUE INDEX project_requests_pending ON project_requests (workspace_id, name) WHERE state = 'pending';

-- the worktrees: `last_at` was when something about one last changed

CREATE TABLE worktree_log_new (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    project_id INTEGER REFERENCES projects (id) ON DELETE SET NULL,
    directory TEXT,
    name TEXT NOT NULL,
    branch TEXT,
    first_at INTEGER NOT NULL,
    known_start INTEGER NOT NULL,
    gone_at INTEGER,
    made_by TEXT,
    travels INTEGER NOT NULL DEFAULT 0,
    peak_files INTEGER NOT NULL DEFAULT 0,
    peak_ahead INTEGER NOT NULL DEFAULT 0,
    last_files INTEGER NOT NULL DEFAULT 0,
    last_ahead INTEGER NOT NULL DEFAULT 0,
    sessions TEXT NOT NULL DEFAULT '[]',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO worktree_log_new (id, machine_id, path, workspace_id, project_id, directory, name, branch, first_at,
        known_start, gone_at, made_by, travels, peak_files, peak_ahead, last_files, last_ahead, sessions,
        created_at, updated_at)
    SELECT l.id, m.id, l.path, l.workspace_id, l.project_id, l.directory, l.name, l.branch, l.first_at,
            l.known_start, l.gone_at, l.made_by, l.travels, l.peak_files, l.peak_ahead, l.last_files,
            l.last_ahead, l.sessions, l.first_at, max(l.last_at, coalesce(l.gone_at, 0))
        FROM worktree_log l JOIN machines m ON m.name = l.host;
DROP TABLE worktree_log;
ALTER TABLE worktree_log_new RENAME TO worktree_log;
CREATE INDEX worktree_log_first ON worktree_log (first_at);
CREATE INDEX worktree_log_machine_path ON worktree_log (machine_id, path, gone_at);

-- how the instructions and skills stand on the machines, and what else lies there

CREATE TABLE harness_on_new (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    entry INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    version INTEGER,
    state TEXT NOT NULL CHECK (state IN ('written', 'taken', 'changed', 'failed')),
    why TEXT,
    refused TEXT,
    at INTEGER NOT NULL,
    UNIQUE (machine_id, entry)
) STRICT;
INSERT INTO harness_on_new (machine_id, entry, version, state, why, refused, at)
    SELECT m.id, o.entry, o.version, o.state, o.why, o.refused, o.at
        FROM harness_on o JOIN machines m ON m.name = o.host ORDER BY m.id, o.entry;
DROP TABLE harness_on;
ALTER TABLE harness_on_new RENAME TO harness_on;

CREATE TABLE harness_found_on_new (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    found INTEGER NOT NULL REFERENCES harness_found (id) ON DELETE CASCADE,
    link TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (machine_id, found)
) STRICT;
INSERT INTO harness_found_on_new (machine_id, found, link, created_at, updated_at)
    SELECT m.id, o.found, o.link, o.seen_at, o.seen_at
        FROM harness_found_on o JOIN machines m ON m.name = o.host ORDER BY m.id, o.found;
DROP TABLE harness_found_on;
ALTER TABLE harness_found_on_new RENAME TO harness_found_on;
CREATE INDEX harness_found_on_found ON harness_found_on (found);
