-- Sessions are told by their ids, and so are they in what refers to one: claims, messages, attachments and
-- requests, which get the standard columns with it. Events, samples and the syncs follow when those tables
-- are made anew.

DROP VIEW sessions_named;

-- machines that only a session or a message names

INSERT INTO machines (name, created_at, updated_at, removed_at)
    SELECT n.name, min(now, n.since), now, now
        FROM (
            SELECT name, min(at) AS since FROM (
                SELECT host AS name, started_at AS at FROM sessions
                UNION ALL SELECT from_host, sent_at FROM session_messages
                UNION ALL SELECT to_host, sent_at FROM session_messages
            ) WHERE name <> '' GROUP BY name
        ) n
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE n.name NOT IN (SELECT name FROM machines)
        ORDER BY n.name;

-- sessions: one the hub has not heard of, or no more, is only its uuid, for what refers to it

CREATE TABLE sessions_new (
    id INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    cwd TEXT,
    name TEXT,
    title TEXT,
    kind TEXT CHECK (kind IN ('interactive', 'background')),
    started_at INTEGER,
    ended_at INTEGER,
    branch TEXT,
    launched INTEGER NOT NULL DEFAULT 0,
    parent_id INTEGER REFERENCES sessions (id) ON DELETE SET NULL,
    continues_id INTEGER REFERENCES sessions (id) ON DELETE SET NULL,
    model TEXT,
    model_id TEXT,
    effort TEXT,
    workspace_id INTEGER REFERENCES workspaces (id) ON DELETE SET NULL,
    project_id INTEGER REFERENCES projects (id) ON DELETE SET NULL,
    directory TEXT,
    placed_by TEXT CHECK (placed_by IN ('directory', 'pinned')),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}',
    CHECK ((started_at IS NULL) = (cwd IS NULL) AND (started_at IS NULL) = (kind IS NULL))
) STRICT;
INSERT INTO sessions_new (uuid, machine_id, cwd, name, title, kind, started_at, ended_at, branch, launched, model,
        model_id, effort, workspace_id, project_id, directory, placed_by, created_at, updated_at)
    SELECT s.id, (SELECT m.id FROM machines m WHERE m.name = s.host), s.cwd, s.name, s.title,
            CASE s.kind WHEN 'background' THEN 'background' ELSE 'interactive' END, s.started_at, s.ended_at,
            s.branch, coalesce(s.launched, 0) <> 0, s.model, s.model_id, s.effort, s.workspace_id, s.project_id,
            s.directory, s.placed_by, s.started_at, max(s.started_at, coalesce(s.ended_at, 0))
        FROM sessions s ORDER BY s.started_at, s.rowid;
INSERT INTO sessions_new (uuid, created_at, updated_at)
    SELECT n.uuid, now, now
        FROM (
            SELECT parent AS uuid FROM sessions
            UNION SELECT continues FROM sessions
            UNION SELECT session FROM claims
            UNION SELECT from_session FROM session_messages
            UNION SELECT to_session FROM session_messages
            UNION SELECT session FROM attachments
            UNION SELECT session FROM project_requests
        ) n
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE n.uuid <> '' AND n.uuid NOT IN (SELECT id FROM sessions)
        ORDER BY n.uuid;
UPDATE sessions_new SET
        parent_id = (SELECT o.id FROM sessions s JOIN sessions_new o ON o.uuid = s.parent
            WHERE s.id = sessions_new.uuid),
        continues_id = (SELECT o.id FROM sessions s JOIN sessions_new o ON o.uuid = s.continues
            WHERE s.id = sessions_new.uuid)
    WHERE uuid IN (SELECT id FROM sessions WHERE parent IS NOT NULL OR continues IS NOT NULL);
DROP TABLE sessions;
ALTER TABLE sessions_new RENAME TO sessions;
CREATE INDEX sessions_continues ON sessions (continues_id) WHERE continues_id IS NOT NULL;
CREATE INDEX sessions_parent ON sessions (parent_id) WHERE parent_id IS NOT NULL;

-- what a session says it is working on: a claim made again is a new one

