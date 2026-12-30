-- The tables of the two syncs: a machine by its row and not by its name, and
-- when a row was made and changed. A file and a unit (a directory that
-- travels) are told by their path, which is the same on every machine and
-- never changes.

-- the machines only these tables name are held (docs/database.md §5)
INSERT INTO machines (name, created_at, updated_at, removed_at)
    SELECT n.name, min(n.since), now, now
        FROM (
            SELECT host AS name, min(at) AS since FROM sync_files GROUP BY host
            UNION ALL SELECT host, min(at) FROM sync_history GROUP BY host
            UNION ALL SELECT host, min(at) FROM sync_conflicts GROUP BY host
            UNION ALL SELECT host, min(at) FROM workspace_refs GROUP BY host
            UNION ALL SELECT host, min(at) FROM workspace_removed GROUP BY host
            UNION ALL SELECT host, min(at) FROM workspace_seen GROUP BY host
            UNION ALL SELECT host, min(at) FROM workspace_conflicts GROUP BY host
            UNION ALL SELECT other_host, min(at) FROM workspace_conflicts GROUP BY other_host
            UNION ALL SELECT host, min(at) FROM workspace_events GROUP BY host
            UNION ALL SELECT host, min(at) FROM workspace_transfers GROUP BY host
            UNION ALL SELECT host, min(hour) FROM workspace_traffic GROUP BY host
            UNION ALL SELECT host, min(hour) FROM workspace_cost GROUP BY host
            UNION ALL SELECT removed_by, min(at) FROM workspace_units WHERE state = 'removed' GROUP BY removed_by
        ) n
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE n.name <> '' AND n.name NOT IN (SELECT name FROM machines)
        GROUP BY n.name ORDER BY n.name;

-- Claude Code's files

