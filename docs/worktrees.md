# Worktrees

A git worktree is a second working copy of a repository on its own
branch. Sessions that change a repository in a worktree leave its base
checkout alone, so several of them can work on one repository at the same
time. ccdash shows every worktree of the repositories under your
workspaces: which exist, what is in them and which session works where.

1. [What is listed](#1-what-is-listed)
2. [Where it shows](#2-where-it-shows)
3. [Sessions and claims](#3-sessions-and-claims)
4. [Configuration](#4-configuration)

## 1. What is listed

Each collector asks git in the repositories of its machine: the
workspace's own directory and the directories directly under it. A
worktree counts whoever made it: a session with `git worktree add`, Claude
Code itself (`claude --worktree`, the `EnterWorktree` tool), or you by
hand. The collector only reads; it never changes a repository.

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
| `<machine> is offline, as of …` | the machine's last report, kept while it is away                            |

Sessions started from the panel run in the workspace's directory. By
convention a session's worktree lives at
`<repository>/.claude/worktrees/<task>`:

```sh
cd ~/work/acme/api
git worktree add .claude/worktrees/rate-limits -b rate-limits
```

Add `.claude/worktrees/` to your global git ignore so the base checkout
does not list them as untracked.

## 2. Where it shows

- **Projects**: the **Worktrees** tab of a project lists that
  repository's, the one of a workspace all of its repositories'.
- **Machines**: a machine's page lists the worktrees on that machine.
- A session that runs inside a worktree carries its name next to the
  branch, and counts for the worktree's repository everywhere: its
  project, History and Analytics.

The list follows the machines: a collector looks again every half minute
and tells the hub when something changed.

## 3. Sessions and claims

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

## 4. Configuration

| Key (collector)           | Default | Meaning                              |
| ------------------------- | ------- | ------------------------------------ |
| `worktrees.enable`        | `true`  | report this machine's worktrees      |
| `worktrees.interval_secs` | `30`    | how often the repositories are asked |

A repository that has no worktree costs one directory read per round; git
runs only where worktrees exist. Sizes are measured at most every ten
minutes.
