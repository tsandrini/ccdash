# Knowledge: memories, issues, progress, documents

The hub holds what Claude should know across sessions and machines, as
notes with `[[slug]]` links, backlinks and full-text search, each in one
workspace.

1. [Notes](#1-notes)
2. [Tools](#2-tools)
3. [Injections](#3-injections)
4. [Offline](#4-offline)
5. [Lifecycle](#5-lifecycle)
6. [Import and export](#6-import-and-export)

## 1. Notes

| Kind     | For                                                                      |
| -------- | ------------------------------------------------------------------------ |
| memory   | facts worth keeping                                                      |
| issue    | open work, with a status                                                 |
| progress | dated entries                                                            |
| doc      | plans, specs, anything long                                              |
| report   | an HTML report's abstract; the file is the hub's ([reports](reports.md)) |

The **Projects** page shows every project's notes, searches and edits them.
Tick notes in its search results, across searches, and **Export** gives a
`.zip` for someone without ccdash: markdown with frontmatter under
`<kind>/<slug>.md` and an `INDEX.md`, so their Claude can read it like a memory
directory. Links inside the selection stay `[[slug]]`; a link out of it
becomes that note's title.

An edit loses nothing: the hub keeps what a note said before, every version
of it. The panel does not show them yet; [the database](database.md#9-notes)
says how to read one, and how to take a secret out of them.

## 2. Tools

Sessions reach the notes through tools of the ccdash plugin's MCP server
(`ccdash channel`), which the Home Manager module gives every session
(`claudeCode.plugin.enable`, on by default; the channel is not needed):
`recall`, `remember`, `verify`, `issue_add`, `issue_update`, `progress`,
`doc_write`, `report_publish` ([reports](reports.md)), `file_show`
([what Claude shows](attachments.md#9-what-claude-looks-at-and-shows)),
`project_request`
(asks you to make a directory a project, to restore a removed one, or to
make a new one), `harness_propose` (a change to an instruction or a skill
the hub keeps, or a new one, as a draft for you, merged with what others
changed meanwhile: [Harness](panel.md#5-machines-workspaces-and-the-syncs)),
and between sessions `claim`, `release` and `tell_session`. The plugin
also carries the `ccdash:wrap-up`, `ccdash:report` and `ccdash:project`
skills.

The tools need a **workspace** (System › Workspaces): a session
outside every one, or in an archived one, is refused. Bring in
what you had before with `ccdash import` ([below](#6-import-and-export)).

- `recall` finds the notes with **any** of the words of a search, as a word
  or the start of one, in the title, the slug, the summary or the body; the
  best come first. Each hit says which of the words the note lacks (`lacks
remote, classifier`): the more, the likelier it is about something else.
- Every call is scoped to the calling session's workspace; a session never
  sees another workspace's notes, nor a private project's unless it works
  in it ([private projects](private.md)).
- A note belongs to a **project** or to the whole workspace. The projects
  of a workspace are a list the hub keeps: you make one or add a directory
  a machine has on the Projects page ([panel](panel.md#3-projects)), and
  only a name on that list takes notes, claims, reports and sessions. A
  call names it with `project`, else the note takes the session's. An
  empty `project` makes a note workspace-wide.
- A write under a **directory that is no project** is refused with what to
  do: `project_request` asks you, and waits. You answer on the session
  (Add, Add as private, Refuse), on the Projects page or from the
  notification; the tool hears the answer, or after ten minutes that
  there is none yet (the request stays open, and the answer then comes
  with a later prompt). With **Claude adds projects without asking**
  (Settings › Knowledge, or a workspace's Settings tab; off by default)
  the write makes the directory a project by itself and you are told. A
  project you **removed** never comes back by a write: the session asks
  to restore it, and that always waits for you.
- A session asks for a **new project** the same way: `project_request`
  with a name that is no project and no directory on any machine (each
  connected one is asked again when you answer). You
  answer **Make**, **Make as private** or **Refuse**. On Make the
  session's own machine makes the directory with an empty git repository
  (what New project › New directory does), and only then is it a project;
  the tool hears what was made. This always waits for you, whatever
  **Claude adds projects without asking** says: that setting is about
  directories that exist. If the machine cannot make it (it is away, the
  workspace has no directory there, `git init` fails) you are told why
  where you answered, nothing is made, and the request stays open for
  another answer.
- A session's project is the launch's (the panel), or `claude --project
<name>` in a terminal (which sets `CCDASH_PROJECT`; the `channel` wrapper
  takes the flag), else the one it `claim`s with `project`, `/ccdash:project
<name>` asks for, or the owner picks on its page (Details), else
  the directory it started in, else none. It is placed once: a `cd`, a
  `claim`, `/resume`, a wake or a restart of the hub never moves it, and
  what comes out of it (`/clear`, a fork, an agent it starts) is placed
  with it. Only you move a session, on its page. Claude Code runs at the workspace
  root as a rule, so a session there is told at its start to claim its
  project; claim `paths` resolve under the project's directory, and a
  claim covers the same place on a machine that keeps the workspace under
  another path. Only the
  launch and `claude --project` place a session before its first context,
  so only they scope the notes it starts with. Claude reads the project as
  that context's heading (`## ccdash knowledge: workspace / project`); the
  prompt and the working directory stay as they are. A name the workspace
  has no directory for leaves the session where it is, and Claude is told.
- A call is one round trip session → collector → hub with a 5 s budget.
- `doc_write` carries the version the edit was based on, and the hub
  refuses a stale one, so a shared document never loses an edit silently.

## 3. Injections

The hooks add what matters to the session's context:

| When                  | What                                                                | Switch                 |
| --------------------- | ------------------------------------------------------------------- | ---------------------- |
| session start         | open issues, relevant memories, documents, reports, recent progress | `inject.session_start` |
| every prompt          | other sessions active in the project, messages for it               | `inject.prompt`        |
| before editing a file | who else edited it lately, claims covering it                       | `inject.edits`         |

## 4. Offline

While the hub is unreachable, writes wait in the collector's outbox (the
tool says so) and are replayed in order when the link returns. A replayed
note under a directory that is no project is kept under that name (nobody
is there to be told otherwise) and shows on the board once you add the
project; `project_request` itself is not queued, it says the hub is
offline, and so does `harness_propose`. Reads come
from a cache of the live notes the hub pushes to every collector
(`~/.local/state/ccdash/notes-cache.json`). A session that started during
an outage catches up at its first prompt after the link returns.

## 5. Lifecycle

A daily pass marks memories stale when they were not verified for 90 days
or not recalled for 60 (Settings › Knowledge sets both, and turns the
pass off). Stale notes stay searchable but are no longer injected; the Projects
page lists them to verify, rewrite or archive. A note that `supersedes`
another retires it.

## 6. Import and export

```sh
ccdash import memory ~/code/work/.claude/memory              # one note per file, subdirectories too
ccdash import memory ~/code/work/.claude/memory/ops          # one subdirectory (its own MEMORY.md or INDEX.md)
ccdash import plan ~/code/work/meta/plans/x.md --project x   # doc, checkboxes as issues, log as progress
ccdash import plan ~/code/work/notes/design.md --doc --slug design   # the document alone
ccdash export --config /etc/ccdash/hub.toml ./notes          # every note as markdown
```

`import` runs on a workstation and sends through its collector; `export`
reads the database (or a backup copy with `--db`) directly. Every import is
safe to rerun: an unchanged file changes nothing, and a note the hub changed
after the file's modification time is kept (the report counts it as
`kept`). A memory's title is its index line's, its summary the frontmatter
`description` or the index hook when that says more; `status: archived` in
the frontmatter retires the note, so an export imports back as it was. A
plan's checkbox is keyed by its section and text: tick it without rewording
it.
