# Development

1. [The daemons](#1-the-daemons)
2. [The panel](#2-the-panel)
3. [Checks](#3-checks)
4. [The demo](#4-the-demo)
5. [The rig](#5-the-rig)

## 1. The daemons

```sh
direnv allow                                            # or: nix develop
just build                                              # target/debug/ccdash: §3, "The dev binary"
target/debug/ccdash hub --config hub.toml               # http.listen, collect.tokens, store.path
target/debug/ccdash collector --config collector.toml   # hub.url = "ws://127.0.0.1:7837/collect"
```

- `CCDASH_RUNTIME_DIR` (sockets) and `XDG_STATE_HOME` (outbox, sync index)
  give a second collector, or the hooks of a test session, a place next to
  the real one.
- `CCDASH_LOG=info,ccdash=debug` for more log; one module's is named with
  its crate (`ccdash_hub::hub::http=trace`), as the log's lines name it.
- For trying a change end to end, [the rig](#5-the-rig) starts both with
  the built panel in one command (`just rig up`) and plays hook payloads
  into them.
- A route under `/api/v1` is added through `Routes`
  (`crates/hub/src/hub/routes.rs`) with the permission a token needs for
  it ([security](security.md#3-what-a-token-may-do)); there is no way to
  add one without. A new permission is a line in
  `crates/data/src/permissions.rs`, and `just types` hands the list to
  the panel. The tests walk every route with a read-only key and an
  owner's (`just test permission`). What an answer or the stream holds of
  another permission than its route's is left out for a token without it
  (`Seen::may`, `Seen::update` in `crates/hub/src/hub/http/seen.rs`), with
  a line in security's table and a test.
- What an answer or the stream names of a workspace is left out for a
  token held to other workspaces
  ([security](security.md#4-what-a-token-sees)): a handler takes `Seen`
  and asks it (`Seen::check`, `path`, `unit`, its `sight`). The leak test
  (`just test leak_tests`) reads every `GET` of the route table and the
  stream with such a key, on a hub seeded with two workspaces whose every
  name carries a marker, and fails on the other workspace's marker. A new
  route is read without being listed; one with a parameter needs its ids
  in `World::asks` (`crates/hub/src/hub/http/leak_tests.rs`), one that
  names nothing of a workspace a line in `NAMELESS` there and in
  security's section 4.2, and a new kind of data its seed in `world`. The
  same world has devices that get notifications, with a sink that records
  what each is sent in the place of the push service: a notice is read
  like an answer (nothing of the other workspace, of what stands in none,
  or beyond the device's permissions), and a new kind of notice or of
  button gets its lines in
  `a_device_is_notified_of_nothing_its_key_does_not_see`.

## 2. The panel

`web/` is SvelteKit with Svelte 5, Tailwind, shadcn-svelte and LayerChart;
Node and npm are in the devshell.

```sh
cd web && npm ci
npm run dev                   # Vite on :5180; /api and /act go to CCDASH_HUB (127.0.0.1:7837)
just live up                  # the same detached, on this checkout's rig: "The live stack" below
just live up real             # and on a hub in use, signed in with a key (CCDASH_HUB, CCDASH_KEY)
just web                      # svelte-check, prettier, eslint, npm test (Node's own runner, for helpers
                              # that import nothing: web/tests, and *.test.ts beside the code in src/lib)
npm run build                 # → web/build, what a hub started in the checkout serves
```

- The hub serves `http.web_dir` (the NixOS module links the `ccdash-web`
  package at `/etc/ccdash/web`; a hub without the key falls back to
  `web/build`; `CCDASH_WEB_DIR` overrides both), with `index.html` for
  every route. It reads the files on every request, so a new build is
  served without a restart.
- The API's TypeScript types (`web/src/lib/api/types.ts`) are generated
  from the Rust models, and so is the list of permissions and presets
  (`web/src/lib/api/permissions.json`): `just types` rewrites them. A
  stale list fails `just test`, stale types only `just verify` (§3, "The
  generated types").
- After a change to `web/package-lock.json`, put the hash that
  `prefetch-npm-deps web/package-lock.json` prints into
  `flake-parts/pkgs/ccdash-web.nix`.
- The dev server has a port of ccdash's own, not Vite's 5173 that every
  other project takes: 5180 plus the checkout's [slot](#5-the-rig) (5180
  for a checkout that never had one), so each worktree's dev server has
  its own; the one `just live` starts on a hub in use is on 5230 plus
  the slot, so both run at once. It does not move on to the next port
  when that one is taken: it says so and stops. `vite preview` is on 4180
  plus the slot in the same way. All are decided in `web/vite.config.ts`;
  `-- --port N` after `just live up <name>` overrides it.
- The service worker only registers in the built app, so push and the
  offline shell are checked against `web/build` served by a hub.

### Interface conventions

What is decided once and then the same everywhere:

- **The shell is a rail and a pane** (`web/src/lib/components/shell/`,
  `lib/nav-views.ts`), one idea in two sizes. On a phone, and wherever
  there is room for one thing at a time (`oneAtATime` in `lib/places.ts`,
  asked as `shell.phone`), the rail is a tab bar and a view's pages are
  one level in the sheet of its last tab (`MoreSheet`). That sheet is a
  history entry (`page.state.more`), so the phone's Back closes it.
  Everywhere else the pane stays beside the page or slides over it, and a
  session's dock is on the right, at the bottom, floating or over the
  chat, as you left it on this monitor. `lib/places.ts` has what a
  monitor of each shape (`wide`, `small`, `upright`) starts with and what
  fits, as plain functions; `lib/shell.svelte.ts` asks the window. Code
  asks `shell.docked` and `shell.dock`, never a width of its own.
- **What is arranged in place is the monitor's, what is picked as a setting
  is everyone's.** What you drag, pin, fold or toggle where it stands goes
  through `lib/monitor.svelte.ts`: `monitor.keep(name, change)` writes it
  for the monitor the window is on, and `monitor.follow(take)` reads it, at
  once and again when a tab comes back or the window is on another monitor.
  `lib/monitors.ts` (plain, with the tests) has the rules: which monitor it
  is at any zoom, what a new one starts with. Never a `storage` listener
  for these: a window does not change while it is looked at. What is open
  in a session is the tab's (`lib/per-session.ts`), and the monitor's only
  for a new tab. A setting of the browser (`prefs`, `layout`) is the
  opposite: it listens, so that it holds in every open tab at once.
- **What a page has decides its columns, not the window**: the pane takes
  288 px of it, so a grid goes by the page's own width (`@container` on
  the page's root and `@xl:`, `@5xl:` …), never by `sm:` or `lg:`.
- **The session list of the pane** is `shell/side/`: `lib/side-rows.ts` makes
  a row of an open session or an earlier one, `lib/side-list.ts` (plain, with
  the tests) counts and lays them out, `lib/side.svelte.ts` keeps the choice
  of the layout. The colour of a mark is whose turn it is, its filling whether
  a process runs, and the order is when the owner last wrote: a new kind of
  row keeps to all three.
- **Now has a part for each thing one can act on** (`components/now/`):
  `Now.svelte` sorts what the stores know into them, `lib/now.ts` (plain,
  with the tests) has the rules: what is fresh, what is old, what is
  wrong with a machine. A part is a `Section` of `Item`s, is drawn only
  when it has something, and does what it offers in place or opens the
  sheet for it. A new one says what can be done, not only how much there
  is of it.
- **`/sessions` is a page on a phone alone**: elsewhere it leads on to the
  chat this tab showed last, or any tab (`lib/last-chat.ts`), else to the
  newest.
- **Columns side by side are resizable** (`app/ResizeHandle.svelte`). A
  column takes the handle as its child and says how little it may have and
  how much the rest of the row keeps, in rem; its usual size stays in its
  CSS. The handle has the rest: the drag, the double click and Enter back
  to the usual size, the arrows, the touch grip, the glide. The size is
  kept for the monitor under the column's name (`lib/sizes.svelte.ts`),
  not on the hub, since what fits depends on the screen. The column is
  `relative` and no scroller itself: what scrolls goes into a box in it.
- **A page's head is in the bar** (`lib/topbar.svelte.ts`), with the same
  places on every page: `shell/PageHead.svelte` for the name (the way down
  to it, a figure, what the page is behind an "i") and what "Actions"
  offers (`actions`, the thing's own menu; `lib/page-menu.ts` adds the
  address), `shell/InBar.svelte` for the one main button and the views
  (`shell/Views.svelte`). The shell draws "Actions" itself, so it is at the
  same place everywhere, also where a page has nothing for it but its
  address: every state of a page has a `PageHead`, "not found" too. A second
  button beside the main one is a row of "Actions" instead. A table keeps
  its toolbar: it is not put into the bar.
- **What can be done with a thing is its context menu**, one list of rows
  (`lib/menu.ts`: plain data, made by one function per kind of thing:
  `lib/session-menu.ts`, `workspace-menu.ts`, `issue-menu.ts`,
  `shell-menu.svelte.ts`). An element gets it with
  `{@attach contextMenu(() => sessionMenu(s))}`
  (`lib/context-menu.svelte.ts`): a right click, the menu key, a long
  press; the innermost element that has one answers. A `DataTable` takes
  it as `menu`, for its rows and its cards. The same list is behind a "…"
  (`app/MoreButton.svelte`), since a right click is never the only way to
  an action: without a "…" (a project's heading, a line under a session)
  the page the thing leads to has them too. A row that cannot be done now is
  switched off with why. A link that gets a menu has "Open in new tab" and
  "Copy link" in it (`lib/menu-links.ts`), which it takes from the
  browser's own, and is the menu's `href`: a link inside the thing that
  leads elsewhere keeps the browser's. That one stays in fields,
  terminals, on selected text and with Shift, too. With a finger the text
  of a thing with a menu cannot be selected: a path in it has "Copy path".
  The menu and what came of it (`told.say`) are in the shell, since the row
  may be gone by then; so are the questions about a session or a shell
  (`SessionDialogs`, `RenameDialog`, `EndShell`). A worktree's and a file's
  are on their page; an open menu closes when the page changes.
- **A thing the owner makes is a row of `+`** (`shell/NewMenu.svelte`), with
  its letter and its permission; what a page also offers to make stays on
  that page.
- **A key is written as it is pressed**: letters small (`c`, `Ctrl k`),
  since a capital reads as Shift; where Shift is needed it is named
  (`Ctrl Shift f`).
- **Purple is the help's** (`--help`); a session state never takes it.
- **A list of things is a `DataTable`** (`web/src/lib/components/data-table/`,
  on `@tanstack/table-core`): a search whose words are marked in the rows
  (`Highlight`, `lib/match.ts`: any order, any case, accents or not),
  filters as `FacetFilter` (several choices, each with its count), headers
  that sort, pages, a column picker, ticks with what can be done to
  several. Its columns are resizable, their widths kept under the table's
  `name`. With a `card` snippet the rows become cards on a narrow width.
  A list that grows is paged on the hub: the table gets `total` and only
  says what to ask for ([Lists](#lists); Reports is the pattern). One that
  is bounded by what a person set up (Worktrees, Workspace sync › Units) hands
  it every row, and the table searches, sorts and pages them itself. A new
  list starts there, never with a hand-made table.
- **A table shows all its columns on a PC**: opened as it is, at 1280 px
  and wider and with the pane open, no table scrolls sideways or is cut
  off. The sweep fails one that is ([Viewports](#viewports)). What gives
  way is the text, never a figure or a control:
  - a column of text says how narrow it may get and wraps down to that
    (`cellClass: 'min-w-40 whitespace-normal'`). What stays on one line is
    cut with `line-clamp-1 break-all`, not `truncate`, which keeps the
    column as wide as its longest text;
  - where that is not enough, a column that says little goes under its
    neighbour below a width of the table's own (`bind:width`, `shed`:
    Worktrees, Harness), or starts hidden in the column picker;
  - a chart's table of more than five columns gets the whole row while it
    is open (`charts/Pair.svelte`).

  Columns the reader made wider, or added in the picker, may scroll, and
  so may a table on a phone that has no cards.

- **When something is from is a `TimeRangePicker`**
  (`components/time-range/`): quick ranges that move with the clock,
  calendar spans, or two moments. The hub resolves it.
- **What the user waits for shows itself**: every request of the API
  client and every navigation counts towards the thin line at the top
  (`ActivityBar`), which shows after 300 ms. What nobody waits for, a poll
  or a refresh the stream asked for, goes through `background()`
  (`lib/api/client.ts`).
- **A page's view survives**: `new ViewState('<page>', defaults)`
  (`lib/view.svelte.ts`) keeps the search, the filters, the sorting and
  the page in the address and, per browser tab, in sessionStorage; bind to
  `view.value.<key>`. What narrows every page (workspaces, machines) is
  `scope` (`lib/scope.svelte.ts`); what is a taste of the device (theme,
  text size, code wrapping) is in `prefs`.
- **Code is a `CodeBlock`**: colours, line numbers, copy, wrap.
- **A control that writes names its permission**: `needs="sessions:stop"`
  on a `Button` (or a `SmartSelect`), `{...needs('sessions:stop')}` spread
  last on any other control (`lib/access.svelte.ts`), with the code of
  the route it calls. A token without it gets the control where it is,
  switched off, the reason as its tooltip; nothing is hidden. What reads
  another area's data on a page asks `access.can('<area>:read')` first, so
  no request is made that the hub would refuse, and an area names its
  read permission in `lib/nav.ts`: the shell says in one line that it is
  missing. A handler reached by a key as well checks `access.can` itself.
  A control that is off for what it acts on, whatever the token holds (a
  key that has ended is not renamed), says so the same way under a mark
  of its own: `{...offBecause(why)}` (`lib/access.ts`). `data-denied`
  stays what a missing permission switched off, which
  `just rig shot --as` counts. What a token held to some workspaces is
  kept from although it holds the permission (the hub's 403 that names
  no code: a setting that lists workspaces, the workspace sync's rules)
  is off that way too, with the hub's sentence:
  `{...offBecause(access.held('change a setting that lists workspaces'))}`.
  What stands in no workspace such a token keeps on the device or does
  not start (the start sheet's draft, a file attached before there is a
  session): the hub would answer 404, and the panel does not ask.
- **What a token may do is picked with `GrantField`**
  (`components/permissions/`): the choice between a preset and a set of
  its own, and under it the `PermissionsPicker` (a tree and cards per
  resource over one selection, a search, the `+N −M` marks against what
  is saved, "more" and "care" beside what reaches further). It is fed
  from the hub's catalogue (`lib/permissions.ts`) and shows what the
  caller does not hold itself as closed, with the hub's reason. The
  request says `grantBody(grant)`: the preset's name or the codes, never
  a guess between the two. `PermissionList` is the same to read. Their
  logic is plain TypeScript with its tests beside it
  (`lib/permissions/`).
- **A dialog with a form or a list in it is a `SheetDialog`**
  (`components/app/`): centred on a wide screen, the whole screen on a
  phone, where its heading and its buttons stay and what is between them
  scrolls. What has to be read before the buttons (a warning, an error)
  goes in its `notice`; what is shown once (`stays`) closes by its own
  button alone; one with a search in it is `tall`, so that it does not
  jump while the list narrows. A question with two buttons stays a plain
  `Dialog`.
- **A picture or a video over the page is the `Lightbox`**
  (`components/app/`): the page gives it its pictures and videos in the
  order it shows them (`mediaOf(files)`, `lib/lightbox.ts`) and puts
  `onclick={(e) => viewer?.open(id, e)}` on each file's own link, which
  stays a link. The open file is a history entry of the page
  (`page.state.lightbox`), so Back closes it; one instance per page.
- **A recording is an `AudioPlayer`** (an `AudioButton` where there is no
  room), **a video a `VideoPlayer`** (`components/player/`), never a bare
  `<audio controls>` or `<video controls>`. Give it the link, the name and
  the file's id: with the same id a newer link keeps the playback, and
  `onproblem` tells the page that the old one is `gone`. All are made of
  one `Track` (`lib/player/`) and share the `SeekBar`, so one thing plays
  at a time and the speed and the sound are the page's. A `VideoPlayer`
  with `onstill` offers its frame to the page; on a session's page that is
  `usePromptFiles()?.take`, the message being written.
- **A setting has one home** ([configuration](configuration.md)): what
  runs where is a key in a daemon's file; anything else is a **shared
  setting** unless it makes no sense on another device (then it is in
  `prefs`, in the browser). A shared setting is one entry in
  `crates/data/src/settings/defs.rs` (key, kind, default, the words for
  it); `just types` hands it to the panel
  (`web/src/lib/api/settings.json`), and `<SharedSetting key="…" />`
  draws it. The panel reads it with `shared.get(key)`.
  So a new knob is a shared setting, kept on the hub and edited in the
  panel, unless it is a fact of the deployment (an address, a path, a
  secret's file): that stays a key of the daemon's file and an option of
  its Nix module. A key the daemon does not know is a warning at its
  start, and an error of `ccdash config check`, which the modules run at
  build time ([configuration](configuration.md)); a new key therefore
  needs no machine but its own to be updated.
- **Settings are drawn with the kit** (`components/settings/kit/`): a
  `SettingsGroup` of rows, a card whose heading names its subject (a
  short noun phrase: "Vim mode", not "With vim keys") and says where its
  values live (every device, this device, or set in a file). Its `id`
  names it for what a device keeps folded. A group whose rows only
  matter while one setting is on takes that setting as its `master`: it
  sits in the heading and the group is folded while it is off. A shared
  setting is a `SharedSetting` (its control from its kind: a switch, a
  number, a few choices, a text, a list; a row's own editor for what is
  richer); a device's is a `DeviceRow`, whose words are in
  `DEVICE_SETTINGS` (`lib/settings.ts`); what a file says is a plain
  `SettingRow`. No hand-made label and checkbox. A row shows its
  setting's identifier beside the name (`name`: the key, or for what a
  file says the key in the file). A row with an `id` can be linked to
  (`/settings/<section>#<id>`), and a setting listed in
  `lib/settings-index.ts` is found by the Settings search and the
  palette: a new row goes in there too.
- **A setting about the sessions working somewhere** (not about how the
  panel looks or behaves) can be set at a workspace and a project:
  `.per_project()` on its definition. Its row then goes on the Settings
  tab of the project pages too (`components/projects/SettingsTab.svelte`),
  which gives its rows the place they are about (`providePlace`); the
  same `SharedSetting` says where its value comes from there and sets it
  for that place. Whoever reads such a setting asks at the session's
  scope (`Scope::of_session`).
- **A setting the hub itself acts on** is asked of `Core::settings`, the
  settings in effect as last read (`settings::Effective`, loaded in
  `Core::apply_settings` at the start and on every change), never of the
  database per event.
  A key that moves out of a daemon's file into the shared settings is
  added to `settings::seed_from_file`, so the value the file had is
  taken over once; the new hub must be rolled out before the key leaves
  the file.
- **What opens over the page animates as the primitives say**: 100 ms of
  fade, 200 for a sheet, nothing with reduced motion. bits-ui marks state
  with `data-state` and `data-orientation`; the primitives are written
  for `data-open`, `data-checked`, `data-horizontal` and the like, which
  `routes/layout.css` maps (`@custom-variant`). A new primitive styled on
  another such attribute needs its line there, or its state never shows.
- **A session's dock** (`components/session/dock/`, `lib/dock.svelte.ts`)
  takes a new module as a `Kind` with its icon and an `add(…)` in `modules`:
  its title, why it is shown and how much it matters now (0 to 100; from 40
  on the dock opens for it by itself), and its component in `DockModule`. Its
  strip of icons, the stack of cards and the choice to leave it out come with
  that. `dock.show(kind)` opens it from anywhere. What is open is kept per
  session by `dock`; `putDock` (`lib/dock-move.svelte.ts`, which also drags
  it) changes where it is. The dock is one element in every place, moved by
  CSS alone: made anew it would end the shell in it. Its icons have a fixed
  order (`inPlace`), new kinds included: nothing may move under a pointer.
  Which thing a module shows belongs in `pane.aim`
  (`lib/pane.svelte.ts`), kept the same way. The Classic layout still has the
  tabs of that file.
- **How a session's page is laid out is a choice** (`lib/layout.svelte.ts`):
  a part with its options, what each preset has for it, and the component
  that reads `layout.now`. It is kept by the browser until it settles; then a
  part becomes a shared setting like any other.
- **Copying says that it did**: a button is `app/CopyButton.svelte`, a menu's
  item goes through `copyAndSay` (`lib/copied.ts`).
- **What moves goes by `lib/motion.svelte.ts`** (Settings › Appearance ›
  Motion), never by `prefers-reduced-motion` alone.
- **A shell is a `TerminalView`** (`components/terminal/`): given a
  machine and a shell's id it attaches, given none it starts one. It owns
  the socket, the reconnecting, the size and the colours; a page only
  places it, under a `ShellBar`, which has the state, the browsers on it
  and the idle timeout. What is put at a prompt for the user goes through
  its `place`, never as typed bytes, and never with a line break at its
  end. What happens by itself on a shell (the next command placed) asks
  its `seat.yours` first: several browsers may see the same.

### Lists

A list of the API is searched, filtered, sorted and cut to a page on the
hub, and says how many rows match. It is given whole only when what it
lists is bounded by what a person set up, and then it says so: `just test
list_tests` reads the route table and fails for a `GET` that is neither
paged nor in the test's `WHOLE`, with the reason, or `ONE` (it answers
one thing).

Every list takes the same parameters and answers the same page:

| Parameter                            | Meaning                                                                                                                                                          |
| ------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `limit`                              | Rows of the page, 1 to 1000; 100 without it                                                                                                                      |
| `offset`                             | Rows before it; past the end there are no items and the true `total`                                                                                             |
| `q`                                  | A search: every word must match, as the start of a word, in any order; 200 characters at most                                                                    |
| `order_by`, `order_dir`              | One of the list's own names, `asc` or `desc`; without a direction the one the name reads best in                                                                 |
| `datetime_from`, `datetime_to`, `tz` | Where rows have a time: ISO 8601, or `now`, `now-7d`, `now/d`, `now-1M/M` (units `s m h d w M y`) by the days of the IANA zone `tz`; the end is not in the range |

```json
{ "items": [], "total": 135, "limit": 100, "offset": 0 }
```

A parameter that is wrong is a 400 that says what it takes. Nothing is
put right silently: who asks for 5000 rows and gets 1000 believes that
those are all. The totals and a filter's counts are of what the token
sees ([security](security.md#4-what-a-token-sees)), and a filter's
choices are counted under every other filter.

To add one, in this order:

- **The query**, in `ccdash-data`: a `Spec` (what it sorts by, which order
  is the best match, the tie-breaker) and a function over a `Where` that
  calls `list::page`, or `list::slice` for rows the hub has in memory
  (`crates/data/src/list.rs`; `knowledge/lists.rs` is the pattern).
  `list::facet` counts a filter's choices, `time_range::RangeParams`
  resolves a range.
- **The route** checks `ListParams` against the spec and answers the
  `Page<T>`, flattened beside what else it says. It goes into `PAGED` of
  `crates/hub/src/hub/http/list_tests.rs`, which then asks it for pages
  and every refusal, and into `leak_tests.rs`.
- **The panel** reads it with a `Paged` (`lib/paged.svelte.ts`): asked
  again when the question changes, older answers dropped, read again when
  notes change or the link came back. A table binds its page (`DataTable`
  with `total`), a feed ends in `ShowMore`.

JSON answers of more than 1 KiB are compressed when the client takes gzip
(a browser does); files, the stream and the terminals are not.

### The live stack

`just live` runs the panel's dev server detached, so a change to `web/`
shows in the browser a second after it is saved, with nothing deployed,
while the shell that started it does something else or is gone. A
checkout has up to three, side by side, and every checkout and worktree
its own:

| Name   | Address                          | Data                                                                                 |
| ------ | -------------------------------- | ------------------------------------------------------------------------------------ |
| `demo` | `http://localhost:<5180 + slot>` | this checkout's [rig](#5-the-rig): made up, writable, `just rig emit` plays sessions |
| `real` | `http://localhost:<5230 + slot>` | a hub in use: `CCDASH_HUB`, signed in with `CCDASH_KEY`                              |
| `copy` | `http://localhost:<5180 + slot>` | a second rig, a slot of its own: this checkout's hub on a copy of a hub's database   |

```sh
just live up                     # demo; the rig comes up first when it is not
just live up demo real           # both (real: CCDASH_HUB and CCDASH_KEY, below)
just live up copy                # real data on this checkout's own hub (CCDASH_COPY, below)
just live status                 # per server its address, pid, log and what it is on
just live where                  # for a script: a line per running server, <name><TAB><address>
just live open                   # the running servers as tabs of one new browser window (--print: the addresses)
just live restart [demo] [real] [copy]  # none named: the ones that run
just live down [demo] [real] [copy]     # none named: all, and the rigs
just live up real -- --host      # what follows `--` goes to Vite
```

- **`up`** is back once each server it started answers on its address,
  with a line per server: its name, its address and what it is on. One
  that runs already is left as it is, and it says so. One that does not
  come up within 30 s is stopped, with the end of its log, and the
  command fails; what came up before it stays. The servers are detached
  like the rig's processes: a pid, a log (`target/rig/live-<name>.log`)
  and the Vite arguments of each are in the rig's directory, and
  `restart` goes on with those arguments unless others follow a `--`.
- **`demo`** needs the rig and brings it up as `just rig up` does. It is
  signed in with the rig's own token. `just rig restart` leaves it
  running, on the new rig's fresh data; `just rig down` stops it with the
  rig, so that nothing of the rig is left.
- **`real`** needs no rig and builds no Rust: `CCDASH_HUB` and
  `CCDASH_KEY` in the environment are all it takes, and with either
  missing it says which and starts nothing. The rig itself can be that
  hub: with its address and a read-only key made on it, `real` shows the
  panel as such a key sees it.
- **A tab says which server it is**: in a dev server of `just live` every
  title starts with a mark, the checkout's directory and the data
  (`◆ ccdash real · Sessions · ccdash`), so two worktrees' tabs and the
  deployed panel's are told apart. The build has no mark; what puts it
  there (`web/src/lib/tab-title.ts`) also says how many sessions wait.
- **`open`** starts `$BROWSER` when that names a command, else the
  desktop's default browser (`xdg-settings`, else `xdg-mime`, its entry's
  `Exec`). Firefox and Chromium and what is built on them get one new
  window with a tab per server; any other browser gets each address
  through `xdg-open`. Without a display (`DISPLAY`, `WAYLAND_DISPLAY`) it
  prints the addresses and says so.
- **Two servers from one `web/`** have a dependency cache each
  (`node_modules/.vite-<name>`). They share `.svelte-kit`, which
  SvelteKit writes only where it differs, and both write the same. A
  change to `vite.config.ts` restarts a server in its place.

### On real data

Two servers show real data. **`real`** is the panel alone, on the hub in
use: right for a change to the panel. **`copy`** is this checkout's hub as
well, on a copy of that hub's database: the only one that shows what the
hub in use does not have yet (a new page over new endpoints, a new
permission), and a try of a database migration. On `real` such a page says
that it is newer than the hub.

```sh
export CCDASH_COPY=~/backups/ccdash-2026-12-26.db   # a file `ccdash backup` made
just live up copy
just live down copy                                 # its copy of the data is deleted
```

In `copy` everything works and nothing reaches the hub in use. That hub's
machines are listed as not connected; the one that is, `rig`, is this
computer with its real directories. The copy is made anew when its rig
starts, so what is changed there is gone after `down`. For a database from
before workspaces were kept in it, `CCDASH_RIG_WORKSPACES` names their
directories ([the rig](#5-the-rig), Data).

`real` works against a hub that is in use, so a change shows on real
sessions, with nothing deployed:

```sh
export CCDASH_HUB=https://ccdash.example.org        # the hub's public URL
export CCDASH_KEY=$(cat ~/.config/ccdash/dev-key)   # a key of that hub
just live up real
just live up real -- --port 5299                    # what follows `--` goes to Vite
```

Open the address it prints (<http://localhost:5230>, plus the slot), or
`just live open`. Everything goes through Vite's proxy: the API, the live
stream, the view links of reports and attachments.

- **With a key** the panel comes up signed in, with no dialog. Make one
  in the real panel (Settings › Devices › New key; read-only, its
  default, is enough to look at a change) and keep it in a file only you
  read. It is taken from the environment and nowhere else: never an
  argument, which the shell's history and the process list would have,
  and it is in no file, log or line that `just live` writes.

- **The key stays in the dev server's process.** The proxy puts it on a
  request to `/api`, in the place of whatever token the browser sent,
  only when this machine itself asked: the peer is loopback, the address
  asked for is `localhost` or a loopback one, no proxy passed the request
  on, and no other site's page made it (`web/src/lib/dev-key.ts`, with
  its tests). It is never printed, never part of an address and never
  sent to the browser, whose storage stays empty. Whoever else has an
  account on this machine reaches the dev server on loopback too, and so
  acts with the key: on a shared machine give it a read-only one.
  The requests that would end the key are never signed:
  `DELETE /api/v1/me`, and `DELETE /api/v1/tokens/{id}` on the key's own
  row (the dev server asks the hub at its start which token its key is).
  It answers them itself (409), since the key is ended in the hub's own
  panel, Settings › Devices, where the row's Revoke is off for the same
  reason. Until the hub has said which row the key's is, it revokes none
  (502).
- **From another device** (`just live up demo real -- --host` listens on
  every address; reach it by the machine's IP address, the dev servers'
  ports, 5180 to 5279, open in its firewall to the networks the device is
  on) nothing is added: that browser signs in with a token of its own.
  `demo` takes `demo` (`http://<ip>:<port>/#token=demo`), `real` a key of
  the hub, made as below; a read-only one is enough to look.
- **Without a key** it is `CCDASH_HUB=… npm run dev`, in the foreground:
  the dev origin keeps a token of its own. Mint a link under Settings ›
  Devices in the real panel and paste it into the sign-in dialog (or open
  `http://localhost:5180/#token=…`).
- The dev server says at its start whom the key signs in as, that the hub
  refused it, that the hub is from before there were keys (older than
  this panel), or that no hub answers; `just live up` and `status` repeat
  that line. With a refused key the panel says so where the sign-in
  dialog would be; with no hub it keeps reconnecting.
- The buttons are real as far as the key goes: with an owner's, Stop
  stops a session and Remove removes a worktree; with a read-only one
  they are switched off, each with the permission it lacks as its
  tooltip ("This key may not do this: missing sessions:stop"), and the
  composer keeps what is typed on the device without sending any of it.
  Settings › Devices offers no Sign out there: the key is the dev
  server's, not this browser's to end.

## 3. Checks

One command per tier, from the [justfile](https://github.com/tsandrini/ccdash/blob/main/justfile)
(`just` is in the dev shell; `just --list` names them):

```sh
just warm            # a new checkout's first build, test binaries, clippy pass and `npm ci`
just check           # clippy with warnings as errors, then `cargo fmt --check`
just build           # the dev binary, target/debug/ccdash, on the libraries the tests build
just test hub::core  # the tests with a filter, every crate's side by side; all 493 tests without one
just test-crate core # one crate's tests alone (core, collector, data, hub, bin), a filter after it
just web             # the panel: svelte-check, prettier, eslint, the node tests
just schema          # the databases' schemas written anew, after a new migration (docs/database.md)
just types           # the API's TypeScript types and lists written anew, after a change to a model, a setting or a permission
just verify          # all of `nix flake check`
just rig up          # a hub, a collector and the built panel to try the change on: §5
```

| Command           | Takes                                                                                | Run it                                                                          |
| ----------------- | ------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------- |
| `just warm`       | 53 s in a new checkout (25 + 14 + 14 s), then nothing                                | once, in the background, before the first change                                |
| `just check`      | 1.3 s after a change in the hub's crate, 3.3 s after one in `core`                   | while working on Rust                                                           |
| `just build`      | 0.5 s after a test run; as the first build after a change 0.5 to 3.6 s               | before starting the binary by hand; the rig runs it                             |
| `just test`       | 0.4 to 4 s for the test binaries after a change, then the filter's tests; all: 3.8 s | while working, with the filter of the area changed; all tests before a review   |
| `just test-crate` | 0.4 to 1.8 s for the one test binary after a change in its crate, then its tests     | while working in `core` or `data`; for all tests of one crate                   |
| `just types`      | 5.4 s after a change to a model; 27 s the first time in a checkout                   | after a change to an API model, a shared setting or a permission                |
| `just schema`     | 1 s after the test binaries                                                          | after a new migration ([the database](database.md#3-changing-a-table))          |
| `just web`        | 5 s; 20 s the first time                                                             | while working on the panel                                                      |
| `just verify`     | 2 to 3 minutes                                                                       | when a feature is finished; earlier only for the protocol, the schema, a module |

- What a change costs depends on its crate ([the crates](#the-crates)):
  the fewer crates stand on it, the less is compiled again.
- Each crate's tests are a binary of their own. `cargo test` runs them
  one after another; `just test` (`scripts/test.sh`) builds them with one
  `cargo test --no-run` and starts all five side by side, so all tests
  take as long as the longest binary: the hub's 3.6 s, the collector's
  2.2 s, the others under a second each. A binary's output is printed
  whole when it ends; every test that failed is listed at the end with
  its crate, and the exit code is 101 then, or cargo's when the build
  fails.
- Without a filter the tests also write down the SQL they run, and a
  statement of the source that none ran fails at the end
  ([what the tests hold to](database.md#12-what-the-tests-hold-to)).
- `just test [FILTER…] [-- ARGS…]`: a test runs when its path contains
  one of the filters, and what follows `--` goes to every test binary as
  `cargo test` hands it on (`-- --nocapture`, `-- --ignored`,
  `-- --test-threads=1`). An option before `--` is refused: what cargo
  itself takes (`-p`, `--release`) is a plain `cargo test`. Not as under
  cargo: a binary's stdout and stderr are printed as one stream, and its
  stdin is empty. A run that is interrupted stops every test binary and
  prints what those still running had said, so a test that hangs is
  found as under cargo.
- `just test <filter>` is the one to use after a change in the hub's or
  the collector's crate: only the test binaries the change reaches are
  built (2.0 and 1.3 s), and a binary the filter finds nothing in costs
  nothing. After a change to the code of `core` or `data` every binary
  standing on it is built (4.0 and 2.6 s), and
  `just test-crate core <filter>` builds the one (1.7 and 0.8 s). A
  change to their tests alone builds the one binary either way (1.9 and
  1.0 s with the tests), since those are files of their own
  ([where a change lands in a file](#where-a-change-lands-in-a-file)).
  `just test-crate` is also the way to all tests of one crate
  (`just test-crate hub`: 5.3 s).
- `just test-crate` builds on what `just warm` built. Cargo decides a
  dependency's features by the crates it is asked for, so one crate
  alone would get builds of its own of some dependencies and of every
  crate above them (8 to 28 s at the first run, 2 GB for all five).
  Two things keep it to the one build: `just test-crate` turns `testing`
  on for `core` and `data`, as the whole workspace's tests do, and
  `ccdash-core` names six dependencies it does not use (`futures-sink`,
  `log`, `serde_core`, `smallvec`, `tracing-core`, `typenum`, with
  `raw_value` of `serde_json` the seventh feature), so that their
  features are those the upper crates' dependencies turn on. The list is
  what `cargo tree -e features` says for the whole workspace and not for
  `-p <crate>`. It can go stale with a dependency update: nothing breaks
  then, the first `just test-crate` in a checkout is slow again, and the
  list is found anew the same way; `cargo tree -d` must name none of the
  six twice. They go when cargo's `feature-unification = "workspace"` is
  stable.
- `just check` is clippy alone: `cargo check` and clippy keep caches of
  their own, so running both type-checks every crate twice.
- `just verify` is `nix flake check`: `cargo test` (with the generated
  types, which no other tier compares) and clippy in the sandbox, the
  panel's lint without a `node_modules`, the pre-commit hooks
  (editorconfig, markdownlint, typos, …) and the VM test of the built
  package. A flake sees only the files git knows, so it refuses to start
  while there are files git does not know (`git add -N <file>`).
- `just web` runs `npm ci` first when `web/node_modules` is missing or
  older than the lock file. Its four tools run side by side, and prettier
  and eslint keep a cache under `web/node_modules/.cache` (by content), so
  they look only at the files that changed. svelte-check still type-checks
  everything; an eslint rule that reads types can miss an error a change
  in another file caused, which `just verify` (no cache) then finds.

What the tiers leave out, for when one of them is wanted alone:

```sh
nix build .#ccdash .#ccdash-web .#ccdash-aarch64-linux
nix build .#checks.x86_64-linux.ccdash-test -L       # `cargo test --features ts` in the sandbox
nix build .#checks.x86_64-linux.vm-single-node -L    # one VM test, with its log
```

The terminal's tests (`cargo test terminal::`) run a tmux server of their
own on a socket named after the test; the dev shell and the sandboxed
check bring tmux.

**The dev binary.** `just build` is `cargo build --features testing`:
`target/debug/ccdash` on the libraries as the tests and clippy build
them, with the helpers behind `testing`
([the crates](#the-crates)). A build after a test run so only links
(0.5 s), and a checkout keeps each library once. The rig and `just warm`
build that way; a plain `cargo build` or `cargo run` compiles every crate
a second time without the helpers (19 s and 1.2 GB more), so start the
binary as `target/debug/ccdash` after `just build`. What follows from it:

- The rig's binary holds the test helpers. The packages do not: the Nix
  build and the Windows release are plain release builds.
- Nothing in the loop compiles the libraries without the helpers any
  more. Code outside the tests that uses a helper behind `testing`
  builds in the loop and passes `just check`; the commit hook's
  `cargo check` and `just verify` refuse it.

**The generated types.** A model gets its TypeScript type from
`#[derive(TS)]` ([ts-rs](https://github.com/Aleph-Alpha/ts-rs)), and the
tests of `crates/hub/src/api.rs` write them all into
`web/src/lib/api/types.ts`. What that derive expands to is paid at every
compile of `core`, `data` and the hub's crate, so it is behind their
feature `ts`, which is off: `crate::TS` is then the derive of
`crates/no-ts` (`ccdash-no-ts`), which takes the same `#[ts(…)]`
attributes and emits nothing. A change in `core` so costs 1.2 s less in
`just check` (4.5 to 3.3 s) and 2 s less for the test binaries (5.9 to
4.0 s). What follows from it:

- `just types` is the one command here that builds with the feature
  (`cargo test -p ccdash-hub --features ts api::tests`): `core`, `data`
  and the hub's test binary a second time, 27 s and 0.9 GB at its first
  run in a checkout, 5.4 s after a change to a model.
- `just test` does not notice a stale `types.ts`: it lists
  `api::tests::types_ts_is_current` as ignored, with where it runs.
  `just types` writes the file anew, and `just verify` fails on a stale
  one, since the flake's test check builds with the feature:
  ``web/src/lib/api/types.ts is stale: run `just types` ``. The Windows
  workflow's `cargo test` runs without it, so `types.ts` is not among
  the paths that start it. `settings.json` and
  `permissions.json`, which the panel reads at run time, are compared by
  every `just test`.
- A model is written as before: `use crate::TS;`, `#[derive(TS)]`, and a
  line in `api.rs` for a type that no exported one holds. Code that
  needs the trait itself (`T: TS`, `T::export_all`) goes behind
  `#[cfg(feature = "ts")]`, as the export is: without the feature there
  is a derive of that name and no trait.
- ts-rs stays a dependency of the three crates while the feature is off.
  As an optional one it would give `syn` other features with `ts` than
  without, and `just types` would build half of the dependencies a
  second time.

**Dev builds.** Two settings keep the edit-build-test round short; neither
reaches the Nix packages, the Pi's cross build or Windows releases, which
build with the release profile and their own linker:

- `Cargo.toml` gives the dev and test profiles `debug = "line-tables-only"`
  and no debug info for the dependencies. Backtraces keep their file and
  line; a debugger shows no variables. For a debugging session:
  `CARGO_PROFILE_DEV_DEBUG=full just build`.
- The dev shell links with [mold](https://github.com/rui314/mold) on Linux,
  through `CARGO_TARGET_<host triple>_RUSTFLAGS`, so a `--target` build for
  another platform is not touched. A `RUSTFLAGS` of your own replaces it,
  and `cargo` outside the dev shell links with the system's linker.

Every checkout and worktree keeps a `target/` of its own (3.2 GB after
`just warm`: each library is kept as built for the tests and the binary,
and for clippy). Do not point several of them at one
`CARGO_TARGET_DIR`: cargo names the crate's artifacts by its path inside
the workspace, not by where the workspace is, so a build in one worktree
passes as up to date in the other, which then starts the first one's
code.

The Rust package is built in layers ([crane](https://crane.dev)): the
dependencies are a derivation of their own that only the `Cargo.toml`
files and `Cargo.lock` change, and `ccdash` compiles the crates on top of
it. The tests and clippy are flake checks on the same layer
(`checks.<system>.ccdash-test`, `ccdash-clippy`), not part of the package,
so building or deploying a commit does not wait for them. The test check
builds with `--features ts`, so it is where a stale `types.ts` fails. The
panel is a package of its own (`ccdash-web`) that `ccdash` does not
depend on: a change under `web/` rebuilds the panel alone.

The VM tests (`flake-parts/checks/`) boot NixOS with the modules as a user
would set them up, a stand-in `claude` answering the collector:
`vm-single-node` is one machine as hub and workstation (`localCollector`,
`hub.local`), covering the generated tokens, the link and its feature
report, the panel, the plugin, the knowledge tools in and outside a
workspace, and a hub restart. They need KVM; home-manager is a flake input
for them only.

**Windows.** None of the above builds the `cfg(windows)` half of the code
([a Windows workstation](windows.md)). The `windows` workflow
(`.github/workflows/windows.yml`) lints and tests it on GitHub with both
Windows toolchains, on every push and pull request that touches the crates.
Its `package` job then builds the one file a Windows machine installs: the
run's artifact, and on main the release of the build's protocol
(`windows-p<N>`), from which the machines
[update themselves](windows.md#5-updating). A change to the protocol
number so starts a new release, and the one before keeps its last build
for the hubs still on it. From the dev shell, a cross `cargo check`
type-checks the Windows half without a Windows machine (it runs nothing):

```sh
nix build --impure -o target/win-toolchain --expr 'let f = builtins.getFlake "github:nix-community/fenix"; p = f.packages.x86_64-linux; in p.combine [ p.stable.cargo p.stable.rustc p.targets.x86_64-pc-windows-gnu.stable.rust-std ]'
nix shell nixpkgs#pkgsCross.mingwW64.stdenv.cc -c sh -c \
  'PATH="$PWD/target/win-toolchain/bin:$PATH" CARGO_TARGET_DIR=target/windows cargo check --target x86_64-pc-windows-gnu --all-targets'
```

Code that touches the operating system goes through what both sides
share, so it builds on Windows too:

| For                              | Use                                                                           |
| -------------------------------- | ----------------------------------------------------------------------------- |
| file modes (0700, 0600)          | `fsx::set_mode`, `fsx::ModeExt`                                               |
| the collector's sockets          | `ipc`                                                                         |
| starting a program               | `util::program`, `util::output_within`, `util::answer_within` (with an input) |
| the home directory, ccdash's own | `paths`                                                                       |
| comparing directories and cwds   | `workspace::path_key`                                                         |
| what only Linux has              | `#[cfg(unix)]`, also on tests that drive `sh`                                 |

A test never waits a fixed time for something to have happened: the
Windows runners take many times what a workstation does, and a red run
there holds back the release Windows machines update from. In the hub's
core tests `written(&hub)` waits until everything the hub was sent is in
its database; over HTTP, `Listener` waits for what the stream says.

### The crates

The Rust code is a Cargo workspace: four libraries under the binary, so
that a change compiles its own crate and what stands on it, not all of it.

```text
ccdash-core  <-  ccdash-collector  <-  ccdash (the binary)
ccdash-core  <-  ccdash-data  <-  ccdash-hub  <-  ccdash
```

| Crate                                   | Holds                                                                                                                                                            | Lines  | A one-line change: `just check`, test binaries, `just build` |
| --------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------ | ------------------------------------------------------------ |
| `crates/core` (`ccdash-core`)           | what both daemons share: the protocol, the models, the session reducer, the configuration, the helpers, the shared half of every subsystem                       | 27 800 | 3.3, 4.0, 3.6 s                                              |
| `crates/collector` (`ccdash-collector`) | a machine: the collector, the hooks, the MCP server, the CLI's client, the machine side of the syncs and the shells, the Windows half                            | 33 300 | 0.9, 1.3, 1.2 s                                              |
| `crates/data` (`ccdash-data`)           | the hub's data, under its core and its HTTP API: the store, tokens, permissions, settings, knowledge, the catalog, analytics, notifications, what the syncs keep | 29 050 | 1.8, 2.6, 2.2 s                                              |
| `crates/hub` (`ccdash-hub`)             | the hub: its core, the HTTP API, the hub side of the syncs and the shells, the demo, the generated types                                                         | 34 000 | 1.3, 2.0, 1.7 s                                              |
| `src/` (`ccdash`)                       | the binary: the CLI, and the protocol's link tests, which start a hub and a collector                                                                            | 1 900  | 0.3, 0.4, 0.5 s                                              |

Each of the three as the first command after the change (a 32-thread
workstation, the dev shell's settings, a change that moves no line).
`just build` after the test binaries is 0.5 s whichever crate changed,
and the test binaries after `just build` 0.4 to 2.2 s. As one crate the
same change took 4.8 s to build and 7.4 s for the test binary, wherever
it was. A sixth package, `crates/no-ts` (`ccdash-no-ts`), is the
`derive(TS)` that emits nothing (§3, "The generated types"): a
proc-macro crate of 15 lines without a dependency, under `core`.

- **Down, never up.** A crate names only the ones under it. What two
  crates need moves down: what both daemons use to `core`, what reads or
  writes the hub's database to `data`. `core` holds nothing that only one
  side uses, since every change there compiles everything again.
- **`crate::x` reads the same in every crate.** Each upper crate's
  `lib.rs` gives the modules of the crates under it on
  (`pub use ccdash_core::{model, protocol, …}`), and a module with files
  in several crates is the lower part with the crate's own files beside
  it (`pub mod workspace { pub use ccdash_core::workspace::*; pub mod hub; }`).
  So `workspace::hub`, `sync::collector` and `knowledge::tools` are what
  they were as one crate, and code that moves between crates keeps its
  paths.
- **Tests stay with their code**, in the module `tests` of what they
  test, and each crate has a test binary of its own. In `core` and
  `data` that module is a file beside the code (`state/tests.rs`), never
  a body in the file with the code
  ([where a change lands in a file](#where-a-change-lands-in-a-file)).
  `just test <filter>` applies the filter in all five;
  `just test-crate <crate> <filter>` builds and runs one crate's (which
  of the two when: the list under the table above). A filter is the
  test's module path inside its crate (`hub::core`, `state::`). The link
  tests are the binary's, because they need both sides. A test that
  needs a directory takes an `fsx::Scratch`, which is removed with the
  value, so also when the test fails.
- **A helper that another crate's tests use** is behind the `testing`
  feature of `core` and of `data` (`#[cfg(any(test, feature = "testing"))]`),
  which the dev-dependencies of the crates above switch on. No package
  has it; the dev binary does (`just build`), so that a checkout keeps
  each library once, as the tests build it.
- **A dependency has its version once**, in the root's
  `[workspace.dependencies]`; a crate lists what it uses with
  `workspace = true`. `default-members` names all five packages, so
  `cargo check`, `clippy`, `test` and `fmt` in the root cover the whole
  workspace, as they did the one crate (`crates/no-ts` is not among
  them and is built, and linted, as `core`'s dependency: named there,
  the derive and every crate with it would be built once for
  `cargo build` and once more for `cargo test`, which the binary's test
  `manifest::default_members_leave_no_ts_out` fails on).
- **A path read at compile time** (`include_str!`, `CARGO_MANIFEST_DIR`)
  counts from the crate's own directory, two levels under the root.
- What the upper crates use of a lower one is `pub`; the rest stays
  `pub(crate)` or private, and the compiler says which is which
  (a privacy error names the item to open).

### Where a change lands in a file

Cargo compiles a crate again when one of its files changed, and then
every crate above it. Two rules keep an edit from costing more than
that. Both are about `core` and `data`, which have the most above them.
In the hub's crate, with the binary alone above it, the place in the
file decides: the last part of this section.

**A module's tests are a file of their own.** The tests of `state.rs`
are `state/tests.rs` (of `workspace/mod.rs`: `workspace/tests.rs`), and
the file with the code ends in

```rust
#[cfg(test)]
mod tests;
```

The crates above build `core` and `data` without their tests, so that
file is none of theirs: a test edited there builds its crate's test
binary and nothing above it. In a file with code the same edit is a
change to the code's file, and everything above builds again:

| A line added inside a test of | Tests beside the code: `just build`, the test binaries, clippy | Tests in a file of their own |
| ----------------------------- | -------------------------------------------------------------- | ---------------------------- |
| `core` (`workspace`)          | 3.4, 2.2, 3.1 s                                                | 0.1, 1.7, 1.7 s              |
| `data` (`knowledge`)          | 2.3, 1.9, 1.8 s                                                | 0.1, 0.9, 0.8 s              |

The three in that order, each on what the one before built. In the
loop's order, `just test <filter>` and then `just check`, that is 4.0
and 3.9 s before and 1.9 and 2.2 s now in `core`, and in `data` 2.5 and
2.5 s before and 1.0 and 1.5 s now.

A test in each of the two crates fails when a file holds a test module
with a body, and says the above
(`tests::test_modules_are_files_of_their_own`, on
`fsx::assert_tests_apart`). The modules `tests` of `workspace/git.rs`
and `workspace/snapshot.rs` are no tests and stay: the repositories and
snapshots the tests of the crates above work on, behind `testing`.

The hub's three largest modules (`hub/core.rs`, `hub/http.rs`,
`workspace/hub.rs`) keep their tests the same way, for a reason of
their own: a line added to the code moved every test under it, and the
test binary compiled those again (after a line at the end of the code
of `hub/http.rs` or of `hub/core.rs`, each one file then, the test
binaries took 3.6 s, and 2.0 and 1.9 s with the tests apart). The hub's
other files and the collector's have their tests at the foot of the
file.

**What the crates above compile has no line added above it.** The dev
profile keeps line numbers, so code is compiled again when its line
moves, and some of what `core` and `data` hold is compiled by the crate
that uses it:

- a generic function, once for each set of types it is called with
  (`Store::exec`, `notify::run`, `settings::Effective::get`);
- an `async fn`, where it is awaited (`Push::send_all`,
  `util::output_within`);
- what a derive writes: serde's `Serialize` and `Deserialize`, `Clone`,
  `PartialEq`, `Default`.

A line added above such an item has the crate above compile it again
with what calls it, on top of what the change costs anyway. So the ones
that cost more than half a second that way stand in a small file of
their own, which holds nothing else that changes:

| File                       | Holds                                                          | A line added at the top of the file it was in: `just build`, the test binaries, clippy | Now             |
| -------------------------- | -------------------------------------------------------------- | -------------------------------------------------------------------------------------- | --------------- |
| `data/src/store/exec.rs`   | `Store::exec`                                                  | 4.8, 4.9, 3.3 s                                                                        | 2.7, 2.2, 2.3 s |
| `data/src/push/send.rs`    | what `Push` awaits, and its `Sink`                             | 4.9, 4.9, 2.7 s                                                                        | 2.6, 2.2, 2.1 s |
| `data/src/notify/run.rs`   | `notify::run`                                                  | 3.8, 3.6, 2.1 s                                                                        | 2.5, 2.1, 2.1 s |
| `data/src/settings/get.rs` | `Effective::get`                                               | 3.7, 3.3, 2.1 s                                                                        | 2.4, 2.1, 2.1 s |
| `core/src/util/awaited.rs` | `util::shutdown`, `util::output_within`, `util::answer_within` | 4.9, 3.7, 3.5 s                                                                        | 3.8, 2.2, 3.5 s |

An edit that moves no line takes 2.0, 1.8, 1.7 s in `data` and 3.0, 2.0,
3.0 s in `core`.

A new generic function or `async fn` of `core` or `data` that the crates
above call goes into such a file, or into one of its own, rather than
into a file that grows.

What is left are the derives, which cannot leave their types. A line
added above the types of `model.rs`, `protocol.rs`, `machine.rs`,
`workspace/mod.rs` and `config.rs` costs 1.0 to 1.8 s more to build than
one that moves none; in `core`'s `knowledge/mod.rs`, `state.rs` and
`sync/mod.rs` and in `data`'s `permissions.rs` and `store.rs` it is 0.4
to 1.0 s.

**The hub's handlers are files by area.** Within the hub's crate a line
costs by what stands under it in its file: that code moves, and is
compiled again. `hub/http.rs` was one file of 4 800 lines, and a line
at its top moved every handler. It now holds the types, `serve`, the
route table (`routes`) and the token check (`auth`), and the handlers
stand in files under `hub/http/`, one per area: `sessions.rs`,
`launches.rs`, `past.rs`, `worktrees.rs`, `machines.rs`, `devices.rs`
(tokens and keys), `shared_settings.rs`, `figures.rs` (history,
analytics, limits), `notes.rs`, `harness.rs` (instructions and skills),
`harness_found.rs` (the ones the machines have on disk),
`web_push.rs`, `state_sync.rs`, `workspace_sync.rs`, and `seen.rs` for
what a caller is told (`Seen`).
A line added to one of them moves that area's handlers and no others:

| A line added                                | As one file: `just build`, the test binaries, clippy | Now             |
| ------------------------------------------- | ---------------------------------------------------- | --------------- |
| at the top of `hub/http.rs`                 | 4.3, 4.6, 2.6 s                                      | 3.3, 3.5, 1.8 s |
| at the top of `http/devices.rs` (700 lines) | 3.9, 4.1, 2.0 s                                      | 3.2, 3.3, 1.5 s |
| half way down it                            | 3.6, 4.1, 2.0 s                                      | 3.1, 3.3, 1.4 s |
| at the top of `http/notes.rs` (400 lines)   | 3.5, 3.7, 1.8 s                                      | 3.0, 3.1, 1.3 s |
| half way down it                            | 3.7, 3.8, 2.0 s                                      | 3.0, 3.1, 1.4 s |

An edit that moves no line takes 1.5, 1.6, 1.1 s there.

- A handler is found from the route table, which names it; its file is
  the one of the route's area. The parent gives every file's items on
  (`use self::notes::*;`), so the table, the other files and the tests
  name a handler as if it stood in `http.rs`.
- A new handler goes into the file of its area, a new area into a file
  of its own. Its `mod` line joins the others at the head of the
  parent, above the imports, where an import added later moves none of
  them.
- What the route table or another file of the module uses is
  `pub(super)`: seen in the module, as all of it was in the one file,
  and no further. A file names what it uses (`use super::{…}`,
  `use crate::{…}`); `use super::*;` is the test files' alone.

**The hub's core is files by area too, with its async code first in
them.** `hub/core.rs` keeps the types, `Core` and what reads the whole
state (the snapshot, the settings). Under `hub/core/` stand `cmd.rs`
(`Input`, `Cmd`), `handle.rs` (`Hub`, which the rest of the hub holds),
`run.rs` (the task's loop), `flush.rs`, and the methods of `Core` by
area, in `impl Core` blocks of the file's own: `machines.rs`,
`launches.rs`, `replies.rs`, `workspace_sync.rs`, `knowledge_calls.rs`,
`machine_asks.rs`, `between_sessions.rs`, `harness_changes.rs`,
`harness_machines.rs`. The conventions are the handlers'.

Async code costs more than its own lines. One of the units the compiler
writes holds what belongs to no module, for the whole crate (what drops
a value of each type, and the like: 12 MB in the hub's crate), and an
`async fn` or an `async` block has its part there, with its line
numbers. So a line added above one has that unit written again: about
1.2 s of a build and 1.4 s of the test binaries, in a file of 200 lines
as in one of 6 000. A line below the last async code of its file, or in
a file that has none, does not. The handlers have no choice, each being
an `async fn`. `Core` has: 17 of its methods hold an `async` block
(`tokio::spawn(async move { … })`). Two of them are `flush.rs`; in the
five other files that have some they stand first, in an `impl Core`
block of their own, the other methods in a second block under it.
`hub/core.rs`, `cmd.rs`, `launches.rs` and `replies.rs` hold none. That
leaves 3 900 of the module's 6 400 lines where a line added moves no
async code; as one file it was the last 190 of 6 100.

| A line added                                         | As one file: `just build`, the test binaries, clippy | Now             |
| ---------------------------------------------------- | ---------------------------------------------------- | --------------- |
| at the top of `hub/core.rs`                          | 3.5, 3.7, 1.9 s                                      | 1.8, 1.9, 1.4 s |
| at the top of `core/cmd.rs` (no async code)          | 3.6, 4.0, 1.9 s                                      | 1.7, 1.9, 1.2 s |
| at the top of `core/launches.rs` (none)              | 3.1, 3.3, 1.4 s                                      | 1.8, 1.8, 1.3 s |
| at the top of `core/replies.rs` (none)               | 3.1, 3.2, 1.3 s                                      | 1.8, 1.7, 1.2 s |
| in `core/workspace_sync.rs`, above its async methods | 3.3, 3.5, 1.6 s                                      | 3.0, 3.1, 1.3 s |
| in the same file, below them                         | 3.2, 3.5, 1.5 s                                      | 1.7, 1.7, 1.2 s |

An edit that moves no line takes 1.5, 1.6, 1.1 s in `hub/core.rs`.

- A new method of `Core` that holds an `async` block goes to the end of
  its file's first block; any other method into the second. A file
  without async code gets a first block for it rather than an `async`
  in its middle.
- `handle.rs` (every method of `Hub` is an `async fn`), `run.rs` (the
  loop is one function) and `flush.rs` are async throughout: a line
  there pays wherever it stands.

### Changing the protocol

What a hub and a collector say to each other is
`crates/core/src/protocol.rs`, and the two are of different versions most of
the time: a feature of the hub and the panel reaches the hub alone, and the
workstations follow when they are next rebuilt
([architecture](architecture.md#5-protocol)). Three numbers hold that
together:

- **An additive change raises `protocol::VERSION` and nothing else.**
  Additive is a new message type, a new call, a new optional field
  (`#[serde(default)]`): the older side leaves out what it does not know,
  logs it once and tells the sender, so nothing stops and no machine has to
  be updated for it. A request the hub newly sends a collector gets its line
  in `unsupported_answer` (`crates/hub/src/hub/core/cmd.rs`), so whoever
  waits for the answer of a collector that lacks it is told "not supported by
  this version" at once instead of at the deadline of its wait; a message
  nothing waits for is named in `UNAWAITED` beside it. A capability the panel
  should only offer where it exists is a field of `HostFeatures`.
- **A breaking change raises a minimum too** (`MIN_COLLECTOR`, what the
  hub still serves; `MIN_HUB`, what a collector still works with), and
  that is a roll-out of every machine: say so in the hand-over. Breaking
  is whatever an older peer cannot simply leave out: a field removed,
  renamed or made required, a changed meaning, and a new variant of an
  enum inside a message the older side must still act on (the enums are
  closed, so the whole message is lost on it).
- A new variant of an enum in a message the older side may miss is
  additive, as long as losing that message there is harmless.

`just test protocol` proves which of the two a change is. The recorded
messages of every number (`src/protocol/fixtures/p<N>.to_hub.jsonl`,
`p<N>.to_collector.jsonl`: the hello, the welcome, and every message,
call and answer) are read by the current build, with and without a field
it has never seen in every object; the link is run with the hub's and
the collector's own code against a recorded peer of the number before and
a scripted one a number ahead. The current number's files must be what
this build writes, so a message cannot change without the number, and
must hold every message type, so a new one cannot go unrecorded. Each
type a hub sends is then held to that decision: a line in
`unsupported_answer` or a name in `UNAWAITED`, and the test fails, saying
which to do, until one of the two is there. After raising the number, add
what is new to `fresh_to_hub` or `fresh_to_collector`
(`src/protocol/recorded.rs`) and write the files:

```sh
CCDASH_UPDATE_FIXTURES=1 cargo test protocol
```

The files of a number stay until a breaking change leaves them
unreadable; then they go with the minimum that passed them.

## 4. The demo

```sh
nix run .#demo                               # or: just build && target/debug/ccdash demo
nix run .#demo -- --listen 127.0.0.1:7841 --dir /tmp/ccdash-demo-2
```

`nix run .#demo` brings the built panel with it. The `ccdash` binary by
itself carries none: `target/debug/ccdash demo`, started in the checkout,
serves `web/build`, and an installed `ccdash demo` wants
`CCDASH_WEB_DIR=<a built panel>`.

`ccdash demo` writes a fresh database (`--dir`, by default a `ccdash-demo`
temporary directory, emptied only when an earlier demo made it) and serves
it at `http://127.0.0.1:7840/#token=demo`:

- a week of sessions on two made-up machines, `desk` and `laptop`, in two
  workspaces, `acme` and `personal`, written through the hub's own reducer,
  so the chats, History and Analytics read as they would for real ones;
- memories, issues, progress, documents and a report;
- eight small files on Files, attached in those sessions: four pictures
  (a wide one, a tall one, a small one, a photo), two short videos, a
  recording and a table;
- eight instructions and skills with their versions, and what the two
  machines have on disk beside them: files that are not in the hub, one
  the same as what is published, one that differs, one that waits as a
  draft, one that reads differently on the two machines, one that was
  not read;
- while it runs, two stand-in collectors keep four sessions open (working,
  waiting on a permission prompt, the owner's turn) and report the machines'
  numbers, the hub's own included, all made up.

The content is `crates/hub/src/demo/script.rs`, and
`crates/hub/src/demo/found.rs` for what lies on the machines' disks.
Screenshots come from the demo, never from a real hub.

The files are `crates/hub/src/demo/files/` (125 kB together, compiled into
the binary) and a line each in `FILES` of the script. All of them are made
up: the pictures were drawn as SVG and rendered with `rsvg-convert`
(the screenshots cut to 16 colours and passed through `oxipng`, the photo
saved as a JPEG), the videos are ffmpeg's test picture as VP9 without
sound, the recording its sine tone:

```sh
ffmpeg -f lavfi -i testsrc=size=320x180:rate=10 -t 6 -c:v libvpx-vp9 -crf 48 -b:v 0 -g 20 -an cart-e2e.webm
ffmpeg -f lavfi -i sine=frequency=440:sample_rate=8000:duration=1 -c:a pcm_u8 voice-note.wav
```

Keep a new one under about 20 kB.

### Viewports

`web/scripts/viewports.mjs` opens the main pages of a running demo at the
sizes the panel is used at (two phones, a phone on its side, a tablet, a
vertical monitor at 125 %, a small laptop, a laptop, a 4K desktop at
150 %), writes a screenshot of each and fails
when a page is wider than its screen or scrolls sideways, a table on a PC
does not show all its columns, a button runs
off the edge, the composer's buttons take more than one row, the chat
keeps under 40 % of a session page, or a page throws. What is open over
a page (a dialog, a menu) is checked the same way: its box within the
screen, nothing in it scrolling sideways or cut off; taller than the
screen is fine where its middle scrolls. Run it after any change to the
layout, the composer or the sizes, and look at the phone screenshots:
the checks catch what overflows, not what merely looks crowded.

```sh
just rig up                                # the demo's data and the built panel: §5
just rig shot                              # every main page at every size → target/rig/shots
just rig shot --only phone-small,phone     # some of the sizes
just rig shot /projects /settings/devices  # these pages instead of the main ones
just rig shot --full /settings/composer    # the whole page, however far it scrolls
just rig shot --as read-only /sessions     # as a key of that preset sees it (`-as-read-only` in the file's name)
just rig shot --as sessions:read /         # or of those permissions, commas between
just rig shot --as owner@acme              # held to a workspace: nothing the hub does not take is asked for
just rig shot --scene devices              # what opens on a click: the kept scenes of an area (§5)
```

Without the rig, on a demo already running (`target/debug/ccdash demo`,
after `just build` and `npm run build`); pages only, since [steps and scenes](#what-opens-on-a-click-steps-and-scenes)
click and so run on the rig alone:

```sh
export PLAYWRIGHT_CORE=$(nix build nixpkgs#playwright-driver --no-link --print-out-paths)
export PLAYWRIGHT_BROWSERS_PATH=$(nix build nixpkgs#playwright-driver.browsers --no-link --print-out-paths)
node web/scripts/viewports.mjs --out /tmp/ccdash-viewports
```

The same on real data, for what the demo has none of (worktrees, units,
shells, token telemetry) and for texts as long as they really are, with
[`just live up real`](#the-live-stack) running and the two variables above:

```sh
node web/scripts/viewports.mjs --base "$(just live where | cut -f2)" --out target/shots \
  --only laptop-small,laptop --route /worktrees --route '/worktrees?view=machines' \
  --route /workspace/units --route /terminals --route /analytics/tokens
```

A phone here is a
screen whose short side is under 600 CSS pixels: that is what the Auto
text size goes by (`prefs.svelte.ts`).

### Screenshots

`docs/images/`, taken through a headless browser (Playwright) on the demo
with the light colour scheme unless named `-dark`, at CSS pixel scale, then
`oxipng -o 4 --strip safe`; each under 150 kB. Reload after switching the
colour scheme, and wait for a page's data (Projects and a report's frame
take a few seconds) before shooting.

| File            | Page                                                             | Viewport  |
| --------------- | ---------------------------------------------------------------- | --------- |
| `panel.png`     | `/sessions/8b5d1f9a-…` (the late fees)                           | 1280×800  |
| `now.png`       | `/`                                                              | 1400×760  |
| `session.png`   | `/sessions/5f1c2a90-…` (the checkout session), its test run open | 1280×1000 |
| `projects.png`  | `/projects`                                                      | 1280×800  |
| `history.png`   | `/history?range=1h`                                              | 1280×800  |
| `analytics.png` | `/analytics/overview?range=7d`                                   | 1280×800  |
| `machines.png`  | `/machines`                                                      | 1280×500  |
| `report.png`    | `/reports/acme/dependency-audit--2026-11`                        | 1280×800  |
| `phone.png`     | `/sessions/8b5d1f9a-…`                                           | 390×844   |

## 5. The rig

A rig is this checkout's own hub, collector and built panel on loopback,
for trying a change end to end before anything is deployed: one command
starts it, and every checkout and worktree can run one of its own beside
the others.

```sh
just rig up                      # build what changed, start the hub and the collector, print the address
just rig status                  # the address, the processes, the logs
just rig emit                    # the scenarios there are
just rig emit start              # play one: a session starts and works
just rig shot /sessions          # screenshots at the standard viewports → target/rig/shots
just rig shot --scene devices    # the same of what opens on a click: an area's kept scenes
just rig up --pair               # two machines that start sessions, instead of the demo
just rig restart                 # after a change to the Rust code
just rig prefs                   # the looks and the editor set on another hub (CCDASH_HUB, CCDASH_KEY)
just rig down                    # with the dev server on it (`just live`), if one runs
```

`just rig up` runs `just build`, builds the panel when `web/src` is
newer than `web/build`, and is back in under a second when neither
changed or the tests have built the Rust change already (up to 6 s
after a change to either, a cold build in a new worktree). On a rig
that runs it does the same and leaves the processes
alone: the hub reads the panel's files on every request, so a panel
change shows at the next reload, with the data and the played sessions
kept; after a Rust change it says that the rig still runs the older
binary. `just rig restart` takes the new binary and starts from fresh
data; it builds first, so a compile error leaves the running rig as it
is. The settings that were set on the rig come along onto the new data
(below).

- **Slots.** A checkout has a number, shared by its rig and its
  [dev servers](#the-live-stack): the rig's port is 7850 plus the slot,
  the dev servers' 5180 and 5230 plus it. The rig's sockets are in
  `$XDG_RUNTIME_DIR/ccdash-rig-<slot>`, its files (database, logs, pids,
  the dev servers' too) in `target/rig` of the checkout. `just rig up`
  and `just live up` take the lowest slot with nothing listening on any
  of its three ports and keep it for the checkout, which changes slot
  only while nothing of it runs; `CCDASH_RIG_SLOT=3 just rig up` names
  one, and fails when it is taken. `CCDASH_RIG_DIR` moves the files.
- **Shells.** `CCDASH_RIG_SHELLS=1 just rig up` (or `just live up`) has the
  rig's machine keep shells, for work on the terminals. They are real
  shells, yours on this computer, kept by a tmux server of the rig's own
  (`ccdash-rig-<slot>`), so the rig's token is a random one then;
  `just rig status` prints the address that signs in with it. A `restart`
  leaves them running, `down` ends them.
- **Two machines.** `just rig up --pair` starts the hub on an empty
  database with two collectors, `rig` and `rig-2`, which start sessions,
  sync Claude Code's state and sync the workspace `acme`, which `up` makes
  of the directory each has: for what goes on
  between machines (a move, a conflict, one session on one machine).
  Neither runs Claude Code: `scripts/rig-claude.mjs` stands in for it, with
  no model and no cost, and answers each prompt with the machine, the model
  and the prompts before. `target/rig/pair/<machine>/claude.sh` is that
  machine's `claude`, for what is done by hand in a terminal (`stop <id>`,
  `--bg --resume <id> -- <prompt>`, run in its `code/acme`). `work 30` in a
  prompt keeps it at work for 30 s; `export RIG_FAIL=start` in
  `pair/<machine>/env` makes it start nothing. It behaves as Claude Code
  2.1.354 did when tried; what a newer one does differently it does not
  know. `just rig restart --pair` starts it afresh; without the word the
  rig is the demo again.
- **Settings.** A rig's hub starts with every setting at its default:
  no Vim keys in a field, for one. What is set on it since (in the
  panel's Settings, or by `just rig prefs`) for the whole hub is the
  writer's own, so `just rig restart` reads it before the old hub stops,
  keeps it in a file of the rig's directory and sets it again on the new
  data, and says how many; a start that fails after the stop leaves the
  file for the next `up`. `just rig down`, then `up`, starts without. Not
  kept: a setting for one workspace or project, and a reset of something
  the data itself sets. `just rig prefs` brings the looks and the editor
  (what was set in the sections `appearance`, `composer` and `graph`) of
  another hub, so that a rig looked at feels like the panel its writer
  uses: `CCDASH_HUB` is that hub's address and `CCDASH_KEY` a key that
  reads its settings, both from the environment as for
  [`just live up real`](#the-live-stack); it prints the settings' keys
  and never a value, and neither the hub nor the collector of the rig is
  handed that pair. Not brought: what a hub does (notifications,
  attachments, private chats) and the writer's texts (quick replies,
  templates), which a picture of a chat would show; it only adds, so what
  was reset on the other hub since stays set here until `down`. Steps and
  scenes press keys and type as the defaults take them: where Vim keys
  are on at a viewport they run at (`auto` is on at the ones with a
  mouse) they are refused, with the two ways out: `just rig down`, then
  `up`, where nobody looks at the rig, or a second rig of the same
  checkout beside it, from the checkout's root
  `CCDASH_RIG_DIR=$PWD/target/rig-check just rig up`, then `shot` and at
  the end `down` with the same variable (it takes the next free slot and
  has files and data of its own). Whatever else was set on a rig gets a
  line at every `shot`, since the pictures are taken with it.
- **Data.** By default the hub is `ccdash demo --collector rig`:
  [the demo's](#4-the-demo) made-up week, written anew at every start,
  and the token `demo`. `just rig up --from backup.db` starts a plain hub
  on a copy of a backup instead (`ccdash backup`; the token is `rig`,
  and for a backup from before workspaces were kept in the database
  `CCDASH_RIG_WORKSPACES=/a:/b` names the ones to take over). The copy
  is made at every `up --from`; the backup itself is only read.
- **Web Push** is off unless the rig is started with `--push` (`just rig
up --push`, `restart --push`): the hub then makes a key pair of its
  own in `target/rig/hub` and notifies a browser that turns push on at
  the rig's address (loopback is a secure context; a headless Chromium
  gets a real subscription once the notification permission is granted
  to its context, a second one at `http://localhost:<port>`, which is
  another origin). The played sessions notify like real ones.
- **The collector** is a real one, called `rig`, with everything that
  looks at this machine or starts something on it turned off (niri, the
  process poll, `/usage`, launches); it never calls `claude`. What the
  panel shows in the file manager is a line in `target/rig/folder.log`
  instead of a window. Its
  Claude directory is an empty one of the rig's own
  (`target/rig/claude`, as `CLAUDE_CONFIG_DIR`), so nothing of your
  `~/.claude` reaches the rig's hub: put a `CLAUDE.md`, a rule or a
  skill there to see `rig` report it. Its
  sessions are the ones `emit` plays; a `sleep` stands in for each
  session's Claude Code process, and `target/rig/agents.sh` for
  `claude agents`. Stop in the panel does not end a played session: on
  an interactive one it is refused (the process is no Claude Code), on a
  background one the session shows as gone and its stand-in lives until
  `just rig down`; `just rig emit end` ends one. Interrupt is accepted.
- **`just rig emit <scenario> [session]`** plays the lines of
  `scripts/rig-scenarios/<scenario>.scenario` through the real hooks
  (`ccdash emit`, `tee`, `ask`):

  | Scenario     | What happens                                                       |
  | ------------ | ------------------------------------------------------------------ |
  | `start`      | a new session: a prompt, a file read, a command still running      |
  | `ask`        | it asks for a permission and waits; the answer lands in `asks.log` |
  | `turn`       | it ends its turn with a reply: the owner's turn                    |
  | `end`        | it ends, its process is gone                                       |
  | `background` | a new background session (`claude --bg`) at work                   |
  | `subagents`  | a new session with subagents, one told again, and two sessions     |
  | `worktree`   | a new session in a worktree (`.claude/worktrees/<task>`)           |
  | `media`      | it looks at two pictures and shows a file of every kind            |

  `start`, `background`, `subagents` and `worktree` make a session; the
  others go on in the last one made, or in the one named. A scenario is a
  text file, a line a step: `hook`, `statusline` or `ask` with a payload,
  `tool` with a tool of the plugin and its arguments, `agent` with the
  session's entry in `claude agents`, `new`, `cwd`, `sleep`, `gone`, and
  `new child` for a session the current one started, with `back` to return;
  `{session}`, `{short}`, `{pid}`, `{cwd}`, `{now}` and `{base64:<file>}`
  (one of the demo's files) are filled in. For a payload of your own,
  `just rig status` prints the environment a hook needs.

- **`just rig shot [route…]`** is the [viewport sweep](#viewports) on the
  rig: with routes, those pages; without, the main ones (they name the
  demo's sessions, so on a backup give routes). Playwright comes from the
  flake's nixpkgs at the first run (a download of 430 MB, once). `--full`
  takes each page whole: the page scrolls inside the panel's frame, so
  the window is made as tall as the page for the picture, and the checks
  are made before, at the viewport's own size. `--as` signs the panel in
  with a key of that preset (`owner`, `observer`, `read-only`) or of
  those permissions, made on the rig for the sweep and revoked after it;
  after an `@` come the workspaces the key is held to (`owner@acme`,
  `observer@acme,personal`). A request the hub then refuses for a missing
  permission is a problem (the panel must not ask for what its token may
  not do), and so is an error on the console, a control switched off for
  an owner, and anything sent while a key that may not reply types into
  a session's composer. For a key held to some workspaces every request
  of the API the hub does not take is a problem, a 404 too (out of its
  sight is "not there", and the panel must not ask for it), unless the
  rig's own token gets the same answer; the main page of a session it
  does not see is left out, with a line that says so. Each page's line
  counts the controls that are off for the key, by permission: run it as
  `read-only` after adding a control that writes, and as `owner@acme`
  after adding a request that names a workspace, a session or a unit.
  With `--do` and `--scene` it clicks before the picture:
  [steps and scenes](#what-opens-on-a-click-steps-and-scenes), below.
- **`just rig scenes`** lists the kept scenes.
- **`just rig where`** prints the running rig's address and token, a
  line each, for what signs in to it by itself.
- **`just rig down`** also stops the `demo` dev server of
  [`just live`](#the-live-stack), which is on the rig; `just rig restart`
  leaves it, since the new rig has the same address. After a restart
  onto other data (`--from`), whose token is another, it says to restart
  that server too.

A rig on a backup shows real sessions and notes on loopback with a
well-known token: keep it on this machine, and `just rig down` when done.
Its machines are the real ones' records: by the code, Wake on one of
them sends real wake-on-LAN packets to that machine.

### What opens on a click: steps and scenes

A dialog, a menu or a sheet is not on the page a route opens, so the
sweep alone never sees it. `just rig shot` takes steps before its
picture: a click, a field filled, a key pressed, a check that something
is there. Given on the command line they are a one-off (the first line
below opens New key and takes its picture; the second takes two, the
dialog and the page after Escape); kept in a file they are a scene, run
by its name.

```sh
just rig shot /settings/devices --only phone --do 'click data-testid=key-new'   # New key, opened
just rig shot /settings/devices --do 'click data-testid=key-new' --do 'shot open' --do 'press Escape' --do 'gone role=dialog'
just rig scenes                                 # the kept scenes
just rig shot --scene devices                   # every scene of web/scenes/devices.scenes
just rig shot --scene devices/new-key --only phone --full
```

A step is a line: its word, then a selector as
[Playwright](https://playwright.dev/docs/other-locators) reads it
(`data-testid=key-new`, `role=button[name="New key"]`, `text=Done`, CSS;
`>>` between a part and what is looked for inside it).

| Step               | What it does                                                                |
| ------------------ | --------------------------------------------------------------------------- |
| `click SEL`        | clicks it                                                                   |
| `menu SEL`         | a right click on it: its context menu                                       |
| `fill SEL "text"`  | types the text into the field, in the place of what it held                 |
| `press KEY`        | presses a key where the focus is: `Escape`, `Enter`, `Control+K`            |
| `hover SEL`        | moves the pointer over it (a tooltip)                                       |
| `swipe SEL left`   | moves a finger across it, to the `left` or the `right`                      |
| `pinch SEL out`    | moves two fingers over it, `out` (apart) or `in` (together)                 |
| `back`             | the browser's Back button                                                   |
| `wait SEL`         | waits for it, up to 15 s: for what a slow answer brings                     |
| `pause`            | waits 1.5 s, longer than a draft is held back: what the page sends late     |
| `see SEL ["text"]` | the check: it is there, with the text in it; brought into the next picture  |
| `gone SEL`         | the other check: it is not there, or no longer (a dialog that should close) |
| `shot NAME`        | a picture here, with every check of the sweep                               |

- A text is in double quotes as JSON writes them, after a space. `see`
  finds it by its letters, capitals as written, with whatever white space
  the page has between the words.
- A step acts on what is shown: `click`, `menu`, `fill` and `hover` want their
  selector to show one thing and say how many it shows otherwise
  (`>> nth=0` picks one). Each has 4 s for it.
- A step that cannot be done ends its sequence: the line names the
  viewport, the scene, the step and why (`nothing matches it`, `it is
there, but says "…"`, `it is switched off: <the reason>`), the page as it
  was is kept as `…-<n>-failed.png`, and the sweep goes on with the next
  scene and exits 1.
- Every picture gets the sweep's checks, of the page and of what is open
  over it, and with steps also: no error on the console, no request the
  hub refuses (403). A sequence that does not end in a `shot` gets one of
  its end. `--full` with a dialog open makes the window taller by what
  the dialog's own middle scrolls (a dialog with a height of its own, as
  on a wide screen, shows no more that way and is taken as it is).
- The files are `<viewport>-<file>-<scene>-<n>-<name>.png` for a scene
  and `<viewport>-<route>-<n>-<name>.png` for `--do`, in
  `target/rig/shots`: look at them. A scene that runs is not yet a scene
  that shows the right thing.

**Scenes** are in `web/scenes/<area>.scenes`: a line a statement, `#` for
a comment, the same step lines as `--do`. They are plain text beside the
panel they click through, where the panel's tests read every one of them
(`tests/scenes.test.ts`, also in the sandbox of `just verify`): a file
that no longer reads fails `just web`, not the next person's sweep.

```text
# Settings › Devices: the dialogs that make, change, renew and revoke a token
as owner
viewports phone,laptop

# Renew: a key that has ended works again.
scene renew /settings/devices
  key "Old script" read-only ended 2d
  click [data-testid=device]:has-text("Old script") >> data-testid=device-renew
  see data-testid=token-renew "Renew Old script?"
  shot open
  click data-testid=renew-save
  gone data-testid=token-renew
  see [data-testid=device]:has-text("Old script") >> data-testid=device-status "works"
  shot renewed
```

- The first comment line says what the file is about (`just rig scenes`
  prints it). `as PRESET|CODES[@WORKSPACES]` is the key the panel is
  signed in with, for the file or, inside a scene, for that scene (`as
owner@acme`: an owner's key held to the workspace `acme`); without one
  it is the rig's own token. `viewports` names the sizes the file's
  scenes are for; `--only` on the command line goes before it, `--as`
  before `as`.
- `scene NAME ROUTE` starts a scene; its rows come first, then its steps.
- A **row** is a token the scene wants in the list before the page
  opens, made through the rig's API: `key LABEL PRESET|CODES [<N>d]` (a
  key, living N days: `3d` is one in its last week), `key … ended <N>d` (a
  key whose end was N days ago, 1 to 6: made, then its end moved back in
  the rig's database, since the hub makes no key that has ended) and
  `link LABEL PRESET|CODES` (a pairing link nobody opened). After the
  grant, `@acme,personal` holds the row's token to those workspaces. A
  token that holds or sees more than the caller is a row with more than
  the scene's `as`.
- Every scene has a browser context, a key and rows of its own at every
  viewport, so scenes do not see each other's rows, and the tokens it
  made (its key, its rows, what its page made) are revoked when it ends:
  the list is as it was. Whatever else a scene writes stays: a note until
  `just rig restart`, a setting until `just rig down`, since a restart
  keeps the settings. Say so in the scene's comment.

Steps click, so they run on this checkout's rig and nowhere else: `just
rig shot` takes no address, the script behind it asks the rig's own
files for one (`--rig`), refuses steps and scenes without it and refuses
an address with it, and a page with steps that asks for anything outside
the rig is stopped and reported. With no rig up it says so and starts
nothing.

**When to add a scene.** A feature that opens on a click gets one: a
dialog, a menu, a sheet, a popover. A picture of it opened in the state
it starts in, one of each state its controls lead to (filled, warned,
saved, cancelled), `see` for the words that matter and `gone` where it
must close, at the widths it is used at (a phone and a laptop unless it
is for one of them). Give what a scene clicks a `data-testid` rather
than its wording, and check totals that follow the catalogue (`28
permissions`) loosely, so that a new permission does not fail a scene. A
page a route opens needs no scene: the sweep takes it.
