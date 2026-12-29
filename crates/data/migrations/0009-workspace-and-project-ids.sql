-- Workspaces and projects are told by their ids: a rename changes one column, and what
-- goes with a workspace is what a foreign key says. A session has one project instead of two.

-- workspaces: a removed one keeps its row while private projects of it stay

CREATE TABLE workspaces_new (
    id INTEGER PRIMARY KEY,
    identifier TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    usual TEXT NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN ('created', 'existing', 'migration')),
    created_at INTEGER NOT NULL,
    created_by TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    archived_at INTEGER,
    archived_by TEXT,
    removed_at INTEGER,
    metadata TEXT NOT NULL DEFAULT '{}'
) STRICT;
INSERT INTO workspaces_new (id, identifier, name, usual, origin, created_at, created_by, updated_at,
        archived_at, archived_by)
    SELECT id, identifier, name, usual, origin, added_at, added_by, max(added_at, coalesce(archived_at, 0)),
            archived_at, archived_by
        FROM workspaces;
-- identifiers that something is kept under and no workspace has
INSERT OR IGNORE INTO workspaces_new (identifier, name, usual, origin, created_at, created_by, updated_at, removed_at)
    SELECT workspace, workspace, '', 'migration', now, 'migration', now, now
        FROM (
            SELECT workspace FROM notes
            UNION SELECT workspace FROM projects
            UNION SELECT workspace FROM project_aliases
            UNION SELECT workspace FROM project_requests
            UNION SELECT workspace FROM sessions
            UNION SELECT workspace FROM session_messages
            UNION SELECT workspace FROM attachments
            UNION SELECT workspace FROM worktree_log
            UNION SELECT workspace FROM harness_entries
            UNION SELECT workspace FROM harness_found
            UNION SELECT identifier FROM workspace_traces
            UNION SELECT scope_id FROM settings WHERE scope = 'workspace'
            UNION SELECT substr(scope_id, 1, instr(scope_id, '/') - 1) FROM settings WHERE scope = 'project'
        ), (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE workspace <> '';
DROP TABLE workspaces;
ALTER TABLE workspaces_new RENAME TO workspaces;

CREATE TABLE workspace_dirs_new (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    host TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('used', 'to_make', 'left_out', 'left')),
    path TEXT,
    real_path TEXT,
    since INTEGER NOT NULL,
    seen_at INTEGER,
    until INTEGER
) STRICT;
INSERT INTO workspace_dirs_new (id, workspace_id, host, state, path, real_path, since, seen_at, until)
    SELECT id, workspace_id, host, state, path, real_path, since, seen_at, until FROM workspace_dirs;
INSERT INTO workspace_dirs_new (workspace_id, host, state, path, real_path, since, until)
    SELECT w.id, t.host, 'left', t.path, t.real_path, t.since, t.until
        FROM workspace_traces t JOIN workspaces w ON w.identifier = t.identifier ORDER BY t.rowid;
DROP TABLE workspace_dirs;
ALTER TABLE workspace_dirs_new RENAME TO workspace_dirs;
CREATE UNIQUE INDEX workspace_dirs_now ON workspace_dirs (workspace_id, host) WHERE until IS NULL;

-- projects: a reserved one is none, only a name that something is kept under

CREATE TABLE projects_new (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('listed', 'removed', 'reserved')),
    origin TEXT NOT NULL CHECK (origin IN ('created', 'existing', 'session', 'import', 'migration')),
    created_at INTEGER NOT NULL,
    created_by TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    removed_at INTEGER,
    removed_notes TEXT,
    metadata TEXT NOT NULL DEFAULT '{}',
    UNIQUE (workspace_id, name),
    CHECK ((state = 'removed') = (removed_at IS NOT NULL))
) STRICT;
INSERT INTO projects_new (workspace_id, name, state, origin, created_at, created_by, updated_at, removed_at,
        removed_notes)
    SELECT w.id, p.name, CASE WHEN p.removed_at IS NULL THEN 'listed' ELSE 'removed' END, p.origin, p.added_at, p.added_by,
            max(p.added_at, coalesce(p.removed_at, 0)), p.removed_at, p.removed_notes
        FROM projects p JOIN workspaces w ON w.identifier = p.workspace ORDER BY p.rowid;
