# Architecture

1. [Components](#1-components)
2. [What Claude Code interfaces are used](#2-what-claude-code-interfaces-are-used)
3. [The collector](#3-the-collector)
4. [The hub](#4-the-hub)
5. [Protocol](#5-protocol)

## 1. Components

```text
on each workstation                      on the hub (always on)
Claude Code hooks ──► ccdash emit ─┐
prompts ────────────► ccdash ask ──┤
statusline ─────────► ccdash tee ──┼──► ccdash collector ══wss══► ccdash hub
claude agents --json ──────────────┤        (forwards, acts,      │ (state, SQLite,
claude -p /usage ──────────────────┤         syncs ~/.claude)     │  notifications)
niri window events ────────────────┘                              ├──► web panel
                                                                  └──► Web Push
```

| Part                        | Runs                                    | Does                                                                       |
| --------------------------- | --------------------------------------- | -------------------------------------------------------------------------- |
| `ccdash emit`, `ask`, `tee` | as Claude Code hooks and the statusline | hand each payload to the local collector; never fail Claude Code           |
| `ccdash collector`          | a user service per machine              | forwards to the hub, carries out what comes back, syncs `~/.claude`        |
| `ccdash hub`                | a system service, one per setup         | keeps live state and history, serves the panel and the API, sends Web Push |
| `ccdash channel`            | an MCP server per session               | delivers replies from the panel; exposes the knowledge tools               |
| `ccdash report`             | the CLI                                 | builds a report in the shared chrome; publishes one through the collector  |

## 2. What Claude Code interfaces are used

Public ones only: `claude agents --json`, `claude --bg`, `claude stop`,
`claude rm`, `claude attach`, `claude daemon run`, hooks, the statusline payload,
[channels](https://code.claude.com/docs/en/channels-reference),
[OpenTelemetry](https://code.claude.com/docs/en/monitoring-usage) and the
`/usage` report.

The one exception is the [state sync](state-sync.md): it copies the files
Claude Code keeps under `~/.claude` byte for byte and reads only the
running-session registry (`sessions/<pid>.json`) and the prompt history's
lines; the transcript format is never parsed.

## 3. The collector

- Takes hook events over a Unix datagram socket and forwards them to the
  hub over one WebSocket (`/collect`, a token per machine). While the hub
  is unreachable, events wait in an on-disk queue and Claude Code runs as
  if ccdash were not there.
- Polls `claude agents --json --all` every 5 s for liveness and background
  sessions, and `claude -p /usage` every 10 minutes for the per-model
  weekly limits the statusline lacks (safe mode: no model request, no
  hooks, nothing saved; about a second of CPU).
- Asks Claude Code which models a session can run on, at its start and
  every 10 minutes, and tells the hub when that changes, for the start
  sheet: `[launch] command` with the `initialize` request the Agent SDK
  opens a session with (its `supportedModels()`), in safe mode and with no
  prompt, so no model request, no hooks and nothing saved; about half a
  second. The user's `availableModels` holds in the answer.
- Reads which skills Claude Code loads on the machine (the user's, the
  plugins', each workspace's) every five minutes and tells the hub when
  they change, for the composer's `/` menu.
- Reads each session's git branch from `.git/HEAD` (worktrees included)
  without running git, and its process tree's CPU and memory (PSS) from
  `/proc` every 5 s.
- Asks git for the linked worktrees of the repositories under the
  workspaces every half minute (branch, uncommitted files, distance from
  the base checkout, size) and tells the hub when they change
  ([worktrees](worktrees.md)). Reading only.
- Reports its machine every 30 s (uptime, CPU, memory, disks, battery,
  its wired cards for wake-on-LAN) and reconnects at once after a long
  sleep ([machines](machines.md)).
- Carries out what the hub sends: replies, prompt answers, renames,
  sessions to start, stop or open, sync work.
- Serves a local API (`$XDG_RUNTIME_DIR/ccdash/api.sock`) for the hooks and
  the CLI, with a mirror of this machine's sessions.

Claude Code reads hooks when a session starts: sessions that were running
before ccdash was installed only show busy and idle until they are resumed.

The hooks answer Claude Code, too: a queued title, the knowledge the hub
injects at a session start or prompt, the one-machine guard, and the stop
of a turn interrupted from the panel: every main-thread tool hook asks the
collector (one local round trip, in memory) whether an interrupt is
pending and, if so, ends the turn ([sessions](sessions.md#4-interrupt)).

## 4. The hub

- One reducer per host turns events and polls into live session state; the
  history goes to SQLite ([data](data.md)).
- Serves the panel (`web/`, built into the `ccdash-web` package) and the
  HTTP API under `/api/v1`, with server-sent events for live updates.
- Sends Web Push for prompts and finished turns, with answer buttons.
- Keeps the synced `~/.claude` files and the knowledge notes, and reads
  the synced transcripts into a searchable catalog of past sessions
  (`crates/data/src/catalog/`, its own `catalog.db`), which is what
  the session list and resuming a session the store never saw run use.
  What the store lacks of a session is replayed from its transcript through
  the same reducer as live hooks (`crates/data/src/replay/`).
- Keeps every node's last report across restarts, reads its own machine,
  and sends wake-on-LAN magic packets ([machines](machines.md)).

A conversation in the panel is rebuilt from hook events, so Claude's
thinking is not part of it.

## 5. Protocol

Collector and hub speak JSON messages over the WebSocket
(`crates/core/src/protocol.rs`). The protocol has a number
(`protocol::VERSION`), which the collector names in its hello and the hub in
its welcome, and each side takes a range of them: the hub serves collectors
from `protocol::MIN_COLLECTOR` on, a collector works with a hub from
`protocol::MIN_HUB` on. So one side can be updated without the other, in
either order, as long as neither minimum is passed; the panel's Machines
page names the two numbers of a machine where they differ ("collector 29,
hub 30"). A collector below the hub's minimum is told so in plain text,
keeps asking every half minute, and shows on that page as outdated with the
reason, not as offline.

What one side does not know never ends the link. A field it has no name
for is ignored (no message type refuses unknown fields; the recorded
messages in `src/protocol/fixtures/` are read again with one added to
every object). A message type it has no name for, or a known message with
a value it cannot read (the enums are closed, so a new variant costs the
whole message), is left out and logged once per type. The sender hears of
it: the hub answers a collector's unknown call with "not supported by this
version of the hub", so the tool that made it says why; a collector
answers the hub's unknown message with `unsupported`, naming the type and
the short values that identify it (its id), and the hub fails whatever
waits for that answer with "not supported by this version of the collector
on …", which the panel shows where the action was started. What a
collector can do at all still travels in its hello (`HostFeatures`, since
protocol 16): the panel offers only that, and a hello that names none is a
collector that only reports. A prompt the hub itself holds on a session
(a project a session asks for, protocol 30) is a kind of prompt an older
collector cannot read, so the hub sends it the session without
(`protocol::HUB_ASKS`). The same holds for the prompt to make a project
that nothing has yet (protocol 34, `protocol::CREATE_ASKS`): its kind is
a name an older collector does not know. Such a collector still makes the
directory when the owner says so, since that ask is older than both.

The numbers before 29 took nothing but their own, in both directions, and
ended the link at anything unknown; that is why both minimums start at 29
and the update to it was the last one every machine had to take together.

The state sync uses plain HTTP routes
under `/sync/` with the collector's token; the workspace sync uses git
smart HTTP under `/git/` with the same token (`git http-backend` behind
the hub) and carries its configuration, unit states and conflict
resolutions over the WebSocket (protocol 8). The collectors' skill reports
came with protocol 11, the desktop's colours with protocol 12, the
machine's report, lock and suspend with protocol 13, the `report` note
kind with protocol 14, drafts opened in an editor on a machine with
protocol 15, the models a machine's Claude Code runs with protocol 32,
whether the pictures Claude looks at are kept (`KeepPictures`; the
pictures themselves go over HTTP) with protocol 33.

What the panel asks a machine about one of its worktrees goes down as one
message with an id and comes back as one answer (`WorktreeAsk`, protocol
21): its changed files with or without the diff, its removal, and since
protocol 25 its changes brought into the repository's own checkout and
taken out again ([worktrees](worktrees.md#31-trying-it-under-the-dev-server)).
The machine only acts on a worktree of its own last report.

The names in a directory, for a path typed in a prompt, are asked for the
same way (`path_ask`, `path_answer`, protocol 36). The hub makes the typed
path absolute and decides whether the caller may see it
(`crates/hub/src/hub/http/completion.rs`); the machine reads that one
directory, never a file, and says where links led it, which the hub
checks again. It answers with at most 200 names, the best for what was
typed first (`crates/core/src/completion.rs`).

**A restart is a sequence the hub walks a session through** (protocol 37,
`crates/hub/src/hub/core/restarts.rs`): moving it to another machine and
switching its model in place are the same thing with another target.

| Step     | Asked of             | Goes on                                                            |
| -------- | -------------------- | ------------------------------------------------------------------ |
| stopping | the source, `stop`   | once the session's process is gone; a stop that fails ends it here |
| sending  | the source, `settle` | when its syncs are in step, or it said what is not (`settled`)     |
| fetching | the target, `settle` | the same                                                           |
| starting | the target, `launch` | with the session's first word from there                           |

In place, the two in the middle are left out. While it goes on, the
session has `moving` (where to, which step), no poll or hook of the source
changes it, and every step has a limit of a minute, after which the next
one starts or the restart has failed. It ends as a `moved` event in the
session's history, and the source is told to drop the job (`left`), so
that its list does not bring the session back. A hub that restarts in
between forgets the sequence: the session is then what its machines
report, asleep where it was or running where it had arrived. The same
event is written when a session was moved by hand: the hub sees it
reported by another machine than before.

**What the hub publishes of the harness is written by the collectors**
(protocol 35). After every welcome and every decision a machine is told
what it is to have (`harness_wanted`): the published instructions and
skills for everywhere and for the workspaces it has, each with its
files' paths and SHA-256, and by name the ones that were removed. It
asks for the files of a version it lacks (`harness_need`,
`harness_files`), checks them against those digests, writes them into
`rules/` and `skills/<name>/` of the Claude directory or of the
workspace root's `.claude`, and says how each entry stands
(`harness_on`). `crates/collector/src/collector/harness.rs` is the whole
of it, and holds to this whatever the hub says:

- What ccdash wrote is in a record of the collector's own
  (`~/.local/state/ccdash/harness/written.json`), file by file with its
  digest. The record names what is about to be written before the first
  file is moved, so a collector that is stopped in between knows its own
  files again.
- A file that is there and not in the record is never written over,
  moved or deleted, also when its text is the same: the name is
  **taken**, and the entry waits until the file is gone.
- A file of the record that somebody changed is left as it is and goes
  up as a proposal (`harness_changed`), a draft of that machine. The
  published text is written over it only once the owner decided on that
  very text: rejected it, or published a version it was merged into. It
  stays decided for the entry, so somebody who saves exactly it there
  once more gets the published version back without a proposal.
- Nothing is read or written through a symbolic link below the Claude
  directory or the workspace's root.
- Files are taken away only for an entry the hub names as removed, and
  only while all of them are as they were written. What a hub merely
  does not name (a new database, another hub) stays.
- What lies there is looked at once more right before a file is moved
  into its place, so an edit that comes in between stays.
- A file is written beside its place and moved there, a skill's
  `SKILL.md` last, and is read-only as a sign. What was written is
  looked at again every minute; a write that failed is tried again then.
- The workspace sync carries none of these files: they come from the hub
  on each machine, and two ways to one file would fight. Where another
  machine has a file of its own of that name, the snapshots keep that one
  as it is, and it is written here once ccdash took its own away.

What lies on a machine's disk of the files Claude Code reads goes up as
`harness_found` (protocol 31), contents and all: the `CLAUDE.md` of the
Claude directory, of each workspace root and of each project directory
in one (there also `CLAUDE.local.md` and `.claude/CLAUDE.md`), the rules
under `rules/` and each skill under `skills/` with its files. Nothing
else of those directories is read: no settings, no credentials, no
commands or agents, no plugin, no worktree, not the skills Claude Code
keeps there for the account (`skills/synced`), and inside a skill
nothing whose name starts with a dot. A report is the whole of what the
machine has and stands in the place of the one before; it goes up after
every welcome and when a look at the disk, every five minutes as for the
skills' names, finds something else than was sent last. A file is read
again only when another file is there or it changed (on Unix its device
and inode, its size and both its times; a Nix store's files all have the
same time), and its content is held in the collector only while it is
reported.

- What is reached without a link below its place's directory (the Claude
  directory, the workspace's root, the project's directory) is read.
  What is reached through a link (the item itself, its `.claude`,
  `rules` or `skills`, a directory under them, a file of a skill) is
  read only where one of these holds: the link that leaves the place is
  written as an absolute path in `/nix/store`, where Home Manager keeps
  what it links into a home, and everything from there on stays in the
  store; a `CLAUDE.md` or a rule leads to a regular file whose name ends
  in `.md` and starts with no dot, in its own place (for a workspace's
  root directly in the root or under its `.claude`, never in a directory
  under the root, which is a project's); a file or a directory of a
  skill leads into the skill's own directory; a `.claude`, `rules`,
  `skills` or skill directory leads into the place (for a workspace's
  root under its `.claude`), a directory under `rules` under that
  `rules`. A `CLAUDE.md`, a rule or a skill the rule keeps out, and a
  skill that holds a link out of itself, is reported with where its link
  points and why it was not read; a `rules`, a `skills` or a directory
  under `rules` that leads elsewhere is left where it is: no report has
  an item for it, so the collector's log names it with where it leads,
  once while it stays so. No setting adds a place a link may lead to.
- The walk looks every path up itself, one name at a time from the
  place's directory on, so it knows each link on the way as it is
  written, and opens the path that came of it. Before it reads a byte it
  checks what it opened: the path resolved again is itself, the file
  that lies there is the one that was opened (device and inode), and on
  Linux the kernel names the same path for the open file, which holds
  whatever is swapped and when; the two looks before it are two moments,
  and elsewhere a name swapped back and forth between them passes. What
  fails that changed while it was read: it is reported without its files
  and nothing of it is kept.
- A machine reports at most 400 items and 16 MiB. An item is held to
  what a version of the hub's takes (64 files, 512 KiB a file, 2 MiB
  together, text in its main file): one beyond that, or one that cannot
  be read, is reported without its files, with why and how large it is.
  The walk never fails as a whole.
- A frame of the link takes 16 MiB and a message that comes in several
  frames 64 MiB (the WebSocket library's defaults, on both sides). A
  collector sends each message as one frame, and a report with its JSON
  around it can pass 16 MiB. So a report travels in parts of at most
  4 MiB, numbered, the last one marked, and the hub keeps it once every
  part came in turn. A report that is cut off or out of turn is dropped,
  and what the machine said before stays.
- The hub checks every item again as it would a stranger's (the bounds,
  the paths, the workspace) and leaves out what fails with a line in its
  log. A part is read with at most 400 items and an item with at most
  128 files (twice a version's): the one past the bound ends the
  reading, nothing after it is built, and the message is left out like
  one of a type the hub does not know, with the link up. For that the
  hub reads this message straight from its text (`protocol/decode.rs`),
  once it knows the frame's type: from its first key, where serde writes
  it, with nothing after it looked at, and by a pass over the whole
  frame that builds nothing where the type stands elsewhere. serde reads
  a message of a tagged type by first keeping every value of the frame,
  whatever the type takes, so a message of many small values in any
  other type still costs the hub many times its size while it is read
  (measured: 1.1 GiB for 60 MiB of numbers). What the hub holds of a
  report while the parts come is bounded too: an item is checked when
  its part arrives and left out at once where it says too much of itself
  (a path, a link's target or a reason longer than a report has them),
  at most 400 items are held, and all of them together, every text and
  every file counted, weigh at most 32 MiB. A part of more than 8 MiB is
  not taken and drops its report. The message makes no version and
  decides none: that is the API's import alone
  ([security](security.md#3-what-a-token-may-do)).
- A collector of protocol 29 sends none of it, and a hub of 29 is sent
  none: the panel then lists nothing for that machine.

A terminal ([terminal](terminal.md), protocol 24) has a socket of its own
on each side. The browser asks the API for a ticket and opens
`/terminals/-/ws` with it; the hub asks the machine over its link, and the
collector dials `/collect/terminal/<id>` for that one shell. The hub joins
the two and passes frames through unread: binary frames are the terminal's
bytes, text frames small JSON messages (`terminal::Control`: the size, a
ping, "ready", "closed" and why). On the machine the collector is a
control-mode client of a tmux server (`tmux -C`,
`crates/collector/src/terminal/`), which owns the pty: keys go in as
`send-keys -H`, output comes back as `%output` lines, and a shell opened
again is drawn from `capture-pane` before live output follows. The list of
shells is tmux's own, reported to the hub when it changes; the hub stores
none of it.

Several browsers may be on one shell (protocol 45), each with its own pair
of sockets and its own client of tmux: the machine dials for a browser by
its seat (`?seat=`, the ticket's nonce). One of them sizes the shell, the
one it was last used from; the collector keeps who that is
(`terminal/viewers.rs`), moves it when a browser says `take`, and tells the
others the size (`size`, read from tmux's `%layout-change`, so that it
comes ahead of what is drawn for it) and who is there (`viewers`).

With each shell the machine says what it does (protocol 44): a
command runs under it, read from the processes, or it is idle since a time,
read from tmux. At every tick the hub asks the machine to end the ones that
were idle for longer than the shared setting, or the shell's own timeout (a
tmux option), allows; the machine checks that against the processes again
before it does (`TerminalAsk::Expire`).
