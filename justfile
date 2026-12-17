# The checks of ccdash, one command per tier: docs/development.md §3.
# Run through the dev shell (`direnv exec . just <recipe>`); every recipe
# starts in the checkout's root, whatever directory `just` is called from.

_default:
  @just --list --unsorted

# Rust lint: clippy with warnings as errors, then the formatting
check:
  cargo clippy --all-targets -- -D warnings
  cargo fmt --check

# The dev binary, target/debug/ccdash, on the libraries as the tests build them (with their `testing` helpers), so nothing is compiled a second time: what the rig runs; never a plain `cargo build`
build *args:
  cargo build --features testing {{ args }}

# Rust tests whose path contains FILTER (all of them without one), in every crate, the crates' test binaries side by side: each one's output whole when it ends, every failed test listed at the end; more after `--` goes to the test binaries
[positional-arguments]
test *args:
  @scripts/test.sh "$@"

# The tests of one crate alone (core, collector, data, hub; bin: the binary's link tests) whose path contains FILTER: shorter after a change in core or data, which builds the one test binary
test-crate crate *filter:
  cargo test -p {{ if crate == "bin" { "ccdash" } else { "ccdash-" + crate } }} {{ if crate =~ '^(core|data)$' { "--features testing" } else { "" } }} {{ filter }}

# The panel: svelte-check, prettier, eslint and the node tests, side by side; prettier and eslint skip the files they passed before
web: _node-modules
  #!/usr/bin/env bash
  set -uo pipefail
  cd web
  PATH=$PWD/node_modules/.bin:$PATH
  # NOTE: caches by content (a checkout changes every file's time), under node_modules/.cache
  declare -A tools=(
    [svelte-check]="svelte-kit sync && svelte-check --tsconfig ./tsconfig.json"
    [prettier]="prettier --check --cache --cache-strategy content ."
    [eslint]="eslint --cache --cache-strategy content --cache-location node_modules/.cache/eslint/ ."
    [tests]="node --test 'tests/*.test.ts' 'src/lib/**/*.test.ts'"
  )
  out=$(mktemp -d)
  trap 'rm -rf "$out"' EXIT
  declare -A pids
  for tool in "${!tools[@]}"; do
    bash -c "${tools[$tool]}" >"$out/$tool" 2>&1 &
    pids[$tool]=$!
  done
  failed=0
  for tool in svelte-check prettier eslint tests; do
    if wait "${pids[$tool]}"; then
      echo "ok    $tool"
    else
      failed=1
      echo "FAIL  $tool"
      cat "$out/$tool"
    fi
  done
  exit $failed

# Write the API's TypeScript types, the settings' definitions and the permissions' catalogue anew from the Rust models: the one build with the `ts` feature, so the only local check of types.ts
types:
  CCDASH_UPDATE_TYPES=1 cargo test -p ccdash-hub --features ts api::tests

# All of `nix flake check`: the tests in the sandbox, clippy, the panel's lint, the pre-commit hooks, the VM test
verify: _all-files-known
  nix flake check --print-build-logs

# A new checkout's first build, test binaries, clippy pass and `npm ci`: start it in the background
warm:
  #!/usr/bin/env bash
  set -euo pipefail
  just _node-modules &
  npm=$!
  just build
  cargo test --no-run
  cargo clippy --all-targets -- -D warnings
  wait "$npm"

# NOTE: `npm ci` again once the lock file is newer than what is installed
_node-modules:
  @[ web/node_modules/.package-lock.json -nt web/package-lock.json ] || (cd web && npm ci --no-audit --no-fund)

# NOTE: a flake sees only the files git knows, so a check without them passes for nothing
_all-files-known:
  #!/usr/bin/env bash
  new=$(git ls-files --others --exclude-standard)
  if [ -n "$new" ]; then
    printf 'git does not know these files, so `nix flake check` would not see them (git add -N):\n%s\n' "$new" >&2
    exit 1
  fi

# The panel's dev server against a hub, signed in on this machine with a key that stays in the server's process: [HUB [KEY]], else CCDASH_HUB and CCDASH_KEY, else this checkout's rig with its token; more after `--` goes to Vite
[positional-arguments]
panel-live *args: _node-modules
  #!/usr/bin/env bash
  set -euo pipefail
  # NOTE: the key goes on in the environment only: never echoed, never an argument of what is started here
  named=()
  while [ $# -gt 0 ] && [ "$1" != "--" ]; do
    named+=("$1")
    shift
  done
  [ $# -eq 0 ] || shift
  if [ ${#named[@]} -gt 2 ]; then
    echo "panel-live: [HUB [KEY]] [-- VITE ARGUMENTS]" >&2
    exit 2
  fi
  [ ${#named[@]} -lt 1 ] || export CCDASH_HUB=${named[0]}
  [ ${#named[@]} -lt 2 ] || export CCDASH_KEY=${named[1]}
  if [ -z "${CCDASH_HUB:-}" ]; then
    # NOTE: no hub named: this checkout's rig, signed in with its own (well-known) token unless a key is given
    rig=$(scripts/rig.sh where) || {
      echo "panel-live: no hub named, so this checkout's rig is meant, and that is not up: \`just rig up\` first, or name a hub" >&2
      exit 1
    }
    export CCDASH_HUB=${rig%%$'\n'*}
    [ -n "${CCDASH_KEY:-}" ] || export CCDASH_KEY=${rig##*$'\n'}
    echo "panel-live: this checkout's rig"
  fi
  if [ -n "${CCDASH_KEY:-}" ]; then
    echo "panel-live: $CCDASH_HUB, this machine's requests signed with the key"
  else
    echo "panel-live: $CCDASH_HUB, no key: sign in with a token of this browser's own"
  fi
  cd web
  exec npm run dev -- "$@"

# The dev rig of this checkout, a hub, a collector and the built panel: up [--from BACKUP.db], down, restart, status, where, emit [SCENARIO], shot [ROUTE…] [--full] [--as PRESET|CODES] [--do STEP]… [--scene FILE[/SCENE]]…, scenes
[positional-arguments]
rig *args: _node-modules
  @scripts/rig.sh "$@"
