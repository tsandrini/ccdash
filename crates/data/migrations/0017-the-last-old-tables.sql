-- The last tables without the standard columns, and the ones that lacked one
-- of them: every table is as docs/database.md §4 says from here on.

CREATE TABLE drafts_new (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    text TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata))
) STRICT;
INSERT INTO drafts_new (key, text, created_at, updated_at)
    SELECT key, text, updated_at, updated_at FROM drafts ORDER BY updated_at;
DROP TABLE drafts;
ALTER TABLE drafts_new RENAME TO drafts;

CREATE TABLE push_subscriptions_new (
    id INTEGER PRIMARY KEY,
    token_id INTEGER REFERENCES tokens (id) ON DELETE CASCADE,
    endpoint TEXT NOT NULL UNIQUE,
    p256dh TEXT NOT NULL,
    auth TEXT NOT NULL,
    user_agent TEXT,
    categories TEXT CHECK (json_valid(categories)),
    desk INTEGER,
    last_success_at INTEGER,
    last_failure_at INTEGER,
    last_failure TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata))
) STRICT;
INSERT INTO push_subscriptions_new (id, token_id, endpoint, p256dh, auth, user_agent, categories, desk,
        last_success_at, last_failure_at, last_failure, created_at, updated_at)
    SELECT id, token_id, endpoint, p256dh, auth, user_agent, CASE WHEN json_valid(categories) THEN categories END,
            desk, last_success_at, last_failure_at, last_failure, created_at,
            max(created_at, coalesce(last_success_at, 0), coalesce(last_failure_at, 0))
        FROM push_subscriptions WHERE token_id IS NULL OR token_id IN (SELECT id FROM tokens) ORDER BY id;
DROP TABLE push_subscriptions;
ALTER TABLE push_subscriptions_new RENAME TO push_subscriptions;
CREATE INDEX push_subscriptions_token ON push_subscriptions (token_id);

-- by the uuid: a session that is past its age has no row, and is not replayed again
CREATE TABLE replayed_new (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    session_uuid TEXT NOT NULL UNIQUE,
    events INTEGER NOT NULL,
    until INTEGER NOT NULL
) STRICT;
INSERT INTO replayed_new (at, session_uuid, events, until)
    SELECT at, session, events, until FROM replayed ORDER BY at;
DROP TABLE replayed;
ALTER TABLE replayed_new RENAME TO replayed;

CREATE TABLE workspaces_owed_new (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    at INTEGER NOT NULL
) STRICT;
INSERT INTO workspaces_owed_new (id, at) SELECT 1, min(since) FROM workspaces_owed HAVING count(*) > 0;
DROP TABLE workspaces_owed;
ALTER TABLE workspaces_owed_new RENAME TO workspaces_owed;

-- the harness: what refers to a row is called after it, and a version is one

ALTER TABLE harness_on RENAME COLUMN entry TO entry_id;
ALTER TABLE harness_found_on RENAME COLUMN found TO found_id;

CREATE TABLE harness_entries_new (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('instruction', 'skill')),
    workspace_id INTEGER REFERENCES workspaces (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    removed_at INTEGER,
    removed_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata))
) STRICT;
INSERT INTO harness_entries_new (id, kind, workspace_id, name, created_at, updated_at, removed_at, removed_by_id)
    SELECT id, kind, workspace_id, name, created_at, updated_at, removed_at, removed_by_id
        FROM harness_entries ORDER BY id;

CREATE TABLE harness_log_new (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    entry_id INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    what TEXT NOT NULL
        CHECK (what IN ('made', 'draft', 'restored', 'published', 'rejected', 'withdrawn', 'removed')),
    version INTEGER,
    from_version INTEGER,
    replaced INTEGER,
    was_over INTEGER NOT NULL,
    brought_back INTEGER NOT NULL,
    by_id INTEGER NOT NULL REFERENCES actors (id) ON DELETE RESTRICT
) STRICT;
INSERT INTO harness_log_new (id, at, entry_id, what, version, from_version, replaced, was_over, brought_back, by_id)
    SELECT id, at, entry, what, version, from_version, replaced, was_over, brought_back, by_id
        FROM harness_log ORDER BY id;
DROP TABLE harness_log;
ALTER TABLE harness_log_new RENAME TO harness_log;
CREATE INDEX harness_log_entry ON harness_log (entry_id, id);

CREATE TABLE harness_versions_new (
    id INTEGER PRIMARY KEY,
    entry_id INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('draft', 'published', 'replaced', 'rejected', 'withdrawn')),
    base INTEGER,
    note TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    lines INTEGER NOT NULL,
    applies TEXT CHECK (json_valid(applies)),
    found TEXT CHECK (json_valid(found)),
    merged TEXT CHECK (json_valid(merged)),
    created_at INTEGER NOT NULL,
    created_by_id INTEGER NOT NULL REFERENCES actors (id) ON DELETE RESTRICT,
    updated_at INTEGER NOT NULL,
    decided_at INTEGER,
    decided_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata)),
    UNIQUE (entry_id, version)
) STRICT;
INSERT INTO harness_versions_new (entry_id, version, state, base, note, bytes, lines, applies, found, merged,
        created_at, created_by_id, updated_at, decided_at, decided_by_id)
    SELECT entry, version, state, base, note, bytes, lines, applies, found, merged,
            created_at, created_by_id, max(created_at, coalesce(decided_at, 0)), decided_at, decided_by_id
        FROM harness_versions ORDER BY created_at, entry, version;

