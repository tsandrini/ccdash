-- The state sync's record of this machine's Claude directory (`sync.db`).
-- A database from before the files has these tables already, hence IF NOT EXISTS.

CREATE TABLE IF NOT EXISTS files (
    path TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    version INTEGER NOT NULL,
    fp TEXT NOT NULL,
    deleted INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS remote (
    path TEXT PRIMARY KEY,
    size INTEGER NOT NULL,
    version INTEGER NOT NULL,
    base INTEGER NOT NULL,
    host TEXT NOT NULL,
    at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value);

CREATE TABLE IF NOT EXISTS lines (
    digest BLOB PRIMARY KEY,
    pending TEXT
);
CREATE INDEX IF NOT EXISTS lines_pending ON lines (digest) WHERE pending IS NOT NULL;
