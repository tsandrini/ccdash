-- Who did something is a row of `actors`: a session, a device or a key, a machine, an import, ccdash itself. Before,
-- a note had a text that was a session's uuid or a word, a project `session:<uuid>` or `panel:<label>`, the harness
-- three columns, a setting the number of a token.

DROP VIEW notes_named;
DROP VIEW sessions_named;

-- devices and keys: one that is gone keeps its row, without its secret, while something names it

CREATE TABLE tokens (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('device', 'key')),
    label TEXT NOT NULL,
    token_hash TEXT UNIQUE,
    user_agent TEXT,
    preset TEXT,
    permissions TEXT,
    workspaces TEXT,
    show_private INTEGER NOT NULL DEFAULT 0,
    reveal_until INTEGER,
    last_seen_at INTEGER,
    expires_at INTEGER,
    revoked_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata)),
    CHECK (token_hash IS NOT NULL OR revoked_at IS NOT NULL)
) STRICT;
INSERT INTO tokens (id, kind, label, token_hash, user_agent, preset, permissions, workspaces, show_private,
        reveal_until, last_seen_at, expires_at, revoked_at, created_at, updated_at)
    -- NOTE: a kind nobody knows was no pairing link: its expiry stays
    SELECT id, CASE kind WHEN 'device' THEN 'device' ELSE 'key' END, label, token_hash, user_agent, preset,
            permissions, workspaces, coalesce(show_private, 0) <> 0, reveal_until, last_seen_at, expires_at,
            revoked_at, created_at, max(created_at, coalesce(last_seen_at, 0), coalesce(revoked_at, 0))
        FROM ui_tokens ORDER BY id;

-- every deed with who did it: `session:<uuid>`, `machine:<name>`, `token:<id>`, `panel:<label>` or a word

CREATE TABLE deeds (
    deed TEXT NOT NULL,
    of INTEGER NOT NULL,
    said TEXT NOT NULL,
    at INTEGER NOT NULL,
    actor_id INTEGER,
    PRIMARY KEY (deed, of)
) WITHOUT ROWID;

-- signed with a text: a word, a kind and a name, or a session's bare uuid. `session:?` was somebody's at a shell

INSERT INTO deeds (deed, of, said, at)
    SELECT deed, of, CASE
                WHEN said IN ('panel', 'import', 'ccdash') OR said LIKE 'panel:%' OR said LIKE 'session:%' THEN said
                WHEN said = 'notification' THEN 'panel'
                WHEN said = 'migration' THEN 'ccdash'
                ELSE 'session:' || said
            END, at
        FROM (
            SELECT 'note made' AS deed, id AS of, created_by AS said, created_at AS at FROM notes
            UNION ALL SELECT 'note written', id, updated_by, updated_at FROM notes
            UNION ALL SELECT 'note archived', id, archived_by, coalesce(archived_at, updated_at) FROM notes
            UNION ALL SELECT 'version written', id, written_by, at FROM note_versions
            UNION ALL SELECT 'worktree made', id, made_by, first_at FROM worktree_log
            UNION ALL SELECT 'project made', id, created_by, created_at FROM projects
            UNION ALL SELECT 'request answered', id, answered_by, coalesce(answered_at, updated_at)
                FROM project_requests
            UNION ALL SELECT 'workspace made', id, created_by, created_at FROM workspaces
            UNION ALL SELECT 'workspace archived', id, archived_by, coalesce(archived_at, updated_at)
                FROM workspaces
        ) WHERE said NOT IN ('', 'session:?');

-- signed with a token's number, which was given out again once its row had gone: then the name counts

INSERT INTO deeds (deed, of, said, at)
    SELECT d.deed, d.of, CASE
                WHEN d.kind IN ('session', 'machine') THEN d.kind || ':' || d.name
                WHEN d.kind = 'import' THEN 'import'
                WHEN d.kind <> 'panel' THEN 'ccdash'
                WHEN t.id IS NOT NULL THEN 'token:' || t.id
                WHEN d.token IS NOT NULL AND d.name <> '' THEN 'panel:' || d.name
                ELSE 'panel'
            END, d.at
        FROM (
            SELECT 'entry removed' AS deed, id AS of, removed_by_kind AS kind, removed_by AS name,
                    removed_by_id AS token, coalesce(removed_at, updated_at) AS at FROM harness_entries
            UNION ALL SELECT 'draft made', rowid, origin, origin_detail, origin_token, created_at
                FROM harness_versions
            UNION ALL SELECT 'draft decided', rowid, decided_by_kind, decided_by, decided_by_id,
                    coalesce(decided_at, created_at) FROM harness_versions
            UNION ALL SELECT 'logged', id, by_kind, by_detail, by_token, at FROM harness_log
            UNION ALL SELECT 'setting set', id, 'panel', NULL, updated_by, updated_at FROM settings
                WHERE updated_by IS NOT NULL
        ) d LEFT JOIN tokens t ON t.id = d.token AND t.created_at <= d.at
        WHERE d.kind IS NOT NULL;

