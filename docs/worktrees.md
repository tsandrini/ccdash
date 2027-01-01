# Worktrees

A git worktree is a second working copy of a repository on its own
branch. Sessions that change a repository in a worktree leave its base
checkout alone, so several of them can work on one repository at the same
time. ccdash makes worktrees for sessions, shows every worktree of the
repositories under your workspaces, and says which session works where.

1. [Making one](#1-making-one)
2. [Removing one](#2-removing-one)
3. [Reviewing and landing](#3-reviewing-and-landing)
4. [What is listed](#4-what-is-listed)
5. [Where it shows](#5-where-it-shows)
6. [Sessions and claims](#6-sessions-and-claims)
7. [Configuration](#7-configuration)
8. [Between machines](#8-between-machines)

## 1. Making one

A worktree belongs to a task: it lives at
`<repository>/.claude/worktrees/<task>` on a branch named after the task.
A piece of work that touches two repositories has a worktree of the same
name in each.

```sh
ccdash worktree new api rate-limits        # from the workspace's directory
ccdash worktree new . rate-limits          # from inside the repository
ccdash worktree new api hotfix --base v2.3 # a new branch from a tag
ccdash worktree list
```

Sessions do the same with the plugin's tools: `worktree_new` (a task, the
project), `worktree_list` and `worktree_remove`. Whoever asks, the same
happens:

- A new branch starts from the repository's `HEAD` (or `--base`); a branch
  that exists under the task's name is checked out as it is, so a feature
  branch can be continued in a worktree.
- The ignored files a checkout needs to run are copied from the base
  checkout: those a `.worktreeinclude` file in the repository names (in
  gitignore syntax, the file Claude Code reads too), else `.env`,
  `.env.*`, `.envrc.local` and `.pre-commit-config.yaml`. Only files git
  ignores are copied, each up to 8 MB.
- direnv is allowed in the worktree when its `.envrc` is the very file the
  base checkout has and direnv allows there. Otherwise the answer says to
  run `direnv allow`.
- The worktree remembers which session had it made.
- A worktree that exists is returned as it is: asking twice is safe.

Dependencies and build output are not copied: install and build in the
worktree as in a fresh clone.

Add `.claude/worktrees/` to your global git ignore so the base checkout
does not list the worktrees as untracked.

To have every starting session told to work this way, turn it on under
Settings › Knowledge; for one workspace or one project only, on the
Settings tab of its page.

## 2. Removing one

```sh
ccdash worktree remove api rate-limits
```

removes the worktree and its branch once nothing would be lost: no
uncommitted file, no new file, no commit the base checkout lacks. Ignored
files (dependencies, build output, the copied `.env`) do not hold it back.
Otherwise it stays and the answer says what it holds.

It also stays, whole, while one of these is true:

| In the worktree                                                 | What to do                                                                       |
| --------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| a process works, runs a program or holds a file                 | end it, or have it asked to end: `ccdash worktree remove api rate-limits --stop` |
| a directory you may not delete (root's, written by a container) | delete it first as its owner: the answer names it                                |
| something is mounted there                                      | unmount it                                                                       |
| a lock (`git worktree lock`, a running Claude Code session)     | `git worktree unlock`, or end the session                                        |

A process whose directory is removed would live on without it and keep its
port. A shell that waits at its prompt does not count. Only your own
processes on Linux are seen: not another user's or a container's, and none
on Windows. `--stop` sends SIGTERM, never SIGKILL; what still runs five
seconds later is named and the worktree stays.

`--discard` removes it with whatever it holds, but ends no process. Both
options are for a person: the command refuses them inside a Claude Code
session, and the plugin's `worktree_remove` has neither. A session ends
what it started itself.

Where worktrees travel between your machines, so does the removal: the
copies on the other machines go too, each once nothing is lost with it
([section 8.1](#81-removing-one-that-travels)).

## 3. Reviewing and landing

A worktree's name in the panel opens its page, the copy on one machine:

- **Changes**: the files it changed and one diff per file (**Collapse
  all** and **Expand all** fold and open them together), from where its
  branch left the base checkout's to its working tree as it is now.
  Committed or not, new files included; ignored files never. The diff is
  read on the worktree's machine when the page asks and is not kept
  anywhere. It is cut at 512 kB, and a new file over 256 kB is listed
  without its content. The list follows the worktree: its machine reports
  about a second after a session's tool ran in it or wrote one of its
  files, and the page reads it again then (it says **live** while a
  session works there). A file that changed between two readings is
  marked with how long ago. Nothing asks on a timer.
- **Try it**: its changes in the repository's own checkout, for what
  already runs there ([section 3.1](#31-trying-it-under-the-dev-server)).
- **Land it**: the commands that commit what is uncommitted, merge the
  branch into the base checkout and remove the worktree. The button in the
  bar opens a shell on the worktree's machine, in the repository, and
  puts the first command at the prompt, unsent: you change the commit
  message and press Enter, then take the next one from the strip above
  ([terminal](terminal.md#3-commands-claude-leaves-you)). ccdash
  itself commits nothing.
- **Remove the worktree**: offered once nothing would be lost with it,
  and for one whose directory is gone. The machine removes it by the
  rules of `ccdash worktree remove`, without `--discard`.

The machine has to be connected: for one that is offline the page shows
its last report and says so.

### 3.1 Trying it under the dev server

A worktree is a second directory: the dev server you already have running
in the repository, with its database and its `.env`, does not see what a
session wrote there. **Try it here** brings the worktree's changes into
the repository's own checkout on that machine:

```sh
ccdash worktree try api rate-limits   # or Try it here in the panel
ccdash worktree back api              # Put it back
```

- The files the worktree changed since its branch left the base
  checkout's (committed or not, new files included, ignored files never)
  are copied over the base checkout's, as **uncommitted changes**. Nothing
  is committed, staged or merged, and the worktree itself is not touched.
- From then on the base checkout **follows the worktree**: every two
  seconds what changed there is copied again, a file the worktree no
  longer changes goes back to what the base checkout's commit has. A dev
  server that watches its files reloads as the session writes.
- **Put it back** restores exactly those files to the base checkout's
  commit and removes the new ones. A worktree that is removed while tried
  takes its files with it.

The base checkout's own work is never written over:

| The base checkout                                        | What happens                                               |
| -------------------------------------------------------- | ---------------------------------------------------------- |
| has changes of its own in a file the worktree changed    | nothing is tried at all; the answer names the files        |
| changed such a file in its commits since the branch left | nothing is tried; bring the worktree up to date first      |
| already has another worktree tried                       | refused: one at a time per repository, put that one back   |
| you edit a tried file there afterwards                   | your edit stays; Put it back leaves that file and names it |
| the worktree later changes a file you have changes in    | that file is left alone, the others follow                 |

A tried worktree carries **tried on \<machine\>** in the list. Its landing
commands start with `ccdash worktree back`, since git merges into no
checkout that holds the same files uncommitted. `ccdash worktree try` and
`back` refuse inside a Claude Code session, and the plugin has no such
tool: what is in your own checkout is yours to decide.

Where the repository itself travels between your machines
([workspace](workspace.md)), the tried files are uncommitted changes of
its checkout like any others: they reach the other machines, and so does
putting them back.

### 3.2 Reviewing with the session

The dock's **Worktree** on a session's page ([the panel](panel.md#the-dock))
shows what the worktree it works in changed, in two ways.

**Beside the chat** it is to glance at while the session works: each file with
what became of it (a green plus is new, a yellow dot changed, a red minus
deleted) and its lines, marked for a moment when it changes. A click opens the
change. Nothing there asks to be ticked off.

**Review** gives it the whole page, to go through before it lands:

- The files stand on the left as a tree of directories that fold, in the
  order of a file manager; the changes have the same order. The field above
  filters both by words of the path (`/`), the three counts under it by what
  became of the file.
- Tick **Seen** on what you looked at (`v` does and goes on to the next). A
  file that changes after that comes back with a dash, and shows only what is
  new in it until you ask for the whole change. **To see**, **Changed since**
  and **Remarks** narrow the list. Beside the chat such a file has a blue dot.
- The tools at the top find a word in all of the changes (`ctrl f`), go from
  change to change (`n`, `p`), put the two sides beside each other, wrap long
  lines, leave out changes of spaces only, and fold every file.
- `j` and `k` go from file to file, `o` opens and folds one, `r` says
  something about it, `esc` leads back beside the chat.
- Lock files and others that programs write are folded until you open them.

**More of a file** than git's three lines around a change, in both: the bar
between two changes shows 20 more lines down or up, its number all of them,
the one at the end the rest of the file. **Show the whole file** in the file's
menu shows every line, **Only the changes** goes back. The file is read from
its machine at that moment and again when it changes, up to 1 MiB; so is one
whose change did not fit into the 512 kB the review starts with.

**Show it in its folder**, in the same menu, opens the file manager with the
file picked, on the machine **Folder** would use (below). For a deleted file it
opens the directory it was in.

**Remarks** can be made in both:

- A click on a line's number says something about that line, the row's menu
  (a right click) about the file. The field is the one you write messages in:
  its markdown, vim keys and pictures.
- They **go with your next message** to the session, as one block with the
  file, the line and the version of the file each was made on. They show
  above the message field, where they can be held back or taken out, and can
  go without a message of their own.
- When the lines a remark is on have changed, it says that it may be
  settled. Once sent it is folded; **Ask again** sends it another time.

**Folder** opens the worktree's directory in the file manager: on the machine
you sit at when a copy of it is there, else on its own. That machine needs a
desktop; what opens it is its `folder.command`, and for a file `folder.file`
([configuration](configuration.md#4-collector-keys)).

A machine whose ccdash is older than protocol 43 gives no single file: there
the bars only say how many lines are left out, and the menu's entry is greyed
and says why.

What you ticked and what you wrote stays with the browser for now: another
device starts the review anew.

## 4. What is listed

Each collector asks git in the repositories of its machine: the
workspace's own directory and the directories directly under it. A
worktree counts whoever made it: ccdash, Claude Code itself
(`claude --worktree`, the `EnterWorktree` tool), or you with
`git worktree add`. Listing only reads. A collector changes a repository
only when you ask it to: a removal ([section 2](#2-removing-one)), Try it
here ([section 3.1](#31-trying-it-under-the-dev-server)), and the sync of
worktrees where it is on ([section 8](#8-between-machines)).

A worktree stays on the machine that made it unless `worktrees.sync` is
on, on the hub and on the machine ([section 8](#8-between-machines)).
Either way the sync of a repository itself carries the base checkout,
not the worktree's files, and never moves or deletes the branch a
worktree has checked out.

For each worktree the panel shows:

| Shown                           | Meaning                                                                     |
| ------------------------------- | --------------------------------------------------------------------------- |
| the name                        | the last component of its path, by convention the task it was made for      |
| `3 changed · 1 new`             | tracked files with uncommitted changes, files git does not track yet        |
| `2 commits to land`             | commits it has that the base checkout has not                               |
| `nothing of its own`            | no uncommitted file and no commit of its own: its content is in the base    |
| `directory gone`                | git still lists it, its directory is missing (`git worktree prune` clears)  |
| the branch, `4 behind main`     | what is checked out, and how far the base checkout has moved on             |
| `changed 2h ago`, the size      | its newest uncommitted file, the bytes on disk with dependencies and builds |
| `locked`                        | locked against removal; a running Claude Code session holds such a lock     |
| `Made for …`                    | the session that had it made through ccdash                                 |
| `tried on <machine>`            | its changes are in the base checkout there now (section 3.1)                |
| a chip per machine              | where its copy there stands in the sync, where worktrees travel (section 8) |
| `<machine> is offline, as of …` | the machine's last report, kept while it is away                            |

## 5. Where it shows

**Worktrees**, in the rail, is the one page for all of them. The bar's
workspaces and machine narrow it. How they add up over time (made, landed,
dropped, how long one lives, per repository) is a section of
[Analytics](panel.md#4-history-and-analytics).

- **By task**: one row per worktree, in the panel's table. Where
  worktrees travel, the copies on the machines are one row with a chip per
  machine (`in step`, `sending`, `waiting`, `kept`, `stays here`,
  `removed`); elsewhere every copy is a row of its own. A row has the
  repository, the branch, what it holds, the sessions around it with their
  state, its last change and its size.
- The search takes words in any order and marks them in the rows.
  **Repository** and **State** (has work, nothing of its own, kept after a
  removal, conflicts, no running session) each take several choices. A
  column header sorts, a second one with Shift; the list is paged; the
  search, the filters, the sorting and the page are in the address.
- On a screen too narrow for every column (a monitor on its side) the
  repository, the sessions and the size move under their neighbours; on a
  phone the rows are cards and the sorting is a menu.
- A row's menu: open it, open its session, **Try it here** or **Put it back**
  (section 3.1), **Land it…** (a shell on its machine with the commands that
  land it, each for you to send), copy those commands, its link or its path,
  **Remove** (only where nothing is lost; it says why not otherwise), and for
  one that travels **Ignore for the sync**, **Let it travel** or **Bring it
  back** (section 8). Ticked rows are removed or ignored together. Where a
  worktree is on several machines, the menu acts on the copy of the machine
  picked in the bar, else the one a session works in, else this machine's.
- **By machine**: what each machine holds (how many, how many with work,
  their size) and how its worktree units stand in the sync. A machine
  lists what needs a look first (conflicts, a kept copy, work to land,
  then the newest change), eight lines until **Show all**, and folds to
  its line of figures; the same search and filters narrow every machine
  at once. Below, the units themselves as Workspace sync › Units lists them.

A **session's page** shows the worktrees the session works in:

- In the chat, a call that made, entered or removed a worktree (the
  plugin's tools, `ccdash worktree`, `git worktree add`, Claude Code's
  `EnterWorktree`) is a card instead of a step: the worktree's name and
  branch, and from then on what it holds now, its last change and where
  it stands between machines.
- The top bar lists them. A name, or a card, opens the worktree in the
  **dock** beside the chat (a sheet over it on a phone): its changed files as
  they change, to review ([section 3.2](#32-reviewing-with-the-session)), with
  **Try it here** and **Land it…** for the worktree. The commands that land
  it are run in the dock's **Terminal** ([terminal](terminal.md)).

Elsewhere:

- **Projects**: the **Worktrees** tab of a project lists that
  repository's, the one of a workspace all of its repositories'.
- **Machines**: a machine's page lists the worktrees on that machine.
- A session that runs inside a worktree carries its name next to the
  branch, and counts for the worktree's repository everywhere: its
  project, History and Analytics.

The list follows the machines: a collector looks again every half minute,
at once after `ccdash worktree`, a tool or the sync made or removed one,
about a second after a session's tool touched a worktree (that
repository alone), and tells the hub when something changed.

## 6. Sessions and claims

A worktree names the sessions seen in it: those that run there, and those
that changed a file in it in their current turn (a session in the
workspace's directory editing `api/.claude/worktrees/rate-limits/src/…`).

Two sessions in two worktrees of one repository hold different copies of
the same files. ccdash treats them as the same place:

- A [claim](knowledge.md) on `src/limits.rs` holds in every worktree of
  the repository: a session about to edit its own copy is told of it.
- A session about to edit a file another session changed in its own copy
  during the last day is told so, with the worktree's name: the two
  copies meet when the branches are merged.

## 7. Configuration

| Key                                   | Default | Meaning                                        |
| ------------------------------------- | ------- | ---------------------------------------------- |
| `worktrees.enable` (collector)        | `true`  | report this machine's worktrees                |
| `worktrees.interval_secs` (collector) | `30`    | how often the repositories are asked           |
| `worktrees.sync` (collector)          | `false` | this machine's worktrees travel, see section 8 |
| `worktrees.sync` (hub)                | `false` | worktrees travel between the machines          |

A repository that has no worktree costs one directory read per round; git
runs only where worktrees exist. Sizes are measured at most every ten
minutes.

## 8. Between machines

With `worktrees.sync` the worktrees of sessions travel: a worktree at
`<repository>/.claude/worktrees/<name>` appears on your other machines a
few seconds after it is made, with its uncommitted files, its staged
state, its HEAD and its branch, and stays in step from then on. What you
edit in it on one machine is in it on the others; the same lines changed
on two machines end as conflict markers and an entry in the panel.

```nix
services.ccdash-hub.worktrees.sync = true;   # NixOS, the hub
services.ccdash.worktrees.sync = true;       # Home Manager, every workstation
```

```toml
# hub and collector config
[worktrees]
sync = true
```

It works in two settings:

- **Next to the workspace sync** (`workspace.enable` on both sides): the
  worktrees of the repositories that are units travel beside them
  ([workspace](workspace.md#2-units)).
- **On its own**, for those who keep their repositories in step
  themselves: nothing but worktrees travels and a base checkout is never
  touched. The repositories are the ones directly under the hub's
  [workspaces](getting-started.md#2-workspaces-and-projects) (and a
  workspace's own directory),
  where they are cloned: a worktree of `app` in the workspace `work` is
  made on another machine in that machine's `work/app`, wherever its
  `work` is. A machine that has no clone there shows the worktree as
  "waiting: no checkout of work/app on this machine" and makes it once
  the clone is there. Commits the worktree stands on that the other
  machine's clone lacks come with it. On the hub each repository with a
  travelling worktree costs one bare copy of its objects, pushed once;
  every worktree after the first adds only what is new in it. A new
  worktree is found within ten seconds.

A worktree's card says where it stands **between machines**: its state
on that machine (`in step`, `sending`, `receiving`, `conflict`, …),
`stays on this machine` for one that does not travel, or
`removed on <machine>, kept here` (section 8.1). Its page (section 3) has
the part **Between machines** while `worktrees.sync` is on on the hub:
where the worktree stands on every machine (in step, behind, waiting for
a checkout), its conflicts with **Keep mine** and **Take theirs**, for
one that does not travel, why, and for one that was removed, the copies
that are left. The rest (history, held snapshots, pausing) is on its
unit's page under Workspace.

What does not travel: dependencies and build output (the directories the
workspace sync never carries, `node_modules`, `target`, …); a new
worktree on another machine gets what `ccdash worktree new` gives one,
the ignored files of that machine's base checkout and direnv where it is
allowed there.

Limits today: a worktree is not put on a branch that another checkout of
the repository has on the receiving machine, or that holds other commits
there, and says so. On Windows without the workspace sync a worktree is
looked at every half minute instead of being watched.

### 8.1 Removing one that travels

A worktree you remove on one machine goes from the others too.

- **What counts as removed.** Git no longer lists the worktree in its
  repository: after `ccdash worktree remove`, the panel's button,
  `git worktree remove` or `git worktree prune`. A directory that was
  merely deleted removes nothing anywhere: that machine shows the
  worktree as missing and the others keep theirs. A repository you delete
  and clone again is no removal either: its worktrees come back.
- **On the other machines** each copy goes by the rule of
  `ccdash worktree remove` without `--discard`, with its branch where
  that is the task's own and merged. That happens within a second or two
  when nothing is lost with it; after the tool call of a session that is
  working there; and for a machine that was off, when it connects again.
- **A copy that holds work stays**: uncommitted files, or commits its
  base checkout lacks. Its card says `removed on <machine>, kept here`,
  its page and `ccdash workspace status` what it holds. It is asked again
  every minute at most and goes once the work is landed or undone.
  `--discard` on one machine never discards a copy on another.
- **Bring it back** on the worktree's page (or under Workspace sync › Units ›
  New directories) undoes the removal while a copy is left: the copies
  travel again and the machine that removed it gets the worktree back.
- Once no machine holds a copy, the hub forgets the worktree and its
  repository. A worktree made under the same name later starts anew. One
  made while a copy of the old one is still kept stays on its machine
  until that copy is gone, then travels.

Two things to know. A worktree removed and made again under its name
within a second or two is taken for the same one on that machine and
shows as "to adopt". And a machine that was forgotten under Machines is
not waited for.
