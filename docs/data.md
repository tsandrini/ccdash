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

The tables themselves, how to look at them and how to change one:
[the database](database.md).

Every row carries the host it came from. **Nothing is deleted by age
unless you set one**:

| Key                    | Default | What goes after that many days                                                                                 |
| ---------------------- | ------- | -------------------------------------------------------------------------------------------------------------- |
| `store.retention_days` | `0`     | everything below; `0` keeps it for good                                                                        |
| `store.text_days`      | `0`     | the texts alone (`event_texts`, `session_messages`): the numbers stay; `0` keeps the texts as long as the rest |

The texts are most of the database; the numbers are about a tenth of them.
With `text_days` an old session still counts in History and Analytics, but
its page has no conversation left (the search of the session list still
finds it while the state sync holds its transcript). Settings › Deployment
in the panel shows what is kept since when and how large each part is. A
first clean-up after setting an age goes in passes of 50 000 rows, a few
seconds apart.

| Table              | Holds                                                                                                                                                                                                                                                                                                                                                                                                          |
| ------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `events`           | what happened, a row each: prompts, task notifications, subagent messages, Claude's messages and replies, tool calls (name, path or first command line, duration, outcome), permission requests and answers, tasks, subagents and their tool calls, compactions, state changes, resolved marks ([the database](database.md#7-events)). History and Analytics read this one, so a year of it is quick to sum up |
| `event_texts`      | what was said in them: prompts (up to 8 KiB), Claude's and the subagents' words, the tasks subagents were given (up to 32 KiB each), a tool's command line and output (up to 8 KiB)                                                                                                                                                                                                                            |
| `samples`          | once a minute per session from the statusline: context, cost, model, lines ([the numbers](database.md#8-numbers))                                                                                                                                                                                                                                                                                              |
| `proc_samples`     | once a minute per session: CPU, memory, process count                                                                                                                                                                                                                                                                                                                                                          |
| `sessions`         | id, directory, title, kind, start and end, branch, the session that started it; its workspace and project                                                                                                                                                                                                                                                                                                      |
| `limit_readings`   | how much of the account's limits was used: the 5-hour and the 7-day one from the statuslines, where one brought news, those of one model from each `/usage` poll                                                                                                                                                                                                                                               |
| `api_requests`     | with telemetry on: every request to the API, with its model, tokens, cost and latency, and the ones that failed                                                                                                                                                                                                                                                                                                |
| `metrics`          | with telemetry on: approvals, commits, pull requests, edits, active time                                                                                                                                                                                                                                                                                                                                       |
| `session_messages` | messages between sessions and from you                                                                                                                                                                                                                                                                                                                                                                         |
| `worktree_log`     | a row for every life of a worktree on a machine: when it was made or first reported, when it was gone, the most files and commits it held, the sessions seen in it. Written when something about one changes                                                                                                                                                                                                   |
| `replayed`         | the sessions whose transcript was looked at for what the hub did not see, when, and how many rows it gave ([sessions](sessions.md#sessions-the-hub-did-not-see))                                                                                                                                                                                                                                               |

Claims end with their session or their deadline; revoked device tokens and
keys, and keys past their expiry, go after a week, except for the name of
one that did something that is still there
([who did it](database.md#10-who-did-it)). Not pruned: `replayed`,
`workspaces`, `projects` and what goes with them
([the database](database.md#5-workspaces-projects-machines-and-sessions)),
`notes`, `note_versions` (what a note said before each edit, for good),
`note_links`, `reports` and `notes_fts`
([knowledge](database.md#9-notes)), `settings` (the shared settings: a row per setting
that is not at its default, with when and from which device it was set),
`settings_seeded` (a row per key that moved out of the hub's file, so its
value there is taken over once only), live device tokens and
keys and their push subscriptions, `sync_files`, `sync_history`,
`sync_conflicts`, `sync_growth` (state sync), `workspace_units`,
`workspace_refs`, `workspace_conflicts`, `workspace_config`,
`workspace_seen` (workspace sync; `workspace_events` keeps 90 days),
`harness_entries`, `harness_versions`, `harness_files`, `harness_contents`,
`harness_log` (Claude Code's instructions and skills: every version of each
with its files, also of a removed one and of a draft that was rejected or
withdrawn; with a version its size and when Claude Code has its text, always
or for the `paths` its main file names, read once as the version is written;
a file's content once, under its SHA-256, however many versions name it; and
a log that is only added to, of what happened to each entry, when and by
which token). What waits there is bounded, so that a token which may only
propose cannot fill the disk: 20 drafts on one entry, 100 entries that were
never published, 64 MiB of waiting drafts in the whole hub. `/store` gives
these tables as a part of their own, `harness`.

Beside them stands what the machines have on disk of those files, as
their collectors report it
([architecture](architecture.md#5-protocol)): `harness_found` (a row for
each content of each item: where it lies, its kind and path, the digest
over its files, its size and when Claude Code has it, or why it was not
read), `harness_found_files` (its files, each naming its content in
`harness_contents`, so a text a version holds too is kept once) and
`harness_found_on` (which machine has it, what its path is a link to,
when it was last reported). This is no history: a machine's report
replaces its rows in one transaction, and a forgotten machine's rows go
with it. A row no machine has any more goes then too, and so does a
content that neither a version nor a found file names; a content a
version names is never touched. What a machine can leave there is
bounded by what a report takes, 400 items and 16 MiB, checked by the hub
again; an item that fails a check is left out with a line in the log,
and the rest of the report is kept. A version made by importing such an
item says where it came from (`harness_versions.found`: the machines,
the place, the path and the digest), and so does its line in the log;
the draft and where it came from are written in one transaction. An
import that is also to publish decides whether it may before it makes
anything; should the hub refuse the publish all the same once the draft
is made, the draft stays with where it came from, and the item's answer
names both what was made and why it is not published.
`harness_on` holds how each entry stands on each machine that has its
workspace: the version that lies there, and, where it is not the
published one, why (the name is taken, the file was changed there, the
write failed). It is what each machine said last, replaced as a whole.
`/store` counts these four tables in the `harness` part too.

A draft of a session or of a machine is a version like any other, but
the next one its maker drafts for the entry takes its place: its row goes,
and its number is given to no other version. 60 of them wait at most in
the whole hub, 10 on one entry. The same happens to every draft that is
merged with a version published after it was made:
`harness_versions.merged` says onto which, and for a machine's draft
which text that machine has on its disk, so that this text counts as
decided together with the merged one.

Which entry a found item belongs to is read from these tables each time
and kept nowhere. An item that lies where an entry is written (in a
Claude directory or at a workspace's root, a rule directly under `rules`
or a skill) belongs to the entry of its scope, kind and name, whoever
made that entry. Every other item (a `CLAUDE.md`, whatever lies in a
project's directory, a rule in a directory under `rules`) belongs to an
entry only by having been imported: to the entry of its scope and kind
that has a version from its place, kind and path, whichever version
that is (a rejected or a replaced one too), and of several such entries
the one whose version from there is the newest. So the `style.md` of
three projects are three things, of which each can be imported under a
name of its own, and a `CLAUDE.md` stays its entry's when the entry gets
later versions. An item that belongs to no entry and is imported under a
name an entry of its scope and kind has is refused as any second entry
of that name (409). So is one imported under a name that another file
has by lying where the new entry would be written, on any machine: the
`rules/api/errors.md` that would be called `api-errors` beside a
`rules/api-errors.md`, a project's `style.md` beside the root's, a
`CLAUDE.md` given the name of a root's rule. The entry would be taken
for that other file's from then on, two files in one entry, so the
refusal names the file and asks for another name; the file that lies
there is imported under its name as before. The name of a removed entry
is held the same way: an import under it becomes a draft of the removed
entry only for a file that is that entry's (the one that lies where it
is written, or one a version of it was imported from) and for an entry
no file was ever imported into, one made in the panel. Any other file is
refused with the file the entry was imported from (409), since bringing
the entry back would make the two one.

The **catalog** (`catalog.db` next to the database, SQLite) is what the
session list searches: a row per transcript the state sync holds (titles,
first and last prompt, Claude's last text, dates, size, numbers, the
machines that wrote it) and every prompt and block of Claude's text (up to
16 KiB each) with a full-text index. It is derived only: the nightly copy
leaves it out, deleting it (hub stopped) rebuilds it from the transcripts,
and a new version of what it extracts rebuilds it by itself. Nothing is
pruned; a transcript that grows is read from where it stopped, one replaced
is read again.

## 3. Backups and imports

```sh
ccdash backup --config /etc/ccdash/hub.toml copy.db   # what the nightly timer runs
ccdash import db old.db --config /etc/ccdash/hub.toml # history of a pre-hub daemon, safe to repeat
ccdash migrate ccdash.db copy.db                      # a copy brought to this version, to try an update on
```

The nightly copy goes through SQLite's backup API and is checked with
`PRAGMA integrity_check`; `backup.keep` copies are kept. Delete the
database to start over. An update that changes the database copies it
first, to `ccdash.v<number>.db` beside it
([going back](database.md#12-an-update-and-going-back)).