CREATE TABLE harness_contents_new (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    digest TEXT NOT NULL UNIQUE,
    content BLOB NOT NULL
) STRICT;
INSERT INTO harness_contents_new (at, digest, content)
    SELECT coalesce(min(v.created_at, f.since), v.created_at, f.since, now), c.digest, c.content
        FROM harness_contents c
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        LEFT JOIN (
            SELECT h.digest, min(v.created_at) AS created_at
                FROM harness_files h JOIN harness_versions v ON v.entry = h.entry AND v.version = h.version
                GROUP BY h.digest
        ) v ON v.digest = c.digest
        LEFT JOIN (
            SELECT h.digest, min(o.created_at) AS since
                FROM harness_found_files h JOIN harness_found_on o ON o.found_id = h.found GROUP BY h.digest
        ) f ON f.digest = c.digest
        ORDER BY 1, c.digest;

CREATE TABLE harness_files_new (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    version_id INTEGER NOT NULL REFERENCES harness_versions (id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    content_id INTEGER NOT NULL REFERENCES harness_contents (id) ON DELETE RESTRICT,
    executable INTEGER NOT NULL,
    UNIQUE (version_id, path)
) STRICT;
INSERT INTO harness_files_new (at, version_id, path, content_id, executable)
    SELECT v.created_at, v.id, f.path, c.id, f.executable
        FROM harness_files f JOIN harness_versions_new v ON v.entry_id = f.entry AND v.version = f.version
        JOIN harness_contents_new c ON c.digest = f.digest ORDER BY v.id, f.path;

CREATE TABLE harness_found_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    at INTEGER NOT NULL,
    workspace_id INTEGER REFERENCES workspaces (id) ON DELETE CASCADE,
    directory TEXT,
    kind TEXT NOT NULL CHECK (kind IN ('file', 'rule', 'skill')),
    path TEXT NOT NULL,
    digest TEXT NOT NULL,
    problem TEXT,
    files INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    lines INTEGER,
    applies TEXT NOT NULL CHECK (json_valid(applies)),
    frontmatter INTEGER NOT NULL
) STRICT;
INSERT INTO harness_found_new (id, at, workspace_id, directory, kind, path, digest, problem, files, bytes, lines,
        applies, frontmatter)
    SELECT f.id, coalesce(o.since, now), f.workspace_id, f.directory, f.kind, f.path, f.digest, f.problem, f.files,
            f.bytes, f.lines, f.applies, f.frontmatter
        FROM harness_found f
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        LEFT JOIN (SELECT found_id, min(created_at) AS since FROM harness_found_on GROUP BY found_id) o
            ON o.found_id = f.id
        ORDER BY f.id;
-- a number that was a copy's once stays its own
DELETE FROM sqlite_sequence WHERE name = 'harness_found_new';
INSERT INTO sqlite_sequence (name, seq) SELECT 'harness_found_new', seq FROM sqlite_sequence WHERE name = 'harness_found';

CREATE TABLE harness_found_files_new (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    found_id INTEGER NOT NULL REFERENCES harness_found (id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    content_id INTEGER NOT NULL REFERENCES harness_contents (id) ON DELETE RESTRICT,
    executable INTEGER NOT NULL,
    UNIQUE (found_id, path)
) STRICT;
INSERT INTO harness_found_files_new (at, found_id, path, content_id, executable)
    SELECT o.at, h.found, h.path, c.id, h.executable
        FROM harness_found_files h JOIN harness_found_new o ON o.id = h.found
        JOIN harness_contents_new c ON c.digest = h.digest ORDER BY h.found, h.path;

DROP TABLE harness_files;
DROP TABLE harness_found_files;
DROP TABLE harness_versions;
DROP TABLE harness_contents;
DROP TABLE harness_found;
DROP TABLE harness_entries;
ALTER TABLE harness_entries_new RENAME TO harness_entries;
ALTER TABLE harness_versions_new RENAME TO harness_versions;
ALTER TABLE harness_contents_new RENAME TO harness_contents;
ALTER TABLE harness_files_new RENAME TO harness_files;
ALTER TABLE harness_found_new RENAME TO harness_found;
ALTER TABLE harness_found_files_new RENAME TO harness_found_files;
CREATE UNIQUE INDEX harness_entries_name ON harness_entries (kind, coalesce(workspace_id, 0), name);
CREATE UNIQUE INDEX harness_versions_published ON harness_versions (entry_id) WHERE state = 'published';
CREATE INDEX harness_versions_waiting ON harness_versions (entry_id) WHERE state = 'draft';
CREATE INDEX harness_files_content ON harness_files (content_id);
CREATE UNIQUE INDEX harness_found_item
    ON harness_found (coalesce(workspace_id, 0), coalesce(directory, ''), kind, path, digest);
CREATE INDEX harness_found_files_content ON harness_found_files (content_id);

-- what one makes carries metadata

ALTER TABLE claims ADD COLUMN metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata));
ALTER TABLE project_requests ADD COLUMN metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata));
ALTER TABLE session_messages ADD COLUMN metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata));
ALTER TABLE settings ADD COLUMN metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata));
ALTER TABLE worktree_log ADD COLUMN metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata));