INSERT INTO deeds (deed, of, said, at)
    SELECT 'message sent', m.id, CASE
                WHEN s.id IS NOT NULL THEN 'session:' || s.uuid
                WHEN m.from_label = 'ccdash' THEN 'ccdash'
                ELSE 'panel'
            END, m.created_at
        FROM session_messages m LEFT JOIN sessions s ON s.id = m.from_session_id;

-- whom only a deed names

INSERT INTO sessions (uuid, created_at, updated_at)
    SELECT n.uuid, now, now
        FROM (SELECT DISTINCT substr(said, 9) AS uuid FROM deeds WHERE said LIKE 'session:%') n
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE n.uuid NOT IN (SELECT uuid FROM sessions)
        ORDER BY n.uuid;
INSERT INTO machines (name, created_at, updated_at, removed_at)
    SELECT n.name, now, now, now
        FROM (SELECT DISTINCT substr(said, 9) AS name FROM deeds WHERE said LIKE 'machine:%') n
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE n.name NOT IN (SELECT name FROM machines)
        ORDER BY n.name;
INSERT INTO tokens (kind, label, revoked_at, created_at, updated_at)
    SELECT 'device', n.label, n.last, n.first, n.last
        FROM (
            SELECT substr(said, 7) AS label, min(at) AS first, max(at) AS last FROM deeds
                WHERE said LIKE 'panel:%' GROUP BY 1
        ) n
        WHERE n.label NOT IN (SELECT label FROM tokens)
        ORDER BY n.first, n.label;

-- of two devices of one name the one that still works, else the later

UPDATE deeds SET said = 'token:' || (SELECT t.id FROM tokens t WHERE t.label = substr(deeds.said, 7)
        ORDER BY t.revoked_at IS NULL DESC, t.id DESC LIMIT 1)
    WHERE said LIKE 'panel:%';

CREATE TABLE actors (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('session', 'panel', 'machine', 'import', 'ccdash')),
    session_id INTEGER UNIQUE REFERENCES sessions (id) ON DELETE RESTRICT,
    token_id INTEGER UNIQUE REFERENCES tokens (id) ON DELETE RESTRICT,
    machine_id INTEGER UNIQUE REFERENCES machines (id) ON DELETE RESTRICT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata)),
    CHECK ((kind = 'session') = (session_id IS NOT NULL)),
    CHECK ((kind = 'machine') = (machine_id IS NOT NULL)),
    CHECK (kind = 'panel' OR token_id IS NULL)
) STRICT;
CREATE UNIQUE INDEX actors_word ON actors (kind)
    WHERE session_id IS NULL AND token_id IS NULL AND machine_id IS NULL;
INSERT INTO actors (kind, session_id, token_id, machine_id, created_at, updated_at)
    SELECT CASE WHEN n.kind = 'token' THEN 'panel' ELSE n.kind END, s.id,
            CASE WHEN n.kind = 'token' THEN CAST(n.name AS INTEGER) END, m.id, n.first, n.first
        FROM (
            SELECT said, min(at) AS first, substr(said, instr(said, ':') + 1) AS name,
                    CASE WHEN instr(said, ':') THEN substr(said, 1, instr(said, ':') - 1) ELSE said END AS kind
                FROM deeds GROUP BY said
        ) n
        LEFT JOIN sessions s ON n.kind = 'session' AND s.uuid = n.name
        LEFT JOIN machines m ON n.kind = 'machine' AND m.name = n.name
        ORDER BY n.first, n.said;
UPDATE deeds SET actor_id = (SELECT a.id FROM actors a JOIN sessions s ON s.id = a.session_id
        WHERE s.uuid = substr(deeds.said, 9))
    WHERE said LIKE 'session:%';
