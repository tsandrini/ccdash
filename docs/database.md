# The database

1. [Three databases](#1-three-databases)
2. [Looking at one](#2-looking-at-one)
3. [Changing a table](#3-changing-a-table)
4. [What a table looks like](#4-what-a-table-looks-like)
5. [Records](#5-records)
6. [What the tests hold to](#6-what-the-tests-hold-to)
7. [An update, and going back](#7-an-update-and-going-back)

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
first brought to 8 by the code from before (`store/legacy.rs`).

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

1. Write the next file, `crates/data/migrations/0009-what-it-does.sql`.
2. Name it in `MIGRATIONS` (`crates/data/src/store/schema.rs`).
3. Run `just schema` and read the difference of `schema.sql`.
4. Change the table's record ([5](#5-records)) and the statements.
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
- What SQL cannot do (reading a transcript, a rule that lives in Rust) is
  no migration: it is filled in after them, in `catch_up` of `store.rs`,
  which runs at every start and so has to find for itself what is left to
  do.

## 4. What a table looks like

For a new table, and for an old one when it is rebuilt:

- **A thing that is made and edited** has `id INTEGER PRIMARY KEY`,
  `created_at`, `updated_at`, `metadata TEXT NOT NULL DEFAULT '{}'`, and
  `archived_at` or `removed_at` where it can be put away. What people call
  it by (a slug, a name) is `UNIQUE` and is no key.
- **A thing that happened** (an event, a sample) has `id` and `at`, and is
  never changed.
- What it belongs to is the other table's `id`, with a foreign key that
  says what a deletion does.
- `STRICT`; a `CHECK` on every state and kind; times are milliseconds
  since 1970 in an `INTEGER`.

## 5. Records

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
        pub to_session: String,
        pub sent_at: i64,
        pub read_at: Option<i64>,
    }
}

let waiting = select::<MessageRecord>(conn, "WHERE to_session = ?1 ORDER BY sent_at", [session])?;
let id = insert(conn, &message)?;       // the new row's id
save(conn, &draft)?;                    // over the row with the same key
```

- `select`, `first`, `insert`, `save`, and `columns::<T>("alias")` for a
  join, are all there is (`crates/core/src/db/record.rs`). Everything
  else is SQL, written out: there is no query builder, on purpose.
- `Id<WorkspaceRecord>` is no `Id<ProjectRecord>`: mixing them up does not
  compile. `Json<T>` is a column that holds a list or an object. A word a
  `text_enum!` does not know is an error on reading.
- A record never goes over the wire. What the panel and the collectors
  get are the types of `model.rs`, made from it with `From`: so a table
  can change without the protocol.

## 6. What the tests hold to

| A test fails when                                                                 | Then                                                         |
| --------------------------------------------------------------------------------- | ------------------------------------------------------------ |
| a file that landed was edited, or a new one has no digest                         | a new file for the change; `just schema`                     |
| `schema.sql` is not what the files make                                           | `just schema`                                                |
| a record's fields are not its table's columns, by name, type or `NULL`            | change the record                                            |
| a new table has no record                                                         | `record!`, and a line in `RECORDS` (`store/schema/tests.rs`) |
| the schema does not take a statement in the source: a column that is gone, a typo | it names the file and line                                   |
| no test ran a statement (`just test` without a filter, and the flake's check)     | write the test                                               |

The last two read the source for strings that start as SQL does. What
only the last one covers is a statement put together with `format!`, and
the `WHERE …` that `select` takes.

`WITHOUT_RECORD` lists the tables from before there were records. It only
gets shorter: a table leaves it when its code is next worked on.

## 7. An update, and going back

Before the first new file runs on a database in use, the hub copies it to
`ccdash.v<number>.db` beside it (checked, its owner's alone), and deletes
older such copies once all files ran. So the update needs that much free
space, and does not start without. A file that fails changes nothing: the
hub stops with the file's name and the reason, and its database is as it
was after the file before. Started again it tries again, and keeps the copy
it has.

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
