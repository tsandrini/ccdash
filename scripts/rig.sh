#!/usr/bin/env bash
# The dev rig of this checkout: a hub, a collector and the built panel,
# for trying a change end to end (docs/development.md §5).
#
#   rig.sh up [--from BACKUP.db] [--push]   start it (the demo's made-up data, or a copy of a backup; --push: Web Push on)
#   rig.sh up --pair                   two machines, `rig` and `rig-2`, that start sessions and share their files,
#                                      with a stand-in for Claude Code on both (scripts/rig-claude.mjs)
#   rig.sh down | restart | status     down also stops the `demo` dev server on it (`just live`), restart leaves it
#                                      and keeps the settings that were set (the data is new)
#   rig.sh prefs                       brings the looks and the editor set on the hub CCDASH_HUB (key: CCDASH_KEY)
#   rig.sh where                       the running rig's address and token, a line each (`just live`)
#   rig.sh emit [SCENARIO [SESSION]]   play recorded hook payloads into it
#   rig.sh shot [ROUTE…] [--only VIEWPORTS] [--full] [--as PRESET|CODES] [--out DIR]   screenshots at the standard viewports
#   rig.sh shot ROUTE --do STEP [--do STEP]…   with steps before the picture: 'click data-testid=key-new'
#   rig.sh shot --scene FILE[/SCENE]…          the kept scenes of web/scenes (rows, steps, pictures)
#   rig.sh scenes                              lists them
#
# Environment:
#   CCDASH_RIG_SLOT        the number of a rig about to start: its port is 7850 + slot.
#                          Unset: the one this checkout had last, else the lowest free one.
#                          The checkout's dev servers (scripts/live.sh) share it: scripts/slot.sh.
#   CCDASH_RIG_DIR         where it keeps its files (default: target/rig).
#   CCDASH_RIG_SHELLS      1: the machine keeps shells, for work on the terminals. They are real ones, yours on this
#                          computer, on a tmux server of the rig's own, so the demo's token is a random one then.
#                          It holds until `down`, which ends them. Not with --pair.
#   CCDASH_RIG_WORKSPACES  with --from a backup from before workspaces were kept in the database: the
#                          directories the hub's configuration listed, `:` between them (taken over once).
#
# Run through the dev shell (`just rig …`): it needs just, cargo, node and npm.

set -euo pipefail

me=rig
# shellcheck source-path=SCRIPTDIR source=slot.sh
. "$(dirname "${BASH_SOURCE[0]}")/slot.sh"
scenarios=$root/scripts/rig-scenarios
host=rig
# NOTE: another hub's address and key (`prefs`, `just live up real`) are not the rig's: nothing started here gets them
other_hub=${CCDASH_HUB:-}
other_key=${CCDASH_KEY:-}
unset CCDASH_HUB CCDASH_KEY

# --- the two processes ---

# Whether the hub or collector ($1) runs a binary that was built anew since.
outdated() {
	[[ $(exe_of "$1") == *' (deleted)' ]]
}

stop() {
	local pid n
	alive "$1" || return 0
	pid=$(pid_of "$1")
	kill "$pid" 2>/dev/null || true
	for n in $(seq 50); do
		kill -0 "$pid" 2>/dev/null || return 0
		sleep 0.1
	done
	kill -KILL "$pid" 2>/dev/null || true
}

# ccdash as a hook or a client of the rig's collector. Nothing of the
# session this runs in may leak into the payloads' envelopes.
ccdash() {
	env -u CLAUDE_CODE_BRIDGE_SESSION_ID -u CCDASH_LAUNCH -u CCDASH_PROJECT -u CCDASH_PRIVATE \
		CCDASH_RUNTIME_DIR="$run" XDG_STATE_HOME="$dir/state" "$bin" "$@"
}

build_panel() {
	local index=$root/web/build/index.html
	if [ ! -f "$index" ] || [ -n "$(find "$root"/web/src "$root"/web/static "$root"/web/*.json \
		"$root"/web/*.ts "$root"/web/*.js -newer "$index" -print -quit)" ]; then
		echo "rig: building the panel"
		(cd "$root/web" && npm run build >"$dir/panel.log" 2>&1) || {
			tail_of "$dir/panel.log"
			die "the panel did not build"
		}
	fi
}