-- names that notes, settings and traces hold and no project has
INSERT OR IGNORE INTO projects_new (workspace_id, name, state, origin, created_at, created_by, updated_at)
    SELECT w.id, held.name, 'reserved', 'migration', now, 'migration', now
        FROM (
            SELECT workspace, project AS name FROM notes
            UNION SELECT substr(scope_id, 1, instr(scope_id, '/') - 1), substr(scope_id, instr(scope_id, '/') + 1)
                FROM settings WHERE scope = 'project'
            UNION SELECT t.identifier, j.value FROM workspace_traces t, json_each(t.projects) j
            UNION SELECT workspace, new FROM project_aliases
            UNION SELECT workspace, project FROM project_removals
        ) held
        JOIN workspaces w ON w.identifier = held.workspace,
        (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE held.name <> '';

-- what a name of a workspace stands for: its project, or the one that was called so
CREATE TABLE named (
    workspace TEXT NOT NULL,
    name TEXT NOT NULL,
    project_id INTEGER NOT NULL,
    PRIMARY KEY (workspace, name)
);
INSERT INTO named (workspace, name, project_id)
    SELECT w.identifier, p.name, p.id FROM projects_new p JOIN workspaces w ON w.id = p.workspace_id;
INSERT OR IGNORE INTO named (workspace, name, project_id)
    SELECT a.workspace, a.old, n.project_id
        FROM project_aliases a JOIN named n ON n.workspace = a.workspace AND n.name = a.new;

CREATE TABLE project_aliases_new (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (workspace_id, name)
) STRICT;
INSERT INTO project_aliases_new (workspace_id, name, project_id, created_at, updated_at)
    SELECT w.id, a.old, n.project_id, a.at, a.at
        FROM project_aliases a
        JOIN workspaces w ON w.identifier = a.workspace
        JOIN named n ON n.workspace = a.workspace AND n.name = a.new
        ORDER BY a.at;

CREATE TABLE project_removals_new (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    host TEXT NOT NULL,
    force INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    error TEXT,
    UNIQUE (project_id, host)
) STRICT;
INSERT OR IGNORE INTO project_removals_new (project_id, host, force, created_at, updated_at, error)
    SELECT n.project_id, r.host, r.force, r.at, r.at, r.error
        FROM project_removals r JOIN named n ON n.workspace = r.workspace AND n.name = r.project
        ORDER BY r.at;

CREATE TABLE project_renames_new (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    host TEXT NOT NULL,
    old TEXT NOT NULL,
    new TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    error TEXT,
    UNIQUE (project_id, old, host)
) STRICT;
INSERT OR IGNORE INTO project_renames_new (project_id, host, old, new, created_at, updated_at, error)
    SELECT n.project_id, r.host, r.old, r.new, r.at, r.at, r.error
        FROM project_renames r JOIN named n ON n.workspace = r.workspace AND n.name = r.new
        ORDER BY r.at;

CREATE TABLE project_requests_new (
    id TEXT PRIMARY KEY NOT NULL,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    session TEXT NOT NULL,
    host TEXT NOT NULL,
    also TEXT NOT NULL DEFAULT '[]',
    why TEXT,
    at INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('pending', 'approved', 'refused', 'withdrawn')),
    answered_by TEXT,
    answered_at INTEGER
) STRICT;
INSERT INTO project_requests_new (id, workspace_id, name, kind, session, host, also, why, at, state,
        answered_by, answered_at)
    SELECT r.id, w.id, r.name, r.kind, r.session, r.host, r.also, r.why, r.at, r.state,
            r.answered_by, r.answered_at
        FROM project_requests r JOIN workspaces w ON w.identifier = r.workspace;
