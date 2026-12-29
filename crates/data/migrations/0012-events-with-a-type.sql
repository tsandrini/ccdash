-- An event is one row, with what is searched and counted in columns and the rest as JSON; what was said is in a
-- table of its own, which `store.text_days` empties. Before, every event stood in two tables that triggers kept
-- in step, all of it as JSON. A row's fields are those of `core::event::Event`.

-- sessions and machines that only an event names

INSERT INTO sessions (uuid, created_at, updated_at)
    SELECT n.uuid, now, now
        FROM (SELECT DISTINCT session AS uuid FROM event_facts) n
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE n.uuid NOT IN (SELECT uuid FROM sessions)
        ORDER BY n.uuid;
INSERT INTO machines (name, created_at, updated_at, removed_at)
    SELECT n.name, n.since, now, now
        FROM (SELECT host AS name, min(ts) AS since FROM event_facts WHERE host <> '' GROUP BY host) n
        CROSS JOIN (SELECT CAST(unixepoch('subsec') * 1000 AS INTEGER) AS now)
        WHERE n.name NOT IN (SELECT name FROM machines)
        ORDER BY n.name;

-- `kind` has no CHECK: a new kind of event would mean making the largest table anew

CREATE TABLE events_new (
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

-- what was said, under the id of its event: a row for each but the changes of state, also for one without words,
-- so that a chat begins where the texts do

CREATE TABLE event_texts (
    id INTEGER PRIMARY KEY REFERENCES events (id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    text TEXT,
    description TEXT,
    command TEXT,
    output TEXT
) STRICT;

-- NOTE: an event whose texts are gone is only in `event_facts`; a row's number can have been given twice

INSERT INTO events_new (id, at, session_id, machine_id, kind, agent, tool, ok, ms, state, summary, data)
    SELECT f.rowid, f.ts, s.id, m.id, f.kind, f.data ->> 'agent',
            CASE WHEN f.kind IN ('tool', 'agent_tool') THEN f.data ->> 'name' ELSE f.data ->> 'tool' END,
            f.data ->> 'ok', f.data ->> 'ms', CASE f.kind WHEN 'activity' THEN f.data ->> 'to' END,
            CASE WHEN f.kind <> 'compact' THEN f.data ->> 'summary' END,
            CASE f.kind
                WHEN 'activity' THEN json_object('from', f.data ->> 'from')
                WHEN 'tool' THEN json_patch('{}', json_object('pictures', f.data -> 'pictures'))
                WHEN 'agent_tool' THEN json_patch('{}', json_object('pictures', f.data -> 'pictures'))
                WHEN 'end' THEN json_object('reason', coalesce(e.data ->> 'reason', ''))
                WHEN 'error' THEN json_object('error', coalesce(e.data ->> 'error', ''))
                WHEN 'interrupted' THEN CASE f.data ->> 'via' WHEN 'ccdash' THEN '{"panel":true}' ELSE '{}' END
                WHEN 'notification' THEN json_object('about', coalesce(f.data ->> 'type', ''))
                ELSE json_patch('{}', json_remove(f.data, '$.agent', '$.tool', '$.ok', '$.ms', '$.summary'))
            END
        FROM event_facts f
        JOIN sessions s ON s.uuid = f.session
        LEFT JOIN machines m ON m.name = f.host
        LEFT JOIN events e ON e.rowid = f.event AND e.session = f.session AND e.ts = f.ts AND e.kind = f.kind
                AND json_valid(e.data)
        ORDER BY f.rowid;
INSERT INTO event_texts (id, at, text, description, command, output)
    SELECT f.rowid, f.ts,
            CASE f.kind
                WHEN 'compact' THEN e.data ->> 'summary'
                WHEN 'notification' THEN e.data ->> 'message'
                WHEN 'denied' THEN e.data ->> 'reason'
                ELSE e.data ->> 'text'
            END,
            e.data ->> 'description', e.data ->> 'command', e.data ->> 'output'
        FROM event_facts f
        JOIN events e ON e.rowid = f.event AND e.session = f.session AND e.ts = f.ts AND e.kind = f.kind
        WHERE f.kind <> 'activity' AND json_valid(e.data)
        ORDER BY f.rowid;
DROP TABLE event_facts;
DROP TABLE events;
ALTER TABLE events_new RENAME TO events;
CREATE INDEX events_agent ON events (session_id, agent, at) WHERE agent IS NOT NULL;
CREATE INDEX events_at ON events (at);
CREATE INDEX events_prompts ON events (at) WHERE kind = 'prompt';
CREATE INDEX events_session ON events (session_id, at);
CREATE INDEX event_texts_at ON event_texts (at);
