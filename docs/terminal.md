# Terminal

A shell on one of your machines, in the panel: next to a session's chat,
or on a page of its own. It is a real shell, running on the machine and
kept there, so it outlives the browser tab, the phone going to sleep and a
restart of ccdash. The commands Claude suggests in a reply have **Run**,
which puts them at the shell's prompt for you to read, change and send.

1. [Turning it on](#1-turning-it-on)
2. [Next to a session](#2-next-to-a-session)
3. [Commands Claude leaves you](#3-commands-claude-leaves-you)
4. [The Terminals page](#4-the-terminals-page)
5. [What a shell is](#5-what-a-shell-is)
6. [Keys, the clipboard and a phone](#6-keys-the-clipboard-and-a-phone)
7. [Configuration](#7-configuration)
8. [Security](#8-security)
9. [Limits](#9-limits)
10. [Idle shells end by themselves](#10-idle-shells-end-by-themselves)

## 1. Turning it on

Shells are off until a machine turns them on. With Home Manager:

```nix
services.ccdash.shells.enable = true;
```

That sets the collector's `shells.enable` and points it at tmux (3.2 or
later), which keeps the shells. Without the module:

```toml
# collector config
[shells]
enable = true
```

Once a machine reports shells, the panel shows **Terminals** in the
rail and in **+**, the **Terminal** tab in a session's side pane and
**Run** on the code blocks of its sessions. The hub needs no setting.

## 2. Next to a session

The dock of a session's page has a **Terminal** module.

- **New shell** starts one on the session's machine, in the session's
  directory. For a session that works in worktrees the button offers
  them too, so the shell starts where the work is.
- Every shell opened for the session has a tab of its own. A double click
  on a tab names it; a right click has that and **End…**.
- The bar over the terminal says what the shell does and when it ends, who
  else is on it ([below](#several-browsers-on-one-shell)), and sets its
  **Idle timeout** ([below](#10-idle-shells-end-by-themselves)). **End it…**
  ends it with everything running in it.
- Closing the dock, or the browser, leaves the shells running. They are
  there again when you open it, from any device.

The dot on a tab is green while its terminal is on the shell.

## 3. Commands Claude leaves you

A reply often ends with commands for you to run:

````markdown
```sh
git -C ~/code/app/.claude/worktrees/fix-limits add -A
git -C ~/code/app/.claude/worktrees/fix-limits commit -m "fix: the limit of a page"
git -C ~/code/app merge --ff-only fix-limits
```
````

On a session's page they are the dock's **Commands for you**: a list over
the shell, a line for each command, headed by what Claude said of the block.
**Place the first** (starting a shell if the session has none) puts it at the
prompt, **unsent**. Then it is yours:

- press Enter to run it as it is,
- change it first (another commit message, one more flag), or
- skip it, or place any other of them.

The list follows what you do: the line says that its command runs, for how
long it ran and what it printed last. When one went well, the next is placed
by itself (**…** turns that off); when one failed the rest waits until **Go
on anyway**, and **Tell Claude** puts the command and what it printed into
your message. Nothing is ever sent for you, and nothing is placed while a
program has the shell's whole screen (an editor, a pager) or while you have
something typed at the prompt.

How closely it follows depends on the shell: fish tells which command ran and
what came of it; from any other one the list knows when a command started and
ended, not whether it went well. **Run** on a block of an earlier answer
brings that block back.

On the Terminals page, where the commands that land a worktree are run, they
are a strip above the shell: **Place at the prompt**, **Skip**, **Clear**.

What counts as one command:

| In the block                                            | Becomes                                   |
| ------------------------------------------------------- | ----------------------------------------- |
| a line                                                  | one command                               |
| lines joined by a trailing `\`                          | one command, on one line                  |
| an open quote, a here-document, `for … done`, `if … fi` | one command of several lines              |
| a trailing `\|`, `&&` or `\|\|`                         | one command with the line after it        |
| blank lines, `#` comments between commands              | left out                                  |
| a `$` prompt in front                                   | dropped; lines without one are the output |

Which blocks have Run:

- A block marked `sh`, `bash`, `shell`, `zsh`, `fish`, `console` or
  `terminal`.
- A block of a reply that names **no language** and reads as commands:
  every line is shaped like one, and at least half of them start with a
  program ccdash knows, a path, or carry what commands carry (a flag, a
  path, a quoted word, a pipe). Such a block is shown as `sh`. Output,
  configuration and prose in a bare block stay as they are; a single
  unusual command alone (`niri msg output DP-1 scale 2`) is not guessed
  at. What a tool printed never has Run.
- A line that starts with `!` and a space (Claude Code's "type this at my
  prompt") is placed without them.

A session started on a machine that keeps shells is told to put the
commands it hands over in a block marked `sh`, so that nothing has to be
guessed.

A command is placed as it is written. When it is written for bash and the
shell is fish, which would refuse it, it is placed as `bash -c '…'`. One with
a place to fill in (`ssh <host>`) says so.

The commands that land a worktree go the same way without a reply to
press Run on: **Land it…** in a worktree's menu, on its page and in the
dock's Worktree
([worktrees](worktrees.md#3-reviewing-and-landing)). From the Worktrees
pages the shell is started on the worktree's machine in its repository
and shown on the Terminals page, with the same strip above it.

## 4. The Terminals page

**Terminals** lists every shell your machines keep: its name, machine,
directory, what it does, the session it was opened for and when it
started. The dot is green while a browser is on it. What it does is one of
two things:

| State             | Means                                               | Ends                   |
| ----------------- | --------------------------------------------------- | ---------------------- |
| **Running** `npm` | a command runs in it, in front or in the background | not while it runs      |
| **Idle** 3h       | it sits at its prompt, unused for that long         | after its idle timeout |

**Idle timeout** sets that time for the shell and says when it ends
([below](#10-idle-shells-end-by-themselves)).

- **Open** shows it below the table, under the same bar as beside a
  session. The link in the address bar names the
  shell, so it can be bookmarked.
- **New shell** starts one on the chosen machine, in the directory you
  give (its home when the field is empty or names no directory there), with
  an idle timeout of its own if you pick one.
- Its **…**, or a right click on its row, has **Rename…** and **End…**.

A machine that is offline keeps its rows: its shells run on and can be
opened again when it is back.

## 5. What a shell is

Each shell is a session of a tmux server that belongs to ccdash (socket
`ccdash`, apart from your own tmux). The collector speaks to it, the hub
passes the bytes on, the browser draws them.

- **It keeps running** when nobody looks: through a closed tab, a lost
  connection, a restart of the hub or of the collector. Under systemd the
  tmux server runs in a scope of its own for that. It ends when you end
  it, when its shell exits, when it has been idle for too long
  ([below](#10-idle-shells-end-by-themselves)), or when your user's
  session on the machine ends (a reboot, a logout without lingering).
- **Opening it again** draws the screen as it stands, with the last 2000
  lines of scrollback above it, rewrapped to the width of the terminal.
- **Any number of browsers** may be on it at once
  ([below](#several-browsers-on-one-shell)).
- **A lost connection** is tried again by itself for ten minutes; the
  terminal says so meanwhile.
- **From the machine itself** the shells are ordinary tmux sessions:

  ```sh
  tmux -L ccdash list-sessions
  tmux -L ccdash attach -t ccdash-<id>
  ```

A new shell is the one tmux picks: `$SHELL`, else your login shell,
started as a login shell, so it has the environment an SSH login has.

### Several browsers on one shell

Open a shell on the desk, the laptop and the phone: all of them show it
live, and each can type in it. The bar says how many are on it; a click on
the number lists them.

A shell has one size, and that is the size of the browser you **use it
from**: the one you opened it in, clicked into or typed in last. The others
show it at that size, with smaller text where it would not fit (and a
sideways scroll where that would be too small to read), and say whose size
it is. Click into one of them, or just type, and the shell takes its size.

- A browser that only gets its connection back never takes the size from
  the one you are at.
- When the browser with the size closes the shell, the one before it has
  the size again.
- Only the browser with the size answers a program that asks the terminal
  something (fish does, at every prompt): an answer from each would be
  typed into the shell.
- A slow browser slows only itself.

A machine whose ccdash is older than protocol 45 still lets one browser on
a shell: opening it elsewhere takes it over, and the first one offers
**Take it back**.

## 6. Keys, the clipboard and a phone

| Key              | Does                                                     |
| ---------------- | -------------------------------------------------------- |
| `Ctrl+Backspace` | cuts the word before the cursor (sent as `Ctrl+W`)       |
| `Ctrl+Shift+C`   | copies the selection                                     |
| `Ctrl+Shift+V`   | pastes (the browser's paste works too)                   |
| everything else  | goes to the shell, `Ctrl+C`, `Ctrl+R` and `Tab` included |

A program may set the clipboard (OSC 52); none can read it. Web addresses
in the output open in a new tab.

On a phone a bar of keys sits under the terminal for what its keyboard
lacks: `Ctrl` (held for the next key you type), `Esc`, `Tab`, `^C`, the
arrows, `|`, `~`, `/`, `-` and Paste.

The terminal uses the panel's monospace font and colours, light and dark.
Symbols of a prompt that needs a Nerd Font show where the device has
"Symbols Nerd Font" installed.

## 7. Configuration

| Key (collector) | Default  | Meaning                                                                   |
| --------------- | -------- | ------------------------------------------------------------------------- |
| `shells.enable` | `false`  | this machine keeps shells for the panel                                   |
| `shells.tmux`   | `"tmux"` | the tmux program, 3.2 or later                                            |
| `shells.socket` | `ccdash` | the name of the tmux server's socket (`tmux -L`)                          |
| `shells.shell`  | `""`     | the shell a new one starts; tmux's own choice when empty                  |
| `shells.scope`  | `true`   | under systemd, run the tmux server in a scope that outlives the collector |

The Home Manager options are `services.ccdash.shells.enable`, `.package`
(the tmux) and `.shell`.

## 8. Security

With `shells.enable` whoever holds a token of the panel has a shell as
your user on that machine. That is no more than the panel already gives,
since it can start Claude Code sessions there and prompt them, but it is
the plainest form of it: turn it on for machines whose panel you would
also trust with SSH, and keep the hub on your LAN or VPN
([security](security.md)).

- A terminal's socket is opened with a ticket: asked for with the panel's
  token, good for one socket and thirty seconds. The token itself is never
  in a socket's address.
- The hub's log names who opened which shell (the device, or the bootstrap
  token) and how many bytes went each way.
- The collector dials the hub for every terminal; nothing listens on the
  workstation.

## 9. Limits

- No Windows machines: tmux keeps the shells.
- The browser keeps a few keys to itself: `Ctrl+W` closes the tab instead
  of cutting a word (`Ctrl+Backspace` cuts it), `Ctrl+T` and `Ctrl+N` open
  a tab and a window.
- What a shell does, and its directory, follow within half a minute.
- A shell's scrollback is 5000 lines on the machine.

## 10. Idle shells end by themselves

A shell nobody uses any more is ended after a while, so that the list does
not have to be cleaned by hand: after **24 hours** idle, unless you say
otherwise.

- **For every shell**: Settings › Terminals, **An idle shell is ended
  after** (`terminals.idle_hours`, in hours; `0`: never). A change counts
  at once, for the shells that are there too.
- **For one shell**: **Idle timeout** in the bar over every open terminal,
  in its row on the Terminals page, and in the form of a new shell: as for
  every shell, one of the usual times, never, or any time you type, from a
  minute to a year (`45m`, `3h`, `2 days`; a number alone is hours). It is
  kept with the shell.

The time is how long the shell has been idle, not how old it is:

- It does not run while a command does: in front (a build, an editor,
  `ssh`, a `claude`) or in the background (`npm run dev &`). It starts
  when the last of them has ended.
- It starts anew with every key, with everything printed, and when the
  shell is opened or clicked into. A browser that is merely left open on
  it, or that gets its connection back, does not keep it; every one that is
  on it says why the shell ended.
- A shell started in the shell (`nix develop`, `bash`) that waits at its
  own prompt is idle as well.

Right before a shell is ended its machine looks once more, and leaves it
when a command runs in it or it was used meanwhile. A machine that is
offline keeps its shells until it is back. One whose ccdash is older than
protocol 44 does not say what its shells do: they show no state, and are
never ended by themselves.
