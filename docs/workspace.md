# The workspace on every machine (workspace sync)

With the workspace sync on, the workspace root (`workspace.root`, such as
`~/code`: every git repository and plain directory under it) behaves like
one directory that happens to be visible on every machine. A file saved on
one machine is on the others within a second; a branch switch, a staged
file and a stash follow; two sessions on two machines editing one
repository collide only where two sessions on one machine would (the same
hunk), and that collision is an ordinary git conflict marker plus an entry
in the panel. Nothing to run by hand.

1. [Turning it on](#1-turning-it-on)
2. [Units](#2-units)
3. [How a change travels](#3-how-a-change-travels)
4. [What stays home](#4-what-stays-home)
5. [Conflicts, held snapshots, diverged branches](#5-conflicts-held-snapshots-diverged-branches)
6. [A new machine, an existing copy](#6-a-new-machine-an-existing-copy)
7. [The Workspace sync area](#7-the-workspace-sync-area)
8. [On the hub](#8-on-the-hub)
9. [Costs](#9-costs)

## 1. Turning it on

```nix
services.ccdash-hub.workspace.enable = true;   # NixOS, the hub
services.ccdash.workspace = {                  # Home Manager, every workstation
  enable = true;
  root = "~/code";                             # no default
  include = [ "work/*" "me/*" ];               # globs on unit ids, empty = everything
  exclude = [ "me/nixpkgs" "*_bkp" ];
};
```

The Home Manager options are the starting configuration: the first
collector to reach a hub without one hands it over, and from then on the
hub owns the configuration and the panel edits it (Workspace sync ›
Configuration). Every machine needs the same user and the same root path.

## 2. Units

A unit is a directory under the root that travels as one git-shaped thing:

| Unit                                           | Example                                       | How                                                                                              |
| ---------------------------------------------- | --------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| a repository at unit depth (`<bundle>/<repo>`) | `tsandrini/ccdash`                            | its own `.git`                                                                                   |
| a bundle root that is a repository             | `tsandrini` (with `.claude/`, `meta/`)        | the same; the directories that are units of their own are left out of its tree by pathspec       |
| a repository nested deeper                     | `meteopress/livance/nested`                   | its own unit; the parent leaves the directory alone (an existing gitlink stays as it is)         |
| a plain directory at unit depth                | `meteopress/tmp` (in a bundle without `.git`) | a hidden repository under `$XDG_STATE_HOME/ccdash/workspace/<unit>.git` with `core.worktree` set |
| a session's worktree, with `worktrees.sync`    | `tsandrini/ccdash/.claude/worktrees/fix`      | the worktree's own git directory, `<repository>/.git/worktrees/<name>`; see below                |

**Worktrees.** With `worktrees.sync` on the hub and on a machine, the
worktrees at `<repository>/.claude/worktrees/<name>` of the repositories
that are units travel as units of their own
([worktrees](worktrees.md#1-making-one)). Such a unit carries the
worktree's files, its staged state, its HEAD and the branch it is on, and
nothing else: every other branch, the tags, the stashes and the remotes
stay with the repository's unit. A machine that lacks the worktree makes
it (`git worktree add`, then the snapshot's files and branch, then what
`ccdash worktree new` gives a new one: the ignored files of that machine's
base checkout, direnv where it is allowed there). The repository's
checkout has to be on the machine first; until it is, the unit shows
"waiting: no checkout of … on this machine". A worktree is not put on a
branch another checkout of the repository has there, nor on one that holds
other commits there; the unit says so and waits. A worktree removed on a
machine is removed on the others too, each copy once nothing is lost
with it ([worktrees](worktrees.md#81-removing-one-that-travels)); one
whose directory merely vanished is not made again there ("its directory
is gone from this machine, git still lists the worktree") and the others
keep theirs. A machine without `worktrees.sync` leaves its
worktrees where they are and lists them as not included. Worktrees also
travel without the workspace sync, for repositories you keep in step
yourself: [worktrees](worktrees.md#8-between-machines).

A plain directory inside a bundle-root repository is part of that
repository's unit, not a unit of its own. Dot-directories count. Unit ids
are paths relative to the root, `/`-separated; `include` and `exclude` are
globs on them (`*` spans `/`), `exclude` wins, a per-unit override in the
panel wins over both.

A directory that appears at unit depth and is not configured is **new**:
the collector reports it with its size (working tree plus `.git`, the
never-travelling directories left out); the hub includes it by itself when
it is under the threshold (500 MB, per bundle in the configuration) and
otherwise lists it on the Workspace sync page for a tap (Include or Ignore). A
unit whose directory disappears on one host shows as missing there; the
directory is never deleted elsewhere.

## 3. How a change travels

One inotify instance watches every directory of every unit that is not
ignored (79,592 on a 1.3 M-file workspace, registered in 0.11 s), each
unit's `.git` and its refs, and the root and bundle directories for units
appearing. A new directory is checked with `git check-ignore` before it is
watched, so an `npm install` costs two events. A burst settles for 250 ms
(2 s at most under a steady stream); then the unit's pass runs on one of
four worker threads (a unit is in one pass at a time):

- **Snapshot.** The real index is copied to a temporary one; `git add -A`
  into it (plus `git add -f` for the opted-in ignored paths, with the
  directories of nested units and untracked files over `max_file_mb`
  excluded by pathspec) gives the **work tree**; `write-tree` on another
  copy of the real index gives the **index tree** (the staged state). A
  commit whose tree holds both (`work/`, `index/`) is made on this host's
  chain (`refs/sync/<host>`, the first one off HEAD) with a message
  carrying HEAD, the branch, every branch, tag and remote-tracking ref
  (`refs/remotes/*`: what `git status` compares against, so "ahead by 3"
  reads the same on every machine), the stashes and the empty
  directories. Nothing changed → no commit. The real index is never
  written by a snapshot.
- **Push.** `refs/sync/<host>` goes to the hub's bare repository of the
  unit over git smart HTTP with the collector token, together with the
  branch tips, tags and stashes under `refs/sync-tips/<host>/…` so their
  objects travel. The hub tells the other collectors (`WorkspaceChanged`).
- **Apply** on the other machines, after their own fresh snapshot `L`:
  fetch `refs/sync/<other>` as `S`, `merge-base L S`. `S` already in → nothing.
  `L` is the base → **fast-forward**: `read-tree -u -m` moves the working
  tree to `S`'s, the index becomes `S`'s staged state, HEAD and the
  branches follow, `refs/sync/<me>` becomes `S`. Otherwise **merge**:
  `merge-tree --write-tree` of the two snapshot trees on the base (the
  staged states merge in the same call; a path staged differently on both
  sides ends unstaged), the result is applied the same way and a two-parent
  commit becomes `refs/sync/<me>`, pushed so the other side fast-forwards.
  `read-tree -u -m` refuses when a file changed underneath; the pass ends
  and the next event retries. Files are written through git's atomic
  rename; the executable bit and symlinks travel, mtimes become "now",
  empty directories are recreated.
- **HEAD, branches, stashes.** HEAD and the checked-out branch follow the
  snapshot (rewinds included); every other branch and tag is set to the
  snapshot's value; a branch moved on both sides since the base stays as
  it is here and the other tip is kept under
  `refs/sync/diverged/<host>/<branch>`. Remote-tracking refs follow the
  machine that fetched further; one that moved apart on both sides (the
  remote was rewritten between two fetches) stays as it is here and is
  never shown as diverged, the next `git fetch` settles it. Stashes from
  the snapshot are recreated when missing (`git stash store`).
- **Git at the same time.** An apply writes only what it changes. It moves
  or deletes a branch only while that branch is where `L` saw it, and
  leaves HEAD, the index and the files alone when nothing about them
  changes. So a commit, a merge or a new branch made here in the meantime
  stays, and the next snapshot tells the others. When both changed the same
  branch, the pass ends and tries again with a fresh snapshot.
- **Branches under a worktree.** A branch that a linked worktree of the
  repository has checked out belongs to that worktree, whose files stand
  on it: an apply neither moves nor deletes it. Until this copy holds what
  the others say of the branch, its snapshots repeat their value instead
  of its own, so the machine that moved the branch is not handed the old
  tip back, and two machines with a worktree on one branch do not take
  turns. Commits made in the worktree travel as before when they build on
  what the others have. A branch deleted elsewhere while a worktree has it
  here stays, and comes back there. Once the worktree is gone, the next
  apply moves the branch when it was only behind; with commits of its own
  it stays and the other tip is kept under
  `refs/sync/diverged/<host>/<branch>`. One case cannot be followed:
  another machine's checkout switching to a branch a worktree has checked
  out here. The unit fails with "navi switched to fix, which the worktree
  … has checked out here" until one of the two lets go of the branch. A
  worktree's own files travel only as a unit of their own (`worktrees.sync`,
  section 2); a repository's snapshot leaves the directories of its
  worktrees out, ignored or not. It also leaves out the instructions and
  skills ccdash writes itself under `.claude`, which each machine has
  from the hub ([panel](panel.md#5-machines-workspaces-and-the-syncs)).
- **Remotes and upstreams.** A repository's snapshot also carries its
  remotes (`remote.<name>.url`, `pushurl`, `fetch`, `push`) and branch
  upstreams (`branch.<name>.remote`, `merge`, `pushRemote`); nothing else
  from `.git/config` travels. A remote whose URL holds a password or a
  token (`https://user:token@…`, or any user in an `http(s)` URL) stays
  home, and so does every upstream naming it. The other machines only
  add: a remote, or a branch's upstream, they lack entirely is written;
  one they have in any form is never changed or removed, so two machines
  may keep different URLs for good. A unit created from the hub fetches
  and pushes like the copy it came from. A changed remote alone makes no
  snapshot (two machines that disagree on a URL would take turns for
  ever): it rides along with the next one, or with
  `ccdash workspace resync`. A resync also adds what the other machines'
  snapshots on the hub carry and this copy lacks: run it once on every
  machine after the update that made remotes travel (older snapshots
  carry none), or after another git held `config.lock` during an apply.

Every git call the collector makes runs with `core.excludesFile` set to
the never-travelling list, `core.hooksPath` pointing at an empty directory
(a `pre-push` hook would otherwise run on every sync push), `gc.auto` off,
no credential helpers, no prompts, stdin closed, a timeout, and the hub
token in `GIT_CONFIG_*` environment variables, never on the command line.
Nothing is written into a repository's configuration but the remotes and
upstreams it lacks (above).

Left alone until done: units with `index.lock`, a merge, rebase, cherry-pick
or bisect in progress; applies while a live Claude Code session's tool call
is in flight on this host (PreToolUse without PostToolUse, stale after 10
minutes). Safety nets: a sweep of every unit at start, after an inotify
overflow and every 30 minutes; every unit's remote refs fetched every 5
minutes. Hub down: nothing moves, work continues, the next connection
merges.

## 4. What stays home

- **Never, whatever the configuration** (`always_exclude`, by directory
  name anywhere): `node_modules`, `.venv`, `venv`, `.direnv`, `.devenv`,
  `target`, `result`, `result-*`, `__pycache__`, `.cache`. Store symlinks
  point into another machine's `/nix/store`; build trees are rewritten by
  every build.
- **Opted in** (`sync_ignored`, per configuration, bundle or unit; the
  Workspace sync page's unit view lists the ignored directories present with
  their size and a switch each): gitignored files and directories that
  travel anyway, by default `.env`, `.env.*`, `.envrc.local`. A
  `node_modules` can be carried this way (measured: 38k files hashed in
  2 s the first time, 81 MB on the hub, 0.7 s per quiet pass afterwards).
- **Quiescent** (the default for anything under `.devenv/state`, a flag on
  any `sync_ignored` entry): snapshotted only while no process on this host
  holds a file under it open (`/proc/*/fd`), and written only under the
  same condition; otherwise the unit shows "waiting: postgres holds … open"
  and the directory keeps its content while everything else in the unit
  moves on. The snapshot still carries the other machine's version, and
  the directory catches up within 15 seconds of the process letting go.
  A dev database travels when its server is down, never under a live one.
- Untracked files above `max_file_mb` (64) are skipped and listed.
- `refs/sync/*` and `refs/sync-tips/*` are visible in `git log --all` and
  `for-each-ref`, like remote-tracking refs.

## 5. Conflicts, held snapshots, diverged branches

- **Text conflict**: the file gets standard markers, every other file
  merges clean, and the hub records the conflict with both blobs. It is
  open until the markers are gone (the next snapshot notices) or the
  panel's **Keep mine** / **Take theirs** writes one side. **Dismiss**
  hides the entry. A unit (or the whole configuration) can choose
  `set_aside` instead: the local version stays and the other side is only
  on the hub.

  The markers read the same on every machine: the two versions stand in
  the order of their content's ids and each is named by the first eight
  digits of its id (`<<<<<<< 588f6e1b` … `>>>>>>> e0c21f0e`), not by who
  merged. The panel's entry says which id is which machine's. That is
  what lets three machines agree: each merges on its own before it sees
  another's merge, and since all three write the same file they settle
  on one snapshot with one set of markers (three snapshots in all: the
  two edits and one merge). Three machines changing the same lines in the
  same moment still end with markers inside markers (2 to 15 sets in test
  runs), within a second or two.

- **Binary conflict**: the local version stays; the other blob is on the
  hub, shown and chosen in the panel.
- **Held snapshot**: a snapshot that would add or delete more than 2,000
  files, or a fifth of a unit with at least 100 tracked files, in one
  settle does not travel. The unit shows held with the numbers, a push
  notification asks, and the panel's **Apply** pushes it as it is while
  **Drop** puts the working tree back to the previous snapshot. The guard
  against a generator writing into the tree and against an accidental
  `rm -rf`.
- **Diverged branch**: `main` committed on two hosts within one window. The
  local branch stays, the other tip is `refs/sync/diverged/<host>/main`,
  the unit view shows both for you to merge or rebase by hand; the working
  trees still merge. The same is shown for a branch committed to in a
  worktree here while another machine moved it, once that worktree is gone.

## 6. A new machine, an existing copy

- **Init** (a machine without the workspace): once the collector connects,
  every unit the hub has and this machine lacks is created (an empty
  repository fast-forwarded to the newest snapshot, branches, HEAD and
  staged state included), in parallel, under the same resource limits.
  `ccdash workspace init` does the same now and `ccdash workspace status`
  follows it. An 800 MB history takes 20 s on the LAN and 80 s over the
  tunnel.
- **Adopt** (a machine with its own copy of the workspace): a unit that
  exists here and already has snapshots on the hub from another machine is
  not touched until you say so — it shows as "to adopt" with the hint; so
  does a copy whose first snapshot never reached the hub.
  `ccdash workspace adopt [unit]` (or **Adopt here** on the unit view)
  takes the first snapshot and merges it with the hub's latest: a
  repository merges on the commit both copies share (edits since then from
  both sides, a deletion stays deleted, the same lines changed on both
  sides end as markers), a plain directory has no common base and merges
  as a union. When one copy is simply older than the other, merge nothing:
  `--prefer hub` makes this copy exactly the hub's content (its own branch
  tips are kept under `refs/sync/diverged/<this machine>/…` when they are
  not behind), `--prefer mine` makes the hub's content exactly this copy's
  and the other machines fast-forward to it. Measured on a 219-unit copy:
  2.5–4 minutes, 33–42 real merges, one genuine conflict.
- A unit that exists only here with nothing on the hub is seeded without a
  question.

```sh
ccdash workspace status [unit] [--json]   # every unit's state on this machine
ccdash workspace resync [unit]            # fetch and snapshot again, remotes and upstreams included
ccdash workspace init                     # create what the hub has and this machine lacks
ccdash workspace adopt [unit] [--prefer mine|hub]   # copies that exist on both sides: merge, or one side wins
```

## 7. The Workspace sync area

Sections, as tabs:

- **Overview**: the tiles (units and how many are in step everywhere,
  machines connected and the slowest link's round trip, what needs you,
  what the hub holds and what landed today, the last day's traffic and
  CPU), what needs you (held snapshots with Apply and Drop, conflicts
  with both versions and Keep mine / Take theirs / Dismiss, new
  directories over the threshold with Include and Ignore — or one quiet
  line), the machines in a line each with **Resync**, the last 24 hours
  of traffic per machine, the units that changed last.
- **Units**: a table that sorts by its columns (unit, kind, state, size,
  pushes, last push), a search over unit ids, states and details, filters
  (needs you, conflicts, held, failing, to adopt, moving, paused, changed
  today), and one compact chip per machine with the state as its colour
  (the full state when the bar picks one machine); the new directories;
  the held snapshots; the conflicts. A unit opens its page (`/workspace/unit/<unit>`):
  the state on every machine with the snapshot id and the last pass,
  diverged branches, its conflicts, the ignored directories present with a
  switch each, overrides (size limit, conflict shape, pause, exclude) and
  the snapshot history (host, time, files changed, branch, merges).
- **Machines**: a card per collector — the link (connected since, the
  round trip of the hub's WebSocket ping), the collector (root, units, in
  step, moving, a seed's progress, errors), traffic today and over seven
  days (bytes up and down, requests, the mean push time, failures), the
  large transfers' throughput (median and best rate of transfers over
  64 kB: the uplink question), today's cost (CPU seconds and the share of
  one core, passes, git calls, disk I/O), what is resident now and how many
  watches are held. Below, bytes per hour per machine and every large
  transfer of the week with its rate.
- **Statistics** (the range in the bar, a year back at most): a
  per-machine table (pushes,
  fetches, bytes, CPU, share of one core, disk I/O, peak resident set,
  failures), traffic and pushes per bucket stacked by machine, CPU seconds
  per bucket, the collectors' peak resident set, the hub's largest
  repositories, conflicts per bucket. Hourly buckets up to three days,
  daily beyond.
- **Configuration**: the rules, open: include and exclude globs as rows
  with a match count each ("8 units", "matches nothing"); the
  never-travelling names with what each keeps home ("node_modules: 12 GB in
  31 units"); the paths that travel although ignored with the quiescent
  flag; depth, the size caps, the conflict shape, the per-bundle
  thresholds. The hub previews a draft as you type (the decision shown for
  every directory is the hub's own), and says how many units would start
  or stop travelling before you save. Then **Coverage**: per machine, what
  the root holds, what travels and what stays home; the never-travelling
  names by what they keep home; every directory at unit depth that does
  not travel with its size and why (excluded by `*_bkp`, matched by no
  include glob, over the threshold, ignored by you, a linked worktree that
  cannot travel), with Include and Ignore; the gitignored directories
  inside travelling units, largest first.
- The bar's workspace and host filters apply: a workspace is a bundle
  here, so picking one shows that bundle's units, new directories, held
  snapshots and conflicts; picking a machine shows its column alone.
- Push notifications: a held snapshot, a conflict, a new directory over the
  threshold, a unit failing for more than 10 minutes — each a kind a
  device can mute in Settings ([notifications](prompts-and-notifications.md#2-notifications-web-push)).

## 8. On the hub

One bare repository per unit under `sync.dir/workspace/<unit>.git`
(`/var/lib/ccdash-hub/claude/workspace/` with the NixOS module, which puts
restic over it), created on the first push with `http.receivepack`,
`receive.shallowUpdate` (69 of 219 real units are shallow clones), `gc.auto`
off and a shared `pre-receive` guard. The smart HTTP routes
`/git/<unit>.git/{info/refs,git-upload-pack,git-receive-pack}` take the
collector tokens and spawn `git http-backend` as CGI with the body streamed
both ways; the NixOS module's nginx location has `client_max_body_size 0`
and `proxy_request_buffering off`.

The guard makes merges compare-and-swap: a push to `refs/sync/<host>` of a
commit with more than one parent is accepted only if every extra parent is
the current tip of another host's ref; otherwise it is refused with the
tips, the collector fetches and merges again, and since identical inputs
give identical trees the second round converges: a conflict's text is
the same whoever merged (section 5), and a host whose merge commit was
refused takes over another host's snapshot of the same content instead
of waiting for the others to come over to a commit only it holds.
Without the guard three hosts merging the same pair at once re-triggered
one conflict eight times. Plain snapshots are never refused.

Tables: `workspace_units` (unit, bundle, kind, state, size, version),
`workspace_refs` (host → snapshot per unit), `workspace_conflicts`,
`workspace_events` (pushes with their bytes, the growth), `workspace_config`
(the one configuration, versioned), `workspace_seen` (what each host sees at
unit depth, with the bytes under each never-travelling name and why a
directory cannot be a unit), `workspace_traffic` (per host, hour and
direction: requests, bytes in and out, time, failures), `workspace_cost`
(per host and hour: the sync's CPU, git's CPU, calls, disk I/O, passes,
snapshots, pushes, fetches, failures, the peak resident set, the watches),
`workspace_transfers` (the last 300 transfers over 64 kB). `ccdash gc` runs
`git gc --quiet` over every repository; the module's timer runs it nightly
at 03:30. Snapshot history is kept whole for now; retention is a later knob;
traffic and cost rows are kept for a year.

A worktree's repository (`<repository>/.claude/worktrees/<name>.git`
next to `<repository>.git`) borrows its repository's objects through
`objects/info/alternates`, so a worktree's first push holds only what is
new in it (4 objects against the repository's 59 in a test run). A
repository others borrow from is packed by `ccdash gc` but never pruned:
what it no longer reaches itself may be what a worktree's history stands
on. A worktree's chain of snapshots is `refs/sync/<host>` on the hub
like any unit's; on the machines it is `refs/worktree/sync/<host>`, a
ref only that worktree has, which goes when the worktree does.

A worktree removed on a machine leaves the setup at once and is kept as
`removed` (`workspace_units.removed_by`, `removed_at`) while a machine
may hold a copy: `workspace_removed` has one row per such machine, with
why its copy stays once it said so. Those are the machines that had a
chain in the worktree's repository or offered a worktree at its place.
Each answers in its unit reports (`removed`: nothing of it here, `kept`:
the copy stays); when the last row is gone the hub drops the unit, its
refs, its repository and what the hosts kept for it in the repository's
store (`refs/sync-tips/<host>/store/<name>`). On a machine, a file per
worktree under `<repository>/.git/ccdash-synced-worktrees/` notes that
this checkout had the worktree in step: only then does a missing
registration count as a removal.

The collector resolves the hub's name once per link (and again five
minutes later, or after a reconnect) and hands every git call the address
as `http.curloptResolve`, so an adopt burst makes no DNS lookups and pushes
keep working while the resolver is unhappy (the last answer stands).

```toml
# hub config
[workspace]
enable = true
# [worktrees]
# sync = true      # worktrees travel as units

# collector config
# [worktrees]
# sync = true      # this machine's worktrees travel, and the others' are made here
[workspace]
enable = true
root = "~/code"
# depth = 2
# include = ["tsandrini/*"]
# exclude = ["tsandrini/nixpkgs"]
# always_exclude = ["node_modules", ".venv", "venv", ".direnv", ".devenv", "target", "result", "result-*", "__pycache__", ".cache"]
# sync_ignored = [".env", ".env.*", ".envrc.local"]
# max_file_mb = 64
# auto_include_mb = 500
```

## 9. Costs

Every collector counts what the sync costs it: the CPU time of its own
threads (`RUSAGE_THREAD` per job) and of every git process it ran (reaped
with `wait4`: CPU, block I/O, peak resident set), the passes, snapshots,
pushes and fetches with their wall time, failures, plus its resident set
and the inotify watches it holds. The hub folds the deltas into hourly
rows per machine (a restarted collector's counters are the delta); the
smart HTTP route records every request's bytes, time and outcome per
machine and hour, and the transfers over 64 kB on their own. The Machines
and Statistics sections show them; `ccdash workspace status --json` prints
the live counters under `cost`.

Measured on the real fleet (`meta/plans/workspace-sync/research.md` in the
owner's workspace) with the collector's unit at `CPUWeight=20`,
`IOWeight=20`, `Nice=10`, which the Home Manager module sets: idle 0.04 %
of one core on the busiest workstation, under 1 % during real work (120
edits, a vite dev server, an `npm install` of 38k files, 9k files written
into an ignored `target/`), 26 MiB resident; the Pi hub at 2–4 % of one
core while three machines work, 1.1–1.25 cores only during a seed. End to
end: a one-line edit lands on the other machine in ~50 ms over the LAN and
~170 ms over WireGuard. A seed of 219 units (13 GB) takes about 4 minutes;
an adoption reads the copy once (12–17 GB) and takes 2.5–4 minutes.
