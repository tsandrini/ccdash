#!/usr/bin/env bash
# The live stack of this checkout: up to two detached dev servers of its
# web/, hot reload as Vite does it, nothing deployed (docs/development.md
# §2 "On real data", §5).
#
#   demo   http://localhost:<5180 + slot>   on this checkout's rig: made-up data, writable
#   real   http://localhost:<5230 + slot>   on a hub in use: CCDASH_HUB, signed with CCDASH_KEY
#
#   live.sh up [demo] [real] [-- VITE ARGS]   start the named ones (demo when none is); back once each answers
#   live.sh down [demo] [real]                stop them; none named: both, and the rig
#   live.sh restart [demo] [real] [-- VITE ARGS]   none named: the ones that run; the arguments of before unless given
#   live.sh status                            per server its address, pid, log and what it is on
#   live.sh where                             a line per running server: <name><TAB><address>
#   live.sh open [--print]                    the running servers as tabs of one new browser window
#
# Environment:
#   CCDASH_HUB, CCDASH_KEY   for `real`: the hub's address and a key of it. The key reaches
#                            the server in its environment only: never an argument, a file or a log.
#   BROWSER                  for `open`: a command, in the place of the desktop's default browser.
#   CCDASH_RIG_SLOT, CCDASH_RIG_DIR   as for the rig (scripts/rig.sh), which shares the slot and the directory.
#
# Run through the dev shell (`just live …`): it needs node, and for `demo` what the rig needs.

set -euo pipefail

me=live
# shellcheck source-path=SCRIPTDIR source=slot.sh
. "$(dirname "${BASH_SOURCE[0]}")/slot.sh"

usage="up [demo] [real] [-- VITE ARGS], down [demo] [real], restart [demo] [real], status, where or open [--print]"

# Sets `names` and `vite` out of `[demo] [real] [-- VITE ARGS]`; `vite_given`
# says whether there was a `--`.
split_args() {
	names=()
	vite=()
	vite_given=
	while [ $# -gt 0 ]; do
		case $1 in
		demo | real)
			[[ " ${names[*]} " == *" $1 "* ]] || names+=("$1")
			shift
			;;
		--)
			shift
			vite=("$@")
			vite_given=1
			return
			;;
		*) die "a server is demo or real, not '$1' ($usage)" ;;
		esac
	done
}

# The address the dev server $1 said it listens on, once it has.
address_in_log() {
	sed -n 's|^.*Local: *\(http://[^ ]*[^/ ]\)/* *$|\1|p' "$dir/live-$1.log" 2>/dev/null | head -n 1
}