build() {
	mkdir -p "$dir"
	# NOTE: the one spelling of the build, on the libraries the tests built
	just --justfile "$root/justfile" --quiet build --quiet || die "the build failed"
	build_panel
}

# Ends the stand-in processes of the sessions `emit` played.
end_sessions() {
	local file
	for file in "$dir"/procs/*; do
		[ -f "$file" ] || continue
		# NOTE: only what is still our sleep; a pid may have been given out again
		if [ "$(cat "/proc/$(<"$file")/comm" 2>/dev/null)" = sleep ]; then
			kill "$(<"$file")" 2>/dev/null || true
		fi
	done
	rm -rf "$dir/procs" "$dir/agents" "$dir/session"
}

# What a machine of the rig takes for its file manager: no window opens
# here, folder.log says what was asked for. It needs no display, which the
# collector looks for: DISPLAY names one where there is none.
write_folder() {
	cat >"$dir/folder.sh" <<-EOF
		#!/bin/sh
		printf '%s\n' "\$1" >>"$dir/folder.log"
	EOF
	chmod +x "$dir/folder.sh"
}

# The collector reports nothing of this machine, starts nothing on it and
# never calls `claude`: its sessions are the ones `emit` plays, listed by
# agents.sh.
write_collector() {
	mkdir -p "$dir/agents" "$dir/procs" "$dir/state"
	cat >"$dir/agents.sh" <<-EOF
		#!/bin/sh
		# What the rig's collector takes for \`claude agents --json --all\`.
		printf '['
		cat "$dir"/agents/*.json 2>/dev/null | paste -sd, -
		printf ']'
	EOF
	chmod +x "$dir/agents.sh"
	cat >"$dir/collector.toml" <<-EOF
		host = "$host"
		[hub]
		url = "ws://127.0.0.1:$port/collect"
		token_file = "$dir/token"
		[agents]
		command = ["$dir/agents.sh"]
		interval_secs = 2
		[niri]
		enable = false
		[procs]
		enable = false
		[usage]
		command = []
		[launch]
		command = []
		stop = ["true"]
		remove = []
		[folder]
		command = ["$dir/folder.sh", "{dir}"]
		file = ["$dir/folder.sh", "{file}"]
	EOF
	[ ! -f "$dir/shells" ] || cat >>"$dir/collector.toml" <<-EOF
		[shells]
		enable = true
		socket = "$(shells_socket)"
		shell = "$(getent passwd "$(id -u)" | cut -d: -f7)"
		scope = false
	EOF
}

# The tmux server that keeps the rig's shells (CCDASH_RIG_SHELLS).
shells_socket() {
	printf 'ccdash-rig-%s' "$slot"
}

# --- the pair: two machines that start sessions ---

# Writes machine $1 of the pair, whose hooks go to the runtime directory
# $2: a directory of workspaces, a Claude directory and state of its own,
# and `claude`, the stand-in as this machine runs it.
write_machine() {
	local name=$1 rundir=$2 at=$dir/pair/$1
	mkdir -p "$at/code/acme" "$at/claude" "$at/state" "$rundir"
	chmod 700 "$rundir"
	printf '%s' "$name" >"$at/token"
	cat >"$at/claude.sh" <<-EOF
		#!/bin/sh
		# What $name runs as \`claude\`; variables of its own go into ./env.
		unset CLAUDE_CODE_BRIDGE_SESSION_ID CLAUDE_CODE_SESSION_ID CCDASH_LAUNCH CCDASH_PROJECT CCDASH_PRIVATE
		export CLAUDE_CONFIG_DIR="$at/claude" CCDASH_RUNTIME_DIR="$rundir" XDG_STATE_HOME="$at/state"
		export RIG_HOST="$name" RIG_CCDASH="$bin"
		if [ -f "$at/env" ]; then . "$at/env"; fi
		exec "$(command -v node)" "$root/scripts/rig-claude.mjs" "\$@"
	EOF
	chmod +x "$at/claude.sh"
	cat >"$at/collector.toml" <<-EOF
		host = "$name"
		[hub]
		url = "ws://127.0.0.1:$port/collect"
		token_file = "$at/token"
		[agents]
		command = ["$at/claude.sh", "agents", "--json", "--all"]
		interval_secs = 2
		[niri]
		enable = false
		[procs]
		enable = false
		[usage]
		command = []
		[launch]
		command = ["$at/claude.sh"]
		channel = false
		stop = ["$at/claude.sh", "stop", "{id}"]
		remove = ["$at/claude.sh", "rm", "{id}"]
		direnv = []
		[folder]
		command = ["$dir/folder.sh", "{dir}"]
		file = ["$dir/folder.sh", "{file}"]
		[sync]
		enable = true
		[workspace]
		enable = true
		root = "$at/code"
	EOF
}

# The hub of the pair, on an empty database, and both machines; the first
# one has a project, which reaches the other through the hub.
write_pair() {
	mkdir -p "$dir/hub"
	write_machine rig "$run"
	write_machine rig-2 "$run/2"
	mkdir -p "$dir/pair/rig/code/acme/storefront"
	printf '# Storefront\n' >"$dir/pair/rig/code/acme/storefront/README.md"
	printf 'rig' >"$dir/token"
	cat >"$dir/hub/hub.toml" <<-EOF
		host = "rig-hub"
		[http]
		listen = ["127.0.0.1:$port"]
		token_file = "$dir/token"
		public_url = "$url"
		[collect.tokens]
		rig = "$dir/pair/rig/token"
		rig-2 = "$dir/pair/rig-2/token"
		[store]
		path = "$dir/hub/ccdash.db"
		[push]
		enabled = $push
		key_file = "$dir/hub/vapid.p8"
		[workspace]
		enable = true
	EOF
}

# Makes the workspace `acme` of the pair out of the directory each machine
# has: a new hub starts with none.
pair_workspace() {
	# shellcheck disable=SC2016 # the `${…}` are JavaScript's
	node -e '
		const [url, token, code] = process.argv.slice(1);
		const at = (m) => `${code}/${m}/code/acme`;
		const body = {
			on: "rig",
			directory: at("rig"),
			machines: { rig: { do: "use" }, "rig-2": { do: "use", path: at("rig-2") } },
			projects: ["storefront"]
		};
		fetch(`${url}/api/v1/manage/workspaces`, {
			method: "POST",
			headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
			body: JSON.stringify(body)
		}).then(async (r) => {
			const said = await r.json();
			const wrong = said.error ?? said.machines.find((m) => m.problem)?.problem;
			if (wrong) throw new Error(wrong);
		}).catch((e) => { console.error(e.message); process.exit(1); });
	' "$url" "$(cat "$dir/token")" "$dir/pair" || die "the workspace of the pair was not made"
}

# Starts the collector of machine $1 of the pair as the process $2.
start_machine() {
	local at=$dir/pair/$1 rundir=$run
	[ "$1" = rig ] || rundir=$run/2
	CLAUDE_CONFIG_DIR=$at/claude CCDASH_RUNTIME_DIR=$rundir XDG_STATE_HOME=$at/state \
		DISPLAY=${DISPLAY:-rig} setsid "$bin" collector --config "$at/collector.toml" >"$dir/$2.log" 2>&1 &
	echo $! >"$dir/$2.pid"
	within 15 grep -q "collector $1 connected" "$dir/hub.log" || {
		tail_of "$dir/$2.log"
		halt
		die "the collector of $1 did not link to the hub"
	}
}

# Ends the sessions of the pair's machines and forgets their files.
end_pair() {
	local file pid
	for file in "$dir"/pair/*/claude/sessions/*.json; do
		[ -f "$file" ] || continue
		pid=$(basename "$file" .json)
		# NOTE: only what is still the stand-in; a pid may have been given out again
		if tr '\0' ' ' 2>/dev/null <"/proc/$pid/cmdline" | grep -q 'rig-claude.mjs run '; then
			kill "$pid" 2>/dev/null || true
		fi
	done
	rm -rf "$dir/pair"
}

# A hub on a copy of the backup $1, in place of the demo.
write_hub() {
	local dirs='' d
	mkdir -p "$dir/hub"
	cp "$1" "$dir/hub/ccdash.db"
	IFS=: read -ra d <<<"${CCDASH_RIG_WORKSPACES:-}"
	[ ${#d[@]} -eq 0 ] || dirs=$(printf '"%s", ' "${d[@]}")
	cat >"$dir/hub/hub.toml" <<-EOF
		host = "rig-hub"
		[http]
		listen = ["127.0.0.1:$port"]
		token_file = "$dir/token"
		public_url = "$url"
		[collect.tokens]
		$host = "$dir/token"
		[store]
		path = "$dir/hub/ccdash.db"
		[push]
		enabled = $push
		key_file = "$dir/hub/vapid.p8"
		[workspaces]
		dirs = [${dirs%, }]
	EOF
}

# Sets `from`, `push` and `pair` out of what `up` was given: the backup to
# copy or nothing, whether Web Push is on, whether there are two machines.
up_args() {
	from=
	push=false
	pair=false
	while [ $# -gt 0 ]; do
		case $1 in
		--push)
			push=true
			shift
			;;
		--from)
			[ $# -ge 2 ] || die "--from takes a backup file (ccdash backup)"
			[ -f "$2" ] || die "no backup at $2"
			from=$(realpath "$2")
			shift 2
			;;
		--pair)
			pair=true
			shift
			;;
		*) die "up takes --from BACKUP.db, --pair and --push, not '$1'" ;;
		esac
	done
	[ -z "$from" ] || [ "$pair" = false ] || die "--pair has data of its own: not with --from"
}

up() {
	local from push pair demo_push=()
	up_args "$@"
	[ "$push" = false ] || demo_push=(--push)
	mkdir -p "$dir"
	slot_of take
	if alive hub && alive collector; then
		# NOTE: the hub reads the panel's files at every request, so a new build shows at once
		build
		if outdated hub || outdated collector; then
			echo "rig: already up, on a binary older than the one built since: just rig restart runs the new one"
		else
			echo "rig: already up (just rig restart for other data)"
		fi
		status
		return
	fi
	stop collector
	stop hub
	build

	mkdir -p "$run"
	chmod 700 "$run"
	printf '%s' "$dir" >"$run/owner"
	printf '%s' "$slot" >"$dir/slot"
	write_folder
	end_sessions
	end_pair
	# NOTE: with the token: the demo's is known to whoever reads this file, no lock in front of real shells
	if [ "${CCDASH_RIG_SHELLS:-}" = 1 ] && [ ! -s "$dir/shells" ]; then
		(umask 077 && od -An -N16 -tx1 /dev/urandom | tr -d ' \n' >"$dir/shells")
	fi
	write_collector

	rm -rf "$dir/token" "$dir/hub"
	local demo_token=demo
	[ ! -f "$dir/shells" ] || demo_token=$(cat "$dir/shells")
	export CCDASH_WEB_DIR=$root/web/build XDG_STATE_HOME=$dir/state CCDASH_RUNTIME_DIR=$run
	if [ "$pair" = true ]; then
		write_pair
		setsid "$bin" hub --config "$dir/hub/hub.toml" >"$dir/hub.log" 2>&1 &
		printf 'two machines, rig and rig-2, and the workspace acme' >"$dir/data"
	elif [ -n "$from" ]; then
		write_hub "$from"
		printf '%s' "${demo_token/#demo/rig}" >"$dir/token"
		setsid "$bin" hub --config "$dir/hub/hub.toml" >"$dir/hub.log" 2>&1 &
		printf 'a copy of %s' "$from" >"$dir/data"
	else
		# NOTE: the demo fills $dir/hub itself, its token included
		ln -sf hub/token "$dir/token"
		CCDASH_DEMO_TOKEN=$demo_token setsid "$bin" demo --dir "$dir/hub" --listen "127.0.0.1:$port" --collector "$host" \
			"${demo_push[@]}" >"$dir/hub.log" 2>&1 &
		printf "the demo's made-up workspaces" >"$dir/data"
	fi
	echo $! >"$dir/hub.pid"
	within 30 port_open "$port" || {
		tail_of "$dir/hub.log"
		stop hub
		die "the hub did not come up on port $port"
	}
	alive hub || {
		tail_of "$dir/hub.log"
		die "port $port answers, but the rig's hub is gone: something else listens there"
	}

	if [ "$pair" = true ]; then
		start_machine rig collector
		start_machine rig-2 collector-2
		pair_workspace
	else
		# NOTE: the developer's own ~/.claude is not the rig's: what the collector finds there goes to the hub
		mkdir -p "$dir/claude"
		CLAUDE_CONFIG_DIR="$dir/claude" DISPLAY=${DISPLAY:-rig} setsid "$bin" collector --config "$dir/collector.toml" \
			>"$dir/collector.log" 2>&1 &
		echo $! >"$dir/collector.pid"
		within 15 grep -q "collector $host connected" "$dir/hub.log" || {
			tail_of "$dir/collector.log"
			halt
			die "the collector did not link to the hub"
		}
	fi
	# NOTE: what the data sets by itself is not the writer's: `restart` keeps what was set since
	if (umask 077 && settings kept >"$dir/settings.fresh.new" 2>/dev/null); then
		mv "$dir/settings.fresh.new" "$dir/settings.fresh"
	else
		rm -f "$dir/settings.fresh" "$dir/settings.fresh.new"
	fi
	# NOTE: also after a restart whose start failed: the file waits for the next start
	if [ -f "$dir/settings.kept" ]; then
		! settings back "$dir/settings.kept" || rm -f "$dir/settings.kept"
	fi
	# NOTE: a dev server signs with the token it was started with
	if serving demo && [ "$(cat "$dir/live-demo.token" 2>/dev/null)" != "$(cat "$dir/token")" ]; then
		echo "rig: the dev server on it (demo) still signs with the token of the rig before: just live restart demo"
	fi
	status
}

# Stops the hub, the collector and the played sessions.
halt() {
	slot_of
	stop collector
	stop collector-2
	stop hub
	end_sessions
	end_pair
	rm -f "$dir/hub.pid" "$dir/collector.pid" "$dir/collector-2.pid"
	if [ "$(cat "$run/owner" 2>/dev/null)" = "$dir" ]; then
		rm -rf "$run"
	fi
}

# NOTE: with the `demo` dev server on it: after `rig down` nothing of the rig runs
down() {
	halt
	rm -f "$dir/settings.kept"
	if [ -f "$dir/shells" ]; then
		tmux -L "$(shells_socket)" kill-server 2>/dev/null || true
		rm -f "$dir/shells"
	fi
	! live_stop demo || echo "rig: stopped the dev server on it (just live: demo)"
	echo "rig: down (its files stay in $dir)"
}

status() {
	slot_of
	local state=up
	alive hub && alive collector || state=down
	printf 'rig %s, slot %s\n' "$state" "$slot"
	printf '  %-10s %s\n' \
		panel "$url/#token=$(cat "$dir/token" 2>/dev/null)" \
		data "$(cat "$dir/data" 2>/dev/null)" \
		hub "$(alive hub && printf 'pid %s, ' "$(pid_of hub)")log $dir/hub.log" \
		collector "machine \"$host\", $(alive collector && printf 'pid %s, ' "$(pid_of collector)")log $dir/collector.log" \
		hooks "CCDASH_RUNTIME_DIR=$run XDG_STATE_HOME=$dir/state $bin emit"
	if alive collector-2; then
		printf '  %-10s %s\n' \
			"" "machine \"rig-2\", pid $(pid_of collector-2), log $dir/collector-2.log" \
			claude "$dir/pair/<machine>/claude.sh, its workspaces in $dir/pair/<machine>/code"
	fi
	[ $state = up ]
}

# The running rig's address and its token, a line each, for what signs in
# to it by itself (`just live`). The token is the demo's or `rig`: well
# known, no secret, but for a rig that keeps shells.
where() {
	[ -f "$dir/slot" ] || die "no rig here yet: just rig up"
	slot_of
	alive hub || die "the rig is down: just rig up"
	printf '%s\n%s\n' "$url" "$(cat "$dir/token")"
}

# --- emit: a scenario's lines played into the collector ---

# Fills a scenario line's placeholders in.
fill() {
	local line=$1
	line=${line//'{session}'/$session}
	line=${line//'{short}'/${session:0:8}}
	line=${line//'{pid}'/$pid}
	line=${line//'{cwd}'/$cwd}
	line=${line//'{now}'/$(date +%s%3N)}
	# NOTE: {base64:NAME} is one of the demo's files, as a tool's result holds a picture
	while [[ $line =~ \{base64:([a-z.-]+)\} ]]; do
		line=${line//"${BASH_REMATCH[0]}"/$(base64 -w0 "crates/hub/src/demo/files/${BASH_REMATCH[1]}")}
	done
	printf '%s' "$line"
}

# Calls the plugin's tool $1 with the arguments $2 (JSON) in the session, as
# Claude would over MCP; prints what it answers.
call_tool() {
	{
		printf '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"%s","arguments":%s}}\n' "$1" "$2"
		# NOTE: the channel ends with its input, answered or not
		sleep 2
	} | CLAUDE_CODE_SESSION_ID=$session CLAUDE_PROJECT_DIR=$PWD ccdash channel |
		sed -n 's/.*"text":\("[^}]*"\).*/tool: \1/p'
}

