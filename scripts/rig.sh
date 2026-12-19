#!/usr/bin/env bash
# The dev rig of this checkout: a hub, a collector and the built panel,
# for trying a change end to end (docs/development.md §5).
#
#   rig.sh up [--from BACKUP.db] [--push]   start it (the demo's made-up data, or a copy of a backup; --push: Web Push on)
#   rig.sh down | restart | status
#   rig.sh where                       the running rig's address and token, a line each (`just panel-live`)
#   rig.sh emit [SCENARIO [SESSION]]   play recorded hook payloads into it
#   rig.sh shot [ROUTE…] [--only VIEWPORTS] [--full] [--as PRESET|CODES] [--out DIR]   screenshots at the standard viewports
#   rig.sh shot ROUTE --do STEP [--do STEP]…   with steps before the picture: 'click data-testid=key-new'
#   rig.sh shot --scene FILE[/SCENE]…          the kept scenes of web/scenes (rows, steps, pictures)
#   rig.sh scenes                              lists them
#
# Environment:
#   CCDASH_RIG_SLOT        the number of a rig about to start: its port is 7850 + slot.
#                          Unset: the one this checkout had last, else the lowest free one.
#   CCDASH_RIG_DIR         where it keeps its files (default: target/rig).
#   CCDASH_RIG_WORKSPACES  with --from: the hub's workspace directories, `:` between them.
#
# Run through the dev shell (`just rig …`): it needs just, cargo, node and npm.

set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
dir=${CCDASH_RIG_DIR:-$root/target/rig}
bin=$root/target/debug/ccdash
scenarios=$root/scripts/rig-scenarios
base_port=7850
max_slot=49
host=rig

die() {
	printf 'rig: %s\n' "$*" >&2
	exit 1
}

# --- the slot: what keeps the rigs of several checkouts apart ---

run_dir() {
	printf '%s/ccdash-rig-%s' "${XDG_RUNTIME_DIR:-/tmp}" "$1"
}

