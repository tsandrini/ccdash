-- The schema as every migration leaves it. Written by `just schema`, never by hand:
-- a change is a new file in `migrations/` (docs/database.md).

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

CREATE TABLE api_requests (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    model TEXT,
    source TEXT,
    ok INTEGER NOT NULL,
    status TEXT,
    ms INTEGER,
    ttft_ms INTEGER,
    input_tokens INTEGER NOT NULL DEFAULT 0,
    output_tokens INTEGER NOT NULL DEFAULT 0,
    cache_read_tokens INTEGER NOT NULL DEFAULT 0,
    cache_write_tokens INTEGER NOT NULL DEFAULT 0,
    cost_usd REAL
) STRICT;
CREATE INDEX api_requests_at ON api_requests (at);
CREATE INDEX api_requests_session ON api_requests (session_id, at);

CREATE TABLE "attachments" (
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
CREATE INDEX attachments_created ON attachments (created_at);
CREATE INDEX attachments_session ON attachments (session_id);

CREATE TABLE "claims" (
    id INTEGER PRIMARY KEY,
    session_id INTEGER NOT NULL UNIQUE REFERENCES sessions (id) ON DELETE CASCADE,
    what TEXT NOT NULL,
    paths TEXT NOT NULL,
    issue TEXT,
    until INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
, metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata))) STRICT;

CREATE TABLE "drafts" (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    text TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata))
) STRICT;