DROP TABLE project_requests;
ALTER TABLE project_requests_new RENAME TO project_requests;
CREATE UNIQUE INDEX project_requests_pending ON project_requests (workspace_id, name) WHERE state = 'pending';

-- settings: at a workspace, at a project, or everywhere

CREATE TABLE settings_new (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL,
    workspace_id INTEGER REFERENCES workspaces (id) ON DELETE CASCADE,
    project_id INTEGER REFERENCES projects (id) ON DELETE CASCADE,
    value TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    updated_by INTEGER,
    CHECK (workspace_id IS NULL OR project_id IS NULL)
) STRICT;
INSERT INTO settings_new (key, workspace_id, project_id, value, created_at, updated_at, updated_by)
    SELECT s.key, w.id, n.project_id, s.value, s.updated_at, s.updated_at, s.updated_by
        FROM settings s
        LEFT JOIN workspaces w ON s.scope = 'workspace' AND w.identifier = s.scope_id
        LEFT JOIN named n ON s.scope = 'project' AND n.workspace || '/' || n.name = s.scope_id
        WHERE s.scope = 'everywhere' OR w.id IS NOT NULL OR n.project_id IS NOT NULL;
CREATE TABLE settings_seeded (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    at INTEGER NOT NULL
) STRICT;
INSERT INTO settings_seeded (key, at) SELECT key, updated_at FROM settings WHERE scope = 'seeded';
DROP TABLE settings;
ALTER TABLE settings_new RENAME TO settings;
CREATE UNIQUE INDEX settings_place ON settings (key, coalesce(workspace_id, 0), coalesce(project_id, 0));

-- notes: the search index holds them by id and stays as it is

CREATE TABLE notes_new (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    project_id INTEGER REFERENCES projects (id) ON DELETE CASCADE,
    slug TEXT NOT NULL,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    stale_reason TEXT,
    version INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    created_by TEXT,
    updated_by TEXT,
    verified_at INTEGER,
    expires_at INTEGER,
    recalls INTEGER NOT NULL DEFAULT 0,
    recalled_at INTEGER,
    extra BLOB,
    body TEXT NOT NULL,
    UNIQUE (workspace_id, slug)
) STRICT;
INSERT INTO notes_new (id, workspace_id, project_id, slug, kind, title, summary, status, stale_reason,
        version, created_at, updated_at, created_by, updated_by, verified_at, expires_at, recalls,
        recalled_at, extra, body)
    SELECT o.id, w.id, n.project_id, o.slug, o.kind, o.title, o.summary, o.status, o.stale_reason,
            o.version, o.created_at, o.updated_at, o.created_by, o.updated_by, o.verified_at, o.expires_at,
            o.recalls, o.recalled_at, CASE typeof(o.extra) WHEN 'text' THEN jsonb(o.extra) ELSE o.extra END, o.body
        FROM notes o
        JOIN workspaces w ON w.identifier = o.workspace
        LEFT JOIN named n ON n.workspace = o.workspace AND n.name = o.project;
DROP TABLE notes;
ALTER TABLE notes_new RENAME TO notes;
CREATE INDEX notes_place ON notes (workspace_id, kind, status, updated_at);
CREATE INDEX notes_project ON notes (project_id);
CREATE TRIGGER notes_ad AFTER DELETE ON notes BEGIN
    INSERT INTO notes_fts (notes_fts, rowid, title, summary, body)
        VALUES ('delete', old.id, old.title, old.summary, old.body);
END;
CREATE TRIGGER notes_ai AFTER INSERT ON notes BEGIN
    INSERT INTO notes_fts (rowid, title, summary, body)
        VALUES (new.id, new.title, new.summary, new.body);
END;
CREATE TRIGGER notes_au AFTER UPDATE ON notes BEGIN
    INSERT INTO notes_fts (notes_fts, rowid, title, summary, body)
        VALUES ('delete', old.id, old.title, old.summary, old.body);
    INSERT INTO notes_fts (rowid, title, summary, body)
        VALUES (new.id, new.title, new.summary, new.body);