# What the dev server $1 is on, as it said itself at its start: the hub
# and whom its key signs in as, or that the hub refused it.
on_of() {
	local said
	said=$(grep -m 1 -o 'ccdash: .*' "$dir/live-$1.log" 2>/dev/null || true)
	said=${said#ccdash: }
	[ -n "$said" ] || said="$(cat "$dir/live-$1.hub" 2>/dev/null), which has not said yet what the key is"
	[ "$1" != demo ] || said="this checkout's rig: $said"
	printf '%s' "$said"
}

# The line of a running server: its name, its address, what it is on.
line_of() {
	printf '%-5s %s  %s\n' "$1" "$(cat "$dir/live-$1.url")" "$(on_of "$1")"
}

# Whether `$1` answers a page within $2 seconds.
answers() {
	node -e 'fetch(process.argv[1], { signal: AbortSignal.timeout(process.argv[2] * 1000) }).then((r) => process.exit(r.ok ? 0 : 1), () => process.exit(1))' "$1" "$2"
}

# Starts the dev server $1 with the Vite arguments after it, detached, and
# is back once it answers on its address. One that does not within 30 s
# is stopped, the end of its log shown: 1.
start() {
	local name=$1 hub key address='' deadline=$((SECONDS + 30))
	shift
	local log=$dir/live-$name.log
	if [ "$name" = demo ]; then
		hub=$url
		key=$(cat "$dir/token")
		# NOTE: the rig's token is well known (`demo`, `rig`), no secret: kept to tell a rig started on other data
		printf '%s' "$key" >"$dir/live-demo.token"
	else
		hub=$CCDASH_HUB
		key=$CCDASH_KEY
	fi
	printf '%s' "$hub" >"$dir/live-$name.hub"
	: >"$dir/live-$name.args"
	[ $# -eq 0 ] || printf '%s\n' "$@" >"$dir/live-$name.args"
	rm -f "$dir/live-$name.url"
	(
		cd "$root/web"
		unset FORCE_COLOR
		# NOTE: the key goes on in the environment only: never echoed, never an argument; and no stdin of the shell that starts it, which the server outlives
		CCDASH_LIVE=$name CCDASH_RIG_DIR=$dir CCDASH_HUB=$hub CCDASH_KEY=$key NO_COLOR=1 \
			exec setsid node node_modules/vite/bin/vite.js dev "$@" </dev/null >"$log" 2>&1
	) &
	echo $! >"$dir/live-$name.pid"

	while [ $SECONDS -lt $deadline ] && serving "$name"; do
		address=$(address_in_log "$name")
		[ -z "$address" ] || break
		sleep 0.1
	done
	if [ -z "$address" ] || ! answers "$address" $((deadline - SECONDS + 1)); then
		tail_of "$log"
		live_stop "$name" || true
		printf 'live: the dev server %s did not come up%s\n' "$name" "${address:+ on $address}" >&2
		return 1
	fi
	printf '%s' "$address" >"$dir/live-$name.url"
	# NOTE: the server asks the hub what the key is after it listens; a hub far away takes a moment
	within 10 grep -q 'ccdash: ' "$log" || true
}

# Refuses `real` among the names given without the hub and the key it is
# started with. NOTE: before anything is started or stopped.
real_named() {
	local missing=''
	[[ " $* " == *" real "* ]] || return 0
	[ -n "${CCDASH_HUB:-}" ] || missing="CCDASH_HUB (the hub's address: https://ccdash.example.org)"
	[ -n "${CCDASH_KEY:-}" ] || missing="${missing:+$missing and }CCDASH_KEY (a key of that hub: Settings › Devices › New key)"
	[ -z "$missing" ] ||
		die "real is the dev server on a hub in use and takes that hub and a key of it from the environment; missing: $missing"
}

up() {
	local names vite vite_given name failed=0
	split_args "$@"
	[ ${#names[@]} -gt 0 ] || names=(demo)
	serving real || real_named "${names[@]}"

	mkdir -p "$dir"
	for name in "${names[@]}"; do
		if serving "$name"; then
			echo "live: $name runs already (pid $(pid_of "live-$name")): left as it is" >&2
			line_of "$name"
			continue
		fi
		if [ "$name" = demo ] && ! { alive hub && alive collector; }; then
			"$root/scripts/rig.sh" up >&2 || die "the rig did not come up, so demo has nothing to be on"
		fi
		slot_of take
		printf '%s' "$slot" >"$dir/slot"
		if start "$name" "${vite[@]}"; then
			line_of "$name"
		else
			failed=1
		fi
	done
	return $failed
}

down() {
	local names vite vite_given name all=
	split_args "$@"
	[ ${#names[@]} -gt 0 ] || {
		names=(demo real)
		all=1
	}
	for name in "${names[@]}"; do
		if live_stop "$name"; then
			echo "live: $name stopped"
		else
			echo "live: $name was not running"
		fi
	done
	[ -z "$all" ] || [ ! -f "$dir/slot" ] || "$root/scripts/rig.sh" down
}

restart() {
	local names vite vite_given name again=() args
	split_args "$@"
	if [ ${#names[@]} -eq 0 ]; then
		for name in demo real; do
			! serving "$name" || names+=("$name")
		done
	fi
	[ ${#names[@]} -gt 0 ] || names=(demo)
	real_named "${names[@]}"
	for name in "${names[@]}"; do
		# NOTE: a server goes on with the Vite arguments it had, unless others are given
		if [ -z "$vite_given" ] && [ -s "$dir/live-$name.args" ] && serving "$name"; then
			mapfile -t args <"$dir/live-$name.args"
			live_stop "$name" || true
			up "$name" -- "${args[@]}" || again+=("$name")
		else
			live_stop "$name" || true
			up "$name" -- "${vite[@]}" || again+=("$name")
		fi
	done
	[ ${#again[@]} -eq 0 ]
}

status() {
	local name any=
	for name in demo real; do
		if serving "$name"; then
			any=1
			printf '%-5s %s\n' "$name" "$(cat "$dir/live-$name.url")"
			printf '      %s\n' "pid $(pid_of "live-$name"), log $dir/live-$name.log" "$(on_of "$name")"
		else
			printf '%-5s not running\n' "$name"
		fi
	done
	[ -n "$any" ] || echo "live: no dev server of this checkout runs: just live up [demo] [real]"
}

# A line per running server, for what reads it by itself: <name><TAB><address>.
where() {
	local name any=
	for name in demo real; do
		serving "$name" || continue
		any=1
		printf '%s\t%s\n' "$name" "$(cat "$dir/live-$name.url")"
	done
	[ -n "$any" ] || die "no dev server of this checkout runs: just live up [demo] [real]"
}

# --- open: the running servers in the user's browser ---

# Whether `$1`, a command's or a desktop entry's name, is a browser of the
# family $2 (firefox, chromium): the two take a new window's tabs differently.
family() {
	local name=${1##*/}
	name=${name,,}
	case $2 in
	firefox) [[ $name == *firefox* || $name == *librewolf* || $name == *floorp* || $name == *waterfox* || $name == *icecat* || $name == *zen* ]] ;;
	chromium) [[ $name == *chrom* || $name == *brave* || $name == *vivaldi* || $name == *edge* || $name == *opera* ]] ;;
	esac
}

# Sets `browser`, the command that starts the user's browser, and `entry`,
# the desktop entry it came from if any: BROWSER when that is a command,
# else the desktop's default one by its entry's `Exec`. Empty when neither
# names one.
browser_of() {
	local id='' base file line word
	local IFS=$' \t\n'
	browser=()
	entry=
	if [ -n "${BROWSER:-}" ] && command -v "$BROWSER" >/dev/null 2>&1; then
		browser=("$BROWSER")
		return
	fi
	id=$(xdg-settings get default-web-browser 2>/dev/null || true)
	[ -n "$id" ] || id=$(xdg-mime query default x-scheme-handler/http 2>/dev/null || true)
	[ -n "$id" ] || return 0
	IFS=: read -ra base <<<"${XDG_DATA_HOME:-$HOME/.local/share}:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
	for file in "${base[@]}"; do
		file=$file/applications/$id
		[ -f "$file" ] || continue
		line=$(sed -n 's/^Exec=//p' "$file" | head -n 1)
		# NOTE: without the entry's field codes (%u, %U; flatpak's @@u … @@)
		for word in $line; do
			case $word in %* | @@*) ;; *) browser+=("${word//\"/}") ;; esac
		done
		entry=$id
		return
	done
}

open() {
	local name addresses=() browser entry
	for name in demo real; do
		! serving "$name" || addresses+=("$(cat "$dir/live-$name.url")")
	done
	[ ${#addresses[@]} -gt 0 ] || die "no dev server of this checkout runs, so there is nothing to open: just live up [demo] [real]"
	case ${1:-} in
	--print)
		printf '%s\n' "${addresses[@]}"
		return
		;;
	'') ;;
	*) die "open takes --print, not '$1'" ;;
	esac
	if [ -z "${DISPLAY:-}" ] && [ -z "${WAYLAND_DISPLAY:-}" ]; then
		printf '%s\n' "${addresses[@]}"
		echo "live: no display here (DISPLAY, WAYLAND_DISPLAY), so no browser was started: the addresses are above" >&2
		return
	fi
	browser_of
	# NOTE: detached, so this is back at once whatever the browser does
	if [ ${#browser[@]} -gt 0 ] && { family "${browser[0]}" firefox || family "$entry" firefox; }; then
		# NOTE: Firefox opens several addresses as the tabs of one new window by itself; one alone would join the last window
		[ ${#addresses[@]} -gt 1 ] || browser+=(--new-window)
		setsid "${browser[@]}" "${addresses[@]}" </dev/null >/dev/null 2>&1 &
	elif [ ${#browser[@]} -gt 0 ] && { family "${browser[0]}" chromium || family "$entry" chromium; }; then
		setsid "${browser[@]}" --new-window "${addresses[@]}" </dev/null >/dev/null 2>&1 &
	else
		for name in "${addresses[@]}"; do
			setsid xdg-open "$name" </dev/null >/dev/null 2>&1 &
		done
	fi
	printf 'live: opened %s\n' "${addresses[*]}"
}

cmd=${1:-}
[ $# -eq 0 ] || shift
case $cmd in
up) up "$@" ;;
down) down "$@" ;;
restart) restart "$@" ;;
status) status ;;
where) where ;;
open) open "$@" ;;
*) die "$usage" ;;
esac
