import QtQuick
import Quickshell
import Quickshell.Io
import qs.Common
import qs.Services
import qs.Widgets
import qs.Modules.Plugins
import "Ccdash.js" as Cc

// The one connection to ccdash: subscribes on api.sock, publishes the live
// state to the other surfaces (global var "state"), sends notifications and
// answers `dms ipc call ccdash …`. Surfaces call its actions through the
// global var "daemon".
PluginComponent {
    id: root

    property var popoutService: null

    readonly property string socketPath: (pluginData.socketPath || "").trim() || Quickshell.env("XDG_RUNTIME_DIR") + "/ccdash/api.sock"
    readonly property string command: (pluginData.command || "").trim() || "ccdash"
    // NOTE: anything but an http(s) address (say, a pasted token) is ignored
    readonly property string webUrl: Cc.isWebLink((pluginData.webUrl || "").trim()) ? pluginData.webUrl.trim().split("#")[0] : ""
    readonly property var notifyPrefs: ({
            permission: pluginData.notifyPermission ?? true,
            yourTurn: pluginData.notifyYourTurn ?? true,
            unfocusedOnly: pluginData.notifyUnfocusedOnly ?? true
        })
    readonly property string iconPath: Qt.resolvedUrl("icon.svg").toString().replace("file://", "")

    property var sessions: ({})
    property var rateLimits: null
    property var workspaces: []
    property string host: ""
    property var lastNotified: ({})
    // NOTE: notify-send with actions runs until its notification is clicked
    // or closed, and DMS keeps unclicked ones: one notifier per session,
    // closed once stale (`settle`) or old (`notifyMaxAge`), 4 fds each here
    property var notifiers: ({})

    /**
     * The longest (ms) a notification waits for a click before it is closed:
     * a turn not taken within the hour counts as parked.
     */
    property int notifyMaxAge: 3600000

    readonly property string pid: pluginId || "ccdash"

    DankSocket {
        id: socket
        path: root.socketPath
        connected: true

        onConnectionStateChanged: {
            if (linkUp)
                send({ cmd: "subscribe" });
            publishTimer.restart();
        }

        parser: SplitParser {
            onRead: line => root.receive(line)
        }
    }

    Timer {
        id: publishTimer
        interval: 120
        onTriggered: root.publish()
    }

    function receive(line) {
        let msg;
        try {
            msg = JSON.parse(line);
        } catch (e) {
            console.warn("ccdash: bad line from api.sock:", e);
            return;
        }
        switch (msg.type) {
        case "snapshot":
            {
                const byId = {};
                for (const s of msg.sessions || [])
                    byId[s.id] = s;
                sessions = byId;
            }
            rateLimits = msg.rate_limits || null;
            workspaces = msg.workspaces || [];
            host = msg.host || "";
            for (const id of Object.keys(notifiers))
                settle(id);
            break;
        case "session":
            {
                const prev = sessions[msg.session.id];
                sessions[msg.session.id] = msg.session;
                settle(msg.session.id);
                maybeNotify(prev, msg.session);
                break;
            }
        case "removed":
            delete sessions[msg.id];
            settle(msg.id);
            break;
        case "rate_limits":
            rateLimits = msg.rate_limits;
            break;
        default:
            return;
        }
        publishTimer.restart();
    }

    function publish() {
        PluginService.setGlobalVar(pid, "state", {
            connected: socket.linkUp,
            host: host,
            sessions: Object.values(sessions),
            rateLimits: rateLimits,
            workspaces: workspaces,
            updatedAt: Date.now()
        });
    }

    function maybeNotify(prev, next) {
        const kind = Cc.notifyKind(prev, next, NiriService.lastFocusedWindowId, notifyPrefs);
        if (!kind)
            return;
        const key = next.id + ":" + kind;
        if (Date.now() - (lastNotified[key] || 0) < 30000)
            return;
        lastNotified[key] = Date.now();
        const text = Cc.notifyText(next, kind);
        dismiss(next.id);
        const proc = notifier.createObject(root, {
            sessionId: next.id,
            kind: kind,
            // NOTE: --pdeathsig: notify-send dies with the shell instead of living on as an orphan
            command: ["setpriv", "--pdeathsig=TERM", "notify-send", "--app-name=Claude Code", "--icon=" + iconPath, "--action=default=Focus", "--action=focus=Focus", text.title, text.body]
        });
        notifiers[next.id] = proc;
        proc.running = true;
    }

    /** Closes the session's notification once it no longer holds (see `Cc.notifyHolds`). */
    function settle(id) {
        const proc = notifiers[id];
        if (proc && !Cc.notifyHolds(sessions[id], proc.kind))
            dismiss(id);
    }

    /** Closes the session's notification, if it has one. */
    function dismiss(id) {
        if (notifiers[id])
            notifiers[id].close();
    }

    /** Frees the session's slot if the notifier `proc` holds it. */
    function release(proc) {
        if (notifiers[proc.sessionId] === proc)
            delete notifiers[proc.sessionId];
    }

    Component {
        id: notifier

        Process {
            id: proc

            property string sessionId
            property string kind
            property bool closing: false
            property Timer maxAge: Timer {
                interval: root.notifyMaxAge
                running: true
                onTriggered: proc.close()
            }

            /** Closes the notification (notify-send does on SIGINT, then exits) and frees the session's slot. */
            function close() {
                root.release(proc);
                if (closing)
                    return;
                closing = true;
                // NOTE: a signal before `started` is lost; onStarted sends it then
                if (running)
                    signal(2);
            }

            stdout: StdioCollector {
                onStreamFinished: {
                    if (!proc.closing && ["default", "focus"].includes(text.trim()))
                        root.open(proc.sessionId);
                }
            }

            onStarted: {
                if (closing)
                    signal(2);
            }

            // NOTE: not onExited: a process that failed to start never exits
            onRunningChanged: {
                if (running)
                    return;
                root.release(proc);
                destroy();
            }
        }
    }

    // --- actions, shared with the other surfaces ---

    /** Focuses the session's terminal, or attaches to a background session. */
    function open(id) {
        Proc.runCommand("ccdash.open." + id, [command, "open", id], (out, code) => {
            if (code !== 0)
                ToastService.showWarning("ccdash", "No window is known for this session. Open it from the web UI.");
        }, 0);
    }

    /** Opens the web UI with the access token (from `ccdash url`) and `fragment`. */
    function openWebWith(fragment) {
        Proc.runCommand("ccdash.url", [command, "url", "--host", "127.0.0.1"], (out, code) => {
            const token = code === 0 ? (/#token=(\S+)/.exec(out) || [])[1] : "";
            const base = webUrl || (code === 0 ? out.trim().split("#")[0] : "http://127.0.0.1:7837/");
            const parts = [token ? "token=" + token : "", fragment].filter(p => p);
            Qt.openUrlExternally(base + (parts.length ? "#" + parts.join("&") : ""));
        }, 0);
    }

    function openWeb(id) {
        openWebWith(id ? "session=" + encodeURIComponent(id) : "");
    }

    function openPair() {
        openWebWith("pair");
    }

    /** Renames a session; Claude Code adopts the title at its next prompt. */
    function rename(id, title) {
        Proc.runCommand("ccdash.rename." + id, [command, "rename", id, title], (out, code) => {
            if (code === 0)
                ToastService.showInfo("Renamed", "Claude Code adopts the name at the session's next prompt");
            else
                ToastService.showWarning("ccdash", "Could not rename the session");
        }, 0);
    }

    function openRemote(session) {
        if (session && session.remote_url)
            Qt.openUrlExternally(session.remote_url);
    }

    function focusWaiting() {
        const target = Cc.longestWaiting(Cc.visible(Object.values(sessions), null));
        if (!target)
            return "nothing is waiting on you";
        open(target.id);
        return "opening " + Cc.label(target);
    }

    IpcHandler {
        target: "ccdash"

        function focusWaiting(): string {
            return root.focusWaiting();
        }

        function open(id: string): string {
            root.open(id);
            return "opening " + id;
        }

        function rename(id: string, title: string): string {
            root.rename(id, title);
            return "renaming " + id;
        }

        function status(): string {
            const c = Cc.counts(Cc.visible(Object.values(root.sessions), null));
            return JSON.stringify({ connected: socket.linkUp, needs_you: c.needs, working: c.working, agents: c.agents, idle: c.idle });
        }
    }

    onPidChanged: {
        PluginService.setGlobalVar(pid, "daemon", root);
        publish();
    }

    Component.onCompleted: {
        PluginService.setGlobalVar(pid, "daemon", root);
        publish();
    }

    Component.onDestruction: PluginService.setGlobalVar(pid, "daemon", null)
}
