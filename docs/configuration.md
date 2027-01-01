# Configuration

A setting of ccdash has one of three homes:

| Home                | Holds                                                                         | Changed                                  |
| ------------------- | ----------------------------------------------------------------------------- | ---------------------------------------- |
| **Deployment**      | what runs where: addresses, paths, tokens, commands, which features are on    | in the files below, with a restart       |
| **Shared settings** | what is the same from every device: how the composer behaves, the vimrc, …    | in the panel; kept in the hub's database |
| **Device settings** | what makes no sense on another device: theme, text size, the machine it is at | in the panel; kept in that browser       |

This page is the first. The other two are in the panel: [shared and device
settings](panel.md#7-settings). Nothing has two homes: what the panel
changes has no key in a file.

A shared setting that is about the sessions working somewhere (which of
their events notify, whether they are told to work in worktrees) can also
be set for one workspace or one project, on its page's Settings tab. The
most specific value counts: the project's, else its workspace's, else the
one set everywhere, else the default.

Both daemons read TOML (`--config`, else `$XDG_CONFIG_HOME/ccdash/config.toml`;
on Windows `%APPDATA%\ccdash\config.toml`). The Nix modules write the
files, and on Windows [`ccdash win setup`](windows.md) the collector's:
their options cover the common keys, `settings` takes the rest. In paths,
`$VAR` and `${VAR}` expand.

A key the daemon does not know (a typo, a key in the wrong table, one of
another version of ccdash) does not stop it: it is ignored, the daemon
warns of it at its start, and the panel's Machines page shows it, on the
hub's card for the hub and on the machine's page for a collector. So a
file written for a newer ccdash still starts an older one. A value of the
wrong type is an error, and the daemon does not start. To have a typo
caught before the daemon runs:

```sh
ccdash config check hub /etc/ccdash/hub.toml
ccdash config check collector ~/.config/ccdash/config.toml
```

It prints nothing the daemon would not know and exits 0, or names every
unknown key (`http.lisen`; `stor` for a whole table) and fails. Both Nix
modules run it on the file they generate when the system or the home is
built (`checkConfig`, on wherever the machine that builds can run the
package), so there a misspelt key in `settings` fails the build.

1. [NixOS module (hub)](#1-nixos-module-hub)
2. [Home Manager module (collector)](#2-home-manager-module-collector)
3. [Hub keys](#3-hub-keys)
4. [Collector keys](#4-collector-keys)

## 1. NixOS module (hub)

`services.ccdash-hub.*` runs the hub; `programs.ccdash.channel.allow` (the
default NixOS module) allowlists the channel plugin in Claude Code's managed
settings. Every option with its type, default and example, generated from
the module: [hub module
options](https://tsandrini.github.io/ccdash/options/hub.html).

## 2. Home Manager module (collector)

`services.ccdash.*` runs the collector and wires Claude Code to it (hooks,
the plugin, the channel wrapper, the statusline). Every option, generated
from the module: [Home Manager module
options](https://tsandrini.github.io/ccdash/options/home-manager.html).

## 3. Hub keys

| Key                                                                          | Default                                     | Meaning                                                                                                      |
| ---------------------------------------------------------------------------- | ------------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
| `host`                                                                       | the kernel's host name                      | the name the panel shows for the hub                                                                         |
| `http.listen`                                                                | `["127.0.0.1:7837"]`                        | addresses of the API and the panel                                                                           |
| `http.token_file`                                                            | generated in the state dir                  | the bootstrap token                                                                                          |
| `http.public_url`                                                            | LAN address and first port                  | where phones open the panel (links, pairing)                                                                 |
| `http.web_dir`                                                               | `web/build`; the module: `/etc/ccdash/web`  | the panel's files, read on every request                                                                     |
| `collect.tokens`                                                             | `{}`                                        | host name → collector token file                                                                             |
| `store.path`                                                                 | `<state dir>/ccdash.db`                     | the database                                                                                                 |
| `store.retention_days`, `.text_days`                                         | `0`, `0`                                    | days the history, and its texts alone, are kept; `0` is for good ([data](data.md#2-what-the-database-keeps)) |
| `store.tool_output_bytes`                                                    | `8192`                                      | Bash output kept per call (0 keeps none)                                                                     |
| `workspaces.dirs`                                                            | `[]`                                        | deprecated: read once by a hub from before workspaces were managed in the panel, then only warned about      |
| `notify.web_url`                                                             | `http.public_url`                           | where notification taps lead                                                                                 |
| `push.enabled`                                                               | `true`                                      | Web Push                                                                                                     |
| `push.subject`, `.ttl_secs`, `.key_file`                                     | public URL, `3600`, state dir               | VAPID contact, message lifetime, key pair                                                                    |
| `sync.dir`                                                                   | `claude/` next to the database              | the synced files                                                                                             |
| `workspace.enable`                                                           | `false`                                     | the workspace sync (repositories under `sync.dir/workspace`)                                                 |
| `worktrees.sync`                                                             | `false`                                     | worktrees travel between the machines ([worktrees](worktrees.md#8-between-machines))                         |
| `reports.dir`                                                                | `reports/` next to the database             | the published reports' HTML files                                                                            |
| `reports.max_mb`                                                             | `32`                                        | the largest report taken                                                                                     |
| `attachments.enable`, `.dir`                                                 | `true`, `attachments/` next to the database | files attached to prompts ([attachments](attachments.md#6-turning-it-off-and-the-bounds))                    |
| `attachments.max_image_mb`, `.max_audio_mb`, `.max_video_mb`, `.max_file_mb` | `25`, `50`, `300`, `50`                     | the largest file taken, by kind                                                                              |
| `attachments.quota_mb`, `.retention_days`                                    | `5120`, `30`                                | all attachments together; the first value of the shared setting `attachments.keep_days` (`0`: no bound)      |
| `wake.via.<host>`                                                            | —                                           | where magic packets go for a machine on another network ([machines](machines.md#4-wake))                     |

**Moved to the panel**: what notifies and after how long (`notify.permissions`,
`.questions`, `.plans`, `.turns`, `.delay_secs`, `.focused_delay_secs`,
`.workspaces`), the daily pass that marks memories stale and its two
thresholds (`knowledge.reflect`, `.stale_unverified_days`,
`.stale_unrecalled_days`) and `knowledge.worktrees` are shared settings now,
under Settings › Notifications and Settings › Knowledge
([panel](panel.md#7-settings)). A hub that finds one of them in its file
takes the value over once, at its first start, says so in its log, and
does not read the key again: take it out of the file then.

## 4. Collector keys

| Key                                                   | Default                                            | Meaning                                                                                                                 |
| ----------------------------------------------------- | -------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `host`                                                | the kernel's host name                             | must match a key of the hub's `collect.tokens`                                                                          |
| `hub.url`, `hub.token_file`                           | —                                                  | the hub's `/collect` endpoint, this machine's token                                                                     |
| `agents.command`, `.interval_secs`                    | `["claude","agents","--json","--all"]`, `5`        | the liveness poll                                                                                                       |
| `usage.command`, `.interval_secs`                     | `["claude"]`, `600`                                | the `/usage` poll (`[]` is off)                                                                                         |
| `skills.plugin_dirs`                                  | `[]` (the ccdash plugin when the channel is on)    | plugin directories sessions start with; their skills join the composer's `/` menu                                       |
| `launch.command`                                      | `["claude"]`                                       | starts sessions from the panel, and is asked which models it runs (`[]` is off)                                         |
| `launch.channel`                                      | `false`                                            | launched sessions load the ccdash channel (`--channels`)                                                                |
| `launch.stop`, `.remove`                              | `claude stop {id}`, `claude rm {id}`               | stop a background session; remove one nothing runs                                                                      |
| `launch.direnv`, `.env`                               | `[]`, `[]`                                         | `direnv export json` in the launch dir; the globs of the variables launched sessions get                                |
| `attach.command`                                      | `[]` (off)                                         | opens a background session in a terminal (`{id}`: its short id)                                                         |
| `edit.command`                                        | `[]` (off)                                         | opens a draft from the panel in an editor; `{file}` is its path                                                         |
| `folder.command`                                      | `["xdg-open", "{dir}"]`                            | opens a worktree's directory from the panel; `open` on macOS, `explorer` on Windows; `[]`, or no desktop, is off        |
| `folder.file`                                         | `busctl` and the desktop's `ShowItems`             | shows a file, picked in its directory, by its `{file}` or `{uri}`; where it fails, and with `[]`, the directory opens   |
| `attachments.enable`, `.dir`, `.keep_days`            | `true`, `attachments/` in the state directory, `7` | fetches a prompt's attached files for this machine's sessions; days an unused one stays                                 |
| `transcribe.command`, `.timeout_secs`, `.attachments` | `[]` (off), `300`, `true`                          | puts recordings into words: dictation, and attached recordings and videos ([attachments](attachments.md#7-dictation))   |
| `video.ffmpeg`, `.frames`, `.edge`, `.timeout_secs`   | `""` (off), `12`, `1568`, `300`                    | cuts still frames from attached videos ([attachments](attachments.md#8-recordings-and-videos))                          |
| `worktrees.enable`, `.interval_secs`                  | `true`, `30`                                       | reports the worktrees of the repositories under the workspaces ([worktrees](worktrees.md))                              |
| `worktrees.sync`                                      | `false`                                            | this machine's worktrees travel, the others' are made here ([worktrees](worktrees.md#8-between-machines))               |
| `shells.enable`, `.tmux`, `.socket`, `.shell`         | `false`, `"tmux"`, `"ccdash"`, `""`                | shells on this machine in the panel, kept by tmux ([terminal](terminal.md#7-configuration))                             |
| `niri.enable`, `.terminals`                           | `true`, common terminals' app ids                  | window focus and which windows are terminals                                                                            |
| `procs.enable`, `.interval_secs`                      | `true`, `5`                                        | CPU and memory sampling                                                                                                 |
| `telemetry.listen`                                    | `[]`                                               | OTLP receiver (loopback only)                                                                                           |
| `queue.max_bytes`                                     | 32 MiB                                             | the outbox while the hub is unreachable                                                                                 |
| `inject.session_start`, `.prompt`, `.edits`           | `true`                                             | the knowledge injections                                                                                                |
| `sync.enable`                                         | `false`                                            | the state sync                                                                                                          |
| `sync.root`                                           | `$CLAUDE_CONFIG_DIR`, else `~/.claude`             | what is kept in step                                                                                                    |
| `sync.include`, `.exclude`                            | see [state sync](state-sync.md#7-on-the-hub)       | what travels                                                                                                            |
| `sync.interval_secs`                                  | `3`                                                | full scans, only without inotify                                                                                        |
| `workspace.enable`, `.root`                           | `false`, —                                         | the workspace sync and its root (`~/` and `$VAR` expand); a relative workspace of an older hub is under it, sync or not |
| `workspace.depth`                                     | `2`                                                | units at `<root>/<bundle>/<repo>`                                                                                       |
| `workspace.include`, `.exclude`                       | `[]`, `[]`                                         | globs on unit ids; the starting configuration a hub without one takes                                                   |
| `workspace.always_exclude`                            | see [workspace](workspace.md#4-what-stays-home)    | directory names that never travel                                                                                       |
| `workspace.sync_ignored`                              | `[".env", ".env.*", ".envrc.local"]`               | gitignored paths that travel anyway (`.devenv/state/*` quiescent)                                                       |
| `workspace.max_file_mb`, `.auto_include_mb`           | `64`, `500`                                        | the untracked file cap, the new-directory threshold                                                                     |
| `power.suspend`                                       | `false`                                            | carry out the panel's Suspend                                                                                           |
| `power.suspend_command`                               | `["systemctl", "suspend"]`                         | suspends; returns once the sleep is on its way                                                                          |
| `power.lock`                                          | `false`                                            | carry out the panel's Lock                                                                                              |
| `power.lock_command`                                  | `["loginctl", "lock-session", "{session}"]`        | locks the user's display session (`{session}`: its id)                                                                  |

On Windows `host` defaults to the DNS host name, lowercased; `niri.enable`
to `false`; `power.lock_command` to `["rundll32.exe",
"user32.dll,LockWorkStation"]`; and `power.suspend_command` to a hidden
PowerShell calling `SetSuspendState` (sleep, not hibernation).
