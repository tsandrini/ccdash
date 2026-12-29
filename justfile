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

# The databases' schemas (`crates/data/schema.sql`, `crates/collector/migrations/*.sql`) as the migrations make them, and the digests of new migrations: after a new file in a `migrations/` directory
schema:
  CCDASH_UPDATE_SCHEMA=1 cargo test -p ccdash-data --features testing -- schema::tests::a_migration schema::tests::schema_sql
  CCDASH_UPDATE_SCHEMA=1 cargo test -p ccdash-collector tests::a_migration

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

# The live stack of this checkout, detached dev servers of its panel with hot reload, `demo` on its rig, `real` on a hub in use (CCDASH_HUB, CCDASH_KEY) and `copy` on a rig of its own with a copy of a hub's database (CCDASH_COPY): up [demo] [real] [copy] [-- VITE ARGS], down [demo] [real] [copy], restart [demo] [real] [copy], status, where, open [--print]
[no-exit-message]
[positional-arguments]
live *args: _node-modules
  @scripts/live.sh "$@"

# The dev rig of this checkout, a hub, a collector and the built panel: up [--from BACKUP.db], down (with the `demo` dev server on it), restart (keeps the settings set on it), status, where, prefs (the looks and the editor of the hub CCDASH_HUB, key CCDASH_KEY), emit [SCENARIO], shot [ROUTE…] [--full] [--as PRESET|CODES] [--do STEP]… [--scene FILE[/SCENE]]…, scenes
[no-exit-message]
[positional-arguments]
rig *args: _node-modules
  @scripts/rig.sh "$@"
