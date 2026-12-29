-- The schema as every migration leaves it. Written by `just schema`, never by hand:
-- a change is a new file in `migrations/` (docs/database.md).

CREATE TABLE attachments (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    mime TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    sha256 TEXT NOT NULL,
    session TEXT,
    workspace TEXT,
    created_at INTEGER NOT NULL,
    fetched_at INTEGER,
    pinned INTEGER NOT NULL DEFAULT 0,
    source TEXT NOT NULL DEFAULT 'panel',
    caption TEXT,
    metadata TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX attachments_created ON attachments (created_at);

CREATE TABLE claims (
    session TEXT PRIMARY KEY,
    what TEXT NOT NULL,
    paths TEXT NOT NULL,
    since INTEGER NOT NULL,
    until INTEGER,
    issue TEXT
);

CREATE TABLE drafts (
    key TEXT PRIMARY KEY,
    text TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE event_facts (
    ts INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT NOT NULL,
    kind TEXT NOT NULL,
    data TEXT NOT NULL,
    event INTEGER NOT NULL
);
CREATE INDEX event_facts_session_ts ON event_facts (session, ts);
CREATE INDEX event_facts_ts ON event_facts (ts);

CREATE TABLE events (
    ts INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT NOT NULL,
    kind TEXT NOT NULL,
    data TEXT NOT NULL
);
CREATE INDEX events_agents ON events (session, json_extract(data, '$.agent'), ts)
    WHERE kind IN ('agent_start', 'agent_told', 'agent_tool');
CREATE INDEX events_prompts ON events (ts) WHERE kind = 'prompt';
CREATE INDEX events_session_ts ON events (session, ts);
CREATE INDEX events_ts ON events (ts);
CREATE TRIGGER event_facts_insert AFTER INSERT ON events BEGIN
    INSERT INTO event_facts (ts, host, session, kind, data, event)
        VALUES (new.ts, new.host, new.session, new.kind, CASE WHEN json_valid(new.data)
            THEN json_remove(new.data, '$.text', '$.output', '$.command', '$.description', '$.message',
                '$.error', '$.reason')
            ELSE '{}' END, new.rowid);
END;
CREATE TRIGGER event_facts_update AFTER UPDATE OF kind, data ON events BEGIN
    UPDATE event_facts SET kind = new.kind, data = CASE WHEN json_valid(new.data)
            THEN json_remove(new.data, '$.text', '$.output', '$.command', '$.description', '$.message',
                '$.error', '$.reason')
            ELSE '{}' END
        WHERE session = old.session AND ts = old.ts AND event = old.rowid;
END;

CREATE TABLE harness_contents (
    digest TEXT PRIMARY KEY,
    content BLOB NOT NULL
);

CREATE TABLE harness_entries (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    scope TEXT NOT NULL,
    workspace TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    removed_at INTEGER,
    removed_by_kind TEXT,
    removed_by TEXT,
    removed_by_id INTEGER,
    UNIQUE (kind, scope, workspace, name)
);

CREATE TABLE harness_files (
    entry INTEGER NOT NULL,
    version INTEGER NOT NULL,
    path TEXT NOT NULL,
    digest TEXT NOT NULL REFERENCES harness_contents (digest),
    executable INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (entry, version, path),
    FOREIGN KEY (entry, version) REFERENCES harness_versions (entry, version) ON DELETE CASCADE
);

CREATE TABLE harness_found (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    workspace TEXT NOT NULL DEFAULT '',
    project TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL,
    path TEXT NOT NULL,
    digest TEXT NOT NULL,
    problem TEXT,
    files INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    lines INTEGER,
    applies TEXT NOT NULL,
    frontmatter INTEGER NOT NULL DEFAULT 0,
    UNIQUE (workspace, project, kind, path, digest)
);

CREATE TABLE harness_found_files (
    found INTEGER NOT NULL REFERENCES harness_found (id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    digest TEXT NOT NULL REFERENCES harness_contents (digest),
    executable INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (found, path)
);
CREATE INDEX harness_found_files_digest ON harness_found_files (digest);

CREATE TABLE harness_found_on (
    host TEXT NOT NULL,
    found INTEGER NOT NULL REFERENCES harness_found (id) ON DELETE CASCADE,
    link TEXT,
    seen_at INTEGER NOT NULL,
    PRIMARY KEY (host, found)
);
CREATE INDEX harness_found_on_found ON harness_found_on (found);

CREATE TABLE harness_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    entry INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    what TEXT NOT NULL,
    version INTEGER,
    from_version INTEGER,
    replaced INTEGER,
    was_over INTEGER NOT NULL DEFAULT 0,
    brought_back INTEGER NOT NULL DEFAULT 0,
    by_kind TEXT NOT NULL,
    by_detail TEXT NOT NULL DEFAULT '',
    by_token INTEGER
);
CREATE INDEX harness_log_entry ON harness_log (entry, id);

CREATE TABLE harness_on (
    host TEXT NOT NULL,
    entry INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    version INTEGER,
    state TEXT NOT NULL,
    why TEXT,
    refused TEXT,
    at INTEGER NOT NULL,
    PRIMARY KEY (host, entry)
);

CREATE TABLE harness_versions (
    entry INTEGER NOT NULL REFERENCES harness_entries (id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    state TEXT NOT NULL,
    base INTEGER,
    origin TEXT NOT NULL,
    origin_detail TEXT NOT NULL DEFAULT '',
    origin_token INTEGER,
    note TEXT NOT NULL DEFAULT '',
    bytes INTEGER NOT NULL,
    lines INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    decided_at INTEGER,
    decided_by_kind TEXT,
    decided_by TEXT,
    decided_by_id INTEGER,
    applies TEXT,
    found TEXT,
    merged TEXT,
    PRIMARY KEY (entry, version)
);
CREATE UNIQUE INDEX harness_versions_published
    ON harness_versions (entry) WHERE state = 'published';
CREATE INDEX harness_versions_waiting
    ON harness_versions (entry) WHERE state = 'draft';

CREATE TABLE hosts (
    name TEXT PRIMARY KEY,
    status TEXT NOT NULL
);

CREATE TABLE limit_samples (
    ts INTEGER NOT NULL,
    label TEXT NOT NULL,
    used_pct REAL NOT NULL,
    resets_at INTEGER NOT NULL
);
CREATE INDEX limit_samples_ts ON limit_samples (ts);

CREATE TABLE links (
    src INTEGER NOT NULL REFERENCES notes (id) ON DELETE CASCADE,
    dst TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'mentions',
    pos INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (src, dst, kind)
);
CREATE INDEX links_dst ON links (dst, kind);

CREATE TABLE notes (
    id INTEGER PRIMARY KEY,
    workspace TEXT NOT NULL,
    slug TEXT NOT NULL,
    kind TEXT NOT NULL,
    project TEXT,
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
    UNIQUE (workspace, slug)
);
CREATE INDEX notes_ws_kind_status ON notes (workspace, kind, status, updated_at);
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

CREATE VIRTUAL TABLE notes_fts USING fts5(
    title, summary, body,
    content='notes', content_rowid='id',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TABLE proc_samples (
    ts INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT NOT NULL,
    cpu_pct REAL NOT NULL,
    mem_bytes INTEGER NOT NULL,
    procs INTEGER NOT NULL
);
CREATE INDEX proc_samples_session_ts ON proc_samples (session, ts);
CREATE INDEX proc_samples_ts ON proc_samples (ts);

CREATE TABLE project_aliases (
    workspace TEXT NOT NULL,
    old TEXT NOT NULL,
    new TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (workspace, old)
);

CREATE TABLE project_removals (
    workspace TEXT NOT NULL,
    project TEXT NOT NULL,
    host TEXT NOT NULL,
    force INTEGER NOT NULL,
    at INTEGER NOT NULL,
    error TEXT,
    PRIMARY KEY (workspace, project, host)
);

CREATE TABLE project_renames (
    workspace TEXT NOT NULL,
    old TEXT NOT NULL,
    new TEXT NOT NULL,
    host TEXT NOT NULL,
    at INTEGER NOT NULL,
    error TEXT,
    PRIMARY KEY (workspace, old, host)
);

CREATE TABLE project_requests (
    id TEXT PRIMARY KEY,
    workspace TEXT NOT NULL,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    session TEXT NOT NULL,
    host TEXT NOT NULL,
    also TEXT NOT NULL DEFAULT '[]',
    why TEXT,
    at INTEGER NOT NULL,
    state TEXT NOT NULL,
    answered_by TEXT,
    answered_at INTEGER
);
CREATE UNIQUE INDEX project_requests_pending
    ON project_requests (workspace, name) WHERE state = 'pending';

CREATE TABLE projects (
    workspace TEXT NOT NULL,
    name TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    added_by TEXT NOT NULL,
    origin TEXT NOT NULL,
    removed_at INTEGER,
    removed_notes TEXT,
    PRIMARY KEY (workspace, name)
);

CREATE TABLE push_subscriptions (
    id INTEGER PRIMARY KEY,
    endpoint TEXT NOT NULL UNIQUE,
    p256dh TEXT NOT NULL,
    auth TEXT NOT NULL,
    user_agent TEXT,
    created_at INTEGER NOT NULL,
    last_success_at INTEGER,
    last_failure_at INTEGER,
    last_failure TEXT,
    token_id INTEGER,
    categories TEXT,
    desk INTEGER
);

CREATE TABLE replayed (
    session TEXT PRIMARY KEY,
    at INTEGER NOT NULL,
    events INTEGER NOT NULL,
    until INTEGER NOT NULL
);

CREATE TABLE samples (
    ts INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT NOT NULL,
    context_pct REAL,
    cost_usd REAL,
    five_hour REAL,
    seven_day REAL,
    model TEXT,
    lines_added INTEGER,
    lines_removed INTEGER
);
CREATE INDEX samples_ts ON samples (ts);

CREATE TABLE session_messages (
    id INTEGER PRIMARY KEY,
    workspace TEXT NOT NULL,
    from_session TEXT,
    from_host TEXT,
    from_label TEXT NOT NULL,
    to_session TEXT NOT NULL,
    to_host TEXT,
    text TEXT NOT NULL,
    sent_at INTEGER NOT NULL,
    delivered_at INTEGER,
    read_at INTEGER
);
CREATE INDEX session_messages_from ON session_messages (from_session, sent_at);
CREATE INDEX session_messages_to ON session_messages (to_session, delivered_at);

CREATE TABLE sessions (
    id TEXT PRIMARY KEY,
    host TEXT NOT NULL,
    cwd TEXT NOT NULL,
    name TEXT,
    title TEXT,
    kind TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    ended_at INTEGER,
    branch TEXT,
    launched INTEGER,
    cwd_key TEXT,
    workspace TEXT,
    place TEXT,
    parent TEXT,
    project TEXT,
    continues TEXT,
    model TEXT,
    effort TEXT,
    model_id TEXT
);

CREATE TABLE settings (
    scope TEXT NOT NULL,
    scope_id TEXT NOT NULL,
    key TEXT NOT NULL,
    value TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    updated_by INTEGER,
    PRIMARY KEY (scope, scope_id, key)
) WITHOUT ROWID;

CREATE TABLE sqlite_sequence(name,seq);

CREATE TABLE sync_conflicts (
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

CREATE TABLE sync_files (
    path TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    version INTEGER NOT NULL,
    base INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT,
    at INTEGER NOT NULL
);
CREATE INDEX sync_files_session ON sync_files (session);
CREATE INDEX sync_files_version ON sync_files (version);

CREATE TABLE sync_growth (
    day TEXT NOT NULL,
    grp TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    files INTEGER NOT NULL,
    PRIMARY KEY (day, grp)
);

CREATE TABLE sync_history (
    id INTEGER PRIMARY KEY,
    host TEXT NOT NULL,
    digest BLOB NOT NULL UNIQUE,
    line TEXT NOT NULL,
    at INTEGER NOT NULL
);

CREATE TABLE telemetry (
    ts INTEGER NOT NULL,
    host TEXT NOT NULL,
    session TEXT NOT NULL,
    name TEXT NOT NULL,
    data TEXT NOT NULL
);
CREATE INDEX telemetry_ts ON telemetry (ts);

CREATE TABLE ui_tokens (
    id INTEGER PRIMARY KEY,
    token_hash TEXT NOT NULL UNIQUE,
    label TEXT NOT NULL,
    user_agent TEXT,
    created_at INTEGER NOT NULL,
    last_seen_at INTEGER,
    expires_at INTEGER,
    revoked_at INTEGER,
    show_private INTEGER,
    reveal_until INTEGER,
    kind TEXT NOT NULL DEFAULT 'device',
    preset TEXT DEFAULT 'owner',
    permissions TEXT,
    workspaces TEXT
);

CREATE TABLE workspace_config (
    scope TEXT PRIMARY KEY,
    json TEXT NOT NULL,
    version INTEGER NOT NULL,
    at INTEGER NOT NULL
);

CREATE TABLE workspace_conflicts (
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
CREATE INDEX workspace_conflicts_open ON workspace_conflicts (unit, host)
    WHERE resolved_at IS NULL;

CREATE TABLE workspace_cost (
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

CREATE TABLE workspace_dirs (
    id INTEGER PRIMARY KEY,
    workspace_id INTEGER NOT NULL REFERENCES workspaces (id),
    host TEXT NOT NULL,
    state TEXT NOT NULL,
    path TEXT,
    real_path TEXT,
    since INTEGER NOT NULL,
    seen_at INTEGER,
    until INTEGER
);
CREATE UNIQUE INDEX workspace_dirs_now
    ON workspace_dirs (workspace_id, host) WHERE until IS NULL;

CREATE TABLE workspace_events (
    id INTEGER PRIMARY KEY,
    unit TEXT NOT NULL,
    host TEXT NOT NULL,
    kind TEXT NOT NULL,
    files INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    at INTEGER NOT NULL
);
CREATE INDEX workspace_events_at ON workspace_events (at);

CREATE TABLE workspace_refs (
    unit TEXT NOT NULL,
    host TEXT NOT NULL,
    ref TEXT NOT NULL,
    commit_id TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (unit, host, ref)
);

CREATE TABLE workspace_removed (
    unit TEXT NOT NULL,
    host TEXT NOT NULL,
    why TEXT,
    at INTEGER NOT NULL,
    PRIMARY KEY (unit, host)
);

CREATE TABLE workspace_seen (
    host TEXT NOT NULL,
    unit TEXT NOT NULL,
    kind TEXT NOT NULL,
    size INTEGER NOT NULL,
    selected INTEGER NOT NULL,
    at INTEGER NOT NULL,
    excluded TEXT,
    unsyncable TEXT,
    PRIMARY KEY (host, unit)
);

CREATE TABLE workspace_traces (
    identifier TEXT NOT NULL,
    host TEXT NOT NULL,
    path TEXT NOT NULL,
    real_path TEXT,
    since INTEGER NOT NULL,
    until INTEGER NOT NULL,
    projects TEXT NOT NULL
);

CREATE TABLE workspace_traffic (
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

CREATE TABLE workspace_transfers (
    id INTEGER PRIMARY KEY,
    host TEXT NOT NULL,
    unit TEXT NOT NULL,
    kind TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    ms INTEGER NOT NULL,
    at INTEGER NOT NULL
);

CREATE TABLE workspace_units (
    unit TEXT PRIMARY KEY,
    workspace TEXT NOT NULL,
    kind TEXT NOT NULL,
    state TEXT NOT NULL,
    size INTEGER NOT NULL DEFAULT 0,
    version INTEGER NOT NULL DEFAULT 0,
    at INTEGER NOT NULL,
    removed_by TEXT,
    removed_at INTEGER
);

CREATE TABLE workspaces (
    id INTEGER PRIMARY KEY,
    identifier TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    usual TEXT NOT NULL,
    added_at INTEGER NOT NULL,
    added_by TEXT NOT NULL,
    origin TEXT NOT NULL,
    archived_at INTEGER,
    archived_by TEXT
);

CREATE TABLE workspaces_owed (
    since INTEGER NOT NULL
);

CREATE TABLE worktree_log (
    host TEXT NOT NULL,
    path TEXT NOT NULL,
    workspace TEXT NOT NULL,
    project TEXT,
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
);
CREATE INDEX worktree_log_first ON worktree_log (first_at);
CREATE INDEX worktree_log_host_path ON worktree_log (host, path, gone_at);

CREATE TABLE worktree_log_hosts (
    host TEXT PRIMARY KEY,
    since INTEGER NOT NULL
);
