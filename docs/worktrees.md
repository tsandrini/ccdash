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

To have every starting session told to work this way, set
`knowledge.worktrees = true` on the hub.

## 2. Removing one

```sh
ccdash worktree remove api rate-limits
```

removes the worktree and its branch once nothing would be lost: no
uncommitted file, no new file, no commit the base checkout lacks. Ignored
files (dependencies, build output, the copied `.env`) do not hold it back.
Otherwise it stays and the answer says what it holds.

`--discard` removes it with whatever it holds. That is for a person: the
command refuses it inside a Claude Code session, and the plugin's
`worktree_remove` has no such option.

## 3. Reviewing and landing

A worktree's name in the panel opens its page:

- **Changes**: the files it changed and one diff per file, from where its
  branch left the base checkout's to its working tree as it is now.
  Committed or not, new files included; ignored files never. The diff is
  read on the worktree's machine when the page asks and is not kept
  anywhere. It is cut at 512 kB, and a new file over 256 kB is listed
  without its content.
- **Land it**: the commands that commit what is uncommitted, merge the
  branch into the base checkout and remove the worktree, to copy into a
  terminal. ccdash itself commits nothing.
- **Remove the worktree**: offered once nothing would be lost with it,
  and for one whose directory is gone. The machine removes it by the
  rules of `ccdash worktree remove`, without `--discard`.

The machine has to be connected: for one that is offline the page shows
its last report and says so.

## 4. What is listed

Each collector asks git in the repositories of its machine: the
workspace's own directory and the directories directly under it. A
worktree counts whoever made it: ccdash, Claude Code itself
(`claude --worktree`, the `EnterWorktree` tool), or you with
`git worktree add`. The collector only reads; it never changes a
repository.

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
| `<machine> is offline, as of …` | the machine's last report, kept while it is away                            |

## 5. Where it shows

- **Projects**: the **Worktrees** tab of a project lists that
  repository's, the one of a workspace all of its repositories'. A name
  opens the worktree's page.
- **Machines**: a machine's page lists the worktrees on that machine.
- A session that runs inside a worktree carries its name next to the
  branch, and counts for the worktree's repository everywhere: its
  project, History and Analytics.

The list follows the machines: a collector looks again every half minute,
at once after `ccdash worktree` or a tool made or removed one, and tells
the hub when something changed.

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

| Key                                   | Default | Meaning                                          |
| ------------------------------------- | ------- | ------------------------------------------------ |
| `worktrees.enable` (collector)        | `true`  | report this machine's worktrees                  |
| `worktrees.interval_secs` (collector) | `30`    | how often the repositories are asked             |
| `worktrees.sync` (collector)          | `false` | this machine's worktrees travel, see section 8   |
| `worktrees.sync` (hub)                | `false` | worktrees travel between the machines            |
| `knowledge.worktrees` (hub)           | `false` | tell every starting session to work in worktrees |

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

A worktree's page (section 3) has a part **Between machines** while
`worktrees.sync` is on on the hub: where the worktree stands on every
machine (in step, behind, waiting for a checkout, removed there), its
conflicts with **Keep mine** and **Take theirs**, and, for one that does
not travel, why. The rest (history, held snapshots, pausing) is on its
unit's page under Workspace.

What does not travel: dependencies and build output (the directories the
workspace sync never carries, `node_modules`, `target`, …); a new
worktree on another machine gets what `ccdash worktree new` gives one,
the ignored files of that machine's base checkout and direnv where it is
allowed there.

Limits today: a worktree removed on one machine stays on the others
(there it is yours to remove), and is not made again where it was
removed; a worktree is not put on a branch that another checkout of the
repository has on the receiving machine, or that holds other commits
there, and says so. On Windows without the workspace sync a worktree is
looked at every half minute instead of being watched.
