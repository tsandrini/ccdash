-- The workspace sync's record of this machine's units (`workspace.db`).
-- A database from before the files has these tables already, hence IF NOT EXISTS.

CREATE TABLE IF NOT EXISTS units (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    adopted INTEGER NOT NULL DEFAULT 0,
    tracked INTEGER NOT NULL DEFAULT 0,
    pushed TEXT
);

CREATE TABLE IF NOT EXISTS merged (
    unit TEXT NOT NULL,
    host TEXT NOT NULL,
    commit_id TEXT NOT NULL,
    PRIMARY KEY (unit, host)
);

CREATE TABLE IF NOT EXISTS conflicts (
    unit TEXT NOT NULL,
    path TEXT NOT NULL,
    kind TEXT NOT NULL,
    ours TEXT NOT NULL,
    theirs TEXT NOT NULL,
    other_host TEXT NOT NULL,
    at INTEGER NOT NULL,
    PRIMARY KEY (unit, path)
);

CREATE TABLE IF NOT EXISTS held (
    unit TEXT PRIMARY KEY,
    commit_id TEXT NOT NULL,
    added INTEGER NOT NULL,
    deleted INTEGER NOT NULL,
    tracked INTEGER NOT NULL,
    at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS lagging (
    unit TEXT NOT NULL,
    path TEXT NOT NULL,
    PRIMARY KEY (unit, path)
);

CREATE TABLE IF NOT EXISTS adopt (
    unit TEXT PRIMARY KEY,
    prefer TEXT
);
