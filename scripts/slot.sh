# shellcheck shell=bash
# What scripts/rig.sh and scripts/live.sh share, sourced by both: where a
# checkout keeps the files of its rig and its dev servers, the slot that
# keeps the stacks of several checkouts apart, and how its detached
# processes are told and stopped (docs/development.md §5).
#
# A slot is three ports: the rig's hub on 7850 + slot, the `demo` dev
# server on 5180 + slot and the `real` one on 5230 + slot.
#
# The script that sources this sets `me`, its name in what it prints.

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
dir=${CCDASH_RIG_DIR:-$root/target/rig}
bin=$root/target/debug/ccdash
base_port=7850
max_slot=49
# NOTE: the dev servers' ports are decided in web/vite.config.ts; here only to tell a slot that is taken
live_ports=(5180 5230)

die() {
	printf '%s: %s\n' "${me:-rig}" "$*" >&2
	exit 1
}

# --- the slot ---

run_dir() {
	printf '%s/ccdash-rig-%s' "${XDG_RUNTIME_DIR:-/tmp}" "$1"
}

# Whether something on this machine listens on port $1, on either loopback
# address (Vite binds `localhost`, which may be `::1` alone).
port_open() {
	(exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null || (exec 3<>"/dev/tcp/::1/$1") 2>/dev/null
}

# Whether slot $1 is there to take: nothing listens on any of its three
# ports (what a stack that was killed left behind does not count).
slot_free() {
	local base
	for base in "$base_port" "${live_ports[@]}"; do
		! port_open $((base + $1)) || return 1
	done
}

# Refuses a CCDASH_RIG_SLOT that is no slot, that another checkout holds,
# or that is not the one this checkout's dev servers run on; $1 is the
# slot this checkout's own running rig is on, if one runs.
asked_slot() {
	[ -n "${CCDASH_RIG_SLOT:-}" ] || return 0
	[[ $CCDASH_RIG_SLOT =~ ^[0-9]+$ ]] && [ "$CCDASH_RIG_SLOT" -le "$max_slot" ] ||
		die "CCDASH_RIG_SLOT is a number from 0 to $max_slot, not '$CCDASH_RIG_SLOT'"
	[ "$CCDASH_RIG_SLOT" != "${1:-}" ] || return 0
	if serving demo || serving real; then
		die "slot $CCDASH_RIG_SLOT is asked for, but this checkout's dev server runs on slot $(cat "$dir/slot"): just live down first"
	fi
	slot_free "$CCDASH_RIG_SLOT" ||
		die "slot $CCDASH_RIG_SLOT is taken: something listens on one of its ports ($((base_port + CCDASH_RIG_SLOT)), $((live_ports[0] + CCDASH_RIG_SLOT)), $((live_ports[1] + CCDASH_RIG_SLOT))), another checkout's rig or dev server most likely"
}

# Sets slot, port, run and url: the slot the checkout has. With `take`,
# for a rig or a dev server about to start: the one it runs on while
# anything of it runs, else CCDASH_RIG_SLOT, else the slot it had last
# while that is free, else the lowest free one.
slot_of() {
	local take=${1:-} n
	slot=$(cat "$dir/slot" 2>/dev/null || true)
	if [ -n "$take" ] && ! alive hub; then
		if [ -n "$slot" ] && { serving demo || serving real; }; then
			asked_slot "$slot"
		elif [ -n "${CCDASH_RIG_SLOT:-}" ]; then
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
	# shellcheck disable=SC2034
	run=$(run_dir "$slot")
	# shellcheck disable=SC2034
	url="http://127.0.0.1:$port"
}

# --- the detached processes ---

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

# Whether the dev server $1 (demo, real) of this checkout runs: its pid is
# alive and is still the Vite that `just live` started in this web/ under
# that name. NOTE: the environment is matched, never printed: the key is in it.
serving() {
	local pid
	pid=$(pid_of "live-$1") || return 1
	[ "$(readlink "/proc/$pid/cwd" 2>/dev/null)" = "$root/web" ] &&
		tr '\0' '\n' 2>/dev/null <"/proc/$pid/environ" | grep -x "CCDASH_LIVE=$1" >/dev/null
}

# Stops the dev server $1 and what it started; 1 when none ran. A pid file
# that names another program goes, the program stays.
live_stop() {
	local pid n
	serving "$1" || {
		rm -f "$dir/live-$1.pid" "$dir/live-$1.url"
		return 1
	}
	pid=$(pid_of "live-$1")
	# NOTE: the group: setsid made the server its leader
	kill -- "-$pid" 2>/dev/null || kill "$pid" 2>/dev/null || true
	for n in $(seq 50); do
		kill -0 "$pid" 2>/dev/null || break
		sleep 0.1
	done
	! kill -0 "$pid" 2>/dev/null || kill -KILL -- "-$pid" 2>/dev/null || true
	rm -f "$dir/live-$1.pid" "$dir/live-$1.url"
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
