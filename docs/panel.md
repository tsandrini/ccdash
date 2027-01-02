# The panel

The web panel (`web/`, SvelteKit) is served by the hub at `/` and is built
phone first. Every view can be narrowed to workspaces and machines: the scope
is kept per device (browser storage), across pages and reloads, until you
change it. The time range and the analytics section live in the URL, so
links can be shared and the back button works.

Start with [finding your way](#finding-your-way); then the areas:

1. [Now and Sessions](#1-now-and-sessions)
2. [A session's page](#2-a-sessions-page)
3. [Projects](#3-projects)
4. [History and Analytics](#4-history-and-analytics)
5. [Machines, workspaces and the syncs](#5-machines-workspaces-and-the-syncs)
6. [Themes](#6-themes)
7. [Settings](#7-settings)

## Finding your way

The **rail** on the left holds the areas and never changes: your workspaces,
**+**, the daily areas, then **Insights** (History and Analytics) and
**System** (Machines, Workspaces, Workspace sync, Claude state, Harness). An
orange number is what waits for you there. At its foot is **ccdash** itself:
whether it is connected, the pages of **Settings**, light or dark, and every
key (`?`). A phone has Settings under **More**.

The number on **Sessions** is in the browser tab's title as well, "(3)", so
Firefox puts its dot on a pinned tab when it changes. Installed as an app on
Windows or a Mac, ccdash has it as the system's badge on its icon; Linux
shows none.

The **tiles** at the top of the rail are your workspaces, and what you pick
behind them holds for every page: any number of workspaces, on any number
of machines. A click on a line ticks it or takes the tick away, **only**
(under the pointer) leaves that one alone. A picked workspace is one large
tile, a badge says that machines are picked too, and the name of each page
has a blue chip beside it for as long as something is hidden; its **×**
shows everything again.

The **pane** beside it lists the sessions, open and earlier ones as one list
([below](#the-session-list)). In Insights, System and Settings it lists that
view's pages instead. `Ctrl k`, or the end of its search box, searches
everything. The button at its top puts the pane away; while it is away, both
stand in the bar above the page.

The **bar** above a page says where you are and what you can do there, at
the same places on every page: the name, the page's views, the button used
most (**New project**, **Start**, **Edit**) and, last, **Actions** (`a`)
with everything else that can be done with what the page shows. It is the
list a right click on the thing opens elsewhere. A table's search, filters
and columns are not in the bar: they stay with the table, which looks the
same on its own page and in a project's tab.

When the hub cannot be reached, the thin line at the very top runs until it
answers again: what you see meanwhile may be old.

**+** makes something new, from anywhere: a session, a terminal, an issue,
a document, a project, an instruction or a skill. On a project's or a
session's page it is for that project. `c` opens it, and the letter beside
a row picks it.

| Screen             | What changes                                                                  |
| ------------------ | ----------------------------------------------------------------------------- |
| a desktop          | nothing: rail, pane, page; a session's dock is beside the chat                |
| a vertical monitor | a narrower pane; a session's dock comes over the chat when you ask for it     |
| a tablet           | the same, held upright and on its side                                        |
| a phone            | a tab bar at the bottom; **More** has the other areas, the theme and the help |

A window too small for the sessions and a chat side by side is laid out as
on a phone: a narrow one, a phone on its side, one with very large text.

These are only what each starts with. The **pin** at the top of the pane
says whether it stays beside the page or slides over it and goes again, and
[the dock](#where-the-dock-is) goes where you put it.

**Each monitor keeps its own arrangement**: where the sessions and the dock
are, every size you dragged, how the session list is laid out and what is
folded in it. So a vertical monitor to glance at and a large one to work on
are arranged apart, in one browser:

- It goes by the monitor's size, not the window's: a tiled window is
  arranged as a full one, as far as it fits. Two monitors of one size count
  as one.
- A window does not change while you look at it. A tab you come back to has
  what you last set on that monitor, and a window you move to another
  monitor takes the arrangement of that one.
- A monitor ccdash has not been on starts as the one you changed last, and
  is its own from then on.

What you pick as a setting is another matter: the theme, the size of the
text and the choices in [Layout](#layout) hold on every monitor, in all open
tabs at once. Firefox with `privacy.resistFingerprinting` hides the monitor;
there it goes by whether the window is wide, small or taller than wide.

Where two columns stand side by side (the pane, a session's dock, the
graph's side panel) and between the columns of a table,
drag the edge to resize them. A double click on the edge brings the usual
size back; for a whole table that is **Usual widths** under **Columns**.
The edge of a pane can be focused too: the arrow keys move it, with Shift
further, and `Enter` is the double click. `Esc` in the middle of a drag
undoes it.

On a phone, Settings, Insights and System open one level further in the
sheet of **More**, as the list of their pages. While you are on one of
them the last tab carries its name instead of More: tap it for the other
pages, and the arrow in the sheet leads to the other areas. The phone's
own back closes the sheet. The filter button at the top picks the
workspaces and the machines, and a session's page has an arrow back in
place of the tab bar. **Actions** is the **…** at the top right there.

### The session list

Each session has a mark: the **colour** says whose turn it is, the
**filling** whether a process runs it.

| Mark                | The session                                 |
| ------------------- | ------------------------------------------- |
| orange with a **!** | asks for permission, or asks you a question |
| a filled green dot  | is on your turn                             |
| a hollow green ring | is on your turn, no process runs            |
| a turning blue ring | is working                                  |
| a filled grey dot   | is open, nothing to do                      |
| a hollow grey ring  | is an earlier one, no process runs          |

A running session has a second line with what it does, asks or said last,
and a bar of how full its context is. The order is **when you last wrote**,
so no session moves while Claude works.

**What runs under a session** never has a row of its own: its subagents, and
the sessions it started ([how ccdash tells](sessions.md#7-background-sessions)).
Each is a small square, a session a dot, in the order they started: blue at
work, orange when it asks, grey once it is done. A click opens their names,
one under the one that started it, each the way into it: a subagent is
[looked into](#looking-into-a-subagent) beside its session's chat, a
session has its own page. The session on the page has the names by itself,
and one that asks for permission is named everywhere. Settings ›
Composer picks squares or names for all. What is done stays until your next
prompt, a session as long as a process runs it.

The foot of the pane picks the layout, and whether running sessions have
their second line. Each browser keeps its own choice:

- **Projects**: a heading per project, the one you wrote to last on top. A
  click folds it, its **+** starts a session there, and **N earlier** shows
  more of its earlier sessions. A project you have not touched for four days
  is folded.
- **Recent**: what runs, then today, yesterday, this week and the months.
- **Attention**: what needs you, a permission first and then who waits the
  longest, then what works, then the rest.

The numbers on top count the sessions that ask for permission, wait for you
and work; a click shows only those.

**The search** goes over the titles and over what was said in every session,
your prompts and Claude's replies, however old: it marks its words, and
under a title that does not say them the place where they were said. A
session counts when it has all the words; `"…"` looks for a phrase. `/` goes
into the page's own search where it has one, else into this one, and
`Ctrl k` hands it what you typed there.

The earlier sessions leave out what a script or another session started and
a session that goes on in a copy.

### Context menus

A right click shows what can be done with the thing under the pointer; so
do the **…** on a row or a card, the menu key on what has the focus, and on
a touch screen a finger that rests on it (on a phone it is a sheet).

| On                                                     | What it offers                                                                                                                                                                                                      |
| ------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| an open session: in the pane, on a card, under another | open in a new tab, **Rename**, **Wrap up**, **Interrupt**, **Open on**, **Move or switch**, **Change project**, copy its link, **Kill**, and **Keep open** or **Forget** where they apply ([sessions](sessions.md)) |
| an earlier session                                     | open in a new tab, **Resume**, copy its link                                                                                                                                                                        |
| a project: its heading in the pane, its tile           | a new session, a new issue, its page, copy its link                                                                                                                                                                 |
| a workspace's heading                                  | open in a new tab, **Rename**, its settings, copy its link, **Archive**, **Delete**; on a machine under it, what can be said of it there, and copy its path                                                         |
| a worktree's row in the list                           | the worktree, its session, **Try it here**, **Land it**, the sync, copy its link or its path, **Remove** ([worktrees](worktrees.md))                                                                                |
| a shell: its tab, its row on Terminals                 | **Rename**, copy its path, **End**; on Terminals **Open**, too                                                                                                                                                      |
| an issue on the board                                  | open it, **Work on this**, its priority, copy its link, **Close** or **Reopen**                                                                                                                                     |
| a file                                                 | open in a new tab, **Download**, its session, **Keep**, **Delete**                                                                                                                                                  |

What cannot be done now is switched off, with why. In a text field, in a
terminal, on selected text, on a link inside a thing that leads elsewhere
and on anything without a menu of ours you get the browser's own menu, and
with `Shift` everywhere: over a picture in Files that is the way to copy it.

## 1. Now and Sessions

![Now: a sentence on what waits, then a permission prompt, a reply and a request for a project, each answered in place, and beside them the limits and the last 24 hours](images/now.png)

**Now** says how things stand and what you can do about it. A part with
nothing in it is not there.

- **The first line** says what waits and what works. Under it, a button for
  each project you worked in last starts a session there.
- **Waiting for you**: every permission, question and reply, with the answer
  given on the card. What you type is the same draft as in the chat. Then
  what sessions propose, and what else is stuck: a directory in the
  workspace sync, a message no session took.
- **At work**: what each session does this moment, its tasks and agents.
- **Pick up again**: the chats of the last three days, and older ones up to
  a week with something left open: a message you began, work in a worktree,
  an issue it claims.
- **To land**: worktrees with work in them that no session is busy with, the
  ones changed last first. The button copies the commands that land one.
- **Next up**: issues nobody has claimed, high priority first. The button
  starts a session on one.
- **Tidy up**: sessions nobody wrote to for a week, messages begun in
  sessions that are closed, worktrees with nothing of their own, notes the
  hub wants looked at again.
- Beside or below it: the limits, the last 24 hours, the machines (with what
  is wrong with one, such as a full disk) and what was written down lately.

The workspaces and machines you picked narrow all of it.

**Sessions** leads to the chat you looked at last in this tab, or on this
device, or the newest one. Where there is no session yet, a large plus
starts the first. On a phone it is [the session list](#the-session-list) as
a page.

- A session left on your turn for an hour is **parked**: most likely done,
  it no longer counts as needing you.
- A session's **Actions** menu has Rename, Wrap up, Keep open, Open on,
  Resume, Kill, Forget, whichever apply ([sessions](sessions.md)).

## 2. A session's page

![A finished session's chat: two prompts, Claude's steps as lines with the test run opened, the replies, and the dock closed to its strip of icons](images/session.png)

The page is the chat, the message field under it and the **dock** beside it.
The session itself is one line in the top bar: whose turn it is and since
when, its title (a click renames it), its project and host, its worktrees,
how full its context is, the search in it and **Actions** with everything
that can be done with it.

### The dock

What stands beside the chat goes by what the session is about right now. The
strip of icons at its edge has a **module** for each thing there is to see,
with a number for what waits in it:

| Module            | Shows                                                                                                 |
| ----------------- | ----------------------------------------------------------------------------------------------------- |
| Commands for you  | the commands Claude left for you, over a shell ([terminal](terminal.md#3-commands-claude-leaves-you)) |
| Agents            | its subagents and the sessions it started ([below](#looking-into-a-subagent))                         |
| Running           | the output of a command that takes a while                                                            |
| Worktree          | what it changed, to review ([worktrees](worktrees.md#32-reviewing-with-the-session))                  |
| Files             | what you sent and what Claude showed or looked at: pictures, videos, sounds, texts                    |
| Notes             | the notes it read or wrote since your last prompts                                                    |
| Tasks             | its task list                                                                                         |
| Terminal          | a shell where the session works ([terminal](terminal.md))                                             |
| Everything it ran | every command with its output                                                                         |
| About             | where it runs, the turn, files, processes, the claim, totals                                          |
| Found             | the places of a search in the chat                                                                    |

Left alone, the dock shows the module that matters most and opens by itself
when one matters enough: agents at work, files that change, commands that
wait for you. A click on an icon holds that module; **Follow** lets go of
it. A second click on the icon closes the dock, and the button in its head
gives it the whole page (Escape brings the chat back).

The icons keep their places: first those that are always there, then, after
a line, what is there for the moment.

Each session keeps its dock as you left it in this tab: closed or open, the
module you picked, and whether it has the whole page. A new tab starts with
what you left open on that monitor, and two tabs of one session can show
different modules. So a review in
one session and a video in another are both there when you come back, the
review at the line you were at. A dock that follows goes on following.
Where Claude asks you something the chat comes first: a module that had the
page is beside it.

In **Files**, a click on the big picture, or a double click on any of them,
opens it over the page; the arrow keys go through the others. The icon under
it leads to its place in the chat.

**About** begins with where the session runs: its workspace, project and
host lead to their pages, and its directory to the worktree or the project
it is. A worktree's folder opens in the file manager of the machine you sit
at, where that machine's collector does it.

**Change project…** is in the session's **…** and in its context menu: the
projects of its workspace, the one its directory belongs to named, and what
moves with it. Nothing changes until you confirm.

### Where the dock is

The icon in the dock's head that shows a window offers four places, and
dragging the dock by its head does the same:

| Place         | What it is                                                                  |
| ------------- | --------------------------------------------------------------------------- |
| On the right  | a column beside the chat; its icons are the page's right edge               |
| At the bottom | a row under the chat; its icons are the page's lower edge                   |
| Floating      | a window of its own over the page: move it by its head, size it at any edge |
| Over the chat | it slides over the chat, and goes with a click beside it or `Esc`           |

Dragged near the right or the lower edge, a dashed area shows where it will
go; anywhere else it floats; `Esc` takes the drag back. On the right and at
the bottom its icons stay when it is closed. Floating and over the chat they
are in the dock itself, and the button at the end of the bar above the page
shows it: with a number when something is going on, and never by itself.

Where the window is too narrow for the sessions, the chat and the dock, **On
the right** is off until you put the sessions away.

### Layout

The button at the end of the dock's icons (in Classic, at the end of its
tabs), or **Layout…** in **Actions**, opens **Layout**: every part
of the page as a choice, seen at once behind it. A preset makes all of them:

- **Calm**, the one it starts with: quiet lines, and a dock that follows the
  work.
- **Workbench**: the dock as a stack of cards, a step opens in it.
- **Terminal**: a wide, tight chat with the end of every output.
- **Classic**: the page as it was, with tabs above the chat and a side pane.

**This screen** has the places of the sessions and of the dock, for the
monitor the window is on; **As usual** puts both back. They are no part of a
preset.

What you change becomes your own mix, and **Save my mix…** keeps it under a
name. A module you never use can be left out. **Minimap** is off at first:
**Your prompts** puts a mark for each at the chat's edge, **The chat, small**
a little map of what is around you, to click and to drag. The choices stay
with the browser; Settings › Appearance has the presets and your mixes too.

### The chat

**Earlier messages** load by themselves as you scroll up, and what you are
reading stays where it is. A line at the top says so while they are on their
way, or offers **Try again** when they could not be loaded. **Everything it
ran** loads the same way, and asks before it goes far back through messages
without a command.

**Steps** are the tool calls between Claude's messages, written to be read
at a glance: a run of them has one line ("Ran 9 commands, edited 2 files ·
1 failed · 2m") and its time range; each step is a sentence with an icon
for what kind of thing it is: for a shell command, what Claude said it does
("Run the tests through the dev env", the command dim below it; older
calls, recorded before the description was kept, show the command), for
files "Edited `src/state.rs`", for searches the pattern, for a plugin tool
its server and action with the argument that tells most ("playwright:
click `Units tab`"). Consecutive reads, edits or searches of one kind fold
into one row ("Read 4 files", their names below). A failed step is red
with the error's first line, and the others end with what came of them ("378
passed", "+12 −3", "25 lines"). Tap a step for the command and its output,
coloured by what it is (a diff, JSON, a file, a test run) and with its middle
folded when it is long; the module **Everything it ran** has every command in
full. The run of the exchange Claude is working on stays open, older ones are
folded.

**Find** (`Ctrl f`, or the icon in the top bar) searches this session: every
place is marked in the chat and listed in the dock, and You, Claude, Steps
and Output narrow it. Enter and Shift Enter go from one to the next.

A **right click** on a prompt, an answer or a step has what can be done with
it: use a prompt again, quote an answer in your message, ask about a step,
run its command yourself, copy a link to the place.

**Agents** that finish between two of Claude's messages are one line ("6
agents done", their names, how long they took together), with a card each
inside: its type, its tool calls, how long it ran, what it came back with,
and the way to its task and work.

**Commands in the background** end as one quiet line where Claude was told
of it: what it was, how it ended, how long it ran. A click has the command
and the way to where it was started. Layout › Background commands makes
cards or a divider of the lines, or shows only those that failed.

The block under the newest exchange shows what is happening now: the
state, the running tool (what it does, the call below), the text Claude
is writing, the turn's tools and files, the agents and the tasks, and a
pending **Stop** ([sessions](sessions.md#4-interrupt)). The agents, its
subagents and the sessions it started, are bars over time: one from when it
started to when it was done, or to now, with what it does right now, so what
ran side by side and what takes long shows without reading. A click
[looks into a subagent](#looking-into-a-subagent), and on a session shows
what it does. Of more than eight, the ones that are done are folded.
Settings › Composer makes a plain list of the bars.

**Worktrees** the session works in are listed in the top bar, and a call
that made or removed one is a card in the chat that stays live. Both open
the dock's **Worktree** ([worktrees](worktrees.md#32-reviewing-with-the-session)).

**Code blocks** in replies, notes, diffs and the steps of a command have
syntax colours in the theme's palette, line numbers (kept out of a
selection), a copy button and one that wraps long lines instead of
scrolling them sideways. Wrapping is a setting of the device (Settings ›
Appearance) that the button flips for every block at once; a wrapped line
keeps its number beside its first row. A language the panel does not know,
or a chunk it could not fetch, leaves the block plain. A block of shell
commands in a session has **Run**, which puts its commands at the prompt of
a shell on the session's machine, one at a time and unsent
([terminal](terminal.md#3-commands-claude-leaves-you)).

**Links**: a web address is a link that opens in a new tab wherever a text
is shown whole: Claude's text and replies, your prompts, messages between
sessions, notes. A code span that holds nothing but an address is one too;
a code block is not, and in your prompts only the address itself, since they
are shown as you typed them.

**Task notifications** are what Claude Code tells a session when a
background task reports: a subagent finished, a background command exited,
a monitor saw an event, an MCP task completed. **Subagent messages** are a
subagent's report handed back, or a message it sends while it runs. Both
reach the hooks as if you had typed them; the hub records them apart, so
the chat shows them on Claude's side in their own colour (what it is, the
subagent's or task's name, the outcome, the report or event) and they
never count as your prompts: not in the prompt history, the session's last
prompt, prompt counts or waits. A notification Claude Code appends to
Claude's text, when one arrives while Claude writes, is cut from it; Claude
Code delivers it again on its own.

### The message field

Open prompts are pinned above a composer. **Send** starts a turn through the
channel; the arrow beside it leaves the text as a note instead, which starts
nothing and is read with your next prompt. Remarks you made in a review go
along with the message, shown above the field as what they are
([worktrees](worktrees.md#32-reviewing-with-the-session)). While Claude works, **Stop**
interrupts the turn, so what you type next is what Claude reads
([sessions](sessions.md#4-interrupt)). The composer is an editor made for
long prompts: Enter is always a new line and only `Ctrl Enter` sends, on
every device; it wraps, highlights markdown lightly, keeps an undo history
that survives what the toolbar inserts, and **Expand** (`Ctrl Shift f`)
gives it most of the screen. Vim keys are off until Settings › Composer
turns them on (On, or Auto: on with a mouse, off on touch), for every
device at once ([settings](#7-settings)); it also holds
a vimrc of maps they start with (`jk` leaves insert mode, `Space w` is
`:w`); `:w` keeps the draft now,
`:x` is done editing. Line numbers (none, absolute, or relative to the
cursor's line with the current one absolute, as Neovim's `number` +
`relativenumber`; Auto is relative with vim keys), the markdown
highlighting and the wrapping are switches there too, kept per device.
Two more go with vim keys, each a switch: the **system clipboard** is
the unnamed register (yanks and deletes go to it; the browser's paste
keys, `Ctrl Shift v` and `Shift Insert`, paste as `p` does with no
prompt anywhere, and a bare `p` reads the clipboard, which is a
permission: Chromium asks once, Firefox puts a small Paste button under
the cursor whenever the text came from another program, unless the
helper below is installed; Settings can make `p` read the register
instead), and **hop**: `,` in normal or
visual mode, then two characters, labels every match in view with the
keys you set (`asdfghjkl`, nearest match first, two-character labels
when one does not suffice) while the rest of the text dims and a line
under the text echoes what was typed; the label puts the cursor there,
or in visual mode extends the selection through it; Escape or any other
key cancels.
When a message starts with `/` the composer offers the skills Claude Code
loads for that session (the machine's, the plugins', the workspace's), as
the terminal does.

**A path is completed from the session's machine.** A word that starts
with `/`, `./`, `../` or `~/` opens a menu at the cursor with what is in
that directory: directories first, hidden names last, narrowed as you type
(a name is found from its middle too). A word that starts with anything
else (`src/`, `and/or`, a web address) opens nothing and asks nothing. The
keys are those of a Neovim completion: `Tab`, `Shift Tab`, the arrows or
`Ctrl j` and `Ctrl k` pick, `Enter` takes what is picked and is a new line
while nothing is, `Escape` closes the menu, and a click or a tap takes a
name. A directory goes on with what is in it; a space in a name is written
with a backslash before it. `./` and `../` start where Claude reads them
from: the session's working directory (often the workspace's root, not the
project's), and in the start dialog the directory the new session gets.
When the machine is offline or may not read the directory, the menu says
so. **Complete file paths as you type** in Settings › Composer switches it
off for every device. Only names are read, and only for a token that may
write prompts ([security](security.md)).

The field and its buttons are one frame, and the buttons are one row on
every screen, so the chat keeps the height:

- **+** adds to the prompt: a photo or a file
  ([attachments](attachments.md); pasting a screenshot or dropping files
  on the field does the same), a template (Settings › Composer holds
  them), a `[[note]]` link, a skill, the text opened in your editor on a
  machine (below), and the panel's keys.
- The **microphone** dictates (`Ctrl Shift d`): it records, a machine
  puts the recording into words, and they land at the cursor to read
  over ([dictation](attachments.md#7-dictation)). It shows when a
  connected machine offers it; on a phone it takes Expand's place in the
  row, and Expand moves into **+**.
- **Aa** shows the formatting bar above the text: bold, italic,
  strikethrough, code, a code block, a link, lists, a quote, a heading,
  and **Preview**, which renders the markdown in place. Each button works
  on the selection and takes its mark away again when it is there. The
  bar stays as you left it on each device; it is off at first, since with
  vim keys or on a phone it is rarely worth its row.
- **Prompt history** (`Ctrl r`) is a dialog over every prompt of the
  workspace, each text once, newest first and 100 at a time (**Show
  older**); **This session** leaves its own alone. The search takes
  several words in any order and looks through all of them; matches are
  set apart. Each prompt shows its session, its time and its length, a
  wide screen shows the picked one in full beside the list, a phone opens
  it in place. `Enter` or a tap uses it instead of the text (undo brings
  the draft back), `Shift Enter` inserts it at the cursor.
- **Expand** (`Ctrl Shift f`), then the session's own buttons: Stop while
  Claude works, and Send.

`?` anywhere outside a field, or the round **?** at the end of the rail
(on a phone in **More**), lists every key:

| Keys               | Does                                          |
| ------------------ | --------------------------------------------- |
| `Ctrl Enter`       | Send (`Enter` is a new line)                  |
| `Ctrl Shift Enter` | Leave it as a note: read with the next prompt |
| `Ctrl Shift 1–9`   | That quick reply                              |
| `Ctrl .`           | Stop the turn                                 |
| `Ctrl g`           | Edit in the editor on a machine (below)       |
| `Ctrl Shift f`     | Expand the field, and back                    |
| `Ctrl Shift d`     | Dictate; again to finish                      |
| `Ctrl j`           | Go to the open question                       |
| `Ctrl ↑` `Ctrl ↓`  | Walk the prompt history                       |
| `Ctrl r`           | Search the prompt history                     |
| `Ctrl f`           | Find in this session                          |
| `Ctrl b` `Ctrl i`  | Bold, italic (with vim keys: in insert mode)  |
| `Ctrl e`           | Code block around the selection               |
| `Ctrl p`           | Preview                                       |
| `Esc`, then `i`    | Leave the field (vim: normal mode), come back |
| `c`                | **+**, outside a field                        |
| `?`                | Every key, outside a field                    |
| `Ctrl k`           | Search everything                             |

**The Firefox helper.** Firefox lets only extensions read the clipboard
without its Paste button (the `clipboardRead` permission is checked on
the extension, never on a site), so `firefox-ext/` holds one of a few
lines: a content script on the panel's origin that answers the page's
request for the clipboard. With it, `p` reads the clipboard at once, as
in Neovim; without it the page falls back to the browser's own read and
its prompt. Settings › Composer says whether it is on the page. To use
it: set `matches` in `firefox-ext/manifest.json` to your hub's address,
sign it (release Firefox installs signed extensions only; `web-ext sign
--channel unlisted` with an AMO API key, from `nix run nixpkgs#web-ext`,
gives an `.xpi` in a minute), then install the `.xpi` from the file, or
through Home Manager with `buildFirefoxXpiAddon` from the NUR. The
extension asks for nothing but reading the clipboard, and answers only
the page it runs on.

**Drafts live on the hub.** What you type is kept there after a short
pause (and on the device meanwhile), so a prompt begun on the phone is on
the desktop, a reload or a closed tab loses nothing, and the start sheet
opens with what you left in it. A draft belongs to one session. It is
dropped when its prompt is sent, or after 90 days untouched, and then it
goes from the field on your other devices too, unless you typed on there.

**Edit in the editor** (`Ctrl g`, the terminal button) opens the draft in
an editor on a machine, as Claude Code's own `Ctrl g` opens the prompt in
`$EDITOR`: the collector there writes the text to a file and runs its
`edit.command` (off by default; the Home Manager module's `terminal` and
`editor` set it, such as `ghostty -e nvim {file}`,
[configuration](configuration.md#4-collector-keys)); the field waits,
with Cancel, until the editor closes, then takes the file's content. Exit
without saving (`:cq`) and the text stays as it was. Which machine:
Settings › Composer names one; else the machine this device sits on,
which the hub tells from the address (a connected collector linking from
the same one; behind the module's nginx the client address is passed
on); else the session's own machine; else the first connected one whose
collector has the command. A machine without the command cannot be
picked; one that disconnects while the editor is open frees the draft,
and the text saved later still lands when its collector comes back.

**Actions** in the top bar has what can be done with the session: **Open
on**, **Wrap up**, **Move or switch…** (another machine, another model) and
the rest; **Resume** is at the foot once it ended ([sessions](sessions.md)).

### Looking into a subagent

A subagent's bar, its card or its name in the list of sessions opens it in
the dock's **Agents**; the chat and what you are writing stay as they are. A
subagent is no chat: Claude talks to it, you talk to the session. So it has
no bubbles and no message field, but three parts:

- **Task**: what Claude told it, folded to its first line.
- **Work**: its steps like those of the chat, open while it works and folded
  once it is done, and the subagents it started itself.
- **Result**: what it came back with.

When Claude writes to it again, that is a further round under the first
(**Told again**, work, result). The arrows go to the one before and after
it, the line above its name out through the ones it is under. **Give this
agent the whole page** makes it large; Escape or **Back to the chat** goes
back to where you left the chat, and when the session asks you something
meanwhile, the foot of the page says so. Without a subagent picked the
module has the bars of all of them.

One that ran before the hub kept what subagents do, or longer ago than
[texts are kept](data.md), has only its card.

## 3. Projects

![Projects: two requests from Claude for a project, two pinned projects, then a workspace's own band with its projects under it](images/projects.png)

Each workspace's projects with their board (open issues), live sessions,
progress, documents, memories and the note graph, and a reader and editor
for every note ([knowledge](knowledge.md)). The worktrees of every
repository and machine have a page of their own, **Worktrees**
([worktrees](worktrees.md#5-where-it-shows)).

**A workspace** is a band in its own colour, above its projects. It stands
for what belongs to the whole workspace and to no single project: the
sessions at its root, its own open issues, memories to check. It starts a
session at the root, opens the workspace's settings, makes a project or a
note (**New**), and has the rest under **⋯** (rename, archive, delete). Its
name opens the workspace's own page, whose tabs are about all of its
projects together. Workspaces are managed on a page of their own, **Manage
workspaces** under **Actions** or System › [Workspaces](#51-workspaces).

**A project** is a tile: the sessions at work there or what was done last,
its open issues, and when it was last touched. The latest come first, and
one nobody touched for three weeks is a small tile below the others. Under
the pointer are a new session, a new issue, the pin and **⋯**.

**An order of your own.** Drag a tile (with a mouse or a pen) to another
place, to the small ones and back, or to the top, where the **pinned**
projects stand. The tile's menu has the same, for a finger too: **Pin to the
top**, **Show it small**, **Show it large**, **Move up**, **Move down**. A
project you made small is large while a session works there. **Actions ›
Latest first again** forgets the order and keeps the pins. All of it is the
same on every device.

**The board** of a project has the sessions working there on top, then
what is in progress, and the other open issues in a column per priority.
Drag a card to another column to change its priority. What was closed this
week is folded at the end. On a phone the priorities are under each other,
each to fold, and **⋯** on a card has its priority.

**Settings of a workspace and of a project** have the same three parts:
what it is (a workspace's name, identifier and machines; a project's name
and whether it is private), what the sessions in it go by, and the danger
zone. A project's settings are as its workspace has them until they are
changed there.

**What a project is.** The hub keeps the list of each workspace's
projects. A directory under the workspace is a project only once it is on
that list: every project has its card (one without a note too), sessions
start only in a project, and notes, claims and reports are filed under
one.

**Making or adding a project.** **New project** (on Projects, or a
workspace's **New** menu) offers two ways:

- **New directory** makes the directory and runs `git init` in it (no
  commit). A name a project has is refused, and a removed project's offers
  **Restore it**.
- **Existing directory** lists the directories a machine has under the
  workspace and that are no project yet; the one you pick becomes a
  project under its own name, as it is (nothing is made or changed in it).
  A name with a space in it can be no project's: the dialog says how many
  it left out for that.

**On your machines**, below, asks every machine that has the workspace
while you type, and says what each has in the project's place and how its
files get there:

- **With the workspace sync**, one machine makes the project and it comes
  to the others by itself.
- **Without it**, each machine has files of its own. One machine makes the
  project: this device's, or the first that is connected. The others say
  "clone it there later". You can tick them too, but then each gets an
  empty repository of its own, with no history in common.
- **A directory of that name is there already.** The same repository (the
  same remote address, or the same first commit) is the project without a
  question. Anything else is shown, and you say **Yes, it is** or take
  another name: within a workspace a name is one project on every machine.
- **A machine that is not connected** is not waited for. What it last
  reported counts; a directory of the name it has besides is the project
  once it connects.

The project's **Settings › On your machines** shows the same list later,
with a repository that is not the one the other machines have marked.

Either can be private from the start ([private projects](private.md)).
Opening a project's page for a directory that is none says so ("cv is a
directory, not a project in ccdash") with **Add it**.

**When Claude asks.** A session that wants to file something under a
directory that is no project asks with `project_request`
([knowledge](knowledge.md#2-tools)). The request shows as a prompt on the
session, in a **Requests** strip at the top of Projects, and as a
notification: **Add**, **Add as private** or **Refuse** (with a note, if
you like); for a removed project **Restore with its notes**, **Restore
without** or **Refuse**. The session works on meanwhile and counts as one
that needs you. Answering takes `projects:manage`; the request is taken
back when its session ends. **Claude adds projects without asking**
(Settings › Knowledge, per workspace) lets a session's write add the
directory by itself; you are then told that it did.

A session can also ask for a project that nothing has yet ("Claude wants
to make a new project **nixos-upgrade** on laptop: a new directory with
an empty git repository"): **Make**, **Make as private** or **Refuse**.
Make has the session's machine make the directory and run `git init` in
it, as New directory does, and the project is listed once the machine
says it did. This one always asks, the setting above or not. When the
machine cannot make it, the prompt says why ("not made on laptop: laptop
is not connected") and stays for another answer.

**Removing and restoring.** A project's **Settings › Danger zone ›
Remove…** shows first what goes, then asks you to type the project's
name:

- **Notes**: archived (the default: retired, still searchable), moved to
  another project, made workspace-wide, or deleted with their reports.
- **Directory**: kept, deleted on one machine, or deleted everywhere.
  Everywhere means every machine of the workspace (an offline one when it
  comes back, listed until then). It also takes the workspace sync's copy
  on the hub once no machine is left.
- **What each machine would lose**: uncommitted files, commits on no
  remote, stashes, worktrees outside the directory. A machine holding any
  of it refuses until you tick "Delete it anyway".
- **While a session works in the project**, nothing happens.
- **Archives first**: the notes as a `.zip`, and the hub's copy of the
  repository as a git bundle (with the workspace sync).

The project's settings go with it (its Private mark stays), and its
sessions' history stays. A removed project is listed under **Removed** at
the foot of its workspace on Projects, and its name stays taken.
**Restore…** there (or New project › Existing directory, or its page)
makes it a project again, with the notes its removal archived when you
leave that on, as far as they are still archived; what was moved or
deleted then does not come back. When no machine has its directory any
more, the dialog offers to make a new one.

**Renaming a project** (Settings › The project › **Rename…**) moves its
directory on every machine (an offline one when it comes back) and repairs
git's links to its worktrees, inside it or elsewhere. Its notes, settings
(Private too) and sessions move with it, and the hub remembers the old
name, so the session list shows its old sessions under the new one. Nothing
moves while a session works in it.

With the workspace sync, the old name stops travelling. The new name is
carried anew: one machine seeds it and the others adopt it by themselves.
The old name's copy on the hub is forgotten once every machine has moved.
Claude Code's own transcripts keep the old directory: `claude --resume`
lists them from there.

**Search** is one thing everywhere: the box on Projects and `Ctrl k`, from any
page. It looks through every note's title, summary and body by word prefix,
ranked across workspaces (those in the scope), with the matching text shown.
Every word has to match. Narrow it by kind (or `kind:issue` in the text),
order it by best match, newest or most recalled, and leave out retired
notes, which otherwise come after the live ones. Projects shows a page at a
time and picks what an export takes: the notes of the page, or all that
were found (500 at most). `Ctrl k` finds sessions and pages too (and offers to
search the past sessions for the text), and a note opens beside the page you
are on. Typing `[[` in the composer searches the same way and inserts the
link.

**Graph** is for exploring what the notes say about each other.

- **Search** (`/`) is the same full-text search: matches stay bright and the
  rest dims, `n` steps through them, **Only matches** hides the others.
- A click selects a note: it and its neighbours stay bright, and the panel
  beside the graph shows its links to walk along. A double click, or
  **Open**, reads it. With nothing selected, the panel has the numbers and the
  most linked notes.
- **Local graph** (`l`) keeps only what is within 1 to 4 links of the note.
- **Path from here** (`p`), then a click on another note, finds the shortest
  way between them.
- The bar filters by kind, project, retired notes and notes without links; the
  slider goes back in time and plays the growth.
- **Display** sets the colour (kind, project, age, links, recalls), the size,
  the layout (free, by project, along a timeline), which kinds of link count
  and the physics. It is the same on every device (Settings › Appearance
  has the same choices).
- **2D or 3D** (`d`). 3D uses WebGL and is fetched the first time it is
  asked for; drag rotates, the wheel zooms, right drag pans. Layouts are 2D's.
- **Full screen** (`f`). Notes and the start sheet open on top of it.
- `0` fits the view, Esc steps back: the path, the selection, the local graph,
  then full screen. Two fingers zoom on a phone.

**In the graph**, on any note, opens the graph with that note selected.

**Work on this**, on an open issue's card and in the issue itself, opens the
start sheet with its workspace and project picked and a prompt written, to
edit. The session claims the issue as soon as it reports, so the card moves
to In progress with the session on it.

**Settings**, the last tab of a workspace's and of a project's page, has
what the sessions working there go by: whether a starting session is told
to work in worktrees, and which of their events notify (permission
prompts, questions, plans, finished turns). Each row says where its value
comes from: **As everywhere**, **As its workspace**, **Default**, or
**Set for this project**. A change sets it for this project (or
workspace) only; **Reset** gives it back to the place above. The same rows
under [Settings](#7-settings) name the workspaces and projects that have
their own value, each a link to this tab.

**Progress** is a timeline, newest day first, 50 entries at a time
(**Show older**), with a search over all of them and a range. A day has a
chapter per session that logged something (a link to it), with its entries
under each other: the first line, what follows it, and the issue it is on
with whether that is open or closed now. **All of it** unfolds the whole
entry in place.

## 4. History and Analytics

**History** draws the sessions of a time range as lanes coloured by state,
with the totals, time per project, the most used tools and the 5-hour
limit over time. A span is 31 days at most, anywhere in the past the hub
keeps.

![History over the last hour: totals, each machine's share, four sessions as lanes (working, on a permission prompt, your turn) and the time per project](images/history.png)

![Analytics over seven days: prompts, working time, waits, cost, lines changed and peak memory, each machine's share and the daily activity](images/analytics.png)

**Analytics** sections:

| Section     | Answers                                                                                                            |
| ----------- | ------------------------------------------------------------------------------------------------------------------ |
| Overview    | daily activity, when you prompt (weekday × hour), work per prompt, cost, lines changed, CPU and memory per project |
| Waits       | how long sessions waited on you and how fast you replied, apart from parked time                                   |
| Parallel    | how many sessions worked or waited at once; time everything waited with nothing working                            |
| Limits      | how often each limit ran out, what a week leaves, a typical day and how spiky, this week against the usual         |
| Projects    | time, prompts, cost, lines, tool calls, compactions and CPU per project, wherever its sessions ran                 |
| Worktrees   | how many were made, landed or dropped, how long one lives, per repository, which are open the longest              |
| Turns       | what fills a turn, the slowest tools and commands, the commands that fail most                                     |
| Context     | compactions and how full sessions got                                                                              |
| Tokens      | tokens by type, cache hits, API latency, commits, edits by language (needs telemetry)                              |
| Permissions | what asks you most, grouped by the rule that would cover it, how you answered                                      |

A **wait** runs from Claude handing the turn back to what came next: a
reply within an hour counts as waiting on you; a later reply, closing the
session or leaving it open counts as parked; Claude carrying on by itself
(a task notification, a wakeup) counts as neither. Permission prompts
always count.

**Limits** finds each limit's windows in the readings of the range: a week
runs on the server's schedule, a fall to below half is a reset ahead of time
(or another account), and a reading counts only when its session asked the
server something since its last one, as an idle session repeats old numbers.
What a week leaves at its reset counts the weeks that ran at least half their
length; a typical day counts the whole days with any use, and **steady or
spiky** is how much they differ (the standard deviation over the mean: under
0.4 steady, past 0.8 spiky). **This week against the usual** sets the open
week beside the weeks before at the same point of their run, and **by the
reset, as usual** adds to the reading now what each of them spent from there.
The 7-day limit also gets each day's spending and its weekday × hour map; the
5-hour windows get how high they went.

The time range in the top bar: quick ranges or an exact span, `‹ ›` to
step, `⊖` to double it, and dragging across a time chart zooms in. Every
chart has a tooltip and a table view. Analytics takes a span of up to a
year: two days or less are summed by the hour, up to a quarter by the day,
anything longer by the week from Monday. The picker says where the history
starts, and **Everything kept** is the span from there to now. A range that
reaches back past it starts where the history does.

**Worktrees** comes from a log the hub keeps of what the machines report:
it starts the day the hub first hears of a worktree, and what was there
that day counts as open, never as made. A worktree that travels counts
once. How one ended is read off the last thing a machine said of it:
nothing uncommitted and nothing its repository lacked is **landed**; one
that still held either is **dropped**; one that never held either was
**never used**.

**Settings › Deployment** says since when the hub keeps its history, how
large the database is and, after **Measure**, where the space goes: the
texts (prompts, replies, tool output) apart from the numbers History and
Analytics sum up ([data](data.md#2-what-the-database-keeps)).

The Tokens section and the approval sources under Permissions need Claude
Code's OpenTelemetry export: `services.ccdash.claudeCode.telemetry.enable`
sets the `OTEL_*` variables and starts a receiver in the collector on
`127.0.0.1:7839`. It keeps counts and timings only; prompt text stays
redacted, as Claude Code sends it by default.

## 5. Machines, workspaces and the syncs

**System** in the rail holds this section's pages. **Files**, also in the
rail, lists what was attached to prompts and is still on the hub, with
Keep and Delete; a picture or a video opens over the page, with the
previous and the next one a key or a swipe away
([attachments](attachments.md#4-files-what-is-kept-and-for-how-long)).

![Machines: the hub's own machine and two nodes with uptime, CPU, temperature, memory, battery, the screen's lock state, their sessions and a Lock button](images/machines.png)

**Machines** shows the hub's own machine (uptime, CPU, temperature,
memory, disks, system), then every node, that is every machine with a
collector. A node's card has how it is doing (up, CPU, temperature,
memory, battery), its link and round trip, the sessions on it, its copy
of Claude's state, its share of the workspace sync, whether its screen is
unlocked (with **Lock**), and **Wake** while it is down. A node's page
starts with the machine itself:

- tiles for uptime (with the time slept and the last resume), CPU,
  memory, each disk and the battery
- the OS, the kernel and whether a reboot is pending
- its power: Lock, Suspend, Wake, Forget ([machines and power](machines.md))

Then it gathers what the other areas know about the node:

- the sessions on it now
- Claude's usage there over the range in the bar (sessions, working time,
  cost, lines, CPU, activity by state)
- its copy of Claude's state
- its workspace sync (units in step, what moved and what it cost in the
  range, the units not in step there, its large transfers)

Host names in the Workspace sync area open it.

**Harness** keeps what Claude Code is told: instructions (a markdown file
each, as under `~/.claude/rules`, with `paths:` in its frontmatter when it
is for some files only) and skills (`SKILL.md` and whatever stands beside
it), for every machine or for one workspace. One for a project is a
workspace's with `paths:` under the project's directory
(`storefront/**`): Claude Code then has it when it touches that project's
files, and nothing is written into the project's repository. The list
names the project beside the workspace and says when Claude has each
text (not known, where the hub does not read all of a frontmatter); with
workspaces picked it shows theirs and the ones for
everywhere. A workspace's page and a project's page under Projects have
the same list as their **Instructions & skills** tab: the project's own
("Only storefront"), the workspace's ("All of acme", or "Parts of acme"
for paths that reach further than one project) and everywhere's, with
the drafts that wait and a new one started with its place filled in.
Every change is a version, and a new version is a draft:

- A draft's card shows it as a difference from the published version,
  with what the hub noticed in its files: a frontmatter it cannot read for
  sure, a character that draws nothing on a screen. The difference writes
  such a character out (`⟨U+200B⟩`), and one that passes for a space or a
  carriage return too.
- **Publish** asks first and says what the version replaces. The other
  drafts that wait are merged with it: each becomes a version made from
  the new one, with both changes in it, and its card says so, since its
  text is another now. Where two changed the same lines, or lines next to
  each other, nothing is merged: that draft says in which files, and its
  button names the version it goes over. The session it came from is told;
  when it proposes again, that draft is withdrawn and stays in the history.
- **Reject** and **Withdraw** (by whoever made the draft) keep it in the
  history; **Restore** there makes a draft of any older version again.
- **Remove** takes an entry away with its history kept, and its files off
  the machines (but for a copy that was changed there); publishing a
  draft of it brings it back. Ticked rows of the list are removed
  together, after a dialog that names them; the state filter **Copied
  from a project** finds what an import took from a project's directory.
- **Edit** opens the published text in the composer's field, as a text
  that is no prompt: its Vim keys, wrapping, line numbers and the other
  choices of Settings › Composer, the formatting bar with its preview,
  the expanded view, `[[` for a link to a note (in a markdown file; in a
  script it is typed as it is) and dictation; no templates, no prompt
  history, no limit on the length. The preview shows a frontmatter as a
  block of its own and runs and fetches nothing of the text, which may
  be another writer's draft: raw HTML is written out, a picture is its
  words. Ctrl Enter and `:w` save. A text that opens (Edit, a new entry's
  text, another file of a skill) has the focus, so its keys are there
  without a click; not on a touch screen, where that would raise the
  keyboard over it. A skill's other files
  are added by path or from the device. A text keeps its line ends (CR LF
  stays CR LF). Saving makes a draft; **Edit further** on a draft makes
  another from it, which is behind the published version where the first
  one was.
- **New** asks for the kind, the place (everywhere, a workspace, or one
  project of it, which is what the paths say: picking a project writes
  `<project>/**`) and the name, then opens the text. Once the text is
  changed its frontmatter is the word on the paths, and the fields say so.

What is published is written to `~/.claude` or to the workspace root's
`.claude` on every machine that has the workspace, within seconds where
the machine is on. A skill is there for running sessions too; an
instruction reaches a session at its next start or compaction. The
**Machines** column counts the machines that have the published version,
and an entry's page says of each other one what holds it back:

- **name taken**: a file of that name is there and ccdash did not write
  it. It is never touched; move or delete it, and the entry is written.
- **changed there**: somebody changed the written file. It stays as it
  is, and the change waits as a draft of that machine. Publishing it
  takes it to every machine; rejecting it writes the published text back.
  Where the hub cannot keep it as a draft, the page says why.
- **not written**: the write failed, with the reason; it is tried again
  every minute.

A session proposes a change, or a new instruction or skill, with the tool
`harness_propose`. It waits here as a draft like any other, you are
notified as for a permission, and the session hears with its next prompt
what became of it. On the session's page it is a card above the message
box, like an approval: what it changes and why, the difference from what
is published, **Publish**, **Reject**, and **Open** for its page here.
**Reject with a note** says what to propose instead: the session reads it
with its next prompt, and it is kept nowhere else. No session waits for
the answer, so the card folds to its first line, and what the session
asks permission for stands before it. A proposal that could not be merged
with what was published since is decided on its page. The chat keeps a
line where it was proposed, with what became of it. The number beside
**Harness** counts those that wait, also what was changed on a machine.

The area's second tab, **On disk**, lists what the machines have of the
files Claude Code reads, as their collectors last reported them: the
`CLAUDE.md` files (`CLAUDE.local.md` and `.claude/CLAUDE.md` too), the
rules and the skills in each machine's Claude directory, in a workspace's
root and in the projects directly under it. A row names the file from
where it lies (`~/.claude/CLAUDE.md`, `acme/storefront/CLAUDE.md`), the
machines that have it, when Claude has it, and how it stands to the hub:

- **not in the hub**: no entry of it. **Import…** makes one.
- **differs from the hub**: an entry of it has other text. The file's page
  shows what the disk has other than the version it is compared with;
  Import makes a draft of that entry.
- **differs between machines**: the machines have more than one content of
  it. Its page lists them and shows what one machine has other than
  another; one of them is imported there.
- **waits as a draft** and **in the hub**: nothing to import; the row
  links to the entry.
- **not read**: its machine could not take it (not UTF-8, too large, too
  many files, a link that leaves its directory), and the row says why.
  Nothing is imported of it.

A file that is a symbolic link says where it points, and of one into
the Nix store that something else writes it. A collector follows a link only
where it leads to what Claude Code would read as that file: into the Nix
store, when the link is written as a store path; from a `CLAUDE.md` or a
rule to a Markdown file of the same place (from a workspace's root never
into a project); inside a skill to the skill's own files. Any other link
is listed and not read, and its row says why
([what reaches the hub](security.md#5-what-reaches-the-hub)). The same
list stands under the
entries on a workspace's and a project's **Instructions & skills** tab,
with what lies there and what reaches it from further out: a rule of the
workspace's root whose `paths` lie in another project is not on this
project's tab, as an entry would not be.

**Import** takes one file or the ticked ones together. Files of projects
among them are left out unless you say otherwise: a project keeps its
own, so Claude would read the text twice, and the copy would not follow
it. The dialog lists each file with what it becomes: a draft of the entry
it belongs to, or a new entry under a name. What lies where the hub's
entries are written (a rule directly under `rules` and a skill, in a
Claude directory or a workspace's root) belongs to the entry of its
name; a `CLAUDE.md`, a project's own files and a rule in a directory
under `rules` belong to
the entry they were imported into before, and to none until then. An
import binds such a file to its entry, also when its draft was rejected:
the next import of it is a draft of that entry again, and removing the
entry frees the file for another name (the form says so for an entry
that was never published). A rule
and a skill keep their own name; a `CLAUDE.md` has none and is proposed
as `global` (a Claude directory's), else as its workspace's or its
project's name. Where an entry has that name already, a project's file
is proposed with its project before it (`shop-style`), anything else
with a number; a skill keeps its name, since it is called by it, and the
form says that the name is taken. The hub refuses a new entry under a
name whose own file lies on a machine and is another file (a rule
`api/errors.md` as `api-errors` beside a rule `api-errors.md`), and says
which. A project's own file or rule is
proposed with `<project>/**` as its paths, since in the hub an entry is
its workspace's and the paths say which project it is for; a draft of an
entry is proposed with the paths that entry has. The paths are in the
form to change or to clear, and nothing the form does not show is sent.
A text that has a frontmatter of its own, and a skill, is taken as it
is, with a line on what to change after; a private project's file says
that its entry is read with the workspace's. The
drafts wait like any other, or, for a token that holds
`harness:publish`, the import publishes them in the same step as they
are on disk ("what Claude reads today"); what replaces a published
version says so before it is sent. Each file's row then says what came of
it; a refused one stops no other. A version that was imported says where
it lay, on its draft's card and in the history. Nothing on a machine
changes by an import: the file it was imported from has the name, so it
stays, and the entry is written once you delete it.

Drafting and importing need `harness:write`; publishing, rejecting and
removing need `harness:publish` ([who may do what](security.md)).

**Claude state** is each machine's copy of `~/.claude` (the [state
sync](state-sync.md)): machines with Resync, conflicts with their
resolutions, sizes and growth.

### 5.1 Workspaces

Every workspace with the machines it is on: where it is there, what is in
it, and what waits for your word
([what each line means](getting-started.md#2-workspaces-and-projects)).
A directory that turned up on another machine is counted on System until you
answered. **Look again** asks the machines anew.
All of it takes `workspaces:manage`, and never a key held to some
workspaces.

- **New workspace** makes one of a new directory or of one a machine has,
  and says for every machine what will happen there before it does.
- **Not on this machine…** (a machine's **⋯**) leaves a machine out: its
  sessions there belong to no workspace from then on, past ones stay. The
  directory stays too, with what ccdash wrote into it (instructions and
  skills under `.claude`).
- **Elsewhere…** says where it is on one machine, or where it is to be
  made: you go to what it lies in, and its directory is called by the
  workspace's identifier there too.
- **Rename…** changes what it is called and nothing else.
- **Archive…** takes it out of every list and search with everything kept.
  Sessions in its directory get no notes and can write none. It is under
  **Archived workspaces** at the foot of the page, with **Restore…**.
- **Delete…** shows what goes for good (its notes, projects, reports,
  instructions and settings) and offers the notes as a `.zip` first. **Its
  directories stay on your machines for you to clean up**: the dialog
  lists them by machine, before and after. With the workspace sync on,
  **Stop syncing it** also deletes the hub's copies; left off, the sync
  goes on, and what you delete on one machine is deleted on the others.
  The history of its sessions stays, in no workspace.

Everything here is about all that is in a workspace, so nothing happens
with one click: a dialog says first what follows from it. Archiving,
restoring and deleting also ask you to type the workspace's identifier.
Archiving and deleting do nothing while a session works in it. A session
of a machine that is off counts as well; if the machine is gone for good,
forget it under Machines. ccdash never moves a directory: move it
yourself, then **Find it…** on that machine.

### 5.2 Claude state and the workspace sync

Claude state and Workspace sync are in **System** only while their sync is on
(a collector with `sync.enable`, a hub with `workspace.enable`); so are
their lines on the Machines page. Each collector tells the hub
what it does, so Open, Edit, Start and Wrap up show only on machines that
can.

**Workspace sync** is the workspace root on every machine (the [workspace
sync](workspace.md#7-the-workspace-sync-area)), in sections: **Overview** (the
tiles, what needs you with the buttons at hand, the machines in a line
each, the last day's traffic, the units that changed last), **Units** (a
sortable table with a search, state filters and a chip per machine, new
directories, held snapshots, conflicts; a unit's page with
its state on every machine, diverged branches, conflicts, the ignored
directories with a switch each, overrides and the snapshot history),
**Machines** (a card per collector: the link's round trip, what it moved
today and this week, the rate of its large transfers, what the sync cost
in CPU, I/O and memory), **Statistics** (the range in the bar, a year back: traffic,
pushes, CPU and memory per machine, the hub's repositories, conflicts) and
**Configuration** (the rules with live match counts and what each never-
travelling name keeps home, previewed by the hub as you type; then the
coverage: what travels and what stays home on every machine, and why).

## 6. Themes

Settings › Appearance › **Size** sets how big the panel is on this device:
text, buttons and spacing change together, in five steps from Smallest
(80 %) to Largest (125 %). Auto, the default, is Small (87.5 %) on a phone
and Normal on a tablet or a computer: a phone's own apps set their text a
size under a web page's, and at Normal the panel's bars take the room the
chat needs. A zoom set in the browser, or in an installed app's site
settings, applies on top; set it back to 100 % before judging the sizes.

The menu of **ccdash** at the rail's foot picks the mode (system, light,
dark). Settings › Appearance has that and the colour scheme, per device:
Neutral, ccdash, Catppuccin, Gruvbox, Nord, Tokyo Night, Rosé Pine,
Everforest, Kanagawa, Solarized, Dracula (dark only), or **Wallpaper**.

**Wallpaper** follows a machine's desktop colours, as they change. The
collector reads them from the files the desktop already generates, on every
machine that has one, and reports them to the hub, so the phone can follow
them too:

| Read first                          | Otherwise         |
| ----------------------------------- | ----------------- |
| `DankMaterialShell/dms-colors.json` | `wal/colors.json` |

Both under `$XDG_CACHE_HOME` (`~/.cache`).

DankMaterialShell's has both modes and Material's colour roles; pywal's has
one mode, which then decides light or dark. The newer file wins, so running
`wal` on a machine that used to run DankMaterialShell takes effect. pywalfox
needs nothing here: it shows the same `wal/colors.json` in Firefox, and a page
cannot read an extension. With several machines reporting, Settings ›
Appearance picks which one to follow; a machine that stops reporting leaves
its last colours in place.

A palette names colours, not meanings: pywal fills its slots in any order. So
the panel takes each state's hue from the nearest colour the wallpaper has,
makes one at the wallpaper's strength when it has none, and moves lightness
until text reads against the background (`web/src/lib/theme.ts`).

## 7. Settings

Settings come in groups, each a card under a heading that names its
subject and says where its values live:

| Mark              | Lives                                             | Changed                           |
| ----------------- | ------------------------------------------------- | --------------------------------- |
| **Every device**  | on the hub: the same on the phone and at the desk | here; the others follow at once   |
| **This device**   | with this browser (theme, size, its token, push)  | here; other devices keep theirs   |
| **Set in a file** | in the hub's or a machine's configuration file    | there, with a rebuild; shown here |

A click on a group's heading folds it away, and the device remembers
which ones it keeps folded. A group whose subject one setting switches
on has that setting in its heading and stays folded while it is off:
**Vim mode** (Auto, On, Off) with the clipboard, hop and the vimrc under
it, **Stale memories** with its two thresholds. Turning the setting on
unfolds the group; so does a search result that leads into it.

The sections:

- **Composer**: how the field behaves, shared. The text field (line
  numbers, markdown, wrapping, completing file paths), vim mode (off by
  default; Auto is on with a mouse and off on touch) with the clipboard,
  what a bare `p` pastes, hop and its label keys and the vimrc, quick
  replies (up to 20, in an order), templates (up to 50), whether photos
  are made smaller before upload, and how agents are drawn in the list of
  sessions and in the chat. This device's own: which machine
  puts dictation into words and which opens the external editor.
- **Appearance**: this device's theme, colours, size, whether code wraps
  and how much moves. Shared: the background (none, dots, a grid and
  others, how strong it is, and whether it is behind the project pages or
  every page; **Actions › Background…** on Projects leads here) and how the
  knowledge graph is drawn (the same choices as under Display on the graph
  itself).
- **Notifications**: what notifies at all and after how long, shared
  (permission prompts, questions, plans, finished turns; the wait before
  a notification, the short one of a device at the desk and the longer
  one while the session's window has focus; which workspaces notify).
  Then this device: push, whether it stands at the desk (a desktop
  browser, notified in the place of a desktop notification), the kinds
  it wants of those, a test; and every device the hub sends to with how
  the last one went.
- **Terminals**: after how many idle hours a shell on a machine is ended
  ([terminal](terminal.md#10-idle-shells-end-by-themselves)).
- **Knowledge**: whether every starting session is told to work in
  worktrees; whether memories nobody looked at are marked stale, and
  after how many days without being verified or recalled.
- **Devices**: this device's token and the panel as an app, a link that
  pairs one more device, a key for a program (read-only, an observer or
  everything, with an expiry, shown once), each for every workspace or
  for those ticked, and every paired device and key with what it may do
  and sees, renamed, changed and revoked
  ([security](security.md#3-what-a-token-may-do)).
- **Deployment**: read-only. What the hub does and keeps (history and the
  texts, the database's size and, after **Measure**, where the space
  goes) and what each machine's collector does, each with the key in the
  file that sets it ([configuration](configuration.md)).

**Find a setting**, beside the sections, searches all of them by name and
by what a setting does, in any order of words; a result opens its section
with the row marked. The palette (`Ctrl k`) finds settings the same way.

A setting marked **Per workspace or project** can be given its own value
on a workspace's or a project's [Settings tab](#3-projects); the row here
then names the places that have one. What is set here holds everywhere
else.

Beside a setting's name stands its **identifier** (`composer.vim`,
`notify.turns`; for what a file sets, the key in the file:
`store.retention_days`). A click copies it, and the search finds a
setting by it.

A setting that is not at its default has **Reset** beside its name. What
is written in several strokes (the vimrc, the quick replies, the
templates) is given on **Save**; a switch or a choice at once, a slider
once it rests. When the hub cannot be reached a change is not taken, and
the row says so.

Before a setting was shared each device kept its own. The first device
that opens the panel after the upgrade gives the hub what it had; a
device whose own differ is told once, on top of Settings and in a line on
the other pages, and picks: **Use this device's everywhere**, or **Keep
the shared ones**.

What opens over the page (a menu, a dialog, a sheet, a tooltip) fades in
and out in a tenth of a second; a system set to reduce motion gets it at
once.
