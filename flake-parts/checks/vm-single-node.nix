# --- flake-parts/checks/vm-single-node.nix
# One machine as the hub and a workstation (`localCollector` + `hub.local`),
# with a stand-in `claude`: the tokens the module generates, the collector's
# link and feature report, the panel the hub serves, the plugin in every
# session, the knowledge tools in and outside a workspace, a shell opened
# through the hub that outlives the collector, and the link coming back
# after the hub restarts.
{ inputs, self }:
{ pkgs, ... }:
let
  # NOTE: answers what the collector and the daemon unit ask; the version picks
  # home-manager's skills-dir plugins over its `--plugin-dir` wrapper
  claude =
    pkgs.runCommand "claude-code-2.1.318"
      {
        version = "2.1.318";
        meta.mainProgram = "claude";
      }
      ''
        mkdir -p $out/bin
        cat > $out/bin/claude <<'SH'
        #!${pkgs.runtimeShell}
        case "''${1-}" in
          agents) echo '[]' ;;
          daemon) exec sleep infinity ;;
          --version) echo '2.1.318 (Claude Code)' ;;
        esac
        SH
        chmod +x $out/bin/claude
      '';
in
{
  name = "ccdash-single-node";

  nodes.solo = {
    imports = [
      self.nixosModules.hub
      self.nixosModules.default
      inputs.home-manager.nixosModules.home-manager
    ];

    networking.hostName = "solo";
    # NOTE: the test's own hands: a browser's socket, and a look at the shells
    environment.systemPackages = [
      pkgs.websocat
      pkgs.tmux
    ];
    users.users.alice = {
      isNormalUser = true;
      uid = 1000;
      # NOTE: the user manager, and so the collector, without a login
      linger = true;
    };

    services.ccdash-hub = {
      enable = true;
      localCollector = {
        enable = true;
        user = "alice";
      };
    };

    home-manager = {
      useGlobalPkgs = true;
      useUserPackages = true;
      users.alice = {
        imports = [ self.homeModules.default ];
        home.stateVersion = "25.05";
        programs.claude-code = {
          enable = true;
          package = claude;
        };
        services.ccdash = {
          enable = true;
          hub.local = true;
          systemdTarget = "default.target";
          shells.enable = true;
        };
      };
    };
  };

  testScript = ''
    import json
    import shlex

    def mcp(cwd, tool, args):
        """One tools/call through `ccdash channel` as alice, from cwd."""
        hello = {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "vm", "version": "0"},
        }
        lines = [
            {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": hello},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {"name": tool, "arguments": args}},
        ]
        feed = " ".join(shlex.quote(json.dumps(l)) for l in lines)
        out = solo.succeed(
            f"cd {cwd} && (printf '%s\\n' {feed}; sleep 3) | "
            "runuser -u alice -- env XDG_RUNTIME_DIR=/run/user/1000 CLAUDE_PID=999999 "
            "timeout 15 /etc/profiles/per-user/alice/bin/ccdash channel"
        )
        reply = [json.loads(l) for l in out.splitlines() if '"id":2' in l][0]
        return reply["result"]

    def links():
        return int(solo.succeed(
            "journalctl -u ccdash-hub.service | grep -c 'collector solo connected' || true"
        ))

    def relinked(seen):
        """Waits until the collector linked again after `seen` links."""
        solo.wait_until_succeeds(
            f"test $(journalctl -u ccdash-hub.service | grep -c 'collector solo connected') -gt {seen}"
        )

    solo.wait_for_unit("ccdash-hub.service")
    solo.wait_for_unit("ccdash.service", "alice")
    solo.wait_until_succeeds("journalctl -u ccdash-hub.service | grep -q 'collector solo connected'")

    with subtest("tokens are generated once, for the right users"):
        assert solo.succeed(
            "stat -c '%U:%G %a' /var/lib/ccdash-hub-local/collector.token"
        ).strip() == "alice:ccdash 440"
        assert solo.succeed("stat -c '%U:%G %a' /var/lib/ccdash-hub/ui-token").strip() == "ccdash:ccdash 400"
        before = solo.succeed("cat /var/lib/ccdash-hub-local/collector.token")
        # NOTE: made before the collector links again, so the hub hears of it then
        solo.succeed("runuser -u alice -- mkdir -p /home/alice/code/proj /home/alice/elsewhere")
        seen = links()
        # NOTE: restarts the hub too (Requires=): a new token must be read again
        solo.systemctl("restart ccdash-hub-tokens.service")
        assert solo.succeed("cat /var/lib/ccdash-hub-local/collector.token") == before
        relinked(seen)

    token = solo.succeed("cat /var/lib/ccdash-hub/ui-token").strip()

    with subtest("the hub reports the collector's features"):
        snap = json.loads(solo.succeed(
            f"curl -sf -H 'Authorization: Bearer {token}' http://127.0.0.1:7837/api/v1/snapshot"
        ))
        host = next(h for h in snap["hosts"] if h["name"] == "solo")
        assert host["connected"], host
        assert host["features"] == {
            "edit": False, "attach": False, "launch": True,
            "channel": False, "sync": False, "workspace": False,
            "attachments": True, "transcribe": False, "worktrees": True,
            "terminal": True, "folder": False, "worktree_files": True,
        }, host["features"]
        assert snap["hub"]["features"] == {
            "workspace": False, "worktree_sync": False, "attachments": True,
        }, snap["hub"]
        assert snap["workspaces"] == [], snap["workspaces"]

    with subtest("a workspace is made of a directory the machine has"):
        post = f"curl -s -H 'Authorization: Bearer {token}' -H 'content-type: application/json'"
        workspaces = "http://127.0.0.1:7837/api/v1/manage/workspaces"
        ask = {
            "name": "Alice's code", "on": "solo",
            "directory": "/home/alice/code", "machines": {"solo": {"do": "use"}},
        }
        solo.succeed(f"cat > /tmp/ask.json <<'EOF'\n{json.dumps(ask)}\nEOF")
        made = json.loads(solo.succeed(f"{post} -f -d @/tmp/ask.json {workspaces}"))
        # NOTE: kept under the home, so it is suggested in the same place on every machine
        assert (made["id"], made["usual"]) == ("code", "~/code"), made
        # one that is made is the user's, not root's
        ask = {
            "on": "solo", "directory": "~/side",
            "machines": {"solo": {"do": "make"}},
        }
        solo.succeed(f"{post} -f -d '{json.dumps(ask)}' {workspaces}")
        assert solo.succeed("stat -c %U /home/alice/side").strip() == "alice"
        solo.succeed(f"{post} -f -d '{json.dumps({'confirm': 'side', 'unsync': False})}' {workspaces}/side/delete")
        solo.succeed("test -d /home/alice/side")
        snap = json.loads(solo.succeed(f"{post} -f http://127.0.0.1:7837/api/v1/snapshot"))
        assert snap["workspaces"] == ["code"], snap["workspaces"]
        assert snap["workspace_names"] == {"code": "Alice's code"}, snap["workspace_names"]

    with subtest("nothing of the history goes by age unless an age is set"):
        kept = json.loads(solo.succeed(
            f"curl -sf -H 'Authorization: Bearer {token}' http://127.0.0.1:7837/api/v1/store"
        ))
        assert (kept["retention_days"], kept["text_days"]) == (0, 0), kept
        assert kept["bytes"] > 0 and kept["tables"] is None, kept

    with subtest("a shared setting is set for every device, checked, and put back"):
        call = f"curl -s -H 'Authorization: Bearer {token}' -H 'content-type: application/json'"
        url = "http://127.0.0.1:7837/api/v1/settings"
        quick = lambda: json.loads(solo.succeed(f"{call} {url}"))["values"]["composer.quick_replies"]
        assert quick()["from"] is None and quick()["value"][0] == "Continue", quick()
        put = json.loads(solo.succeed(
            f"{call} -X PUT -d '{json.dumps({'value': ['Go on', ' ']})}' {url}/composer.quick_replies"
        ))
        assert (put["value"], put["from"]) == (["Go on"], "everywhere"), put
        assert quick() == put, quick()
        refused = solo.succeed(
            f"{call} -o /dev/null -w '%{{http_code}}' -X PUT -d '{json.dumps({'value': 'x'})}' {url}/composer.vim"
        )
        assert refused == "400", refused
        solo.succeed(f"{call} -f -X DELETE {url}/composer.quick_replies")
        assert quick()["from"] is None, quick()

    with subtest("a project has its own value of a setting about its sessions"):
        at = lambda q: json.loads(solo.succeed(f"{call} '{url}{q}'"))
        told = lambda q: at(q)["values"]["knowledge.worktrees"]
        here = {"workspace": "code", "project": "proj"}
        own = json.loads(solo.succeed(
            f"{call} -X PUT -d '{json.dumps({'value': True, **here})}' {url}/knowledge.worktrees"
        ))
        assert (own["value"], own["from"]) == (True, "project"), own
        assert told("?workspace=code&project=proj")["from"] == "project"
        assert told("?workspace=code")["from"] is None and not told("")["value"]
        assert at("")["lower"] == {"knowledge.worktrees": [{**here, "value": True}]}, at("")
        code = lambda body, key: solo.succeed(
            f"{call} -o /dev/null -w '%{{http_code}}' -X PUT -d '{json.dumps(body)}' {url}/{key}"
        )
        # NOTE: a workspace the hub does not have; a setting about the panel itself
        assert code({"value": True, "workspace": "nowhere"}, "knowledge.worktrees") == "404"
        assert code({"value": False, "workspace": "code"}, "composer.wrap") == "400"
        solo.succeed(f"{call} -f -X DELETE '{url}/knowledge.worktrees?workspace=code&project=proj'")
        assert at("")["lower"] == {}, at("")

    with subtest("the panel is served, and the API wants a token"):
        # NOTE: no pipe into grep -q: curl dies of the early close under pipefail
        solo.succeed("curl -sf -o /tmp/index.html http://127.0.0.1:7837/ && grep -qi '<html' /tmp/index.html")
        solo.fail("curl -sf http://127.0.0.1:7837/api/v1/snapshot")
        # NOTE: through the link, so a new panel changes neither the hub's configuration nor its unit
        solo.succeed("cmp /tmp/index.html /etc/ccdash/web/index.html")
        solo.succeed("grep -qx 'web_dir = \"/etc/ccdash/web\"' /etc/ccdash/hub.toml")

    with subtest("every session gets the plugin"):
        solo.succeed("test -e /home/alice/.claude/skills/ccdash/.claude-plugin/plugin.json")
        solo.succeed("test -e /home/alice/.claude/skills/ccdash/skills/wrap-up/SKILL.md")

    with subtest("knowledge tools: refused outside the workspace, answered inside"):
        out = mcp("/home/alice/elsewhere", "recall", {"query": "x"})
        assert out["isError"], out
        assert "outside every ccdash workspace" in out["content"][0]["text"], out

        # a directory is no project until the owner adds it: the write says how to ask
        manage = "http://127.0.0.1:7837/api/v1/manage"
        solo.wait_until_succeeds(
            f"{call} -f -o /tmp/dirs.json '{manage}/directories/code?host=solo' "
            "&& grep -q '\"name\":\"proj\",\"standing\":\"none\"' /tmp/dirs.json"
        )
        note = {"title": "VM test", "body": "From the VM."}
        out = mcp("/home/alice/code/proj", "remember", note)
        assert out["isError"] and "project_request" in out["content"][0]["text"], out
        add = {"workspace": "code", "name": "proj", "machines": {"solo": "use"}}
        solo.succeed(f"{call} -f -d '{json.dumps(add)}' {manage}/projects")
        out = mcp("/home/alice/code/proj", "remember", note)
        assert not out["isError"], out
        out = mcp("/home/alice/code/proj", "recall", {"query": "VM test"})
        assert not out["isError"] and "VM test" in out["content"][0]["text"], out

    with subtest("a session asks for a new project, and the owner's yes makes it on its machine"):
        api_v1 = "http://127.0.0.1:7837/api/v1"
        as_user = "runuser -u alice -- env XDG_RUNTIME_DIR=/run/user/1000"
        session = "5e55104e-0000-4000-8000-000000000001"
        # NOTE: a session is one while its process lives; a sleep stands in for Claude Code
        pid = solo.succeed(
            "runuser -u alice -- sh -c 'setsid sleep infinity >/dev/null 2>&1 & echo $!'"
        ).strip()
        hook = {
            "session_id": session,
            "cwd": "/home/alice/code/proj",
            "hook_event_name": "SessionStart",
            "source": "startup",
        }
        solo.succeed(
            f"printf '%s' {shlex.quote(json.dumps(hook))} | "
            f"{as_user} CLAUDE_PID={pid} /etc/profiles/per-user/alice/bin/ccdash emit"
        )
        solo.wait_until_succeeds(f"{call} -f {api_v1}/sessions/{session}")
        asked = {
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {
                "name": "project_request",
                "arguments": {"project": "made", "why": "From the VM."},
            },
        }
        # the call waits for the owner: it goes on beside the test
        # NOTE: every stream of the group goes elsewhere, or the driver waits for it to end
        solo.succeed(
            f"(cd /home/alice/code/proj && (printf '%s\\n' {shlex.quote(json.dumps(asked))}; sleep 40) | "
            f"{as_user} CLAUDE_PID={pid} CLAUDE_CODE_SESSION_ID={session} "
            "timeout 60 /etc/profiles/per-user/alice/bin/ccdash channel >/tmp/asked.out 2>&1) "
            ">/dev/null 2>&1 </dev/null &"
        )
        solo.wait_until_succeeds(
            f"{call} -f {api_v1}/projects | grep -q '\"name\":\"made\"'"
        )
        requests = json.loads(solo.succeed(f"{call} -f {api_v1}/projects"))["requests"]
        assert [(r["name"], r["kind"], r["host"]) for r in requests] == [
            ("made", "create", "solo")
        ], requests
        # nothing is made before the owner says so
        solo.fail("test -e /home/alice/code/made")
        assert solo.succeed("cat /tmp/asked.out").strip() == "", "answered before the owner did"
        answer = f"{api_v1}/sessions/{session}/asks/{requests[0]['ask']}"
        solo.succeed(f"{call} -f -d '{{\"action\":\"allow\"}}' {answer}")
        solo.succeed("test -d /home/alice/code/made/.git")
        assert solo.succeed("stat -c %U /home/alice/code/made").strip() == "alice"
        solo.wait_until_succeeds("grep -q 'make the new project made' /tmp/asked.out")
        out = mcp("/home/alice/code/made", "remember", note)
        assert not out["isError"], out
        # answered once: the prompt is gone
        solo.fail(f"{call} -f -d '{{\"action\":\"allow\"}}' {answer}")
        solo.succeed(f"kill {pid}")

    with subtest("a shell opened through the hub outlives the collector"):
        api = f"curl -sf -H 'Authorization: Bearer {token}' -H 'content-type: application/json'"
        as_alice = "runuser -u alice -- env XDG_RUNTIME_DIR=/run/user/1000"

        def shells():
            return solo.succeed(
                f"{as_alice} tmux -L ccdash list-sessions -F '#{{session_name}}' 2>/dev/null || true"
            ).split()

        ask = json.dumps({"host": "solo", "cwd": "/home/alice", "cols": 80, "rows": 24})
        opened = json.loads(solo.succeed(f"{api} -d '{ask}' http://127.0.0.1:7837/api/v1/terminals"))
        socket = f"ws://127.0.0.1:7837/terminals/-/ws?ticket={opened['ticket']}"
        # NOTE: the shell starts with the socket; only a command that ran prints the sum
        out = solo.succeed(
            f"(sleep 3; echo 'echo shell-$((40+2))'; sleep 3) | timeout 20 websocat -b '{socket}' | tr -cd '[:print:][:space:]' || true"
        )
        assert "shell-42" in out, out
        # a ticket opens one socket
        again = solo.succeed(f"timeout 10 websocat -b '{socket}' </dev/null 2>&1 || true")
        assert "401" in again, again
        assert shells() == [f"ccdash-{opened['id']}"], shells()

        # the tmux server is in a scope of its own, not in the collector's unit
        seen = links()
        solo.succeed(f"{as_alice} systemctl --user restart ccdash.service")
        relinked(seen)
        assert shells() == [f"ccdash-{opened['id']}"], shells()
        solo.wait_until_succeeds(
            f"{api} -o /tmp/shells.json http://127.0.0.1:7837/api/v1/terminals && grep -q {opened['id']} /tmp/shells.json"
        )

        solo.succeed(f"{api} -X DELETE 'http://127.0.0.1:7837/api/v1/terminals/{opened['id']}?host=solo'")
        assert shells() == [], shells()

    with subtest("the link comes back after the hub restarts"):
        seen = links()
        refused = "journalctl _SYSTEMD_USER_UNIT=ccdash.service | grep -c 'Connection refused' || true"
        before = int(solo.succeed(refused))
        solo.systemctl("stop ccdash-hub.service")
        solo.wait_until_succeeds(f"test $({refused}) -gt {before}")
        solo.systemctl("start ccdash-hub.service")
        relinked(seen)
        solo.succeed("runuser -u alice -- env XDG_RUNTIME_DIR=/run/user/1000 /etc/profiles/per-user/alice/bin/ccdash status")
  '';
}
