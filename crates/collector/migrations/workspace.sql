-- The schema as every migration leaves it. Written by `just schema`, never by hand:
-- a change is a new file in `migrations/` (docs/database.md).

CREATE TABLE adopt (
    unit TEXT PRIMARY KEY,
    prefer TEXT
);

CREATE TABLE conflicts (
    unit TEXT NOT NULL,
    path TEXT NOT NULL,
    kind TEXT NOT NULL,
    ours TEXT NOT NULL,
    theirs TEXT NOT NULL,
    other_host TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (unit, path)
);

CREATE TABLE held (
    unit TEXT PRIMARY KEY,
    commit_id TEXT NOT NULL,
    added INTEGER NOT NULL,
    deleted INTEGER NOT NULL,
    tracked INTEGER NOT NULL,
    at INTEGER NOT NULL
);

CREATE TABLE lagging (
    unit TEXT NOT NULL,
    path TEXT NOT NULL,
    PRIMARY KEY (unit, path)
);

CREATE TABLE merged (
    unit TEXT NOT NULL,
    host TEXT NOT NULL,
    commit_id TEXT NOT NULL,
    PRIMARY KEY (unit, host)
);

CREATE TABLE units (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    adopted INTEGER NOT NULL DEFAULT 0,
    tracked INTEGER NOT NULL DEFAULT 0,
    pushed TEXT
);
