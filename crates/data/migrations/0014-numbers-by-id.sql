-- What is measured of a session is a row with the session and the machine by id. What `telemetry` had as JSON is two
-- tables with columns, and how much of a limit is used is in a table of its own, whoever told of it. Before, the
-- account's limits stood in every session's sample, those of sessions that only repeated old ones too.

-- nothing could read these

DELETE FROM telemetry WHERE NOT json_valid(data);

-- ccdash asks Claude Code for its limits every ten minutes, and that process told of itself as of any session

CREATE INDEX telemetry_session ON telemetry (session);
DELETE FROM telemetry
    WHERE name = 'active_time' AND data ->> 'type' = 'cli' AND session NOT IN (SELECT uuid FROM sessions)
        AND NOT EXISTS (SELECT 1 FROM telemetry o WHERE o.session = telemetry.session AND o.rowid <> telemetry.rowid);

-- sessions and machines that only a number names

INSERT INTO sessions (uuid, created_at, updated_at)
    SELECT n.uuid, now, now
        FROM (
            SELECT session AS uuid FROM samples
            UNION SELECT session FROM proc_samples
            UNION SELECT session FROM telemetry
        ) n
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE n.uuid NOT IN (SELECT uuid FROM sessions)
        ORDER BY n.uuid;
INSERT INTO machines (name, created_at, updated_at, removed_at)
    SELECT n.name, min(n.since), now, now
        FROM (
            SELECT host AS name, min(ts) AS since FROM samples GROUP BY host
            UNION ALL SELECT host, min(ts) FROM proc_samples GROUP BY host
            UNION ALL SELECT host, min(ts) FROM telemetry GROUP BY host
        ) n
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE n.name <> '' AND n.name NOT IN (SELECT name FROM machines)
        GROUP BY n.name ORDER BY n.name;

-- a session's status line repeats the limits of its last request for as long as the session is there: a sample tells
-- of them only when its session asked the server something since the one before (it cost more, or they changed)

CREATE TABLE limit_readings (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    key TEXT NOT NULL,
    used_pct REAL NOT NULL,
    resets_at INTEGER
) STRICT;
INSERT INTO limit_readings (at, machine_id, key, used_pct, resets_at)
    WITH fresh AS (
        SELECT ts, host, five_hour, seven_day FROM (
            SELECT ts, host, five_hour, seven_day,
                    lag(ts) OVER w IS NOT NULL AND (cost_usd > lag(cost_usd) OVER w
                        OR five_hour IS NOT lag(five_hour) OVER w
                        OR seven_day IS NOT lag(seven_day) OVER w) AS fresh
                FROM samples WHERE five_hour IS NOT NULL OR seven_day IS NOT NULL
                WINDOW w AS (PARTITION BY session ORDER BY ts)
        ) WHERE fresh
    )
    SELECT r.at, m.id, r.key, r.used_pct, r.resets_at
        FROM (
            SELECT ts AS at, NULL AS host, label AS key, used_pct, nullif(resets_at, 0) * 1000 AS resets_at
                FROM limit_samples
            UNION ALL SELECT ts, host, 'five_hour', five_hour, NULL FROM fresh WHERE five_hour IS NOT NULL
            UNION ALL SELECT ts, host, 'seven_day', seven_day, NULL FROM fresh WHERE seven_day IS NOT NULL
        ) r
        LEFT JOIN machines m ON m.name = r.host
        ORDER BY r.at, r.key;
DROP TABLE limit_samples;
CREATE INDEX limit_readings_at ON limit_readings (at);

CREATE TABLE samples_new (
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
INSERT INTO samples_new (at, session_id, machine_id, model, context_pct, cost_usd, lines_added, lines_removed)
    SELECT t.ts, s.id, m.id, t.model, t.context_pct, t.cost_usd, t.lines_added, t.lines_removed
        FROM samples t JOIN sessions s ON s.uuid = t.session LEFT JOIN machines m ON m.name = t.host
        ORDER BY t.ts, t.rowid;
DROP TABLE samples;
ALTER TABLE samples_new RENAME TO samples;
CREATE INDEX samples_at ON samples (at);
CREATE INDEX samples_session ON samples (session_id, at);

CREATE TABLE proc_samples_new (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
    machine_id INTEGER REFERENCES machines (id) ON DELETE RESTRICT,
    cpu_pct REAL NOT NULL,
    mem_bytes INTEGER NOT NULL,
    procs INTEGER NOT NULL
) STRICT;
INSERT INTO proc_samples_new (at, session_id, machine_id, cpu_pct, mem_bytes, procs)
    SELECT t.ts, s.id, m.id, t.cpu_pct, t.mem_bytes, t.procs
        FROM proc_samples t JOIN sessions s ON s.uuid = t.session LEFT JOIN machines m ON m.name = t.host
        ORDER BY t.ts, t.rowid;
DROP TABLE proc_samples;
ALTER TABLE proc_samples_new RENAME TO proc_samples;
CREATE INDEX proc_samples_at ON proc_samples (at);
CREATE INDEX proc_samples_session ON proc_samples (session_id, at);

-- `kind` of `metrics` has no CHECK, as that of `events`: the next kind would mean making the table anew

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
INSERT INTO api_requests (at, session_id, machine_id, model, source, ok, status, ms, ttft_ms, input_tokens,
        output_tokens, cache_read_tokens, cache_write_tokens, cost_usd)
    SELECT t.ts, s.id, m.id, t.data ->> 'model', t.data ->> 'source', t.name = 'api_request', t.data ->> 'status',
            CAST(t.data ->> 'ms' AS INTEGER), CAST(t.data ->> 'ttft' AS INTEGER),
            max(CAST(coalesce(t.data ->> 'input', 0) AS INTEGER), 0),
            max(CAST(coalesce(t.data ->> 'output', 0) AS INTEGER), 0),
            max(CAST(coalesce(t.data ->> 'cache_read', 0) AS INTEGER), 0),
            max(CAST(coalesce(t.data ->> 'cache_write', 0) AS INTEGER), 0),
            t.data ->> 'cost'
        FROM telemetry t JOIN sessions s ON s.uuid = t.session LEFT JOIN machines m ON m.name = t.host
        WHERE t.name IN ('api_request', 'api_error')
        ORDER BY t.ts, t.rowid;
CREATE INDEX api_requests_at ON api_requests (at);
CREATE INDEX api_requests_session ON api_requests (session_id, at);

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
INSERT INTO metrics (at, session_id, machine_id, kind, value, tool, decision, source, language)
    SELECT t.ts, s.id, m.id, t.name, CAST(coalesce(t.data ->> 'secs', t.data ->> 'n', 1) AS REAL),
            t.data ->> 'tool', t.data ->> 'decision', coalesce(t.data ->> 'source', t.data ->> 'type'),
            t.data ->> 'language'
        FROM telemetry t JOIN sessions s ON s.uuid = t.session LEFT JOIN machines m ON m.name = t.host
        WHERE t.name NOT IN ('api_request', 'api_error')
        ORDER BY t.ts, t.rowid;
DROP TABLE telemetry;
CREATE INDEX metrics_at ON metrics (at);
CREATE INDEX metrics_session ON metrics (session_id, at);