emit() {
	local name=${1:-} file verb rest session cwd=/home/demo/code/acme/storefront pid parent='' above=()
	if [ -z "$name" ]; then
		echo "Scenarios (just rig emit <scenario> [session]):"
		for file in "$scenarios"/*.scenario; do
			printf '  %-12s %s\n' "$(basename "$file" .scenario)" "$(sed -n '1s/^# *//p' "$file")"
		done
		return
	fi
	file=$scenarios/$name.scenario
	[ -f "$file" ] || die "no scenario '$name': just rig emit lists them"
	slot_of
	alive collector || die "the rig is down: just rig up"
	session=${2:-$(cat "$dir/session" 2>/dev/null || true)}

	while IFS= read -r line || [ -n "$line" ]; do
		case $line in '' | '#'*) continue ;; esac
		verb=${line%% *}
		rest=
		[ "$verb" = "$line" ] || rest=${line#* }
		case $verb in
		new)
			parent=
			[ "$rest" != child ] || parent=$session above+=("$session")
			[ -n "${2:-}" ] && [ -z "$parent" ] || session=$(</proc/sys/kernel/random/uuid)
			;;
		back)
			session=${above[-1]}
			unset 'above[-1]'
			;;
		cwd) cwd=$rest ;;
		esac
		[ -n "$session" ] || die "'$name' goes on in a session: just rig emit start first, or name one"
		# NOTE: the collector ends a session whose process is gone; a sleep stands in for Claude Code
		if [ ! -f "$dir/procs/$session" ]; then
			# NOTE: and it is asked which session's command started it, which is not the one that runs the rig
			env -u CLAUDE_CODE_SESSION_ID ${parent:+"CLAUDE_CODE_SESSION_ID=$parent"} \
				setsid sleep infinity >/dev/null 2>&1 &
			echo $! >"$dir/procs/$session"
		fi
		pid=$(<"$dir/procs/$session")
		case $verb in
		new | back | cwd) ;;
		hook) fill "$rest" | CLAUDE_PID=$pid ccdash emit >/dev/null ;;
		statusline) fill "$rest" | CLAUDE_PID=$pid ccdash tee >/dev/null ;;
		ask)
			# NOTE: `ccdash ask` holds on until the panel answers; the decision lands in asks.log
			(
				fill "$rest" | CLAUDE_PID=$pid ccdash ask >>"$dir/asks.log" 2>&1
				[ ! -f "$dir/agents/$session.json" ] ||
					sed -i 's/"status":"waiting","waitingFor":"[a-z]*"/"status":"busy"/' "$dir/agents/$session.json"
			) >/dev/null 2>&1 &
			;;
		tool)
			call_tool "${rest%% *}" "$(fill "${rest#* }")"
			;;
		agent)
			# NOTE: one line a file, agents.sh joins the lines
			fill "$rest" >"$dir/agents/$session.json"
			echo >>"$dir/agents/$session.json"
			;;
		gone)
			kill "$pid" 2>/dev/null || true
			rm -f "$dir/agents/$session.json" "$dir/procs/$session"
			;;
		sleep) sleep "$rest" ;;
		*) die "$file: unknown line '$verb'" ;;
		esac
	done <"$file"
	printf '%s' "$session" >"$dir/session"
	echo "rig: played '$name' in the session $session"
	echo "  $url/sessions/$session"
}