CREATE TABLE claims_new (
    id INTEGER PRIMARY KEY,
    session_id INTEGER NOT NULL UNIQUE REFERENCES sessions (id) ON DELETE CASCADE,
    what TEXT NOT NULL,
    paths TEXT NOT NULL,
    issue TEXT,
    until INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO claims_new (session_id, what, paths, issue, until, created_at, updated_at)
    SELECT s.id, c.what, c.paths, c.issue, c.until, c.since, c.since
        FROM claims c JOIN sessions s ON s.uuid = c.session ORDER BY c.since, c.rowid;
DROP TABLE claims;
ALTER TABLE claims_new RENAME TO claims;

-- the messages between sessions: made when they were sent

CREATE TABLE session_messages_new (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    from_session_id INTEGER REFERENCES sessions (id) ON DELETE SET NULL,
    from_machine_id INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    from_label TEXT NOT NULL,
    to_session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    to_machine_id INTEGER REFERENCES machines (id) ON DELETE SET NULL,
    text TEXT NOT NULL,
    delivered_at INTEGER,
    read_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO session_messages_new (id, workspace_id, from_session_id, from_machine_id, from_label, to_session_id,
        to_machine_id, text, delivered_at, read_at, created_at, updated_at)
    SELECT m.id, m.workspace_id, (SELECT s.id FROM sessions s WHERE s.uuid = m.from_session),
            (SELECT h.id FROM machines h WHERE h.name = m.from_host), m.from_label, t.id,
            (SELECT h.id FROM machines h WHERE h.name = m.to_host), m.text, m.delivered_at, m.read_at, m.sent_at,
            max(m.sent_at, coalesce(m.delivered_at, 0), coalesce(m.read_at, 0))
        FROM session_messages m JOIN sessions t ON t.uuid = m.to_session;
DROP TABLE session_messages;
ALTER TABLE session_messages_new RENAME TO session_messages;
CREATE INDEX session_messages_from ON session_messages (from_session_id, created_at);
CREATE INDEX session_messages_to ON session_messages (to_session_id, delivered_at);

-- the files in the chats: `key` is a file's name on the disk and in addresses

CREATE TABLE attachments_new (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('image', 'audio', 'video', 'file')),
    mime TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    session_id INTEGER REFERENCES sessions (id) ON DELETE SET NULL,
    workspace_id INTEGER REFERENCES workspaces (id) ON DELETE SET NULL,
    source TEXT NOT NULL CHECK (source IN ('panel', 'shown', 'seen')),
    caption TEXT,
    fetched_at INTEGER,
    pinned INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}'
) STRICT;
INSERT INTO attachments_new (key, name, kind, mime, bytes, sha256, session_id, workspace_id, source, caption,
        fetched_at, pinned, created_at, updated_at, metadata)
    SELECT a.id, a.name, CASE WHEN a.kind IN ('image', 'audio', 'video') THEN a.kind ELSE 'file' END, a.mime,
            max(a.bytes, 0), a.sha256, (SELECT s.id FROM sessions s WHERE s.uuid = a.session), a.workspace_id,
            CASE WHEN a.source IN ('shown', 'seen') THEN a.source ELSE 'panel' END, a.caption, a.fetched_at,
            a.pinned <> 0, a.created_at, max(a.created_at, coalesce(a.fetched_at, 0)),
            CASE WHEN json_valid(a.metadata) AND json_type(a.metadata) = 'object' THEN a.metadata ELSE '{}' END
        FROM attachments a ORDER BY a.created_at, a.id;
DROP TABLE attachments;
ALTER TABLE attachments_new RENAME TO attachments;
CREATE INDEX attachments_created ON attachments (created_at);
CREATE INDEX attachments_session ON attachments (session_id);

-- what the sessions asked of the owner about projects: `key` is what the prompt that shows it is called by

CREATE TABLE project_requests_new (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('add', 'restore', 'create')),
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    also TEXT NOT NULL DEFAULT '[]',
    why TEXT,
    state TEXT NOT NULL CHECK (state IN ('pending', 'approved', 'refused', 'withdrawn')),
    answered_by TEXT,
    answered_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO project_requests_new (key, workspace_id, name, kind, session_id, machine_id, also, why, state,
        answered_by, answered_at, created_at, updated_at)
    SELECT r.id, r.workspace_id, r.name, r.kind, s.id, r.machine_id, r.also, r.why, r.state, r.answered_by,
            r.answered_at, r.at, max(r.at, coalesce(r.answered_at, 0))
        FROM project_requests r JOIN sessions s ON s.uuid = r.session ORDER BY r.at, r.id;
DROP TABLE project_requests;
ALTER TABLE project_requests_new RENAME TO project_requests;
CREATE UNIQUE INDEX project_requests_pending ON project_requests (workspace_id, name) WHERE state = 'pending';
CREATE INDEX project_requests_session ON project_requests (session_id);

-- the sessions the hub has heard of, with the names

CREATE VIEW sessions_named AS
    SELECT s.*,
            coalesce((SELECT m.name FROM machines m WHERE m.id = s.machine_id), '') AS host,
            (SELECT w.identifier FROM workspaces w WHERE w.id = s.workspace_id) AS workspace,
            coalesce((SELECT p.name FROM projects p WHERE p.id = s.project_id), s.directory) AS project,
            (SELECT o.uuid FROM sessions o WHERE o.id = s.parent_id) AS parent,
            (SELECT o.uuid FROM sessions o WHERE o.id = s.continues_id) AS continues
        FROM sessions s WHERE s.started_at IS NOT NULL;
