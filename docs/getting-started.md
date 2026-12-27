# Getting started

What to do once the hub and a collector run
([installation](installation.md)).

1. [A first session](#1-a-first-session)
2. [Workspaces and projects](#2-workspaces-and-projects)
3. [The knowledge tools and skills](#3-the-knowledge-tools-and-skills)
4. [Bringing in what you have](#4-bringing-in-what-you-have)
5. [From the phone](#5-from-the-phone)
6. [Settings worth a look](#6-settings-worth-a-look)

## 1. A first session

Start `claude` in a project as you always do. It shows up on **Now** and
under **Sessions** within a second: working, waiting on a permission prompt,
your turn, or parked when you have not answered for a while. Its page has
the conversation, the shell output, the files it touched and its cost
(with `claudeCode.statusLine.enable`). A permission prompt can be answered
in the terminal or in the panel, whichever comes first.

On a workstation, `ccdash status` lists the machine's sessions as the hub
sees them; `ccdash url` prints the panel's address.

## 2. Workspaces and projects

A **workspace** is a directory on your machines that holds projects. A
**project** is a directory directly under it, a repository clone as a
rule. You make and manage workspaces in the panel, **System ›
Workspaces** (or the plus menu, `c` then `w`):

- **New directory**: type a name and pick what the directory goes in
  (`~/code`; beside your other workspaces unless you say otherwise). It is
  made there on every machine that stays ticked.
- **Existing directory**: walk to a directory a machine has. It becomes
  the workspace as it is, and the directories you tick in it (its git
  repositories are ticked already) become projects. Past sessions that ran
  there belong to it from then on.

A workspace has a name and an identifier. Its **name** is any text, and
you can change it whenever you like. Its **identifier** is its
directory's name, on every machine, and never changes: links, Claude's
tools and old sessions go by it. So a directory whose name can be no
identifier (`Moje projekty`: a space) has to be renamed before it can be
a workspace, and two workspaces cannot both be called `app`.

**Where it is, you say for every machine.** ccdash suggests the same
place on each (`~/code` is `/home/me/code` on one and
`C:\Users\me\code` on another), and the Workspaces page shows what each
machine has there:

| What it says                        | What it means                                                                                                         |
| ----------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| a path, with what is in it          | this is the workspace on that machine                                                                                 |
| there is a directory                | it lies in the same place, and may be anything: **Use it**, say that it is **Elsewhere…**, or **Not on this machine** |
| nothing there                       | **Make it**, or say that it is, or goes, **Elsewhere…**                                                               |
| the directory is gone from there    | you moved or deleted it: **Find it…**, or make a new one                                                              |
| not connected: looked at when it is | nothing is known yet; **Make it when it connects** makes one only where nothing is                                    |
| not on this machine                 | you left the machine out; **Use it here after all** asks it again                                                     |

A directory that turns up on another machine is never taken in without
your word, since its sessions would share the workspace's notes. The one
exception is the [workspace sync](workspace.md): what it keeps the same
on two machines is the same workspace on both, so nothing is asked.

A project lies in its workspace on every machine, under its own name. New
project asks the machines the same way ([panel](panel.md#3-projects)):
one makes it, and it comes to the others with the workspace sync, or with
your `git clone` where the sync is off. Notes, issues and sessions are
shared either way; only the files differ.

- Workspaces neither overlap nor lie in one another.
- Memories, issues, progress, documents and reports belong to a workspace,
  and to a project of it or to the whole workspace. Every session of the
  workspace shares them, on every machine.
- A session takes its project from the directory it runs in. At the
  workspace root, name it: `/ccdash:project shop` in the session, or
  `claude --project shop` to start one (the channel's `claude` wrapper
  takes the flag).
- A session outside every workspace still shows in the panel, but the
  knowledge tools refuse it, and the Now page warns while the hub has no
  workspace at all.
- The machines' paths may differ: a session's workspace is found by its
  own machine's directory. Started or resumed from the panel on another
  machine, a session runs in that machine's directory of the same
  workspace ([sessions](sessions.md#2-resume)).
- A past session stays where it was recorded, also after its directory was
  moved or its workspace deleted.

## 3. The knowledge tools and skills

Every session gets the ccdash plugin (`claudeCode.plugin.enable`, on by
default):

| Tools                       | For                                            |
| --------------------------- | ---------------------------------------------- |
| `recall`                    | search the notes, or read one in full          |
| `remember`, `verify`        | keep a fact, confirm one still holds           |
| `issue_add`, `issue_update` | open work, with a status and a priority        |
| `progress`                  | a dated entry: what landed, what was decided   |
| `doc_write`                 | plans, specs, anything long                    |
| `report_publish`            | an HTML report, kept on the hub                |
| `file_show`                 | a picture, sound, video or text in the chat    |
| `project_request`           | asks you for a project: a directory, a new one |
| `harness_propose`           | proposes a change to an instruction or a skill |
| `claim`, `release`          | tell the other sessions what this one works on |
| `tell_session`              | a message to another running session           |

| Skill             | Does                                                                    |
| ----------------- | ----------------------------------------------------------------------- |
| `/ccdash:wrap-up` | records what the session learned and did, then lets it close (Resolved) |
| `/ccdash:report`  | writes a report in the shared design and publishes it                   |
| `/ccdash:project` | places the session under a project                                      |

At its start a session is told the project's open issues, memories and
recent progress ([knowledge](knowledge.md#3-injections)). Claude uses the
tools more when your `CLAUDE.md` asks it to, for instance:

```markdown
## Knowledge

Durable knowledge lives in ccdash: `recall` before asking about past
decisions, `remember` facts worth keeping, `issue_add` for work we agree on,
`progress` when something lands.
```

## 4. Bringing in what you have

`ccdash import memory` reads a workspace's `.claude/memory` directory (one
note per file, titled by its `MEMORY.md` line) and sends it to the hub
through this machine's collector; it is safe to repeat:

```sh
ccdash import memory ~/code/.claude/memory
```

Notes kept elsewhere, such as Claude Code's own memory directory, go into
the workspace's `.claude/memory` first. Plans come in with
`ccdash import plan`, and `ccdash export` writes every note back out as
markdown ([knowledge](knowledge.md#6-import-and-export)).

## 5. From the phone

Pair it ([installation](installation.md#6-your-phone)) and leave **Now**
open: prompts are answered inline or from the notification's buttons, a
quick reply or a note for the next prompt goes to a session on your turn,
and **+**, then **Session**, launches one in the background on a machine
you pick. A notification waits 15 s, so a prompt answered at the desk never
sends one ([prompts and notifications](prompts-and-notifications.md)).

## 6. Settings worth a look

- **Settings › Devices**: the paired devices and keys with what each may
  do, one more device by a link, a key for a program.
- **Settings › Notifications**: push on this device, what it is notified
  about, a test.
- **Settings › Composer**: vim keys (off by default), line numbers, quick
  replies and templates, the same on every device.
- **Settings › Appearance**: the size of the panel on this device (smaller
  by default on a phone), light, dark or the system's, and the colour
  schemes.
