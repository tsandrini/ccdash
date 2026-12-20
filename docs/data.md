# Data

1. [Where](#1-where)
2. [What the database keeps](#2-what-the-database-keeps)
3. [Backups and imports](#3-backups-and-imports)

## 1. Where

On the hub:

| What       | Where (NixOS module)                                                                |
| ---------- | ----------------------------------------------------------------------------------- |
| Live state | hub memory, one reducer per host                                                    |
| History    | `/var/lib/ccdash-hub/ccdash.db` (SQLite, WAL), `ccdash` user                        |
| Backups    | `/var/lib/ccdash-hub/backups/`, nightly, checked                                    |
| State sync | `/var/lib/ccdash-hub/claude/`, plain files (not in backups)                         |
| Catalog    | `/var/lib/ccdash-hub/catalog.db`, past sessions read from the synced transcripts    |
| Workspace  | `/var/lib/ccdash-hub/claude/workspace/<unit>.git`, bare repos                       |
| Reports    | `/var/lib/ccdash-hub/reports/<workspace>/<slug>.html`, plain files (not in backups) |
| Config     | `/etc/ccdash/hub.toml`                                                              |

On each workstation the collector keeps only what it cannot deliver yet:

| What      | Where                                                                                                                   |
| --------- | ----------------------------------------------------------------------------------------------------------------------- |
| Mirror    | collector memory (this machine's sessions, for the CLI and the tray)                                                    |
| Outbox    | `~/.local/state/ccdash/outbox.ndjson`, bounded                                                                          |
| Notes     | `~/.local/state/ccdash/notes-cache.json`                                                                                |
| Sync      | `~/.local/state/ccdash/sync.db` (what is in step)                                                                       |
| Workspace | `~/.local/state/ccdash/workspace/` (hidden gitdirs of plain units, temporary indexes, `workspace.db`, the cached setup) |
| Config    | `~/.config/ccdash/config.toml`                                                                                          |
| Sockets   | `$XDG_RUNTIME_DIR/ccdash/` (`ingest.sock`, `api.sock`)                                                                  |
| Telemetry | `127.0.0.1:7839` (OTLP/HTTP JSON), when enabled                                                                         |

## 2. What the database keeps

Every row carries the host it came from. **Nothing is deleted by age
unless you set one**:

| Key                    | Default | What goes after that many days                                                                            |
| ---------------------- | ------- | --------------------------------------------------------------------------------------------------------- |
| `store.retention_days` | `0`     | everything below; `0` keeps it for good                                                                   |
| `store.text_days`      | `0`     | the texts alone (`events`, `session_messages`): the numbers stay; `0` keeps the texts as long as the rest |

The texts are most of the database; the numbers are about a tenth of
them. With `text_days` an old session still counts in History and
Analytics, but its page has no conversation left (Sessions › Past still
has it while the state sync holds its transcript). Settings › Deployment in
the panel shows what is kept since when and how large each part is. A
first clean-up after setting an age goes in passes of 50 000 rows, a few
seconds apart.

| Table              | Holds                                                                                                                                                                                                                                                                                     |
| ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `events`           | prompts (up to 8 KiB), task notifications, subagent messages and Claude's messages and replies (up to 32 KiB), tool calls (name, path or first command line, duration, output up to 8 KiB), permission requests and answers, tasks, subagents, compactions, state changes, resolved marks |
| `samples`          | once a minute per session from the statusline: context, cost, limits, model, lines                                                                                                                                                                                                        |
| `proc_samples`     | once a minute per session: CPU, memory, process count                                                                                                                                                                                                                                     |
| `sessions`         | id, directory, title, kind, start and end, branch                                                                                                                                                                                                                                         |
| `limit_samples`    | per-model weekly limits from each `/usage` poll                                                                                                                                                                                                                                           |
| `telemetry`        | with telemetry on: API requests (tokens, cost, latency), errors, approvals, commits, edits, active time                                                                                                                                                                                   |
| `session_messages` | messages between sessions and from you                                                                                                                                                                                                                                                    |
| `event_facts`      | every row of `events` again without its long texts (what was said, a tool's output and command line): kinds, tools, durations, outcomes. History and Analytics read this one, so a year of it is quick to sum up; the database keeps it in step by itself                                 |
| `worktree_log`     | a row for every life of a worktree on a machine: when it was made or first reported, when it was gone, the most files and commits it held, the sessions seen in it. Written when something about one changes                                                                              |

Claims end with their session or their deadline; revoked device tokens
and keys, and keys past their expiry, go after a while. Not pruned:
`notes`, `links`, `notes_fts` (knowledge),
`settings` (the shared settings: a row per setting that is not at its
default, with when and from which device it was set; and a `seeded` row
per key that moved out of the hub's file, so its value there is taken
over once only), live device tokens and keys
and their push subscriptions, `sync_files`,
`sync_history`, `sync_conflicts`, `sync_growth` (state sync),
`workspace_units`, `workspace_refs`, `workspace_conflicts`,
`workspace_config`, `workspace_seen` (workspace sync; `workspace_events`
keeps 90 days), `harness_entries`, `harness_versions`, `harness_files`,
`harness_contents`, `harness_log` (Claude Code's instructions and
skills: every version of each with its files, also of a removed one and
of a draft that was rejected or withdrawn; with a version its size and
when Claude Code has its text, always or for the `paths` its main file
names, read once as the version is written; a file's content once, under
its SHA-256, however many versions name it; and a log that is only
added to, of what happened to each entry, when and by which token).
What waits there is bounded, so that a token which may only propose
cannot fill the disk: 20 drafts on one entry, 100 entries that were
never published, 64 MiB of waiting drafts in the whole hub. `/store`
gives these tables as a part of their own, `harness`.

The **catalog** (`catalog.db` next to the database, SQLite) is what Sessions
› Past searches: a row per transcript the state sync holds (titles, first and
last prompt, Claude's last text, dates, size, numbers, the machines that
wrote it) and every prompt and block of Claude's text (up to 16 KiB each)
with a full-text index. It is derived only: the nightly copy leaves it out,
deleting it (hub stopped) rebuilds it from the transcripts, and a new
version of what it extracts rebuilds it by itself. Nothing is pruned; a
transcript that grows is read from where it stopped, one replaced is read
again.

## 3. Backups and imports

```sh
ccdash backup --config /etc/ccdash/hub.toml copy.db   # what the nightly timer runs
ccdash import db old.db --config /etc/ccdash/hub.toml # history of a pre-hub daemon, safe to repeat
```

The nightly copy goes through SQLite's backup API and is checked with
`PRAGMA integrity_check`; `backup.keep` copies are kept. Delete the
database to start over.