UPDATE deeds SET actor_id = (SELECT a.id FROM actors a JOIN machines m ON m.id = a.machine_id
        WHERE m.name = substr(deeds.said, 9))
    WHERE said LIKE 'machine:%';
UPDATE deeds SET actor_id = (SELECT id FROM actors WHERE token_id = CAST(substr(said, 7) AS INTEGER))
    WHERE said LIKE 'token:%';
UPDATE deeds SET actor_id = (SELECT id FROM actors WHERE kind = said AND token_id IS NULL)
    WHERE said IN ('panel', 'import', 'ccdash');

DROP TABLE ui_tokens;

-- workspaces and projects

CREATE TABLE workspaces_new (
    id INTEGER PRIMARY KEY,
    identifier TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    usual TEXT NOT NULL,
    origin TEXT NOT NULL CHECK (origin IN ('created', 'existing', 'migration')),
    created_at INTEGER NOT NULL,
    created_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    updated_at INTEGER NOT NULL,
    archived_at INTEGER,
    archived_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    removed_at INTEGER,
    metadata TEXT NOT NULL DEFAULT '{}'
) STRICT;
INSERT INTO workspaces_new (id, identifier, name, usual, origin, created_at, created_by_id, updated_at, archived_at,
        archived_by_id, removed_at, metadata)
    SELECT w.id, w.identifier, w.name, w.usual, w.origin, w.created_at, c.actor_id, w.updated_at, w.archived_at,
            a.actor_id, w.removed_at, w.metadata
        FROM workspaces w
        LEFT JOIN deeds c ON c.deed = 'workspace made' AND c.of = w.id
        LEFT JOIN deeds a ON a.deed = 'workspace archived' AND a.of = w.id
        ORDER BY w.id;
DROP TABLE workspaces;
ALTER TABLE workspaces_new RENAME TO workspaces;

CREATE TABLE projects_new (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('listed', 'removed', 'reserved')),
    origin TEXT NOT NULL CHECK (origin IN ('created', 'existing', 'session', 'import', 'migration')),
    created_at INTEGER NOT NULL,
    created_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    updated_at INTEGER NOT NULL,
    removed_at INTEGER,
    removed_notes TEXT,
    metadata TEXT NOT NULL DEFAULT '{}',
    UNIQUE (workspace_id, name),
    CHECK ((state = 'removed') = (removed_at IS NOT NULL))
) STRICT;
INSERT INTO projects_new (id, workspace_id, name, state, origin, created_at, created_by_id, updated_at, removed_at,
        removed_notes, metadata)
    SELECT p.id, p.workspace_id, p.name, p.state, p.origin, p.created_at, c.actor_id, p.updated_at, p.removed_at,
            p.removed_notes, p.metadata
        FROM projects p LEFT JOIN deeds c ON c.deed = 'project made' AND c.of = p.id
        ORDER BY p.id;
DROP TABLE projects;
ALTER TABLE projects_new RENAME TO projects;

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
    answered_at INTEGER,
    answered_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO project_requests_new (id, key, workspace_id, name, kind, session_id, machine_id, also, why, state,
        answered_at, answered_by_id, created_at, updated_at)
    SELECT r.id, r.key, r.workspace_id, r.name, r.kind, r.session_id, r.machine_id, r.also, r.why, r.state,
            r.answered_at, a.actor_id, r.created_at, r.updated_at
        FROM project_requests r LEFT JOIN deeds a ON a.deed = 'request answered' AND a.of = r.id
        ORDER BY r.id;
DROP TABLE project_requests;
ALTER TABLE project_requests_new RENAME TO project_requests;
CREATE UNIQUE INDEX project_requests_pending ON project_requests (workspace_id, name) WHERE state = 'pending';
CREATE INDEX project_requests_session ON project_requests (session_id);

CREATE TABLE settings_new (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL,
    workspace_id INTEGER REFERENCES workspaces (id) ON DELETE CASCADE,
    project_id INTEGER REFERENCES projects (id) ON DELETE CASCADE,
    value TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    updated_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    CHECK (workspace_id IS NULL OR project_id IS NULL)
) STRICT;
INSERT INTO settings_new (id, key, workspace_id, project_id, value, created_at, updated_at, updated_by_id)
    SELECT s.id, s.key, s.workspace_id, s.project_id, s.value, s.created_at, s.updated_at, u.actor_id
        FROM settings s LEFT JOIN deeds u ON u.deed = 'setting set' AND u.of = s.id
        ORDER BY s.id;
