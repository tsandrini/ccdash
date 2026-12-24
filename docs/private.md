# Private projects and private chats

ccdash's strength is that every session of a workspace can find what the
others learned. Sometimes you want the opposite: a project nobody else
should stumble on (a job search, a side contract), a screen at work that
should not show it, or a conversation that leaves nothing behind.

1. [Private projects](#1-private-projects)
2. [Showing them on a device](#2-showing-them-on-a-device)
3. [Private chats](#3-private-chats)
4. [What this is not](#4-what-this-is-not)

## 1. Private projects

Mark a project private on its page: **Projects › the project › Settings ›
Private project**. From then on:

| Who                                   | Sees the private project?                                                                                                                                                                                                                                                           |
| ------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| a session of the project              | yes, and the rest of the workspace too                                                                                                                                                                                                                                              |
| a session of another project, or none | no: `recall` never finds its notes (a link to one is left out), its sessions are not among the "others active", their claims and edits are not mentioned before an edit, `tell_session` cannot reach them, and `claim(project=…)` cannot move a session into it ("no such project") |
| a device that shows private projects  | yes, with a lock beside its name                                                                                                                                                                                                                                                    |
| any other device                      | no: its sessions, notes, history details, worktrees, shells, reports, attachments, Workspace units and the instruction files and skills found in its directory are left out of everything the hub sends; its notifications say only "A private session needs you"                   |
| a machine's desktop (tray, CLI)       | yes, unless the machine is listed under **Settings › Devices › Machines whose desktop leaves private projects out**                                                                                                                                                                 |

What a session of the private project writes stays in it: no
workspace-wide note, no note of another project, no edit to one. Totals
in History and Analytics (time, cost, tokens, models) still count the
project; on a device that does not show it, the details (lanes, prompts,
labels, the per-project rows) are left out.

An instruction file or a skill counts as the project's by where it was
found, not by where its text lies. A link that points into the private
project from elsewhere is not read at all: not one in another project,
and not one at the workspace's root (its `CLAUDE.md`, a rule under its
`.claude/rules`, a skill), which is listed with "a link into a project:
not read" and without a content.

A session belongs to the project when it started in its directory, was
started for it from the panel or with `claude --project <name>`, or you
moved it there on its page. It cannot put itself there, and it cannot get
out: working in another directory, claiming another project, a wake or a
restart of the hub leave it where it is, and a session that comes out of
it (`/clear`, a fork, an agent it starts) is in the project too. Only you
move it, on its page (**Details › Project**).

## 2. Showing them on a device

Each device decides for itself, in **Settings › Devices › Private
projects**:

- **Shows private projects**: on for good on this device (your phone at
  home), off everywhere else. A new device starts with it off, and so does
  the hub's shared token.
- **Show them for a while**: ten minutes, then they are hidden again. Press
  **Shift P** anywhere outside a text field to do the same; the topbar shows
  a chip with the minutes left, and clicking it hides them at once. The
  command palette has it too (type "private").

There is no PIN: this keeps the projects off a screen, it does not lock
anyone out who holds a device's token (see [Security](security.md)).

## 3. Private chats

A private chat keeps nothing once it ends. Start one from the panel with
the **Private chat** switch on the start sheet, or in a terminal:

```sh
claude --private
```

While it runs:

- the hub holds its conversation in memory only, so its page works as
  any other session's (the panel marks it with an eye);
- its files and prompt history lines never travel to the hub or another
  machine;
- it cannot write notes, claim, publish a report or message another
  session, and no session can message it; `recall` works.

When it ends (its process exits, or you stop it), the hub forgets it and
the machine deletes what Claude Code wrote of it: the transcript, subagent
and tool output files, checkpoints, tasks, the plans and pasted texts it
used, its job, and its lines in `~/.claude/history.jsonl`. The hub keeps
one row with its cost, tokens, model and project, so Analytics stay
complete. If the machine went down mid-chat, the collector deletes it at
its next start.

Not deleted: the files the chat changed, Claude Code's own counters in
`~/.claude.json`, and what Anthropic keeps of the conversation under your
account's terms. A private chat cannot be continued: `claude --private`
refuses `--resume` and `--continue`, so a kept session is never deleted
by mistake.

## 4. What this is not

Every session runs as your user. A session of another project can still
`cat` a private project's files or read Claude Code's transcripts on the
disk; ccdash only closes its own channels (the knowledge tools, what it
injects, the panel, notifications, the desktop). It guards against
leaking by accident and against a screen at work, not against a process
that goes looking. The hub keeps its data unencrypted, as before.

A private project's name is still a taken name. A session of another
project that asks for a project of that name (`project_request`) hears
that the name is taken in the workspace, and nothing else; New project
says the same of its directory.
