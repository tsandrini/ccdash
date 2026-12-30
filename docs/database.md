# The database

1. [Three databases](#1-three-databases)
2. [Looking at one](#2-looking-at-one)
3. [Changing a table](#3-changing-a-table)
4. [What a table looks like](#4-what-a-table-looks-like)
5. [Workspaces, projects, machines and sessions](#5-workspaces-projects-machines-and-sessions)
6. [Records](#6-records)
7. [Events](#7-events)
8. [Numbers](#8-numbers)
9. [Notes](#9-notes)
10. [Who did it](#10-who-did-it)
11. [The two syncs](#11-the-two-syncs)
12. [What the tests hold to](#12-what-the-tests-hold-to)
13. [An update, and going back](#13-an-update-and-going-back)

What is stored where, and for how long: [data](data.md). This page is for
changing it.

## 1. Three databases

All are SQLite, and each has its schema as numbered files of SQL, built
into the binary:

| Database       | On           | Files                                    | The schema they add up to                   |
| -------------- | ------------ | ---------------------------------------- | ------------------------------------------- |
| `ccdash.db`    | the hub      | `crates/data/migrations/`                | `crates/data/schema.sql`                    |
| `sync.db`      | each machine | `crates/collector/migrations/sync/`      | `crates/collector/migrations/sync.sql`      |
| `workspace.db` | each machine | `crates/collector/migrations/workspace/` | `crates/collector/migrations/workspace.sql` |

A database keeps the number of the last file it ran (`PRAGMA
user_version`). When the hub or a collector opens it, the newer files
run, in order, each in a transaction of its own. The first file is the
**baseline**, the whole schema as it was when the files began; the hub's
has the number 8 because its databases were at 8 then. An older one is
first brought to 8 by the code from before (`store/legacy.rs`). A new
database of the hub, and that of a private chat in memory, is made at once
from `schema.sql`, which a test holds to what the files make.

The fourth, `catalog.db`, has no migrations: it is made from the synced
transcripts, and a new version of it is built anew.

## 2. Looking at one

`crates/data/schema.sql` is the whole schema as text. With data in it, any
viewer for SQLite does, on a copy:

```sh
just build
target/debug/ccdash migrate backup.db target/look.db       # a copy at this checkout's schema
nix run nixpkgs#sqlite-web -- --read-only target/look.db   # opens in the browser, until Ctrl-C
```

`migrate` only reads the first file, a hub's database or a backup of one.
With a new migration in the checkout, the copy shows the data as it will be.

## 3. Changing a table

1. Write the next file, `crates/data/migrations/0018-what-it-does.sql`.
2. Name it in `MIGRATIONS` (`crates/data/src/store/schema.rs`).
3. Run `just schema` and read the difference of `schema.sql`.
4. Change the table's record ([6](#6-records)) and the statements.
5. Run `just test`, then look at it on real data ([2](#2-looking-at-one)).

A new table gets a record, and the record a line in `RECORDS`
(`crates/data/src/store/schema/tests.rs`).

What to know about the files:

- It is plain SQL, without `BEGIN`, `COMMIT` or `PRAGMA user_version`.
- `just schema` writes `schema.sql` and the new file's digest: the
  difference of the one is what the change does, the other is what the
  file is held to from then on. To go on working on a file that has not
  landed, take its line out of `landed.txt` and run it again.
- **A file that has landed never changes.** Databases have run it; a
  mistake is corrected by the next file. A test compares the digests in
  `landed.txt`.
- The number is the next free one. Two branches that took the same one:
  the second to land renames its file.
- `ALTER TABLE` can add, rename and drop a column. Anything else means a
  new table, `INSERT INTO new (…) SELECT … FROM old`, `DROP`, `ALTER TABLE
… RENAME`. Foreign keys are off while a file runs, so this deletes
  nothing elsewhere; they are checked at its end.
- SQLite reads every view when a table is renamed. A file that replaces a
  table a view reads drops the view first and makes it again at the end.
- What SQL cannot do (reading a transcript, a rule that lives in Rust) is
  no migration: it is filled in after them, in `catch_up` of `store.rs`,
  which runs at every start and so has to find for itself what is left to
  do.

## 4. What a table looks like

Every table is one of two:

- **A thing that is made and edited** has `id INTEGER PRIMARY KEY`,
  `created_at`, `updated_at`, `metadata TEXT NOT NULL DEFAULT '{}'`, and
  `archived_at` or `removed_at` where it can be put away. What people call
  it by (a slug, a name) is `UNIQUE` and is no key.
- **A thing that happened** (an event, a sample) has `id` and `at`, and is
  never changed.
- What it belongs to is the other table's `id`, with a foreign key that
  says what a deletion does (`CASCADE`: it goes too, `SET NULL`: it stays).
  A name is never copied into another table, and the column is called
  after what it refers to: `machine_id`, `created_by_id`.
- What comes from outside and names no row is called what it is:
  `session_uuid`, `commit_sha`.
- `STRICT`; a `CHECK` on every state and kind; times are milliseconds
  since 1970 in an `INTEGER`.

A test holds every table to `STRICT`, to `id`, to the times and to the
names of its references. `metadata` is for what one makes: a link between
two rows, a counter and what a machine reports have none.

## 5. Workspaces, projects, machines and sessions

Most of what the hub keeps belongs to a workspace (`workspace_id`), and
much of it to a project (`project_id`). Names are for people and for the
wire: they are looked up on the way in and joined on the way out.

```sql
SELECT slug, project FROM notes_named WHERE workspace = 'acme';     -- with the names, to read
SELECT count(*) FROM notes WHERE project_id = ?1;                   -- by id, in what runs often
```

`notes_named` and `sessions_named` are the two tables with the columns
`workspace` and `project` added. Going through them costs a lookup per
row: where many rows are filtered, filter by id.

- **Whoever writes under a name holds it.** `workspaces::reserve` and
  `projects::reserve` give the id of a name and make a row where there is
  none. Such a row is no workspace (`removed_at` is set) and no project
  (`state` is `reserved`), and is listed nowhere. It is there for a note
  from a machine that was offline, or for the private mark of a project
  that is only being made. When there is one of that name later, the row
  becomes it, with all that was kept.
- **A session counts in one place.** `project_id` is its project.
  `directory` is the directory of the workspace it ran in when that is no
  project; once it becomes one, its sessions are the project's. `placed_by`
  says what decided: `directory`, where it started, or `pinned`, a project
  it was given at its start, by a claim or in the panel. Pinned wins.
- **A rename changes one column.** The old name stays in `project_aliases`,
  so what still comes in under it finds the project.
- **What a deletion takes** is what the foreign keys say. A deleted
  workspace leaves a row only while it had private projects: their names,
  their mark and where it was, so that old transcripts stay private.
- **Machines work the same way.** What is on a machine has a `machine_id`,
  and `machines::reserve` holds a name for what comes in before the
  machine's first report. A machine that is forgotten keeps its row
  (`removed_at` is set) for what happened there, and is the same one when
  it reports again.
- **A session has two ids.** `sessions.id` is the row's, for what refers to
  it; `uuid` is the one Claude Code gave it, for the wire and the
  addresses. Mixing them up is no error to SQLite: `WHERE id = ?1` with a
  uuid finds nothing. `sessions::reserve` holds a uuid for what comes in
  before the session does, such as a claim made while the hub was away. A
  row that is only held has no `started_at`, so read `sessions_named`,
  which leaves it out, or ask for `started_at IS NOT NULL`. It goes once
  nothing refers to it, and so does a session past its age.

## 6. Records

A record is a table's row as a Rust type, next to the SQL that reads it:

```rust
text_enum! {
    /// How a request stands.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum RequestState {
        Pending = "pending",
        Approved = "approved",
    }
}

record! {
    #[derive(Debug, Clone)]
    pub struct MessageRecord in "session_messages" [id] {
        pub id: Id<MessageRecord>,
        pub to_session_id: Id<SessionRecord>,
        pub read_at: Option<i64>,
        pub created_at: i64,
    }
}

let waiting = select::<MessageRecord>(conn, "WHERE to_session_id = ?1 ORDER BY created_at", [session])?;
let id = insert(conn, &message)?;       // the new row's id
save(conn, &draft)?;                    // over the row with the same key
```

- `select`, `first`, `insert`, `save`, and `columns::<T>("alias")` for a
  join, are all there is (`crates/core/src/db/record.rs`). Everything
  else is SQL, written out: there is no query builder, on purpose.
- `Id<WorkspaceRecord>` is no `Id<ProjectRecord>`: mixing them up does not
  compile. `Json<T>` is a column that holds a list or an object. A word a
  `text_enum!` does not know is an error on reading, so its words are the
  column's `CHECK`: a new one needs a migration.
- A record never goes over the wire. What the panel and the collectors
  get are the types of `model.rs`, made from it with `From`: so a table
  can change without the protocol.

## 7. Events

What happens in a session is an `Event` (`crates/core/src/event.rs`): a
variant for every kind, with its fields. In the database it is two rows
under one id:

- `events`: when, whose, on which machine and of what `kind`; in columns
  what is searched and counted (`agent`, `tool`, `ok`, `ms`, `state`,
  `summary`), and as JSON in `data` whatever else the kind has.
- `event_texts`: what was said (`text`, `description`, `command`,
  `output`). These rows are nearly all of the size, and go after
  `store.text_days` while the event stays.

The name of a field decides where it is kept: one that is named as such a
column goes there, every other into `data`. So **a new kind of event is a
variant, its word in `EventKind` and a line in `Event::kind`, with no
migration**, and what was said in it is named `text`. The word has no
`CHECK` for the same reason. An example in `event/examples.rs` is what the
tests store and read it by.

`crates/data/src/events.rs` has the ways in and out:

```rust
events::put(conn, session, machine, at, &Event::Reply { text })?;
let calls = events::without_texts(conn, "WHERE e.session_id = ?1 AND e.kind = 'tool'", [session])?;
let chat = events::with_texts(conn, "WHERE e.session_id = ?1 ORDER BY e.at, e.id", [session])?;
```

- `without_texts` is for what sums up and lists (History, Analytics); the
  texts in its events are empty. `with_texts` is for a chat, and has only
  the events that still have theirs. A change of state (`activity`) never
  has any, and no chat shows it.
- A kind this ccdash does not know was written by a newer one, and is
  passed over.

## 8. Numbers

What is measured has a table for each thing measured. A row says when
(`at`), of which session and on which machine, and is never changed:

| Table            | A row for                                                                       | From                    |
| ---------------- | ------------------------------------------------------------------------------- | ----------------------- |
| `samples`        | a minute of a session: context, and cost and lines so far                       | its status line         |
| `proc_samples`   | a minute of a session: CPU, memory, processes                                   | the collector           |
| `api_requests`   | a request to the API: model, what asked, tokens, cost, how long; or its failure | Claude Code's telemetry |
| `metrics`        | what Claude Code counts: decisions, commits, active time, by `kind`             | Claude Code's telemetry |
| `limit_readings` | how much of a limit of the account was used; no session's                       | status lines, `/usage`  |

```sql
SELECT date(r.at / 1000, 'unixepoch') AS day, r.model, sum(r.output_tokens), sum(r.cost_usd)
    FROM api_requests r GROUP BY day, r.model;
SELECT datetime(at / 1000, 'unixepoch'), used_pct FROM limit_readings WHERE key = 'seven_day';
```

- **Cost comes twice.** `samples.cost_usd` is a running total, there with or
  without telemetry: a period is the rise in it. `api_requests.cost_usd` is
  that one request's. Never add the two.
- **A session can move**, so a row has the machine it was taken on, while
  History and Analytics count it where the session is now (`samples::HOST`).
- **A limit is told by `key`**: `five_hour`, `seven_day`, or the label of a
  weekly limit of one model (`Fable`). A status line repeats the limits of
  its session's last request for as long as the session is open, so only
  what is news in it is stored (`Used::news` in `state.rs`).
- `resets_at` is empty in the 5-hour and 7-day readings from before
  version 14.
- **Something new to measure** of a session is a column or a table of its
  own. Something new that Claude Code counts is a `MetricKind`, with no
  migration while the columns of `metrics` do.
- What ccdash itself asks Claude Code (`crates/collector/src/claude.rs`)
  is kept out of its telemetry.

## 9. Notes

Memories, issues, progress entries, documents and the abstracts of reports
are rows of one table, `notes`: they share the slugs, the search, the links
and the versions. What only one kind has is a column where something asks
for it (an issue's `priority`, the `issue_id` a progress entry is on), and
else in `metadata`. On the wire it is all in the note's `extra`, which
`crates/data/src/knowledge/records.rs` takes apart and puts together.

**`note_versions` has what a note said before.** The database sees to it
itself: a statement that changes `version` puts the row as it was there,
and one that changes the text without a new `version` is refused. So an
`UPDATE notes` of the title, the summary, the body, the project, the
priority or the metadata also says `version = version + 1`. Archiving a note
and superseding it do so too. A memory that goes stale, a recall and a
verification are no new version. The present version is in `notes` alone.

```sql
SELECT v.version, datetime(v.at / 1000, 'unixepoch'), a.kind, a.name, v.title, v.body
    FROM note_versions v JOIN notes n ON n.id = v.note_id
    LEFT JOIN actors_named a ON a.id = v.written_by_id
    WHERE n.slug = 'the-note' ORDER BY v.version;
```

Nothing deletes them but the deletion of their note. A secret that was
edited out of a note is therefore still there, until it is taken out by
hand:

```sql
DELETE FROM note_versions WHERE note_id = (SELECT id FROM notes WHERE slug = 'the-note');
```

- `project_id` of a version is where the note was then. Whoever shows
  versions has to look at it: it may be a private project.
- `archived_at` is set and cleared with the status, and is an issue's
  "closed". It is empty for an issue that was done already when its plan
  was imported: nobody knows when.
- `note_links` are the `[[slug]]`s of the body (`mentions`) and what was
  linked otherwise (`relates`, `supersedes`, `blocks`). An edit brings the
  first to what the text says, and leaves the others. A link names a slug,
  not a row: the note may not be written yet.
- `reports` is what the hub knows of a report's file, under the id of its
  note. The file is on the disk, in its latest version alone.
- `notes_fts` is the search index, over title, summary, body and slug.
  Triggers keep it, and every night it is held against the notes and made
  anew where it differs.

## 10. Who did it

Whoever makes, changes or decides something is a row of `actors`, and what
they did refers to it: `created_by_id`, `updated_by_id`, `archived_by_id`,
`decided_by_id`, `sent_by_id`. There is one row for each

| `kind`    | Who                                                            | Refers to    |
| --------- | -------------------------------------------------------------- | ------------ |
| `session` | a session                                                      | `session_id` |
| `panel`   | a device or a key; without a token the hub's own, or not noted | `token_id`   |
| `machine` | someone at a shell of the machine, or what was found there     | `machine_id` |
| `import`  | `ccdash import`                                                |              |
| `ccdash`  | the hub itself                                                 |              |

```sql
SELECT n.slug, a.kind, a.name FROM notes n JOIN actors_named a ON a.id = n.updated_by_id;
```

- **To note it**, pass an `Actor` (`crates/data/src/actors.rs`) to the
  function that writes, and store `by.id(conn, now)?`, which finds the row
  or makes it. A request of the panel has `caller.actor()`, a call of a
  machine `Actor::on(host, session)`. The column refers to `actors` with
  `ON DELETE RESTRICT`.
- **To show it**, join `actors_named`: `name` is the session's uuid, the
  device's label or the machine. A device's label is only for callers that
  may read the devices, so a note says `panel` (the column `signed`).
- **An empty column** means that nobody noted it.
- **A device that is gone keeps its name.** A week after a token was revoked
  or ran out its row in `tokens` goes, unless something names it: then the
  hash and everything else it could be used with are taken out, and the
  label stays.
- A row that nothing refers to any more goes with the nightly sweep.

## 11. The two syncs

A file of the state sync and a directory that travels (a **unit**) are told
by their path: it is the same on every machine, and never changes. So the
other tables of the workspace sync name a `unit` by its path, also one that
is no unit any more. The machines are rows here too (`machine_id`).

| Table                                 | A row for                                                                               |
| ------------------------------------- | --------------------------------------------------------------------------------------- |
| `sync_files`                          | a file the hub holds, and the `version` it is at                                        |
| `sync_counter`                        | one row: the last `version` that was given to a file                                    |
| `sync_history`                        | a line of the prompt history                                                            |
| `sync_conflicts`                      | a copy a machine kept when a file had changed on both sides                             |
| `sync_growth`                         | a day and a directory: bytes and files that came                                        |
| `workspace_config`                    | one row: what travels, as set in the panel                                              |
| `workspace_units`                     | a directory that travels, waits, is ignored, cannot travel, or was removed (`state`)    |
| `workspace_holders`                   | a machine that still has a copy of a worktree removed elsewhere                         |
| `workspace_refs`                      | the last snapshot of a unit from a machine                                              |
| `workspace_seen`                      | a directory as a machine last reported it                                               |
| `workspace_conflicts`                 | a file with conflict markers on a machine                                               |
| `workspace_pushes`                    | a push that reached the hub (90 days)                                                   |
| `workspace_transfers`                 | one of the last 300 transfers over 64 kB                                                |
| `workspace_traffic`, `workspace_cost` | an hour of a machine: what went over the network, and what the sync took there (a year) |

```sql
SELECT m.name, count(*), sum(s.size) FROM workspace_seen s JOIN machines m ON m.id = s.machine_id GROUP BY m.name;
SELECT path, resolution FROM workspace_conflicts WHERE resolved_at IS NOT NULL ORDER BY resolved_at DESC;
```

- **A number the machines go by is given once.** They ask for the files
  after the last `version` they have, and for the lines after the last
  `id`. The newest file can be deleted (a private chat's), and its number
  must not come back for another: a machine that has it would never ask
  for that one. Hence `sync_counter`, and `AUTOINCREMENT` in
  `sync_history`.
- **Who holds a removed worktree** is only asked of machines that are
  there. One that is forgotten is taken off the lists, and its rows in
  `workspace_seen` go; its refs, conflicts and hours stay.
- The code is `crates/data/src/sync/` and `crates/data/src/workspace/`, a
  file for each of these subjects. What the hub does with files and
  repositories is in its own crate, under the same names.

## 12. What the tests hold to

| A test fails when                                                                 | Then                                                         |
| --------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| a file that landed was edited, or a new one has no digest                         | a new file for the change; `just schema`                     |
| `schema.sql` is not what the files make                                           | `just schema`                                                |
| a record's fields are not its table's columns: name, type, `NULL`, words          | change the record                                            |
| a table has no record                                                             | `record!`, and a line in `RECORDS` (`store/schema/tests.rs`) |
| a table is not `STRICT`, lacks `id` or its times, or a reference has another name | the columns of [4](#4-what-a-table-looks-like)               |
| the schema does not take a statement in the source: a column that is gone, a typo | it names the file and line                                   |
| a statement changes a row and leaves its `updated_at`                             | set it; it names the file and line                           |
| a full-text search would run again for every row it is asked about                | `+rowid IN (…)`; it names the file and line                  |
| no test ran a statement (`just test` without a filter, and the flake's check)     | write the test                                               |

The last four read the source for strings that start as SQL does. What
only the last one covers is a statement put together with `format!`, and
the `WHERE …` that `select` takes. `notes` and `settings` are let off from
`updated_at`: there it is when someone wrote the text or the value.

## 13. An update, and going back

Before the first new file runs on a database in use, the hub copies it to
`ccdash.v<number>.db` beside it (checked, its owner's alone), and deletes
older such copies once all files ran. So the update needs that much free
space, and does not start without. A file that fails changes nothing: the
hub stops with the file's name, the reason and the version it came to, and
its database is as it was after the file before. Started again it tries
again, and keeps the copies it has.

An older ccdash refuses a database that a newer one changed. To go back,
also after a rollback of the machine, put the copy in its place; what the
hub took in since the update is lost:

```sh
systemctl stop ccdash-hub
cd /var/lib/ccdash-hub
rm -f ccdash.db-wal ccdash.db-shm
mv ccdash.db ccdash.new.db && mv ccdash.v8.db ccdash.db
systemctl start ccdash-hub
```
