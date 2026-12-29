-- A note keeps what it said: a new version puts the one before it into `note_versions`. An issue's priority, the
-- issue a progress entry is on and when a note was archived are columns, what the hub knows of a report's file is a
-- table. Before, an edit wrote over the text, and all of these were in `extra`, as JSON.

DROP VIEW notes_named;

-- machines that only a report names

INSERT INTO machines (name, created_at, updated_at, removed_at)
    SELECT n.name, n.since, now, now
        FROM (
            SELECT extra ->> '$.host' AS name, min(created_at) AS since FROM notes
                WHERE kind = 'report' AND json_type(extra, '$.host') = 'text' AND extra ->> '$.host' <> ''
                GROUP BY 1
        ) n
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE n.name NOT IN (SELECT name FROM machines)
        ORDER BY n.name;

CREATE TABLE reports (
    id INTEGER PRIMARY KEY REFERENCES notes (id) ON DELETE CASCADE,
    published_at INTEGER NOT NULL,
    made_on TEXT,
    bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    path TEXT,
    rebuilt_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO reports (id, published_at, made_on, bytes, sha256, machine_id, path, rebuilt_at, created_at, updated_at)
    SELECT n.id, n.extra ->> '$.published_at', n.extra ->> '$.date', n.extra ->> '$.bytes', n.extra ->> '$.sha256',
            m.id, n.extra ->> '$.path', n.extra ->> '$.rebuilt_at', n.created_at,
            max(n.extra ->> '$.published_at', coalesce(n.extra ->> '$.rebuilt_at', 0))
        FROM notes n
        LEFT JOIN machines m ON m.name = n.extra ->> '$.host'
        -- NOTE: one written by hand may have some of it, or something else under a name: that stays in `metadata`
        WHERE n.kind = 'report' AND typeof(n.extra ->> '$.published_at') = 'integer'
            AND typeof(n.extra ->> '$.bytes') = 'integer' AND json_type(n.extra, '$.sha256') = 'text'
            AND coalesce(json_type(n.extra, '$.host'), 'null') IN ('text', 'null')
            AND coalesce(json_type(n.extra, '$.date'), 'null') IN ('text', 'null')
            AND coalesce(json_type(n.extra, '$.path'), 'null') IN ('text', 'null')
            AND typeof(n.extra ->> '$.rebuilt_at') IN ('integer', 'null');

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
    created_by TEXT,
    updated_at INTEGER NOT NULL,
    updated_by TEXT,
    verified_at INTEGER,
    recalls INTEGER NOT NULL DEFAULT 0,
    recalled_at INTEGER,
    archived_at INTEGER,
    archived_by TEXT,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata)),
    body TEXT NOT NULL,
    UNIQUE (workspace_id, slug),
    CHECK (archived_at IS NULL OR status = 'archived')
) STRICT;
INSERT INTO notes_new (id, workspace_id, project_id, slug, kind, title, summary, status, stale_reason, priority,
        issue_id, version, created_at, created_by, updated_at, updated_by, verified_at, recalls, recalled_at,
        archived_at, archived_by, metadata, body)
    SELECT n.id, n.workspace_id, n.project_id, n.slug, n.kind, n.title, n.summary, n.status, n.stale_reason,
            n.priority, i.id, n.version, n.created_at, n.created_by, n.updated_at, n.updated_by, n.verified_at,
            n.recalls, n.recalled_at,
            -- NOTE: a box that was ticked when its plan was imported was done at a time nobody knows
            CASE
                WHEN n.status <> 'archived' THEN NULL
                WHEN n.kind = 'issue' AND typeof(n.said ->> '$.closed_at') = 'integer' THEN n.said ->> '$.closed_at'
                WHEN n.version > 1 OR n.updated_by IS NOT 'import' THEN n.updated_at
            END,
            CASE
                WHEN n.status <> 'archived' THEN NULL
                WHEN n.kind = 'issue' AND typeof(n.said ->> '$.closed_at') = 'integer' THEN n.said ->> '$.closed_by'
                WHEN n.version > 1 OR n.updated_by IS NOT 'import' THEN n.updated_by
            END,
            CASE n.kind
                WHEN 'issue' THEN json_remove(n.said, '$.closed_at', '$.closed_by',
                    CASE WHEN n.priority IS NOT NULL THEN '$.priority' ELSE '$.closed_at' END,
                    CASE WHEN n.said ->> '$.opened_by' = n.created_by THEN '$.opened_by' ELSE '$.closed_at' END)
                WHEN 'progress' THEN CASE WHEN i.id IS NOT NULL THEN json_remove(n.said, '$.issue') ELSE n.said END
                WHEN 'report' THEN CASE WHEN n.id IN (SELECT id FROM reports) THEN json_remove(n.said,
                    '$.published_at', '$.date', '$.bytes', '$.sha256', '$.host', '$.path', '$.rebuilt_at')
                    ELSE n.said END
                ELSE n.said
            END,
            n.body
        FROM (
            -- what is null says nothing
            SELECT *, json_patch('{}', json(coalesce(extra, '{}'))) AS said,
                    CASE WHEN kind = 'issue' AND extra ->> '$.priority' IN ('low', 'normal', 'high')
                        THEN extra ->> '$.priority' END AS priority
                FROM notes
        ) n
        LEFT JOIN notes i ON n.kind = 'progress' AND i.workspace_id = n.workspace_id AND i.slug = n.said ->> '$.issue'
        ORDER BY n.id;

