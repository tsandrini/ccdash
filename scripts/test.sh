#!/usr/bin/env bash
# The Rust tests of every crate, the test binaries side by side: what
# `cargo test --no-fail-fast FILTER -- ARGS` runs one after another
# (docs/development.md §3).
#
#   test.sh [FILTER…] [-- ARGS…]
#
# Builds once, with cargo's own messages. Every test binary then gets the
# filters and the arguments as cargo hands them on, in its package's
# directory; its output is printed whole when it ends, and the tests that
# failed are listed at the end, all of them. Exits with cargo's code when
# the build fails, with 101 when a test does, with 0 when no test ran.
#
# Without a filter or arguments the tests also write down the SQL they run,
# and a statement no test ran fails at the end (docs/database.md).
#
# Not as under cargo: a binary's stdout and stderr are one stream, its
# stdin is empty, and of cargo's environment it gets CARGO_MANIFEST_DIR
# alone. Doc tests are not run (no crate has any: `doctest = false`).
#
# Run through the dev shell (`just test …`): it needs cargo and node.

set -uo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)

filters=()
while [ $# -gt 0 ] && [ "$1" != "--" ]; do
	if [[ $1 == -* ]]; then
		printf "test: '%s' is no filter: the test binaries' arguments go after \`--\` (just test hub::core -- --nocapture)\n" "$1" >&2
		exit 2
	fi
	filters+=("$1")
	shift
done
[ $# -eq 0 ] || shift
args=("$@")
all=
[ ${#filters[@]} -gt 0 ] || [ ${#args[@]} -gt 0 ] || all=1

# NOTE: captured output is no terminal, so libtest is told what it would have seen
if [ -t 1 ] && [[ " ${args[*]} " != *" --color"* ]]; then
	args=(--color=always "${args[@]}")
fi

tmp=$(mktemp -d)
pids=()
whats=()
# NOTE: stderr for the EXIT trap, which a signal runs inside the loop's `2>/dev/null`
exec 3>&2

# No test binary outlives this script, however it ends; what one that
# still ran had printed is shown, so a test that hangs can be found.
# shellcheck disable=SC2329  # the EXIT trap's
leave() {
	local n
	[ ${#pids[@]} -eq 0 ] || kill "${pids[@]}" 2>/dev/null
	wait
	for n in "${!pids[@]}"; do
		printf '     Stopped %s\n' "${whats[$n]}" >&3
		cat "$tmp/$n.out"
	done
	rm -rf "$tmp"
}
trap leave EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

cd "$root" || exit 1

# NOTE: all tests: they write down the SQL they run, and once they have passed each crate's
# `every_statement_is_run_by_a_test` looks for what none of them ran
if [ -n "$all" ]; then
	export CCDASH_SQL_LOG=$tmp/sql
	mkdir "$CCDASH_SQL_LOG"
fi

# NOTE: the diagnostics go to the terminal as ever; stdout is the list of what was built
cargo test --no-run --message-format=json-render-diagnostics >"$tmp/build.json" || exit $?

# A line per test binary, in cargo's order: the crate as `just test-crate`
# names it, the package's directory, the binary, and cargo's words for it.
node -e '
	const path = require("node:path");
	const [file, root] = process.argv.slice(1);
	const built = [];
	for (const line of require("node:fs").readFileSync(file, "utf8").split("\n")) {
		if (!line.startsWith("{")) continue;
		const m = JSON.parse(line);
		if (m.reason !== "compiler-artifact" || !m.profile.test || !m.executable) continue;
		const dir = path.dirname(m.manifest_path);
		const unit = ["lib", "bin"].includes(m.target.kind[0]) ? "unittests " : "";
		const what = unit + path.relative(dir, m.target.src_path) + " (" + path.relative(root, m.executable) + ")";
		const crate = m.target.name === "ccdash" ? "bin" : m.target.name.replace(/^ccdash_/, "");
		built.push([m.target.name, crate, dir, m.executable, what]);
	}
	built.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0));
	for (const b of built) console.log(b.slice(1).join("\t"));
' "$tmp/build.json" "$root" >"$tmp/binaries" || exit 1

crates=()
while IFS=$'\t' read -r crate dir exe what; do
	n=${#crates[@]}
	# NOTE: `env`, because a script's background job ignores SIGINT and SIGQUIT, and so would
	# every process a test starts; under cargo they do not
	CARGO_MANIFEST_DIR=$dir env --chdir="$dir" --default-signal=INT,QUIT \
		"$exe" "${filters[@]}" "${args[@]}" >"$tmp/$n.out" 2>&1 </dev/null 3>&- &
	pids+=($!)
	crates+=("$crate")
	whats+=("$what")
done <"$tmp/binaries"
[ ${#pids[@]} -gt 0 ] || {
	echo "test: cargo built no test binary" >&2
	exit 1
}

# The tests libtest lists as failed at the end of the output $1.
failed_of() {
	awk '
		$0 == "failures:" { n = 0; listing = 1; next }
		listing && /^    [^ ]/ { names[n++] = substr($0, 5); next }
		listing && $0 != "" { listing = 0 }
		END { for (i = 0; i < n; i++) print names[i] }
	' "$1"
}

failures=()
while [ ${#pids[@]} -gt 0 ]; do
	ended=
	# NOTE: bash's own line about a binary a signal ended names the whole command
	{ wait -n -p ended "${pids[@]}"; } 2>/dev/null
	code=$?
	for n in "${!pids[@]}"; do
		[ "${pids[$n]}" != "$ended" ] || break
	done
	if [ "${pids[$n]}" != "$ended" ]; then
		echo "test: lost track of the test binaries (wait: $code)" >&2
		exit 1
	fi
	unset "pids[$n]"
	printf '     Running %s\n' "${whats[$n]}" >&2
	cat "$tmp/$n.out"
	[ $code -ne 0 ] || continue
	names=$(failed_of "$tmp/$n.out")
	if [ -z "$names" ] && [ $code -gt 128 ]; then
		names="(a test ended its test binary: SIG$(kill -l $((code - 128))))"
	elif [ -z "$names" ]; then
		names="(its test binary ended with $code and named no test)"
	fi
	while IFS= read -r name; do
		failures+=("$(printf '%-9s %s' "${crates[$n]}" "$name")")
	done <<<"$names"
done

if [ -n "$all" ] && [ ${#failures[@]} -eq 0 ]; then
	while IFS=$'\t' read -r crate dir exe _; do
		CARGO_MANIFEST_DIR=$dir env --chdir="$dir" "$exe" every_statement_is_run_by_a_test --ignored \
			>"$tmp/ran.out" 2>&1 </dev/null && continue
		cat "$tmp/ran.out"
		failures+=("$(printf '%-9s %s' "$crate" "tests::every_statement_is_run_by_a_test (just test, without a filter)")")
	done <"$tmp/binaries"
fi

[ ${#failures[@]} -gt 0 ] || exit 0
{
	printf '\nerror: %s failed, crate and test (one again: just test-crate CRATE TEST):\n' "${#failures[@]}"
	printf '    %s\n' "${failures[@]}" | sort
} >&2
exit 101