CREATE TABLE sync_files_new (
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
INSERT INTO sync_files_new (path, size, version, base, machine_id, session_uuid, created_at, updated_at)
    SELECT f.path, f.size, f.version, f.base, m.id, f.session, f.at, f.at
        FROM sync_files f JOIN machines m ON m.name = f.host ORDER BY f.version;
DROP TABLE sync_files;
ALTER TABLE sync_files_new RENAME TO sync_files;
CREATE INDEX sync_files_session ON sync_files (session_uuid);
CREATE UNIQUE INDEX sync_files_version ON sync_files (version);

-- the last version given to a file: one is never given twice, also when the
-- file that had it is deleted (the machines ask for what came after)
CREATE TABLE sync_counter (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    version INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO sync_counter (id, version, created_at, updated_at)
    SELECT 1, max(version), min(created_at), max(updated_at) FROM sync_files HAVING count(*) > 0;

CREATE TABLE sync_growth_new (
    id INTEGER PRIMARY KEY,
    day TEXT NOT NULL,
    directory TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    files INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (day, directory)
) STRICT;
INSERT INTO sync_growth_new (day, directory, bytes, files, created_at, updated_at)
    SELECT day, grp, bytes, files, d.start, d.start
        FROM sync_growth
        JOIN (SELECT DISTINCT day AS of, coalesce(unixepoch(day, 'utc'), 0) * 1000 AS start FROM sync_growth) d
            ON d.of = day
        ORDER BY day, grp;
DROP TABLE sync_growth;
ALTER TABLE sync_growth_new RENAME TO sync_growth;

-- AUTOINCREMENT: the machines ask for what came after the last id they have
CREATE TABLE sync_history_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    digest BLOB NOT NULL UNIQUE,
    line TEXT NOT NULL,
    at INTEGER NOT NULL
) STRICT;
INSERT INTO sync_history_new (id, machine_id, digest, line, at)
    SELECT h.id, m.id, h.digest, h.line, h.at FROM sync_history h JOIN machines m ON m.name = h.host ORDER BY h.id;
DROP TABLE sync_history;
ALTER TABLE sync_history_new RENAME TO sync_history;

CREATE TABLE sync_conflicts_new (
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
INSERT INTO sync_conflicts_new (id, path, machine_id, size, copy, details, former_hub, pending, error,
        resolved_at, resolution, dismissed_at, created_at, updated_at)
    SELECT c.id, c.path, m.id, c.size, c.copy, CASE WHEN json_valid(c.details) THEN c.details END,
            coalesce(c.former_hub, 0) <> 0, CASE WHEN c.pending IN ('hub', 'copy') THEN c.pending END, c.error,
            c.resolved_at, c.resolution, c.dismissed_at, c.at,
            max(c.at, coalesce(c.resolved_at, 0), coalesce(c.dismissed_at, 0))
        FROM sync_conflicts c JOIN machines m ON m.name = c.host ORDER BY c.id;
DROP TABLE sync_conflicts;
ALTER TABLE sync_conflicts_new RENAME TO sync_conflicts;

-- the workspaces' units

CREATE TABLE workspace_config_new (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    config TEXT NOT NULL CHECK (json_valid(config)),
    version INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
) STRICT;
INSERT INTO workspace_config_new (id, config, version, created_at, updated_at)
    SELECT 1, json, version, at, at FROM workspace_config WHERE scope = 'root';
DROP TABLE workspace_config;
ALTER TABLE workspace_config_new RENAME TO workspace_config;

INSERT INTO actors (kind, machine_id, created_at, updated_at)
    SELECT 'machine', m.id, min(u.at), min(u.at)
        FROM workspace_units u JOIN machines m ON m.name = u.removed_by
        WHERE u.state = 'removed' AND m.id NOT IN (SELECT machine_id FROM actors WHERE machine_id IS NOT NULL)
        GROUP BY m.id;

CREATE TABLE workspace_units_new (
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
INSERT INTO workspace_units_new (path, kind, state, size, version, created_at, updated_at, removed_at, removed_by_id)
    SELECT u.unit, u.kind, u.state, u.size, u.version, min(u.at, coalesce(e.since, u.at)), u.at,
            CASE WHEN u.state = 'removed' THEN coalesce(u.removed_at, u.at) END,
            CASE WHEN u.state = 'removed' THEN a.id END
        FROM workspace_units u
        LEFT JOIN (SELECT unit, min(at) AS since FROM workspace_events GROUP BY unit) e ON e.unit = u.unit
        LEFT JOIN machines m ON m.name = u.removed_by
        LEFT JOIN actors a ON a.machine_id = m.id
        ORDER BY u.unit;

-- the machines that still have a copy of a worktree removed elsewhere
CREATE TABLE workspace_holders (
    id INTEGER PRIMARY KEY,
    unit_id INTEGER NOT NULL REFERENCES workspace_units (id) ON DELETE CASCADE,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    why TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (unit_id, machine_id)
) STRICT;
INSERT INTO workspace_holders (unit_id, machine_id, why, created_at, updated_at)
    SELECT u.id, m.id, r.why, r.at, r.at
        FROM workspace_removed r JOIN workspace_units_new u ON u.path = r.unit AND u.state = 'removed'
        JOIN machines m ON m.name = r.host ORDER BY u.id, m.id;
DROP TABLE workspace_removed;
DROP TABLE workspace_units;
ALTER TABLE workspace_units_new RENAME TO workspace_units;

-- each machine's last snapshot of a unit, as the unit's repository has it
CREATE TABLE workspace_refs_new (
    id INTEGER PRIMARY KEY,
    unit TEXT NOT NULL,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    commit_sha TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (unit, machine_id)
) STRICT;
INSERT INTO workspace_refs_new (unit, machine_id, commit_sha, created_at, updated_at)
    SELECT r.unit, m.id, r.commit_id, r.at, r.at
        FROM workspace_refs r JOIN machines m ON m.name = r.host WHERE r.ref = 'sync' ORDER BY r.unit, m.id;
DROP TABLE workspace_refs;
ALTER TABLE workspace_refs_new RENAME TO workspace_refs;

-- the directories a machine last reported, whether they travel or not
CREATE TABLE workspace_seen_new (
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
INSERT INTO workspace_seen_new (machine_id, unit, kind, size, excluded, unsyncable, at)
    SELECT m.id, s.unit, s.kind, s.size, CASE WHEN json_valid(s.excluded) THEN s.excluded END, s.unsyncable, s.at
        FROM workspace_seen s JOIN machines m ON m.name = s.host ORDER BY m.id, s.unit;
DROP TABLE workspace_seen;
ALTER TABLE workspace_seen_new RENAME TO workspace_seen;
CREATE INDEX workspace_seen_unit ON workspace_seen (unit);

CREATE TABLE workspace_conflicts_new (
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
INSERT INTO workspace_conflicts_new (id, unit, machine_id, path, kind, ours, theirs, other_machine_id, pending,
        error, resolved_at, resolution, created_at, updated_at)
    SELECT c.id, c.unit, m.id, c.path, c.kind, c.ours, c.theirs, o.id,
            CASE WHEN c.pending IN ('mine', 'theirs') THEN c.pending END, c.error, c.resolved_at, c.how, c.at,
            max(c.at, coalesce(c.resolved_at, 0))
        FROM workspace_conflicts c JOIN machines m ON m.name = c.host
        LEFT JOIN machines o ON o.name = c.other_host ORDER BY c.id;
DROP TABLE workspace_conflicts;
ALTER TABLE workspace_conflicts_new RENAME TO workspace_conflicts;
CREATE INDEX workspace_conflicts_open ON workspace_conflicts (unit, machine_id) WHERE resolved_at IS NULL;

CREATE TABLE workspace_pushes (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    unit TEXT NOT NULL,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('snapshot', 'merge')),
    bytes INTEGER NOT NULL
) STRICT;
INSERT INTO workspace_pushes (id, at, unit, machine_id, kind, bytes)
    SELECT e.id, e.at, e.unit, m.id, e.kind, e.bytes
        FROM workspace_events e JOIN machines m ON m.name = e.host ORDER BY e.id;
DROP TABLE workspace_events;
CREATE INDEX workspace_pushes_at ON workspace_pushes (at);

CREATE TABLE workspace_transfers_new (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    unit TEXT NOT NULL,
    machine_id INTEGER NOT NULL REFERENCES machines (id) ON DELETE RESTRICT,
    kind TEXT NOT NULL CHECK (kind IN ('push', 'fetch')),
    bytes INTEGER NOT NULL,
    ms INTEGER NOT NULL
) STRICT;
INSERT INTO workspace_transfers_new (id, at, unit, machine_id, kind, bytes, ms)
    SELECT t.id, t.at, t.unit, m.id, t.kind, t.bytes, t.ms
        FROM workspace_transfers t JOIN machines m ON m.name = t.host ORDER BY t.id;
DROP TABLE workspace_transfers;
ALTER TABLE workspace_transfers_new RENAME TO workspace_transfers;

CREATE TABLE workspace_traffic_new (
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
INSERT INTO workspace_traffic_new (machine_id, hour, kind, requests, bytes_in, bytes_out, ms, failures,
        created_at, updated_at)
    SELECT m.id, t.hour, t.kind, t.requests, t.bytes_in, t.bytes_out, t.ms, t.failures, t.hour, t.hour
        FROM workspace_traffic t JOIN machines m ON m.name = t.host ORDER BY t.hour, m.id, t.kind;
DROP TABLE workspace_traffic;
ALTER TABLE workspace_traffic_new RENAME TO workspace_traffic;

CREATE TABLE workspace_cost_new (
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
INSERT INTO workspace_cost_new (machine_id, hour, cpu_ms, git_cpu_ms, git_calls, git_wall_ms, io_read, io_write,
        passes, snapshots, pushes, fetches, push_ms, fetch_ms, failures, rss_kb, watches, created_at, updated_at)
    SELECT m.id, c.hour, c.cpu_ms, c.git_cpu_ms, c.git_calls, c.git_wall_ms, c.io_read, c.io_write,
            c.passes, c.snapshots, c.pushes, c.fetches, c.push_ms, c.fetch_ms, c.failures, c.rss_kb, c.watches,
            c.hour, c.hour
        FROM workspace_cost c JOIN machines m ON m.name = c.host ORDER BY c.hour, m.id;
DROP TABLE workspace_cost;
ALTER TABLE workspace_cost_new RENAME TO workspace_cost;