-- a link keeps its place in the text and since when it is there

CREATE TABLE note_links (
    id INTEGER PRIMARY KEY,
    note_id INTEGER NOT NULL REFERENCES notes (id) ON DELETE CASCADE,
    slug TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('mentions', 'supersedes', 'relates', 'blocks')),
    pos INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (note_id, slug, kind)
) STRICT;
INSERT INTO note_links (note_id, slug, kind, pos, created_at, updated_at)
    SELECT l.src, l.dst, l.kind, l.pos, n.updated_at, n.updated_at
        FROM links l JOIN notes n ON n.id = l.src ORDER BY l.src, l.pos, l.dst;
-- an edit used to lose the link of an imported issue or entry to its document
INSERT OR IGNORE INTO note_links (note_id, slug, kind, pos, created_at, updated_at)
    SELECT id, extra ->> '$.doc', 'relates', 0, updated_at, updated_at FROM notes
        WHERE kind IN ('issue', 'progress') AND json_type(extra, '$.doc') = 'text' ORDER BY id;
DROP TABLE links;
CREATE INDEX note_links_slug ON note_links (slug, kind);

DROP TABLE notes;
ALTER TABLE notes_new RENAME TO notes;
CREATE INDEX notes_issue ON notes (issue_id) WHERE issue_id IS NOT NULL;
CREATE INDEX notes_place ON notes (workspace_id, kind, status, updated_at);
CREATE INDEX notes_project ON notes (project_id);

-- what a note said before: `at` and `written_by` are of that version, not of the one that took its place

CREATE TABLE note_versions (
    id INTEGER PRIMARY KEY,
    note_id INTEGER NOT NULL REFERENCES notes (id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    at INTEGER NOT NULL,
    written_by TEXT,
    project_id INTEGER REFERENCES projects (id) ON DELETE SET NULL,
    title TEXT NOT NULL,
    summary TEXT,
    status TEXT NOT NULL CHECK (status IN ('active', 'stale', 'superseded', 'archived')),
    priority TEXT CHECK (priority IN ('low', 'normal', 'high')),
    metadata TEXT NOT NULL CHECK (json_valid(metadata)),
    body TEXT NOT NULL,
    UNIQUE (note_id, version)
) STRICT;
CREATE TRIGGER notes_kept AFTER UPDATE OF version ON notes WHEN new.version <> old.version BEGIN
    INSERT INTO note_versions (note_id, version, at, written_by, project_id, title, summary, status, priority,
            metadata, body)
        VALUES (old.id, old.version, old.updated_at, old.updated_by, old.project_id, old.title, old.summary,
            old.status, old.priority, old.metadata, old.body);
END;
CREATE TRIGGER notes_versioned BEFORE UPDATE OF project_id, title, summary, priority, metadata, body ON notes
    WHEN new.version = old.version
        AND (new.project_id, new.title, new.summary, new.priority, new.metadata, new.body)
            IS NOT (old.project_id, old.title, old.summary, old.priority, old.metadata, old.body) BEGIN
    SELECT RAISE(ABORT, 'a note changes with a new version');
END;

-- the search index follows the text only: before, a note was indexed anew each time it was recalled, which left the
-- index larger than what it is of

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
INSERT INTO notes_fts (notes_fts) VALUES ('rebuild');

CREATE VIEW notes_named AS
    SELECT n.*, w.identifier AS workspace, p.name AS project, i.slug AS issue,
            r.published_at, r.made_on, r.bytes, r.sha256, m.name AS host, r.path, r.rebuilt_at
        FROM notes n
        JOIN workspaces w ON w.id = n.workspace_id
        LEFT JOIN projects p ON p.id = n.project_id
        LEFT JOIN notes i ON i.id = n.issue_id
        LEFT JOIN reports r ON r.id = n.id
        LEFT JOIN machines m ON m.id = r.machine_id;