port_open() {
	(exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null
}

# Whether slot $1 is this checkout's to take: its own, or one nothing
# listens on (what a rig that was killed left behind does not count).
slot_free() {
	[ "$(cat "$(run_dir "$1")/owner" 2>/dev/null)" = "$dir" ] || ! port_open $((base_port + $1))
}

# Refuses a CCDASH_RIG_SLOT that is no slot or that another rig holds; $1
# is the slot this checkout's own running rig is on, if one runs.
asked_slot() {
	[ -n "${CCDASH_RIG_SLOT:-}" ] || return 0
	[[ $CCDASH_RIG_SLOT =~ ^[0-9]+$ ]] && [ "$CCDASH_RIG_SLOT" -le "$max_slot" ] ||
		die "CCDASH_RIG_SLOT is a number from 0 to $max_slot, not '$CCDASH_RIG_SLOT'"
	[ "$CCDASH_RIG_SLOT" = "${1:-}" ] || slot_free "$CCDASH_RIG_SLOT" ||
		die "slot $CCDASH_RIG_SLOT is taken: something listens on port $((base_port + CCDASH_RIG_SLOT)), another checkout's rig most likely"
}

# Sets slot, port, run and url: the slot the checkout's rig has. With
# `take`, for a rig about to start: CCDASH_RIG_SLOT, else the slot it had
# last while that is free, else the lowest free one.
slot_of() {
	local take=${1:-} n
	slot=$(cat "$dir/slot" 2>/dev/null || true)
	if [ -n "$take" ] && ! alive hub; then
		if [ -n "${CCDASH_RIG_SLOT:-}" ]; then
			asked_slot
			slot=$CCDASH_RIG_SLOT
		elif [ -z "$slot" ] || ! slot_free "$slot"; then
			slot=
			for n in $(seq 0 "$max_slot"); do
				if slot_free "$n"; then
					slot=$n
					break
				fi
			done
			[ -n "$slot" ] || die "no free slot from 0 to $max_slot"
		fi
	fi
	[ -n "$slot" ] || die "no rig here yet: just rig up"
	port=$((base_port + slot))
	run=$(run_dir "$slot")
	url="http://127.0.0.1:$port"
}

# --- the two processes ---

pid_of() {
	[ -f "$dir/$1.pid" ] && cat "$dir/$1.pid"
}

# The program the rig's hub or collector ($1) runs, as the kernel names it.
exe_of() {
	local pid
	pid=$(pid_of "$1") && readlink "/proc/$pid/exe" 2>/dev/null
}

# Whether the rig's hub or collector ($1) runs: its pid is alive and is
# still a ccdash of this checkout.
alive() {
	local exe
	exe=$(exe_of "$1") || return 1
	# NOTE: a `cargo build` replaces the file; the kernel then calls the running one deleted
	[ "${exe% (deleted)}" = "$bin" ]
}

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

# Waits up to $1 seconds for the command after it to succeed.
within() {
	local n tenths=$(($1 * 10))
	shift
	for n in $(seq "$tenths"); do
		"$@" && return 0
		sleep 0.1
	done
	return 1
}

# The last lines of a log, for a start that failed.
tail_of() {
	printf -- '--- %s ---\n' "$1" >&2
	tail -n 15 "$1" >&2 || true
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
	EOF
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

# Sets `from` and `push` out of what `up` was given: the backup to copy
# or nothing, and whether Web Push is on.
up_args() {
	from=
	push=false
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
		*) die "up takes --from BACKUP.db and --push, not '$1'" ;;
		esac
	done
}

up() {
	local from push demo_push=()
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
	end_sessions
	write_collector

	rm -rf "$dir/token" "$dir/hub"
	export CCDASH_WEB_DIR=$root/web/build XDG_STATE_HOME=$dir/state CCDASH_RUNTIME_DIR=$run
	if [ -n "$from" ]; then
		write_hub "$from"
		printf 'rig' >"$dir/token"
		setsid "$bin" hub --config "$dir/hub/hub.toml" >"$dir/hub.log" 2>&1 &
		printf 'a copy of %s' "$from" >"$dir/data"
	else
		# NOTE: the demo fills $dir/hub itself, its token included
		ln -sf hub/token "$dir/token"
		setsid "$bin" demo --dir "$dir/hub" --listen "127.0.0.1:$port" --collector "$host" \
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

	setsid "$bin" collector --config "$dir/collector.toml" >"$dir/collector.log" 2>&1 &
	echo $! >"$dir/collector.pid"
	within 15 grep -q "collector $host connected" "$dir/hub.log" || {
		tail_of "$dir/collector.log"
		down
		die "the collector did not link to the hub"
	}
	status
}

down() {
	slot_of
	stop collector
	stop hub
	end_sessions
	rm -f "$dir/hub.pid" "$dir/collector.pid"
	if [ "$(cat "$run/owner" 2>/dev/null)" = "$dir" ]; then
		rm -rf "$run"
	fi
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
	[ $state = up ]
}

# The running rig's address and its token, a line each, for what signs in
# to it by itself (`just panel-live`). The token is the demo's or `rig`:
# well known, no secret.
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
	printf '%s' "$line"
}

emit() {
	local name=${1:-} file verb rest session cwd=/home/demo/code/acme/storefront pid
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
			[ -n "${2:-}" ] || session=$(</proc/sys/kernel/random/uuid)
			;;
		cwd) cwd=$rest ;;
		esac
		[ -n "$session" ] || die "'$name' goes on in a session: just rig emit start first, or name one"
		# NOTE: the collector ends a session whose process is gone; a sleep stands in for Claude Code
		if [ ! -f "$dir/procs/$session" ]; then
			setsid sleep infinity >/dev/null 2>&1 &
			echo $! >"$dir/procs/$session"
		fi
		pid=$(<"$dir/procs/$session")
		case $verb in
		new | cwd) ;;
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
	[ ! -f "$dir/slot" ] || down
	up "$@"
	;;
status) status ;;
where) where ;;
emit) emit "$@" ;;
shot) shot "$@" ;;
scenes) node "$root/web/scripts/viewports.mjs" --scenes ;;
*) die "up [--from BACKUP.db], down, restart, status, where, emit [SCENARIO [SESSION]], shot [ROUTE…] [--do STEP]… [--scene FILE[/SCENE]]… or scenes" ;;
esac