DROP TABLE settings;
ALTER TABLE settings_new RENAME TO settings;
CREATE UNIQUE INDEX settings_place ON settings (key, coalesce(workspace_id, 0), coalesce(project_id, 0));

-- the notes: their triggers go with the table, the search index stays, since it goes by their ids

CREATE TABLE notes_new (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    project_id INTEGER REFERENCES projects (id) ON DELETE CASCADE,
    slug TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('memory', 'issue', 'progress', 'doc', 'report')),
    title TEXT NOT NULL,
    summary TEXT,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'stale', 'superseded', 'archived')),
    stale_reason TEXT,
    priority TEXT CHECK (priority IN ('low', 'normal', 'high')),
    issue_id INTEGER REFERENCES notes (id) ON DELETE SET NULL,
    version INTEGER NOT NULL DEFAULT 1,
    created_at INTEGER NOT NULL,
    created_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    updated_at INTEGER NOT NULL,
    updated_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    verified_at INTEGER,
    recalls INTEGER NOT NULL DEFAULT 0,
    recalled_at INTEGER,
    archived_at INTEGER,
    archived_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata)),
    body TEXT NOT NULL,
    UNIQUE (workspace_id, slug),
    CHECK (archived_at IS NULL OR status = 'archived')
) STRICT;
INSERT INTO notes_new (id, workspace_id, project_id, slug, kind, title, summary, status, stale_reason, priority,
        issue_id, version, created_at, created_by_id, updated_at, updated_by_id, verified_at, recalls, recalled_at,
        archived_at, archived_by_id, metadata, body)
    SELECT n.id, n.workspace_id, n.project_id, n.slug, n.kind, n.title, n.summary, n.status, n.stale_reason,
            n.priority, n.issue_id, n.version, n.created_at, c.actor_id, n.updated_at, u.actor_id, n.verified_at,
            n.recalls, n.recalled_at, n.archived_at, a.actor_id, n.metadata, n.body
        FROM notes n
        LEFT JOIN deeds c ON c.deed = 'note made' AND c.of = n.id
        LEFT JOIN deeds u ON u.deed = 'note written' AND u.of = n.id
        LEFT JOIN deeds a ON a.deed = 'note archived' AND a.of = n.id
        ORDER BY n.id;
DROP TABLE notes;
ALTER TABLE notes_new RENAME TO notes;
CREATE INDEX notes_issue ON notes (issue_id) WHERE issue_id IS NOT NULL;
CREATE INDEX notes_place ON notes (workspace_id, kind, status, updated_at);
CREATE INDEX notes_project ON notes (project_id);

