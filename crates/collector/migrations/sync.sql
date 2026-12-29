-- The schema as every migration leaves it. Written by `just schema`, never by hand:
-- a change is a new file in `migrations/` (docs/database.md).

CREATE TABLE files (
    path TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    version INTEGER NOT NULL,
    fp TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE lines (
    digest BLOB PRIMARY KEY,
    pending TEXT
);
CREATE INDEX lines_pending ON lines (digest) WHERE pending IS NOT NULL;

CREATE TABLE meta (key TEXT PRIMARY KEY, value);

CREATE TABLE remote (
    path TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    version INTEGER NOT NULL,
    base INTEGER NOT NULL,
    host TEXT NOT NULL,
    at INTEGER NOT NULL
);