# --- shot: screenshots of the rig's panel ---

# Sets PLAYWRIGHT_CORE and PLAYWRIGHT_BROWSERS_PATH from the flake's own
# nixpkgs, unless the environment has them.
playwright() {
	local paths
	if [ -n "${PLAYWRIGHT_CORE:-}" ] && [ -n "${PLAYWRIGHT_BROWSERS_PATH:-}" ]; then
		return
	fi
	paths=$(cat "$dir/playwright" 2>/dev/null || true)
	if [ -z "$paths" ] || ! [ -e "${paths%%$'\n'*}" ] || ! [ -e "${paths##*$'\n'}" ]; then
		echo "rig: looking playwright up in the flake's nixpkgs"
		paths=$(nix build --no-link --print-out-paths --no-warn-dirty --inputs-from "$root" \
			nixpkgs#playwright-driver nixpkgs#playwright-driver.browsers) ||
			die "nix could not build playwright-driver"
		printf '%s' "$paths" >"$dir/playwright"
	fi
	export PLAYWRIGHT_CORE=${paths%%$'\n'*} PLAYWRIGHT_BROWSERS_PATH=${paths##*$'\n'}
}

# The rig's settings (web/scripts/rig-settings.mjs): `kept [FILE]` prints
# the ones that were set (since the start, given the file written then),
# `back FILE` sets the ones of that file again, `prefs` brings another
# hub's looks and editor.
settings() {
	node "$root/web/scripts/rig-settings.mjs" "$1" "$url" "$(cat "$dir/token")" "${@:2}"
}

# NOTE: no address goes to the script: with --rig it asks `where`, so steps click on this rig and nothing else
shot() {
	local args=() out=$dir/shots
	slot_of
	alive hub || die "the rig is down: just rig up"
	while [ $# -gt 0 ]; do
		case $1 in
		--out)
			[ $# -ge 2 ] || die "--out takes a directory"
			out=$2
			shift 2
			;;
		--only)
			[ $# -ge 2 ] || die "--only takes viewports, with commas"
			args+=(--only "$2")
			shift 2
			;;
		--full)
			args+=(--full)
			shift
			;;
		--as)
			[ $# -ge 2 ] || die "--as takes a preset (owner, observer, read-only) or permissions (sessions:read,notes:read), and after an @ the workspaces the key is held to (owner@acme)"
			args+=(--as "$2")
			shift 2
			;;
		--do)
			[ $# -ge 2 ] || die "--do takes a step: 'click data-testid=key-new' (docs/development.md §5 has them)"
			args+=(--do "$2")
			shift 2
			;;
		--scene)
			[ $# -ge 2 ] || die "--scene takes a file of web/scenes, or one of its scenes (devices/new-key): just rig scenes lists them"
			args+=(--scene "$2")
			shift 2
			;;
		/*)
			args+=(--route "$1")
			shift
			;;
		*) die "shot takes routes (/projects), --do STEP, --scene FILE[/SCENE], --only VIEWPORTS, --full, --as PRESET|CODES and --out DIR, not '$1'" ;;
		esac
	done
	playwright
	node "$root/web/scripts/viewports.mjs" --rig "$dir" --out "$out" "${args[@]}"
}

cmd=${1:-}
[ $# -eq 0 ] || shift
case $cmd in
up) up "$@" ;;
down) down ;;
restart)
	# NOTE: whatever can refuse or fail comes before the running rig is stopped
	(up_args "$@")
	asked_slot "$(alive hub && cat "$dir/slot")"
	build
	# NOTE: the data is written anew; what was set in Settings is the writer's own and comes along.
	# To a file: a start that fails after the stop leaves it for the next one (`up` sets it back)
	if alive hub; then
		slot_of
		if (umask 077 && settings kept "$dir/settings.fresh" >"$dir/settings.kept.new"); then
			mv "$dir/settings.kept.new" "$dir/settings.kept"
		else
			rm -f "$dir/settings.kept.new"
			echo "rig: so the new rig starts without what was set on this one"
		fi
	fi
	# NOTE: the `demo` dev server stays: the new rig has the same address
	[ ! -f "$dir/slot" ] || halt
	up "$@"
	;;
prefs)
	[ $# -eq 0 ] || die "prefs takes nothing: the other hub is CCDASH_HUB, its key CCDASH_KEY"
	[ -f "$dir/slot" ] || die "no rig here yet: just rig up"
	slot_of
	alive hub || die "the rig is down: just rig up"
	CCDASH_HUB=$other_hub CCDASH_KEY=$other_key settings prefs
	;;
status) status ;;
where) where ;;
emit) emit "$@" ;;
shot) shot "$@" ;;
scenes) node "$root/web/scripts/viewports.mjs" --scenes ;;
*) die "up [--from BACKUP.db | --pair], down, restart, status, where, prefs, emit [SCENARIO [SESSION]], shot [ROUTE…] [--do STEP]… [--scene FILE[/SCENE]]… or scenes" ;;
esac
