# The checks of ccdash, one command per tier: docs/development.md §3.
# Run through the dev shell (`direnv exec . just <recipe>`); every recipe
# starts in the checkout's root, whatever directory `just` is called from.

_default:
  @just --list --unsorted

# Rust lint: clippy with warnings as errors, then the formatting
check:
  cargo clippy --all-targets -- -D warnings
  cargo fmt --check

# Rust tests whose path contains FILTER (all of them without one); more after `--` goes to the test binary
test *filter:
  cargo test {{ filter }}

# The panel: svelte-check, prettier, eslint and the node tests
web: _node-modules
  cd web && npm run check && npm run lint && npm test

# Write the API's TypeScript types and the settings' definitions anew from the Rust models
types:
  CCDASH_UPDATE_TYPES=1 cargo test api

# All of `nix flake check`: the tests in the sandbox, clippy, the panel's lint, the pre-commit hooks, the VM test
verify: _all-files-known
  nix flake check --print-build-logs

# A new checkout's first build, test binary, clippy pass and `npm ci`: start it in the background
warm:
  #!/usr/bin/env bash
  set -euo pipefail
  just _node-modules &
  npm=$!
  cargo build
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