CREATE TABLE event_texts (
    id INTEGER PRIMARY KEY REFERENCES events (id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    text TEXT,
    description TEXT,
    command TEXT,
    output TEXT
) STRICT;
CREATE INDEX event_texts_at ON event_texts (at);

CREATE TABLE "events" (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL,
    agent TEXT,
    tool TEXT,
    ok INTEGER,
    ms INTEGER,
    state TEXT CHECK (state IN ('idle', 'working', 'permission', 'your_turn', 'parked', 'gone')),
    summary TEXT,
    data TEXT NOT NULL DEFAULT '{}'
) STRICT;
CREATE INDEX events_agent ON events (session_id, agent, at) WHERE agent IS NOT NULL;
CREATE INDEX events_at ON events (at);
CREATE INDEX events_prompts ON events (at) WHERE kind = 'prompt';
CREATE INDEX events_session ON events (session_id, at);

CREATE TABLE "harness_contents" (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    digest TEXT NOT NULL UNIQUE,
    content BLOB NOT NULL
) STRICT;

CREATE TABLE "harness_entries" (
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
CREATE UNIQUE INDEX harness_entries_name ON harness_entries (kind, coalesce(workspace_id, 0), name);

CREATE TABLE "harness_files" (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    version_id INTEGER NOT NULL REFERENCES harness_versions (id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    content_id INTEGER NOT NULL REFERENCES harness_contents (id) ON DELETE RESTRICT,
    executable INTEGER NOT NULL,
    UNIQUE (version_id, path)
) STRICT;
CREATE INDEX harness_files_content ON harness_files (content_id);

CREATE TABLE "harness_found" (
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
CREATE UNIQUE INDEX harness_found_item
    ON harness_found (coalesce(workspace_id, 0), coalesce(directory, ''), kind, path, digest);

CREATE TABLE "harness_found_files" (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    found_id INTEGER NOT NULL REFERENCES harness_found (id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    content_id INTEGER NOT NULL REFERENCES harness_contents (id) ON DELETE RESTRICT,
    executable INTEGER NOT NULL,
    UNIQUE (found_id, path)
) STRICT;
CREATE INDEX harness_found_files_content ON harness_found_files (content_id);

CREATE TABLE "harness_found_on" (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    found_id INTEGER NOT NULL REFERENCES harness_found (id) ON DELETE CASCADE,
    link TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (machine_id, found_id)
) STRICT;
CREATE INDEX harness_found_on_found ON harness_found_on (found_id);

CREATE TABLE "harness_log" (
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
CREATE INDEX harness_log_entry ON harness_log (entry_id, id);

CREATE TABLE "harness_on" (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    entry_id INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    version INTEGER,
    state TEXT NOT NULL CHECK (state IN ('written', 'taken', 'changed', 'failed')),
    why TEXT,
    refused TEXT,
    at INTEGER NOT NULL,
    UNIQUE (machine_id, entry_id)
) STRICT;

CREATE TABLE "harness_versions" (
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
CREATE UNIQUE INDEX harness_versions_published ON harness_versions (entry_id) WHERE state = 'published';
CREATE INDEX harness_versions_waiting ON harness_versions (entry_id) WHERE state = 'draft';

CREATE TABLE limit_readings (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    key TEXT NOT NULL,
    used_pct REAL NOT NULL,
    resets_at INTEGER
) STRICT;
CREATE INDEX limit_readings_at ON limit_readings (at);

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

CREATE TABLE metrics (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL,
    value REAL NOT NULL,
    tool TEXT,
    decision TEXT,
    source TEXT,
    language TEXT
) STRICT;
CREATE INDEX metrics_at ON metrics (at);
CREATE INDEX metrics_session ON metrics (session_id, at);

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
CREATE INDEX note_links_slug ON note_links (slug, kind);

CREATE TABLE "note_versions" (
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

CREATE TABLE "notes" (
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
CREATE INDEX notes_issue ON notes (issue_id) WHERE issue_id IS NOT NULL;
CREATE INDEX notes_place ON notes (workspace_id, kind, status, updated_at);
CREATE INDEX notes_project ON notes (project_id);
CREATE TRIGGER notes_ad AFTER DELETE ON notes BEGIN
    INSERT INTO notes_fts (notes_fts, rowid, title, summary, body, slug)
        VALUES ('delete', old.id, old.title, old.summary, old.body, old.slug);
END;
CREATE TRIGGER notes_ai AFTER INSERT ON notes BEGIN
    INSERT INTO notes_fts (rowid, title, summary, body, slug)
        VALUES (new.id, new.title, new.summary, new.body, new.slug);
END;
CREATE TRIGGER notes_au AFTER UPDATE OF title, summary, body, slug ON notes BEGIN
    INSERT INTO notes_fts (notes_fts, rowid, title, summary, body, slug)
        VALUES ('delete', old.id, old.title, old.summary, old.body, old.slug);
    INSERT INTO notes_fts (rowid, title, summary, body, slug)
        VALUES (new.id, new.title, new.summary, new.body, new.slug);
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

CREATE VIRTUAL TABLE notes_fts USING fts5(
    title, summary, body, slug,
    content='notes', content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);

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

CREATE TABLE "proc_samples" (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    cpu_pct REAL NOT NULL,
    mem_bytes INTEGER NOT NULL,
    procs INTEGER NOT NULL
) STRICT;
CREATE INDEX proc_samples_at ON proc_samples (at);
CREATE INDEX proc_samples_session ON proc_samples (session_id, at);

CREATE TABLE "project_aliases" (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (workspace_id, name)
) STRICT;

CREATE TABLE "project_removals" (
    id INTEGER PRIMARY KEY,
    project_id INTEGER NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    force INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    error TEXT,
    UNIQUE (project_id, machine_id)
) STRICT;

CREATE TABLE "project_renames" (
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

CREATE TABLE "project_requests" (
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
, metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata))) STRICT;
CREATE UNIQUE INDEX project_requests_pending ON project_requests (workspace_id, name) WHERE state = 'pending';
CREATE INDEX project_requests_session ON project_requests (session_id);

CREATE TABLE "projects" (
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

CREATE TABLE "push_subscriptions" (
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
CREATE INDEX push_subscriptions_token ON push_subscriptions (token_id);

CREATE TABLE "replayed" (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    session_uuid TEXT NOT NULL UNIQUE,
    events INTEGER NOT NULL,
    until INTEGER NOT NULL
) STRICT;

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

CREATE TABLE "samples" (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    model TEXT,
    context_pct REAL,
    cost_usd REAL,
    lines_added INTEGER,
    lines_removed INTEGER
) STRICT;
CREATE INDEX samples_at ON samples (at);
CREATE INDEX samples_session ON samples (session_id, at);

CREATE TABLE "session_messages" (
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
, metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata))) STRICT;
CREATE INDEX session_messages_from ON session_messages (sent_by_id, created_at);
CREATE INDEX session_messages_to ON session_messages (to_session_id, delivered_at);

CREATE TABLE "sessions" (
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
CREATE INDEX sessions_continues ON sessions (continues_id) WHERE continues_id IS NOT NULL;
CREATE INDEX sessions_parent ON sessions (parent_id) WHERE parent_id IS NOT NULL;

CREATE VIEW sessions_named AS
    SELECT s.*,
            coalesce((SELECT m.name FROM machines m WHERE m.id = s.machine_id), '') AS host,
            (SELECT w.identifier FROM workspaces w WHERE w.id = s.workspace_id) AS workspace,
            coalesce((SELECT p.name FROM projects p WHERE p.id = s.project_id), s.directory) AS project,
            (SELECT o.uuid FROM sessions o WHERE o.id = s.parent_id) AS parent,
            (SELECT o.uuid FROM sessions o WHERE o.id = s.continues_id) AS continues
        FROM sessions s WHERE s.started_at IS NOT NULL;

CREATE TABLE "settings" (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL,
    workspace_id INTEGER REFERENCES workspaces (id) ON DELETE CASCADE,
    project_id INTEGER REFERENCES projects (id) ON DELETE CASCADE,
    value TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    updated_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT, metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata)),
    CHECK (workspace_id IS NULL OR project_id IS NULL)
) STRICT;
CREATE UNIQUE INDEX settings_place ON settings (key, coalesce(workspace_id, 0), coalesce(project_id, 0));

CREATE TABLE settings_seeded (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    at INTEGER NOT NULL
) STRICT;

CREATE TABLE "sync_conflicts" (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    size INTEGER NOT NULL,
    copy TEXT NOT NULL,
    details TEXT CHECK (json_valid(details)),
    former_hub INTEGER NOT NULL DEFAULT 0,
    pending TEXT CHECK (pending IN ('hub', 'copy')),
    error TEXT,
    resolved_at INTEGER,
    resolution TEXT,
    dismissed_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata))
) STRICT;

CREATE TABLE sync_counter (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    version INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE "sync_files" (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    size INTEGER NOT NULL,
    version INTEGER NOT NULL,
    base INTEGER NOT NULL,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    session_uuid TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX sync_files_session ON sync_files (session_uuid);
CREATE UNIQUE INDEX sync_files_version ON sync_files (version);

CREATE TABLE "sync_growth" (
    id INTEGER PRIMARY KEY,
    day TEXT NOT NULL,
    directory TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    files INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (day, directory)
) STRICT;

CREATE TABLE "sync_history" (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    digest BLOB NOT NULL UNIQUE,
    line TEXT NOT NULL,
    at INTEGER NOT NULL
) STRICT;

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

CREATE TABLE "workspace_config" (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    config TEXT NOT NULL CHECK (json_valid(config)),
    version INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;

CREATE TABLE "workspace_conflicts" (
    id INTEGER PRIMARY KEY,
    unit TEXT NOT NULL,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    path TEXT NOT NULL,
    kind TEXT NOT NULL,
    ours TEXT NOT NULL,
    theirs TEXT NOT NULL,
    other_machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    pending TEXT CHECK (pending IN ('mine', 'theirs')),
    error TEXT,
    resolved_at INTEGER,
    resolution TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata))
) STRICT;
CREATE INDEX workspace_conflicts_open ON workspace_conflicts (unit, machine_id) WHERE resolved_at IS NULL;

CREATE TABLE "workspace_cost" (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    hour INTEGER NOT NULL,
    cpu_ms INTEGER NOT NULL,
    git_cpu_ms INTEGER NOT NULL,
    git_calls INTEGER NOT NULL,
    git_wall_ms INTEGER NOT NULL,
    io_read INTEGER NOT NULL,
    io_write INTEGER NOT NULL,
    passes INTEGER NOT NULL,
    snapshots INTEGER NOT NULL,
    pushes INTEGER NOT NULL,
    fetches INTEGER NOT NULL,
    push_ms INTEGER NOT NULL,
    fetch_ms INTEGER NOT NULL,
    failures INTEGER NOT NULL,
    rss_kb INTEGER NOT NULL,
    watches INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (hour, machine_id)
) STRICT;

CREATE TABLE "workspace_dirs" (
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
CREATE UNIQUE INDEX workspace_dirs_now ON workspace_dirs (workspace_id, machine_id) WHERE until IS NULL;

CREATE TABLE workspace_holders (
    id INTEGER PRIMARY KEY,
    unit_id INTEGER NOT NULL REFERENCES workspace_units (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    why TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (unit_id, machine_id)
) STRICT;

CREATE TABLE workspace_pushes (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    unit TEXT NOT NULL,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('snapshot', 'merge')),
    bytes INTEGER NOT NULL
) STRICT;
CREATE INDEX workspace_pushes_at ON workspace_pushes (at);

CREATE TABLE "workspace_refs" (
    id INTEGER PRIMARY KEY,
    unit TEXT NOT NULL,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    commit_sha TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (unit, machine_id)
) STRICT;

CREATE TABLE "workspace_seen" (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    unit TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('git', 'plain', 'worktree')),
    size INTEGER NOT NULL,
    excluded TEXT CHECK (json_valid(excluded)),
    unsyncable TEXT,
    at INTEGER NOT NULL,
    UNIQUE (machine_id, unit)
) STRICT;
CREATE INDEX workspace_seen_unit ON workspace_seen (unit);

CREATE TABLE "workspace_traffic" (
    id INTEGER PRIMARY KEY,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    hour INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('push', 'fetch')),
    requests INTEGER NOT NULL,
    bytes_in INTEGER NOT NULL,
    bytes_out INTEGER NOT NULL,
    ms INTEGER NOT NULL,
    failures INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (hour, machine_id, kind)
) STRICT;

CREATE TABLE "workspace_transfers" (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    unit TEXT NOT NULL,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('push', 'fetch')),
    bytes INTEGER NOT NULL,
    ms INTEGER NOT NULL
) STRICT;

CREATE TABLE "workspace_units" (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL CHECK (kind IN ('git', 'plain', 'worktree')),
    state TEXT NOT NULL CHECK (state IN ('included', 'waiting', 'ignored', 'unsyncable', 'removed')),
    size INTEGER NOT NULL DEFAULT 0,
    version INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    removed_at INTEGER,
    removed_by_id INTEGER REFERENCES actors (id) ON DELETE RESTRICT,
    metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata)),
    CHECK ((state = 'removed') = (removed_at IS NOT NULL))
) STRICT;

CREATE TABLE "workspaces" (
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

CREATE TABLE "workspaces_owed" (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    at INTEGER NOT NULL
) STRICT;

CREATE TABLE "worktree_log" (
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
, metadata TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata))) STRICT;
CREATE INDEX worktree_log_first ON worktree_log (first_at);
CREATE INDEX worktree_log_machine_path ON worktree_log (machine_id, path, gone_at);