END;

-- sessions: one project, or the directory of the workspace that is none, and who decided it

ALTER TABLE sessions ADD COLUMN workspace_id INTEGER REFERENCES workspaces (id) ON DELETE SET NULL;
ALTER TABLE sessions ADD COLUMN project_id INTEGER REFERENCES projects (id) ON DELETE SET NULL;
ALTER TABLE sessions ADD COLUMN directory TEXT;
ALTER TABLE sessions ADD COLUMN placed_by TEXT CHECK (placed_by IN ('directory', 'pinned'));
UPDATE sessions SET
        workspace_id = w.id,
        project_id = (SELECT n.project_id FROM named n
            WHERE n.workspace = w.identifier AND n.name = coalesce(sessions.project, sessions.place)),
        directory = coalesce(sessions.project, sessions.place),
        placed_by = CASE WHEN sessions.project IS NULL THEN 'directory' ELSE 'pinned' END
    FROM workspaces w WHERE w.identifier = sessions.workspace;
UPDATE sessions SET directory = NULL WHERE project_id IS NOT NULL;
ALTER TABLE sessions DROP COLUMN workspace;
ALTER TABLE sessions DROP COLUMN project;
ALTER TABLE sessions DROP COLUMN place;
ALTER TABLE sessions DROP COLUMN cwd_key;

CREATE TABLE worktree_log_new (
    id INTEGER PRIMARY KEY,
    host TEXT NOT NULL,
    path TEXT NOT NULL,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    project_id INTEGER REFERENCES projects (id) ON DELETE SET NULL,
    directory TEXT,
    name TEXT NOT NULL,
    branch TEXT,
    first_at INTEGER NOT NULL,
    known_start INTEGER NOT NULL,
    last_at INTEGER NOT NULL,
    gone_at INTEGER,
    made_by TEXT,
    travels INTEGER NOT NULL DEFAULT 0,
    peak_files INTEGER NOT NULL DEFAULT 0,
    peak_ahead INTEGER NOT NULL DEFAULT 0,
    last_files INTEGER NOT NULL DEFAULT 0,
    last_ahead INTEGER NOT NULL DEFAULT 0,
    sessions TEXT NOT NULL DEFAULT '[]'
) STRICT;
INSERT INTO worktree_log_new (id, host, path, workspace_id, project_id, directory, name, branch, first_at,
        known_start, last_at, gone_at, made_by, travels, peak_files, peak_ahead, last_files, last_ahead, sessions)
    SELECT l.rowid, l.host, l.path, w.id, n.project_id, CASE WHEN n.project_id IS NULL THEN l.project END, l.name,
            l.branch, l.first_at, l.known_start, l.last_at, l.gone_at, l.made_by, l.travels, l.peak_files,
            l.peak_ahead, l.last_files, l.last_ahead, l.sessions
        FROM worktree_log l
        JOIN workspaces w ON w.identifier = l.workspace
        LEFT JOIN named n ON n.workspace = l.workspace AND n.name = l.project;
DROP TABLE worktree_log;
ALTER TABLE worktree_log_new RENAME TO worktree_log;
CREATE INDEX worktree_log_first ON worktree_log (first_at);
CREATE INDEX worktree_log_host_path ON worktree_log (host, path, gone_at);

-- the harness: an entry without a workspace is everywhere's