CREATE TABLE note_versions_new (
    id INTEGER PRIMARY KEY,
    note_id INTEGER NOT NULL REFERENCES notes (id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    at INTEGER NOT NULL,
    written_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    project_id INTEGER REFERENCES projects (id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    summary TEXT,
    status TEXT NOT NULL CHECK (status IN ('active', 'stale', 'superseded', 'archived')),
    priority TEXT CHECK (priority IN ('low', 'normal', 'high')),
    metadata TEXT NOT NULL CHECK (json_valid(metadata)),
    body TEXT NOT NULL,
    UNIQUE (note_id, version)
) STRICT;
INSERT INTO note_versions_new (id, note_id, version, at, written_by_id, project_id, title, summary, status, priority,
        metadata, body)
    SELECT v.id, v.note_id, v.version, v.at, w.actor_id, v.project_id, v.title, v.summary, v.status, v.priority,
            v.metadata, v.body
        FROM note_versions v LEFT JOIN deeds w ON w.deed = 'version written' AND w.of = v.id
        ORDER BY v.id;
DROP TABLE note_versions;
ALTER TABLE note_versions_new RENAME TO note_versions;

CREATE TRIGGER notes_ad AFTER DELETE ON notes BEGIN
    INSERT INTO notes_fts (notes_fts, rowid, title, summary, body)
        VALUES ('delete', old.id, old.title, old.summary, old.body);
END;
CREATE TRIGGER notes_ai AFTER INSERT ON notes BEGIN
    INSERT INTO notes_fts (rowid, title, summary, body)
        VALUES (new.id, new.title, new.summary, new.body);
END;
CREATE TRIGGER notes_au AFTER UPDATE OF title, summary, body ON notes BEGIN
    INSERT INTO notes_fts (notes_fts, rowid, title, summary, body)
        VALUES ('delete', old.id, old.title, old.summary, old.body);
    INSERT INTO notes_fts (rowid, title, summary, body)
        VALUES (new.id, new.title, new.summary, new.body);
END;
CREATE TRIGGER notes_kept AFTER UPDATE OF version ON notes WHEN new.version <> old.version BEGIN
    INSERT INTO note_versions (note_id, version, at, written_by_id, project_id, title, summary, status, priority,
            metadata, body)
        VALUES (old.id, old.version, old.updated_at, old.updated_by_id, old.project_id, old.title, old.summary,
            old.status, old.priority, old.metadata, old.body);
END;
CREATE TRIGGER notes_versioned BEFORE UPDATE OF project_id, title, summary, priority, metadata, body ON notes
    WHEN new.version = old.version
        AND (new.project_id, new.title, new.summary, new.priority, new.metadata, new.body)
            IS NOT (old.project_id, old.title, old.summary, old.priority, old.metadata, old.body) BEGIN
    SELECT RAISE(ABORT, 'a note changes with a new version');
END;

-- the messages: the hub's own and the owner's were told apart by `from_label`

CREATE TABLE session_messages_new (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    sent_by_id INTEGER NOT NULL REFERENCES actors (id) ON DELETE RESTRICT,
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
INSERT INTO session_messages_new (id, workspace_id, sent_by_id, from_machine_id, from_label, to_session_id,
        to_machine_id, text, delivered_at, read_at, created_at, updated_at)
    SELECT m.id, m.workspace_id, f.actor_id, m.from_machine_id, m.from_label, m.to_session_id, m.to_machine_id,
            m.text, m.delivered_at, m.read_at, m.created_at, m.updated_at
        FROM session_messages m JOIN deeds f ON f.deed = 'message sent' AND f.of = m.id
        ORDER BY m.id;
DROP TABLE session_messages;
ALTER TABLE session_messages_new RENAME TO session_messages;
CREATE INDEX session_messages_from ON session_messages (sent_by_id, created_at);
CREATE INDEX session_messages_to ON session_messages (to_session_id, delivered_at);

-- the worktrees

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
    made_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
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
        known_start, gone_at, made_by_id, travels, peak_files, peak_ahead, last_files, last_ahead, sessions,
        created_at, updated_at)
    SELECT l.id, l.machine_id, l.path, l.workspace_id, l.project_id, l.directory, l.name, l.branch, l.first_at,
            l.known_start, l.gone_at, m.actor_id, l.travels, l.peak_files, l.peak_ahead, l.last_files,
            l.last_ahead, l.sessions, l.created_at, l.updated_at
        FROM worktree_log l LEFT JOIN deeds m ON m.deed = 'worktree made' AND m.of = l.id
        ORDER BY l.id;
DROP TABLE worktree_log;
ALTER TABLE worktree_log_new RENAME TO worktree_log;
CREATE INDEX worktree_log_first ON worktree_log (first_at);
CREATE INDEX worktree_log_machine_path ON worktree_log (machine_id, path, gone_at);

-- the harness

CREATE TABLE harness_entries_new (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    workspace_id INTEGER REFERENCES workspaces (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    removed_at INTEGER,
    removed_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT
) STRICT;
INSERT INTO harness_entries_new (id, kind, workspace_id, name, created_at, updated_at, removed_at, removed_by_id)
    SELECT e.id, e.kind, e.workspace_id, e.name, e.created_at, e.updated_at, e.removed_at, r.actor_id
        FROM harness_entries e LEFT JOIN deeds r ON r.deed = 'entry removed' AND r.of = e.id
        ORDER BY e.id;
DROP TABLE harness_entries;
ALTER TABLE harness_entries_new RENAME TO harness_entries;
CREATE UNIQUE INDEX harness_entries_name ON harness_entries (kind, coalesce(workspace_id, 0), name);

CREATE TABLE harness_versions_new (
    entry INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    state TEXT NOT NULL,
    base INTEGER,
    note TEXT NOT NULL DEFAULT '',
    bytes INTEGER NOT NULL,
    lines INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    created_by_id INTEGER NOT NULL REFERENCES actors (id) ON DELETE RESTRICT,
    decided_at INTEGER,
    decided_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    applies TEXT,
    found TEXT,
    merged TEXT,
    PRIMARY KEY (entry, version)
) STRICT;
INSERT INTO harness_versions_new (entry, version, state, base, note, bytes, lines, created_at, created_by_id,
        decided_at, decided_by_id, applies, found, merged)
    SELECT v.entry, v.version, v.state, v.base, v.note, v.bytes, v.lines, v.created_at, m.actor_id, v.decided_at,
            d.actor_id, v.applies, v.found, v.merged
        FROM harness_versions v
        JOIN deeds m ON m.deed = 'draft made' AND m.of = v.rowid
        LEFT JOIN deeds d ON d.deed = 'draft decided' AND d.of = v.rowid
        ORDER BY v.rowid;
DROP TABLE harness_versions;
ALTER TABLE harness_versions_new RENAME TO harness_versions;
CREATE UNIQUE INDEX harness_versions_published
    ON harness_versions (entry) WHERE state = 'published';
CREATE INDEX harness_versions_waiting
    ON harness_versions (entry) WHERE state = 'draft';

CREATE TABLE harness_log_new (
    id INTEGER PRIMARY KEY,
    entry INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    what TEXT NOT NULL,
    version INTEGER,
    from_version INTEGER,
    replaced INTEGER,
    was_over INTEGER NOT NULL DEFAULT 0,
    brought_back INTEGER NOT NULL DEFAULT 0,
    by_id INTEGER NOT NULL REFERENCES actors (id) ON DELETE RESTRICT
) STRICT;
INSERT INTO harness_log_new (id, entry, at, what, version, from_version, replaced, was_over, brought_back, by_id)
    SELECT l.id, l.entry, l.at, l.what, l.version, l.from_version, l.replaced, l.was_over, l.brought_back, d.actor_id
        FROM harness_log l JOIN deeds d ON d.deed = 'logged' AND d.of = l.id
        ORDER BY l.id;
DROP TABLE harness_log;
ALTER TABLE harness_log_new RENAME TO harness_log;
CREATE INDEX harness_log_entry ON harness_log (entry, id);

DROP TABLE deeds;

-- with the names, to read: `signed` is how the wire has whoever wrote a note

CREATE VIEW actors_named AS
    SELECT a.*, coalesce(
            (SELECT s.uuid FROM sessions s WHERE s.id = a.session_id),
            (SELECT t.label FROM tokens t WHERE t.id = a.token_id),
            (SELECT m.name FROM machines m WHERE m.id = a.machine_id)) AS name,
            CASE a.kind
                WHEN 'session' THEN (SELECT s.uuid FROM sessions s WHERE s.id = a.session_id)
                WHEN 'machine' THEN NULL
                ELSE a.kind
            END AS signed
        FROM actors a;
CREATE VIEW notes_named AS
    SELECT n.*, w.identifier AS workspace, p.name AS project, i.slug AS issue,
            r.published_at, r.made_on, r.bytes, r.sha256, m.name AS host, r.path, r.rebuilt_at,
            (SELECT a.signed FROM actors_named a WHERE a.id = n.created_by_id) AS created_by,
            (SELECT a.signed FROM actors_named a WHERE a.id = n.updated_by_id) AS updated_by,
            (SELECT a.signed FROM actors_named a WHERE a.id = n.archived_by_id) AS archived_by
        FROM notes n
        JOIN workspaces w ON w.id = n.workspace_id
        LEFT JOIN projects p ON p.id = n.project_id
        LEFT JOIN notes i ON i.id = n.issue_id
        LEFT JOIN reports r ON r.id = n.id
        LEFT JOIN machines m ON m.id = r.machine_id;
CREATE VIEW sessions_named AS
    SELECT s.*,
            coalesce((SELECT m.name FROM machines m WHERE m.id = s.machine_id), '') AS host,
            (SELECT w.identifier FROM workspaces w WHERE w.id = s.workspace_id) AS workspace,
            coalesce((SELECT p.name FROM projects p WHERE p.id = s.project_id), s.directory) AS project,
            (SELECT o.uuid FROM sessions o WHERE o.id = s.parent_id) AS parent,
            (SELECT o.uuid FROM sessions o WHERE o.id = s.continues_id) AS continues
        FROM sessions s WHERE s.started_at IS NOT NULL;
