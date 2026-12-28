# Prompts, notifications and replies

1. [Answering prompts](#1-answering-prompts)
2. [Notifications (Web Push)](#2-notifications-web-push)
3. [Replying to a session](#3-replying-to-a-session)
4. [Renaming](#4-renaming)

![The Now page on a phone: a permission prompt for a shell command with Allow, Deny and Deny with a note, then a session on your turn](images/phone.png)

## 1. Answering prompts

Tool approvals, questions (`AskUserQuestion`) and plans (`ExitPlanMode`)
show up in the panel while the terminal dialog stays open; whichever answer
comes first wins.

| Prompt    | Answers                                                                        |
| --------- | ------------------------------------------------------------------------------ |
| Tool call | Allow, Deny, Always allow (when Claude Code suggests a rule), Deny with a note |
| Question  | one button per option (several for multi-select), or your own text             |
| Plan      | Approve, Keep planning (with a note)                                           |

"Always allow" saves the rule where the terminal's "don't ask again" does,
usually the project's `.claude/settings.local.json`. Deny stops Claude like
the terminal's No; "Deny with a note" lets it carry on with your note.

How: the PermissionRequest hook is `ccdash ask`. It hands the prompt to the
collector, which holds it until the hub answers or the prompt closes in the
terminal (or the hub link drops: then the hook lets go and the terminal
alone decides). Claude Code runs the hook alongside the dialog (verified on
2.1.302; the [hooks reference](https://code.claude.com/docs/en/hooks)
promises this only for SDK hosts, so recheck after updates).
`services.ccdash.claudeCode.asks.enable = false` makes the hook report
prompts only.

## 2. Notifications (Web Push)

Served over HTTPS, the panel takes Web Push, on a phone (where it
installs as an app) and in a desktop browser, where it stands in for a
desktop notification: Settings › Notifications → **Turn on**, then
**Send a test**.

- **In a desktop browser** (Chromium, Firefox) push is turned on in a
  plain tab; nothing is installed. The browser has to run, the panel's
  tab does not have to be open. The notification is the desktop's own,
  shown by its notification daemon. Firefox needs two things. The hub's
  address has to be allowed to ask: where a hardened profile blocks the
  requests of every site, the push row says notifications are blocked,
  until the site is allowed in Page Info (Ctrl+I) › Permissions or the
  block is lifted in Settings › Privacy & Security › Notifications. And
  `dom.push.connection.enabled` has to be true in about:config: with it
  off, as in a private window, **Turn on** fails with "The browser could
  not register with its push service".
- **A device at the desk** is notified after 3 s, every other device
  after 15 s, so a prompt answered at the desk never reaches the phone;
  while the session's own window has focus, both wait 2 minutes. A
  browser that is no phone or tablet counts as at the desk when push is
  turned on in it; **This device is at my desk**, under the push switch,
  changes that for one device. The three waits are shared settings on
  the same page.
- A notification shows the prompt with as many buttons as the platform
  allows (two on Android and in Chromium, none in Firefox); tapping or
  clicking it opens the session, in the panel's window when one is open.
  Whether a click also raises that window is the desktop's choice. A
  watch mirroring the phone can press the buttons too.
- It closes once the prompt is answered anywhere, on every device that
  showed it; a prompt answered before a device's wait has passed is
  never sent to that device. A prompt's notification asks to stay until
  then, a finished turn's goes away as the desktop's others do.
- A finished turn of a session started from the panel notifies "Finished".
- The hub generates its VAPID key pair on first start; messages are
  encrypted for the device (RFC 8291), so the push service sees only
  ciphertext. Devices the service reports gone are forgotten.
- A button calls `POST /act/<key>/<action>` with a key that belongs to
  that one prompt on that one device and dies with the prompt; the access
  token never goes into a notification. The phone has to reach the hub
  (LAN or VPN).
- A notification is its device's own: a device is notified of what its
  token sees, with the buttons its token may press (Allow and Deny need
  `sessions:answer`; the "Observer" preset is notified and answers
  nothing), and a button stops working once the token is revoked, may no
  longer answer or no longer sees the session
  ([security](security.md#31-notifications)).
- Every notification has a kind: permission prompts, questions, plans,
  finished turns, and the workspace sync's held snapshots, conflicts, new
  directories over the threshold and failing units. Settings › Notifications
  lists them as checkboxes under the push switch; a kind unticked there is
  not sent to that device (the others keep their own choice), and a kind
  Settings › Notifications turns off for every device never notifies.
  The four kinds of a session can be turned on or off for one workspace
  or one project too, on its page's Settings tab: quiet everywhere but
  one project, or the other way round.
  A device muted at the moment a notification is due does not get it later.
- A push endpoint must be `https`; a loopback `http` endpoint (a push
  service on the hub's own machine, for testing) is the one exception.

```nix
services.ccdash-hub.settings.push.subject = "mailto:you@example.org";
services.ccdash-hub.settings.notify = {
  turns = false;              # no "Finished"
  workspaces = [ "work" ];    # only these workspaces
};
```

## 3. Replying to a session

With the channel, a session's page gets a message box. A message sent while
Claude works waits for its next turn; Claude sees it as a
`<channel source="plugin:ccdash:ccdash">` event and the terminal shows
`← ccdash: …`.

```nix
# Home Manager: start interactive sessions with the channel
services.ccdash.claudeCode.channel.enable = true;
# NixOS: allow the plugin in Claude Code's managed settings
programs.ccdash.channel.allow = true;
```

The channel is for replies only: the knowledge tools and the skills reach
every session through the plugin without it ([knowledge](knowledge.md#2-tools)).
Without the channel, Wrap up stays out of the panel and the message box
leaves a note for the session's next prompt.

This uses Claude Code
[channels](https://code.claude.com/docs/en/channels-reference), a research
preview: `ccdash channel` is an MCP server every such session runs,
connected to the collector.

- Without the allowlist entry, `claudeCode.channel.devFlag = true` loads the
  channel with `--dangerously-load-development-channels`, and Claude Code
  asks for confirmation at every launch.
- Claude Code's startup notice lists `plugin:ccdash@inline · plugin not
installed`: it only counts marketplace plugins; the channel works anyway.
- Team and Enterprise accounts need an admin to enable channels.
- Sessions started before (or without the wrapper) show how to restart them.
- `/` at the start of the box lists the skills of the session's machine and
  workspace, with their descriptions; the arrows and Enter, Tab or a tap
  pick one. Built-in commands (`/compact`, `/clear`, …) are not offered: a
  channel message reaches Claude as text, not Claude Code's input line.

## 4. Renaming

Sessions can be renamed in the panel (**Rename** in a session's menu, the
pencil on its page) and with `ccdash rename`. The new
name shows at once and reaches Claude Code at the session's next prompt
(or resume) through the `sessionTitle` output of ccdash's hook, so the
terminal title and Remote Control follow.
