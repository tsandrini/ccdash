# Security

Anyone holding a panel token can read your sessions, answer their prompts,
start and stop sessions in your projects and, with the channel, prompt
them. They can also lock or suspend the machines that allow it
(`power.lock`, `power.suspend`) and wake machines over the LAN, and on a
machine that keeps shells (`shells.enable`) they have a shell as your user
([terminal](terminal.md#8-security)). Treat a token like an SSH key and
keep the hub on your LAN or VPN. That is a token that may do everything,
as a paired device's is unless its link said otherwise; a device or a
key can be given less ([what a token may do](#3-what-a-token-may-do))
and held to some workspaces ([what a token sees](#4-what-a-token-sees)).

1. [Tokens](#1-tokens)
2. [Pairing a device](#2-pairing-a-device)
3. [What a token may do](#3-what-a-token-may-do)
4. [What a token sees](#4-what-a-token-sees)
5. [What reaches the hub](#5-what-reaches-the-hub)

A [private project](private.md) is left out of what the hub sends to a
device that does not show it; that keeps it off a screen, it is no
lock: any device can turn showing on for itself.

## 1. Tokens

| Token            | Held by                             | Checked as                                                                                                 |
| ---------------- | ----------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| bootstrap        | `tokenFile` on the hub              | compared in constant time                                                                                  |
| device           | each paired browser                 | random, stored as SHA-256, revocable                                                                       |
| key              | a program (a script, a server)      | `ccd_` and random bytes, shown once, stored as SHA-256, revocable, with an expiry when given one           |
| collector        | each workstation (`collectors`)     | names the machine; only `/collect`, `/sync/`, `/git/`, the report upload and the attachment routes take it |
| notification key | one prompt's buttons, on one device | made for that device from the prompt's own secret (HMAC), checked against its token at every press         |
| view link        | one report's frame                  | HMAC-signed, an hour, key drawn at start ([reports](reports.md#6-security))                                |
| attachment link  | one attached file                   | HMAC-signed, six hours, key drawn at start                                                                 |
| terminal ticket  | one terminal's socket               | HMAC-signed, thirty seconds, taken once, key drawn at start                                                |

Rotating `tokenFile` (and restarting the hub) signs out only the devices
still on the bootstrap token.

## 2. Pairing a device

```sh
sudo -u ccdash ccdash url --hub --config /etc/ccdash/hub.toml --qr
```

or Settings › Devices › New link on a paired browser: a name for the
device, what it may do (everything, unless picked otherwise; section 3)
and the workspaces it sees (all of them, unless picked otherwise;
section 4). Every link carries a token minted for that one device: good
for an hour until the link is opened, then for as long as the device
keeps it. The link and its QR code are shown once.

Settings › Devices lists them with their browser and last use, what each
may do, what it sees and whether it works; rename one with its pencil,
change what it may do and sees, or revoke it to sign it out at its next
request and end its push notifications. A device still on the bootstrap
token sees "shared token" there and can take one of its own.

## 3. What a token may do

Every route of the API names one permission, and a token passes only
with it. A token holds a preset or a set of permissions of its own:

| Preset      | Holds                                                                                                |
| ----------- | ---------------------------------------------------------------------------------------------------- |
| `owner`     | everything, also what is added later                                                                 |
| `observer`  | every permission ending in `:read`, and `push:manage`: it looks and is notified, and changes nothing |
| `read-only` | every permission ending in `:read`: it looks, and changes nothing                                    |

The bootstrap token is an owner, and so is a paired device unless its
link was made with less. A **key** is for a program rather than a
browser: Settings › Devices › New key gives it a name, what it may do
(read-only, unless picked otherwise) and a life (a day to a year, or
until it is revoked), and shows it once; the hub keeps its hash.

**What a token may do is a choice the dialog shows**: "Owner",
"Observer", "Read-only" or "A set of its own", with every permission
listed under it (as a tree or grouped by what it is about, searchable;
the marks of the table below beside what reaches further). A preset follows the
catalogue: a permission added to it later is the token's too. A set of
its own stays as picked. A permission the one who makes the token does
not hold is shown and cannot be picked, and a preset it does not hold in
full cannot be chosen: a token hands out only what it holds.

A token's row shows its grant (a click lists it), the workspaces it is
held to ("sees only acme") and whether it works: "ends in N days" from a
week before a key's end, "ended" for a key past its expiry, "link not
opened" for a device whose link waits. "Change what it may do" opens the
same choice and the workspaces, with what would be added and taken
away counted against what is saved; "Renew" gives a key a new life from
now. A key past its expiry stays on the list for a week, to be renewed
(it works again, with the secret it has) or revoked; then the hub drops
it. Of a device or key that made or decided something that is still there,
the name is kept and nothing else, so that a list can say who it was
([who did it](database.md#10-who-did-it)). Lowering what this device's own
token may do cannot be undone from that device, and the dialog says so
before it saves.

The same through the API: `POST /api/v1/tokens` takes a `"label"`,
`"kind": "key"` for a key, a `"preset"` or `"codes": […]`, and a key's
`"expires_in_days"`. `PATCH /api/v1/tokens/{id}` changes what a token
holds (a `"preset"` or `"codes"`, a `"label"`, or both).
`POST /api/v1/tokens/{id}/renew` gives a key a new life
(`"expires_in_days"`, 1 to 3650 counted from now; without it the key
lives until it is revoked); a device's token does not expire and takes no
renewal. `GET /api/v1/tokens` lists the devices and keys, a key past its
expiry with `"ended": true` while its row is kept (a pairing link past
its hour is not listed), and `GET /api/v1/me` tells a token what it is
and holds. Any token ends itself with `DELETE /api/v1/me`, which needs no
permission: that is Settings › Devices › Sign out. The hub's configured
token is not ended there (409): it is the one in `http.token_file`.

| Permission          | Lets a token                                                                                                                                                                            | Mark |
| ------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---- |
| `sessions:read`     | See sessions with their conversations, the machines, past sessions and history                                                                                                          |      |
| `sessions:reply`    | Send prompts and messages to sessions, and write their drafts                                                                                                                           | more |
| `sessions:answer`   | Answer a session's permission prompts and questions                                                                                                                                     | more |
| `sessions:stop`     | Stop and interrupt sessions                                                                                                                                                             |      |
| `sessions:manage`   | Rename sessions, set their project, mark them resolved, forget them, open them on their machine                                                                                         |      |
| `sessions:launch`   | Start sessions on a machine                                                                                                                                                             | more |
| `shells:read`       | See the shells kept on the machines                                                                                                                                                     |      |
| `shells:use`        | Open, attach, name and end shells on the machines                                                                                                                                       | more |
| `worktrees:read`    | See the machines' worktrees and what they change                                                                                                                                        |      |
| `worktrees:manage`  | Remove worktrees, try them in their base checkout and take that back                                                                                                                    | more |
| `machines:power`    | Suspend, lock and wake machines                                                                                                                                                         |      |
| `machines:forget`   | Drop an offline machine from the list                                                                                                                                                   |      |
| `notes:read`        | Read notes, the projects' boards, the graph and reports                                                                                                                                 |      |
| `notes:write`       | Write, verify and remove notes; notes are put into sessions at their start                                                                                                              | care |
| `projects:manage`   | Make, add, rename, remove and restore projects with their directories, download them, and answer a session that asks for one                                                            | more |
| `workspaces:manage` | Make, rename, archive, restore and delete workspaces, say which directory each is on a machine, and look at the machines' directories for it; never for a token held to some workspaces | more |
| `harness:read`      | See Claude Code's instructions and skills as the hub keeps them, with every version, and the ones the machines have on disk                                                             |      |
| `harness:write`     | Propose instructions and skills, and changes to them, as drafts; a draft reaches no machine                                                                                             |      |
| `harness:publish`   | Publish, reject and remove instructions and skills; what is published is loaded by every Claude session on every machine and can make them run commands                                 | more |
| `attachments:read`  | See and open the files of the chats                                                                                                                                                     |      |
| `attachments:write` | Attach files, pin and remove them, have recordings put into words                                                                                                                       |      |
| `analytics:read`    | See usage, limits and what the store keeps                                                                                                                                              |      |
| `sync:read`         | See how the machines' copies of Claude Code's state stand                                                                                                                               |      |
| `sync:manage`       | Resync a machine's state and settle its conflicts                                                                                                                                       |      |
| `workspace:read`    | See the workspace sync: units, machines, history and conflicts                                                                                                                          |      |
| `workspace:manage`  | Change the workspace sync's configuration and units, settle what it holds                                                                                                               | more |
| `devices:read`      | See the devices and keys, and which of them get notifications                                                                                                                           |      |
| `devices:manage`    | Pair devices and make keys, rename and revoke them                                                                                                                                      | more |
| `settings:read`     | Read the shared settings                                                                                                                                                                |      |
| `settings:write`    | Change the shared settings, also which projects are private                                                                                                                             | care |
| `private:view`      | Show private projects on this device                                                                                                                                                    | care |
| `push:manage`       | Get notifications on this device: of what it sees, with the buttons its other permissions allow                                                                                         |      |

- **more**: with it a token reaches further than the line says. A prompt
  or an answer makes a session run what it likes, a shell is your user,
  a published instruction or skill is read by every session as if you
  had written it, and whoever makes tokens or changes what is synced
  widens what there is to hold.
- **care**: it reads or changes what not every holder should: what is
  put into every session, the settings, the private projects.
- A refused request answers 403 with what is missing
  (`{"message", "required", "missing"}`) before anything is done, and the
  panel shows the message where the action's error goes: "this key may
  not do that: missing sessions:stop". The hub's log has every refusal at
  `info`, with the token's id and label and never its secret.
- A token hands out only what it holds: one with `devices:manage` that
  asks for a token with more, or to give a token more, is refused the
  same way. It changes, renews and revokes only a token it could have
  made, one whose permissions are all among its own: a token that holds
  more is out of its reach (403, naming what the caller lacks of it; to a
  caller without `devices:read` that tells part of what the other holds).
- When what a token holds changes, its live stream ends as at a revoke,
  and the panel asks again what it may do.
- Who wrote, published, rejected, withdrew or removed something of the
  harness is answered as the token's id (null for the hub's own token).
  The token's label is among the devices' data: it is answered to a
  caller with `devices:read`, and is null to any other. A session's id
  and a machine's name are answered to whoever sees the entry.
- What waits on a decision is bounded: an entry keeps 20 drafts waiting,
  the hub 100 entries that were never published and 64 MiB of waiting
  drafts in all; one more is refused (409) until some are published,
  rejected, withdrawn or removed. A draft is taken back only by the
  token that made it. The bounds are the hub's, not a token's: one token
  with `harness:write` can fill them for every other, and what it drafts
  and takes back stays in the history, which nothing bounds. Give
  `harness:write` as a permission to write is given, not as one to read.
- What the machines have on disk of the files Claude Code reads
  (`/harness/found`: every `CLAUDE.md`, rule and skill of the Claude
  directory, the workspace roots and their projects) is read with
  `harness:read`, texts included, whether the hub keeps them or not. An
  import (`/harness/found/import`) makes drafts of them with
  `harness:write`, bounded as every draft is. With `publish` it takes
  `harness:publish` too: without it the whole request is refused (403)
  and nothing is made, not the drafts either. An imported version's
  line in the log names the token, as any other, and the machine and
  path it came from.
- A machine decides nothing, and neither does a session. What its
  collector reports is kept beside the entries, checked again by the
  hub, and stands in the place of that machine's last report only: no
  message of a collector's publishes, rejects or removes, or changes
  what another machine reported. Two things make a draft without a
  token: a file ccdash wrote that was changed on the machine, for an
  entry that machine has, and a session's `harness_propose`, for
  everywhere or its own workspace. Each has one draft waiting on an entry
  at most, 10 wait on one entry and 60 in the hub, below the bounds a
  token's drafts have, so they never keep you from drafting.
- A publish merges the drafts that wait with what it published, and
  publishes none of them. A merged draft is a version of its own with a
  new number: a dialog that was open on the old one publishes nothing.
- What is published is written to the machines by their collectors, and
  a skill can hold a script: whoever holds `harness:publish` decides what
  runs there. A collector writes only names and paths that stay under
  `rules/` and `skills/`, through no link, and never over a file it did
  not write ([architecture](architecture.md#5-protocol)).
- A text a machine reports is data until a token imports it, and is
  shown with the same warnings as a draft's (a character a reader does
  not see, a frontmatter that is not read for sure).
- The panel asks `GET /me` before its pages load, at every reconnect of
  the stream and after a 403. A control that writes stays where it is,
  switched off, with the missing permission as its tooltip; an area whose
  read permission is missing says so in one line and asks the hub for
  nothing. Until the hub has answered, everything is off.
- What is opened by a link rather than with the token is handed out
  under a permission: a report's frame under `notes:read`, an attached
  file under `attachments:read` (and to whoever just uploaded it), a
  terminal's ticket under `shells:use`. A revoked token or a key past
  its expiry gets no more notifications, and its live stream ends.
- **A notification is its device's own**
  ([section 3.1](#31-notifications)): `push:manage` alone answers no
  prompt and shows nothing its token would not read in the panel, which
  is why it carries no mark.
- A token can be held to some workspaces
  ([section 4](#4-what-a-token-sees)), not to some projects of one (a
  [private project](private.md) aside).
- Not covered: a shell that is open stays open after its token is gone,
  until it is closed.

**What an answer holds of another permission** is left out for a token
without it, so a key with one `:read` reads that and no more:

| Answer                              | Belongs to another permission                                                                                                                                           | Without it                                |
| ----------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------- |
| `/snapshot`, `/stream`              | the limits (`analytics:read`); the prompts being written (`sessions:reply`, the permission of every draft route)                                                        | not sent                                  |
| `/stream`                           | that notes (`notes:read`), worktrees (`worktrees:read`), shells (`shells:read`), a shared setting (`settings:read`) or an instruction or skill (`harness:read`) changed | not told                                  |
| `/worktrees`                        | the sessions in a worktree and the one that made it (`sessions:read`)                                                                                                   | left out                                  |
| `/terminals`                        | the session a shell was opened for (`sessions:read`)                                                                                                                    | left out                                  |
| `/projects`, `/progress`            | who works on an issue; the title, machine and state of the session that wrote a progress entry (`sessions:read`)                                                        | left out; the entry keeps its author's id |
| `/analytics`                        | the sessions it names: fullest contexts, slowest turns, late answers (`sessions:read`); the oldest worktrees (`worktrees:read`)                                         | left out; the figures stay                |
| `/attachments`, `/attachments/{id}` | the session a file was attached in (`sessions:read`)                                                                                                                    | left out                                  |

What stays, and why:

- **A session is read with what it did.** Its row and conversation
  (`/snapshot`, `/stream`, `/sessions/{id}`, `/past`) name its branch, the
  issue it claims, the reports it published (workspace, slug and title),
  the files it was sent and the worktrees it works in: that is the
  session's own record, and `sessions:read` reads it. Opening the note,
  the report or the file itself needs their own permission.
- **The machines and the hub** (`hosts`, `hub` and their updates) are
  part of `sessions:read`, with what each machine does (whether it keeps
  shells or worktrees, syncs, takes attachments), and so are launches:
  sessions being started.
- `/launch-targets` and `/skills` (`sessions:read`) name the projects
  with a directory on a machine, the models its Claude Code runs and its
  skills: what a prompt field offers. The projects' names are in every
  session's row.
- `/paths` names what is in a directory of a machine, for a path typed in
  a prompt. It takes `sessions:reply`, not a permission to read: who may
  prompt a session can have it list any directory, and who only reads
  sessions gets no look at the file system. It gives names and whether
  each is a directory, never a file's contents, size or time.
- `/worktrees` keeps how each worktree stands in the workspace sync: the
  worktree's own state, which its page shows. The sync's configuration,
  history and conflicts stay under `workspace:read`.
- `/projects` says that an issue is being worked on, not by whom, and a
  progress entry (in `/progress` too) keeps the id of the session that
  wrote it: the note's own author, as `/notes` gives it.
- `/analytics` keeps its figures per project, machine, tool and command,
  and one example of each permission rule: usage is what the permission
  is for, and none of it names a session.
- An upload's answer names the session the file was attached in: the
  uploader said it.

**Before going back to an older hub**, revoke the keys and every token
that holds less than everything (Settings › Devices), and make them anew
afterwards. A hub from before there were permissions knows none of this:
on the same database it takes every token for one that may do
everything, a read-only key too, and at a key's first use it clears the
key's expiry (to that hub an expiry is the hour a pairing link is good
for). Rolled forward again, such a key is read-only once more, but it no
longer expires.

A preset a hub does not know holds nothing there: a token on `observer`
is refused everything by a hub from before that preset until the hub is
rolled forward again, and none of them takes it for an owner (but for
the hub from before there were permissions, as above).

**Before going back to a hub from before a notification was its
device's own**, turn notifications off on (or revoke) every device whose
token may not answer prompts or is held to some workspaces. The older
hub sends every subscribed device every session's notice, with buttons
that answer whatever the device's token holds: nothing is checked at the
press there.

### 3.1 Notifications

A device gets notifications when it subscribes (`push:manage`), and each
one is made for that device from what its token holds and sees at that
moment:

- **Whether it is sent.** To a subscription whose token still works
  (not revoked, not past its expiry), holds `push:manage` and the
  permission that reads what the notice is about (`sessions:read` for a
  prompt, a question, a plan or a finished turn; `workspace:read` for
  the workspace sync's notices), and sees it: the session's workspace is
  one the token is held to ([section 4](#4-what-a-token-sees)). A
  session or a unit in no workspace notifies only the devices that see
  every workspace. A [private project](private.md)'s session is told in
  full only to a device that shows private projects; any other device
  that would get the notice gets "A private session needs you", with no
  name and no button.
- **What it carries.** Allow, Deny and a question's options only for a
  token with `sessions:answer`; the Add, Restore and Refuse of a project
  a session asks for only for one that also holds `projects:manage`
  (the same two the panel's answer to that prompt takes, a 403
  otherwise; the session's own machine cannot answer it at all).
  Without them the notice still arrives and
  a tap opens the panel, where the token reads the prompt and cannot
  answer it. (No notice has a button that replies or stops yet: every
  button answers a prompt. One added later is given its own permission
  the same way, `sessions:reply` or `sessions:stop`; a button the hub
  does not know is neither sent nor taken.)
- **What a button does.** It calls `POST /act/<key>/<action>` with a key
  of that one device for that one prompt: the hub makes it from the
  prompt's own secret and the device's subscription (HMAC-SHA256), and
  the secret itself never leaves the hub. At the press the hub checks
  the device again: its token works, holds the action's permission and
  sees the session. Anything else answers **410 with the same words**:
  a revoked token, a lowered grant, a limit that puts the session out of
  sight, a prompt already answered, a made-up key, and a key in the
  format of an older hub. The hub's log says which, at `info`, with the
  subscription and the token's label and never the key.
- **When it is taken down.** The closing message of a prompt answered
  elsewhere goes only to the devices that were shown it.
- A subscription made on the bootstrap token has no token of its own to
  go by: it is an owner's and sees everything, as that token does.
- `POST /api/v1/push/test` reaches the devices whose token works and
  holds `push:manage`, whatever they see: it says nothing of a session.

## 4. What a token sees

A permission says what a token may do, not to which data. A token is
also **held to some workspaces** or to none: it sees every workspace
(any token made before there was a limit, and a new one unless told
otherwise) or a list of them by name.

`POST /api/v1/tokens` and `PATCH /api/v1/tokens/{id}` take
`"workspaces": ["name", …]`, or `null` for every workspace; an empty
list is refused (422). A new token whose request leaves the field out
gets its maker's own limit; a changed one keeps the limit it has.
`GET /api/v1/me` gives the caller's `"workspaces"` and
`GET /api/v1/tokens` each token's (`null`: all of them).

The dialogs of Settings › Devices set it under "What it sees": "All
workspaces", or "Only these" with the hub's workspaces to tick (New key,
New link, Change what it may do). A token held to some workspaces is
offered its own and cannot choose "All workspaces"; a token that sees
more than the one looking has its buttons off, with why. A row says what
its token is held to ("sees only acme"). When a token held to some
workspaces is given a permission marked **more**, the dialog says so in
one line before it is made: "Sees only acme, but may start sessions on a
machine: that reaches beyond it." ([section 4.3](#43-what-a-limit-is-not)).

To a token held to some workspaces:

- **Nothing of another workspace is told**, whatever the project: not in
  an answer, not in the stream, not in a figure. The table below goes
  through every answer.
- **What stands in no workspace is out of sight as well**: a session, a
  shell or a worktree in a directory outside every workspace, a file
  attached to no session, a unit of the workspace sync no machine keeps
  inside a workspace, a prompt written on the start sheet for a session
  that is not there yet. A limit denies what it cannot place.
- **What is out of sight is answered as what is not there**: 404 for a
  session, a note, a report, a file, a shell, a worktree, a unit or a
  conflict, read or written; where a request names a workspace, what a
  name the hub does not have gets (400 for a filter, 404 for a note or a
  setting's scope, 422 for a launch or a new project). The request for
  something of another workspace and the same request for a made-up name
  are answered alike, to the letter.
- **A session is named by its whole id** or its short one: whether fewer
  letters find one depends on the sessions out of sight.
- **A workspace the hub does not have shows nothing**: a token keeps the
  name of one that was removed or renamed, and sees nothing for it.
- **Its device is notified of its workspaces' sessions only**, and a
  notification's button answers only a prompt of a session it sees
  ([section 3.1](#31-notifications)).
- When a token's limit changes, its live stream ends as at a revoke, and
  the panel asks again what it sees.

**A token hands out only what it sees.** One held to some workspaces
makes and changes tokens held to those or fewer, never one that sees
all; it changes, renews and revokes only a token whose workspaces are
all among its own; and it cannot lift a limit, its own included: only a
token that sees every workspace does. The refusal is a 403 in the shape
of a missing permission's, with nothing in `required` and `missing` and
no workspace named: "this key may not hand out a workspace it does not
see: it sees only some workspaces", the same for a workspace out of its
sight and for a name the hub does not have. From a token that sees every
workspace, a name the hub does not have is a 422 that names it.
`GET /tokens` lists every device and key for such a caller too (label,
grant, last use), and of a token that sees more only the workspaces the
caller sees itself, with `"sees_more": true`.

### 4.1 Every answer

What an answer carries of a workspace, a project, a unit, a path or a
session, and what a token held to some workspaces gets of it. "404" is
the answer for what is not there.

| Answer                                                                              | Carries                                                                                                                                              | To a token held to some workspaces                                                                                                                                                                                                                                     |
| ----------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `/snapshot`, `/stream`                                                              | sessions, the workspaces' names, the prompts being written                                                                                           | the sessions of its workspaces, their names, the drafts of sessions it sees                                                                                                                                                                                            |
| `/stream`, each update                                                              | a session, its removal, a launch, a draft, that a workspace's notes or its instructions and skills changed                                           | sent when in sight; a removal only for a session this stream showed, so the id of one out of sight is never sent                                                                                                                                                       |
| `/sessions/{id}` and all under it                                                   | one session, its conversation, every write to it                                                                                                     | 404 out of sight                                                                                                                                                                                                                                                       |
| `/drafts/{key}` and under it                                                        | a prompt being written                                                                                                                               | 404 for a session out of sight, and for a key that is no session's (the start sheet's)                                                                                                                                                                                 |
| `/launches`, `/launches/{id}`, `/launch-targets`                                    | workspaces, projects, directories                                                                                                                    | its workspaces' only; a launch into another is refused as into one the hub does not have (422)                                                                                                                                                                         |
| `/skills`                                                                           | a workspace's skills on a machine                                                                                                                    | none of another workspace; the machine's own user and plugin skills stay                                                                                                                                                                                               |
| `/paths`                                                                            | the names in a directory of a machine                                                                                                                | directories of its workspaces, after `..` and links are followed; any other is answered as one that is not there; a session or a workspace out of sight is a 404                                                                                                       |
| `/past`, `/past/{id}`, `/past/{id}/conversation`, `/prompts`                        | past sessions and their words                                                                                                                        | those of its workspaces; the count of what is indexed is theirs                                                                                                                                                                                                        |
| `/history`, `/analytics`                                                            | figures per project, session, machine, day                                                                                                           | computed over its workspaces' directories only, less those of another workspace nested in one: no total holds the rest                                                                                                                                                 |
| `/worktrees`, `/worktrees/changes`, `/show`, `/remove`, `/try`, `/back`             | worktrees by path, unit and session                                                                                                                  | those under its workspaces; 404 for any other, and for one the machine has not reported                                                                                                                                                                                |
| `/projects`, `/graph`, `/notes`, `/progress`, `/notes/{workspace}/{slug}` and `/op` | notes, boards, links                                                                                                                                 | its workspaces' notes, the totals theirs; 404 for another's                                                                                                                                                                                                            |
| `/notes/export`                                                                     | the notes asked for, as one file                                                                                                                     | 404 as a whole when one of them is out of sight                                                                                                                                                                                                                        |
| `/reports`                                                                          | reports with their file's size and machine                                                                                                           | its workspaces' reports, the totals and the filters' counts over those; a workspace it does not see is refused as one the hub does not have (400)                                                                                                                      |
| `/reports/{workspace}/{slug}/view`, `/file`                                         | a report                                                                                                                                             | 404 out of sight; no view link is made                                                                                                                                                                                                                                 |
| `/attachments` and under it                                                         | files, the session each was attached in, their size in all                                                                                           | files attached in sessions it sees, the size theirs; an upload into a session out of sight is 404 before a byte is read; one for no session is answered once                                                                                                           |
| `/terminals` and under it                                                           | shells: directory, title, session                                                                                                                    | shells in a directory of its workspaces; 404 for any other, and for opening one elsewhere                                                                                                                                                                              |
| `/manage/projects`, `/manage/directories/{workspace}` and under them                | a project, its directories, its download; a machine's directories                                                                                    | 404 for another workspace's; a new project there is refused as in a workspace the hub does not have (422)                                                                                                                                                              |
| `/manage/project-check`                                                             | a name in a workspace: whether it is taken, and what every machine that has the workspace has there                                                  | 404 for another workspace's                                                                                                                                                                                                                                            |
| `/manage/workspaces`, `/manage/workspace-check`, `/manage/directory` and under them | every workspace with its directories, what the hub keeps of it and its notes; any directory of a machine by its names                                | 403: which workspaces there are is about all of them                                                                                                                                                                                                                   |
| `/private`                                                                          | the private projects' names                                                                                                                          | those of its workspaces                                                                                                                                                                                                                                                |
| `/settings`, `/settings/{key}`                                                      | values per workspace and project, the places that set their own                                                                                      | 404 for a scope out of sight; places of its workspaces; a value that lists workspaces (`notify.workspaces`) without the others, and not written (403); one that lists projects (`projects.pinned`, `.order`, `.small`) without those out of sight, which a write keeps |
| `/harness`, `/harness/machines`, `/harness/{id}` and under it                       | instructions and skills with their versions, files and log, and how they stand on each machine; who wrote or decided one as a token's id (section 3) | those of its workspaces; 404 for another's, and for one that is for everywhere: that is the whole hub's, not listed, not read, and not made (403). A new one for a workspace it does not see: 400, as for a workspace the hub does not have                            |
| `/harness/found`, `/harness/found/{id}`, `/harness/found/import`                    | what the machines have on disk: where it lies, its path and link, its files, the machines that have it                                               | what lies in its workspaces and their projects, none of a Claude directory; 404 for any other, and in an import the same refusal as for one the hub has none of, with nothing made                                                                                     |
| `/sync`, `/sync/stats`, `/sync/conflicts/{id}`                                      | conflicts by path, sizes per project and session, a machine's error                                                                                  | conflicts and sizes of what belongs to its workspaces, 404 for another conflict; that a machine reported an error, not its words                                                                                                                                       |
| `/workspace`, `/workspace/coverage`, `/workspace/config/preview`                    | units, held files, conflicts, new directories, sizes, the configuration                                                                              | the units its workspaces hold, sizes and counts over those; the configuration without what names anything else; that a machine reported an error                                                                                                                       |
| `/workspace/stats`                                                                  | transfers, pushes, conflicts and sizes per unit                                                                                                      | those of its units: the counts and the size in all are theirs                                                                                                                                                                                                          |
| `/workspace/history/…`, `/units/…`, `/held/…`, `/conflicts/{id}`                    | one unit, one conflict                                                                                                                               | 404 out of sight                                                                                                                                                                                                                                                       |
| `PUT /workspace/config`                                                             | the configuration of every workspace's sync                                                                                                          | refused (403): it read it in part and would write it back so                                                                                                                                                                                                           |
| Web Push, `/act/{key}/{action}`                                                     | a session's name and project, its prompt; a unit of the workspace sync                                                                               | sent for sessions and units of its workspaces only, none for what stands in no workspace; a button for a session out of sight is 410, as for a made-up key                                                                                                             |
| `/tokens`                                                                           | each token's workspaces                                                                                                                              | as said above                                                                                                                                                                                                                                                          |

A list's `total` and the counts beside its filters are of what the token
sees, never of what it was cut from. JSON answers are compressed (gzip);
no answer that can be asked for twice carries a token, so its size tells
nothing about one.

### 4.2 What a limit leaves as it is

Not a workspace's data, and the same for every token with the route's
permission:

- **The caller itself** (`/me`) and **the machine a request comes from**
  (`/here`).
- **The machines and the hub** (`hosts`, `hub` in `/snapshot` and
  `/stream`): their names, whether they are there, load and disks, what
  each does, where a machine keeps its home and its workspaces' common
  root. That worktrees, shells or a shared setting changed on a machine
  is told to every stream; what changed is asked for, and filtered then.
- **The account's limits** (`/limits`, and in `/snapshot`, `/stream` and
  `/analytics`): one figure for all the work under the account. A
  workspace's share of it is given for the workspaces in sight.
- **What the hub keeps, as a whole**: its database (`/store`: the size,
  since when it keeps history, how many sessions and events), how many
  transcripts wait to be read into the past sessions (`/past`), and the
  machines' `~/.claude` as the state sync holds it (`/sync`,
  `/sync/stats`: files and bytes in all, by kind of file and by day).
- **The devices and keys** (`/tokens`, `/push`): label, kind, grant, last
  use, whether one gets notifications.
- **Shared settings set for everywhere** (`/settings`): they are the
  hub's, and name no workspace but for the one list above.
- **What the workspace sync cost each machine** (`/workspace/stats`):
  requests, bytes and processor time per machine and hour. The machines
  count them with no unit; pushes, conflicts and transfers are counted
  per unit, and given for the units in sight.
- **A view link already handed out** (a report's frame, an attached
  file) is good until it expires, also after its token was held to
  fewer workspaces.
- **How many entries the harness has, roughly.** The ids of its entries
  are counted up for the whole hub, as the sync's conflicts are: from
  the gaps between the ids it sees, a token held to some workspaces
  tells how many entries others made. The bounds on what waits are the
  whole hub's too: a 409 for one of them says that the hub holds that
  much, not whose it is. The ids of what the machines have on disk are
  counted up the same way.
- **What a found file says or links to.** A `CLAUDE.md` in one
  workspace can name another, and a link's target is a path on the
  machine that may lie in another workspace's directory: both are shown
  as they are to whoever sees the item.
- **That something changed on a disk in a private project.** What lies
  in a private project's directory is listed, read and imported only by
  who sees the project, and a version imported from there says where it
  came from to them alone. The stream's note that something of the
  harness changed names the workspace and no more, and is told to every
  token that sees the workspace.

### 4.3 What a limit is not

**No wall once a token can make code run.** A limit decides what the hub
tells a token, not what the token sets off. A prompt, an answered
permission prompt, a launch, a shell and a worktree brought into its
checkout run as your user on a workstation, and what runs there reads
whatever that user reads, the other workspaces too (the same is true of
a [private project](private.md)). The hub does not refuse such a
permission to a token held to some workspaces: what the token is told
stays within them, what it starts does not. A token that must not reach
the rest holds no permission marked **more** in section 3; the dialogs
of Settings › Devices say so when such a token is given one.

**A session in sight is read with what it did.** Its conversation holds
whatever it read and ran, in another workspace's directories too: a
limit goes by where a session works, not by what it touched.

What the permissions that act on a machine or on the hub as a whole
still do for a token held to some workspaces:

| Permission         | Still does                                                                                                                                                            |
| ------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `machines:power`   | suspends, locks and wakes any machine, whatever works there; a suspend refused for sessions at work says how many, and names them only to a token that sees every one |
| `machines:forget`  | drops any offline machine from the list                                                                                                                               |
| `sync:manage`      | resyncs the whole state of any machine; settles only the conflicts of its workspaces                                                                                  |
| `workspace:manage` | resyncs every unit of any machine; changes units and settles held files and conflicts of its workspaces only; does not replace the configuration                      |
| `devices:manage`   | makes tokens that see what it sees or less; renames, changes, renews and revokes those whose permissions and workspaces are among its own                             |
| `settings:write`   | changes a shared setting for everywhere, which is every workspace's, except one that lists workspaces; for a workspace or a project only in sight                     |
| `projects:manage`  | makes, adds, renames, removes, restores and downloads projects of its workspaces, and answers their sessions' requests                                                |
| `harness:write`    | proposes instructions and skills for its workspaces, none for everywhere; takes back a draft it made                                                                  |
| `harness:publish`  | publishes, rejects and removes those of its workspaces, none that is for everywhere; what it publishes is loaded by the sessions of that workspace on every machine   |
| `private:view`     | shows the private projects of its workspaces on its device                                                                                                            |

**Before going back to a hub from before there was a limit**, revoke
every token held to some workspaces (`GET /api/v1/tokens`: those whose
`"workspaces"` is a list). The older hub does not know the limit: on the
same database such a token reads and writes every workspace, and a token
it makes there sees every workspace for good. Rolled forward again, the
token itself is held to its workspaces as before. (A hub that knows the
limit but is from before a notification was its device's own still
notifies such a token's device of every workspace: the lines at the end
of [section 3](#3-what-a-token-may-do).)

## 5. What reaches the hub

- The API under `/api/v1` needs a bearer token for everything, and for
  each route the permission it names
  ([section 3](#3-what-a-token-may-do)); a token held to some workspaces
  is answered with theirs only ([section 4](#4-what-a-token-sees)).
- `/act/<key>/<action>` takes a notification button's key: one device's,
  for one prompt, checked against that device's token at the press
  ([section 3.1](#31-notifications)); anything else is 410. The access
  token never goes into a notification, nor does the prompt's secret.
- `/collect` and `/sync/` take a collector's token; `/sync/` paths are
  checked to stay inside the synced directories.
- `/terminals/-/ws` takes a ticket: asked for through the API, signed,
  good for one socket and thirty seconds. `/collect/terminal/<id>` takes a
  collector's token and is joined only to a browser that waits for that
  shell on that machine.
- `/reports/-/upload` takes a collector's token; `/reports/-/view/<key>`
  takes a signed view link and serves the report as a sandboxed, opaque
  origin that loads nothing from the network, so a report's scripts never
  see the panel's token ([reports](reports.md#6-security)).
- `/attachments/-/put/<id>` takes a collector's token, and a file only
  for a session of that machine: what Claude looked at (a picture by its
  bytes, and only while the setting keeps them) or showed. The id is the
  machine's, a file already there under it is never replaced.
- `/attachments/-/fetch/<id>` takes a collector's token;
  `/attachments/-/view/<key>` takes a signed link and serves the file with
  its kind read from its bytes, `nosniff` and a sandboxing policy:
  pictures, recordings and PDFs show in place, everything else is a
  download, so an uploaded page or SVG never runs in the panel's origin.
  File names are reduced to letters, digits, `.`, `_` and `-` before they
  reach a disk or a prompt. On a workstation the fetched files are the
  owner's alone (0600 under a 0700 directory).
- What the panel asks a machine about a worktree (its changes, its
  removal, its changes brought into the repository's own checkout and
  taken out again) reaches only a worktree of that machine's own last
  report, and only its own repository. A removal never takes work with
  it; Try it here writes uncommitted files, never over the checkout's own
  changes, and commits nothing
  ([worktrees](worktrees.md#31-trying-it-under-the-dev-server)). A file
  is given whole only while it is among the worktree's changes, never an
  ignored one, and a file shown in the file manager lies below the
  worktree: a path with `..` in it is refused.
- What a collector reports of the instruction files and skills on its
  disk is bounded and checked by the hub, path by path, and replaces
  that machine's own last report only; it makes and decides no version
  ([section 3](#3-what-a-token-may-do)). The collector reads the files
  Claude Code reads by convention and nothing beside them: no settings,
  no credentials, nothing hidden inside a skill (a `.env` beside its
  script).
- A link among those files is followed only where the collector's rule
  lets it, so that neither a repository cloned under a workspace's root
  nor an installed skill can have another file of the machine uploaded
  by linking to it. What is reached without a link below its place's
  directory (the Claude directory, the workspace's root, the project's
  own directory) is read. What is reached through one is read only:
  - into `/nix/store`, when the link that leaves the place is written as
    an absolute path in the store and everything from there on stays in
    it, which is how Home Manager links a home's files. A link written
    in another way whose target merely resolves into the store (as
    `/etc/os-release` does on NixOS) is not followed;
  - as a `CLAUDE.md` or a rule, when what it leads to is a regular file
    whose name ends in `.md` and starts with no dot, in the item's own
    place: so a rule that is a link to the repository's `.env`, `.npmrc`
    or `.env.md` is not read, and a `CLAUDE.md -> AGENTS.md` is. A
    workspace's root has its own files directly in it and under its
    `.claude`; a link from there into a directory under the root is a
    link into a project and is not read, so a project's text is never
    listed as the workspace's;
  - inside a skill, when a file or a directory of it leads to something
    in the skill's own directory: a file of a skill that links to the
    credentials beside it is not read;
  - through a `.claude`, `rules`, `skills` or skill directory that is a
    link, when that leads into the place (for a workspace's root under
    its `.claude`); a directory under `rules` only under that `rules`,
    so a link back up (`rules/loop -> ..`) lists nothing.

  What the rule keeps out is listed with where its link points and why
  ("a link that leaves its project: not read", "a link to what is no
  Markdown file: not read", "a link into a project: not read", "… is a
  link that leaves the skill: not read"), never with a content; a FIFO is
  never opened. A directory of rules or of skills that a link leads out
  of its place (a `~/.claude/rules` linked into a dotfiles checkout) is
  not looked at, so nothing in it is listed at all, here or in the
  panel: the collector's log names it, with where it leads, once while
  it stays so ("… leads to …, a link that leaves the Claude directory:
  nothing in it is listed").

- The tree can change between the look at a path and the open, and an
  open follows a link in any name but the last. So the collector looks
  every path up itself, one name at a time, opens the path that came of
  it, and checks before it reads a byte: the path resolved again is
  still itself, and the file that lies there (asked without following a
  link) is the one that was opened, the same file of the same device; on
  Linux it also asks the kernel where the open file lies. What fails is
  listed with "it changed while it was read: not read", and nothing of
  it is kept. On Linux that holds whatever is swapped and when: the
  kernel names the open file's own path. On another system, and on a
  Linux without `/proc`, the two looks happen at two moments: a
  directory swapped with a link and back does not pass, one swapped
  back before the first look and forth again before the second does.
  What the rule does not cover: a link to another `.md` of the same
  place is read as the item, and whoever can write to the Claude
  directory or to a workspace's root itself is the machine's user
  already.
- The OpenTelemetry receiver on a workstation takes no token, so the
  collector binds it to loopback only.
- Lock and suspend reach only a machine whose collector has `power.lock`
  or `power.suspend` on; the collector checks that again itself. Magic
  packets go only to the broadcast address of a network the hub is on,
  or to a `wake.via` address in the hub's own configuration
  ([machines](machines.md#4-wake)).
- Nothing leaves the hub except Web Push to subscribed devices, encrypted
  for the device: the push service sees only ciphertext.
- The hub keeps the synced `~/.claude` as plain files: put its directory in
  an encrypted backup ([state sync](state-sync.md#7-on-the-hub)).