CREATE TABLE harness_entries_new (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    workspace_id INTEGER REFERENCES workspaces (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    removed_at INTEGER,
    removed_by_kind TEXT,
    removed_by TEXT,
    removed_by_id INTEGER
) STRICT;
INSERT INTO harness_entries_new (id, kind, workspace_id, name, created_at, updated_at, removed_at,
        removed_by_kind, removed_by, removed_by_id)
    SELECT e.id, e.kind, w.id, e.name, e.created_at, e.updated_at, e.removed_at,
            e.removed_by_kind, e.removed_by, e.removed_by_id
        FROM harness_entries e LEFT JOIN workspaces w ON e.scope = 'workspace' AND w.identifier = e.workspace;
DROP TABLE harness_entries;
ALTER TABLE harness_entries_new RENAME TO harness_entries;
CREATE UNIQUE INDEX harness_entries_name ON harness_entries (kind, coalesce(workspace_id, 0), name);

CREATE TABLE harness_found_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace_id INTEGER REFERENCES workspaces (id) ON DELETE CASCADE,
    directory TEXT,
    kind TEXT NOT NULL,
    path TEXT NOT NULL,
    digest TEXT NOT NULL,
    problem TEXT,
    files INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    lines INTEGER,
    applies TEXT NOT NULL,
    frontmatter INTEGER NOT NULL DEFAULT 0
) STRICT;
INSERT INTO harness_found_new (id, workspace_id, directory, kind, path, digest, problem, files, bytes, lines,
        applies, frontmatter)
    SELECT f.id, w.id, nullif(f.project, ''), f.kind, f.path, f.digest, f.problem, f.files, f.bytes, f.lines,
            f.applies, f.frontmatter
        FROM harness_found f LEFT JOIN workspaces w ON w.identifier = f.workspace;
DROP TABLE harness_found;
ALTER TABLE harness_found_new RENAME TO harness_found;
CREATE UNIQUE INDEX harness_found_item
    ON harness_found (coalesce(workspace_id, 0), coalesce(directory, ''), kind, path, digest);

-- messages and files

CREATE TABLE session_messages_new (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    from_session TEXT,
    from_host TEXT,
    from_label TEXT NOT NULL,
    to_session TEXT NOT NULL,
    to_host TEXT,
    text TEXT NOT NULL,
    sent_at INTEGER NOT NULL,
    delivered_at INTEGER,
    read_at INTEGER
) STRICT;
INSERT INTO session_messages_new (id, workspace_id, from_session, from_host, from_label, to_session, to_host,
        text, sent_at, delivered_at, read_at)
    SELECT m.id, w.id, m.from_session, m.from_host, m.from_label, m.to_session, m.to_host,
            m.text, m.sent_at, m.delivered_at, m.read_at
        FROM session_messages m JOIN workspaces w ON w.identifier = m.workspace;
DROP TABLE session_messages;
ALTER TABLE session_messages_new RENAME TO session_messages;
CREATE INDEX session_messages_from ON session_messages (from_session, sent_at);
CREATE INDEX session_messages_to ON session_messages (to_session, delivered_at);

ALTER TABLE attachments ADD COLUMN workspace_id INTEGER REFERENCES workspaces (id) ON DELETE SET NULL;
UPDATE attachments SET workspace_id = (SELECT id FROM workspaces WHERE identifier = attachments.workspace);
ALTER TABLE attachments DROP COLUMN workspace;

-- the old tables were read until here

DROP TABLE named;
DROP TABLE workspace_traces;
DROP TABLE project_aliases;
ALTER TABLE project_aliases_new RENAME TO project_aliases;
DROP TABLE project_removals;
ALTER TABLE project_removals_new RENAME TO project_removals;
DROP TABLE project_renames;
ALTER TABLE project_renames_new RENAME TO project_renames;
DROP TABLE projects;
ALTER TABLE projects_new RENAME TO projects;

-- the same rows with the names, for reading and for whoever looks

CREATE VIEW notes_named AS
    SELECT n.*, w.identifier AS workspace, p.name AS project
        FROM notes n
        JOIN workspaces w ON w.id = n.workspace_id
        LEFT JOIN projects p ON p.id = n.project_id;
CREATE VIEW sessions_named AS
    SELECT s.*,
            (SELECT w.identifier FROM workspaces w WHERE w.id = s.workspace_id) AS workspace,
            coalesce((SELECT p.name FROM projects p WHERE p.id = s.project_id), s.directory) AS project
        FROM sessions s;
