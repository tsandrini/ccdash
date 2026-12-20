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
  Sessions › Past and resuming a session the store never saw run use.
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
(`protocol::HUB_ASKS`).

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
protocol 15.

What the panel asks a machine about one of its worktrees goes down as one
message with an id and comes back as one answer (`WorktreeAsk`, protocol
21): its changed files with or without the diff, its removal, and since
protocol 25 its changes brought into the repository's own checkout and
taken out again ([worktrees](worktrees.md#31-trying-it-under-the-dev-server)).
The machine only acts on a worktree of its own last report.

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
