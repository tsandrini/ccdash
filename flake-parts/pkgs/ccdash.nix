# --- flake-parts/pkgs/ccdash.nix
# The hub, collector and hooks, built with crane in two layers: the
# dependencies (`passthru.cargoArtifacts`, rebuilt only when `Cargo.lock` or
# a `Cargo.toml`, the root's or a crate's, change) and the workspace's own
# crates (`crates/*` and the binary at the root) on top of them. The panel
# is no part of it: the hub serves `http.web_dir` (the NixOS module points
# it at `ccdash-web`), so a change to the panel leaves this package as it
# is. The tests and clippy are `passthru.tests` (flake checks), not this
# build.
{
  lib,
  flake-root,
  craneLib,
  stdenv,
  git,
  tmux,
}:
let
  cargoToml = lib.importTOML (flake-root + "/Cargo.toml");

  common = {
    pname = cargoToml.package.name;
    # NOTE: one version for every crate of the workspace
    inherit (cargoToml.workspace.package) version;

    src = lib.fileset.toSource {
      root = flake-root;
      fileset = lib.fileset.unions [
        (flake-root + "/Cargo.toml")
        (flake-root + "/Cargo.lock")
        (flake-root + "/src")
        (flake-root + "/crates")
        # NOTE: the tests check the exported types (the test check alone, with `ts`), the
        # settings' definitions and the permissions' catalogue against these files
        (flake-root + "/web/src/lib/api/types.ts")
        (flake-root + "/web/src/lib/api/settings.json")
        (flake-root + "/web/src/lib/api/permissions.json")
        (flake-root + "/claude-plugin")
      ];
    };

    strictDeps = true;
  };

  # NOTE: a cross build cannot run tests, so it skips their dependencies too
  native = stdenv.buildPlatform.canExecute stdenv.hostPlatform;

  cargoArtifacts = craneLib.buildDepsOnly (common // { doCheck = native; });
in
craneLib.buildPackage (
  common
  // {
    inherit cargoArtifacts;

    # NOTE: `passthru.tests.test`; a deploy does not wait for the tests
    doCheck = false;

    postInstall = ''
      mkdir -p $out/share/ccdash
      cp -r claude-plugin $out/share/ccdash/claude-plugin
      substituteInPlace $out/share/ccdash/claude-plugin/.mcp.json \
        --replace-fail '"command": "ccdash"' "\"command\": \"$out/bin/ccdash\""
    '';

    passthru = {
      inherit cargoArtifacts;

      tests = lib.optionalAttrs native {
        test = craneLib.cargoTest (
          common
          // {
            inherit cargoArtifacts;
            # NOTE: with the models' TypeScript types, which no other build makes but
            # `just types`: a stale `types.ts` fails here
            cargoTestExtraArgs = "--features ts";
            # NOTE: as `just test` does it: a SQL statement that no test ran fails (docs/database.md)
            preCheck = ''
              CCDASH_SQL_LOG=$(mktemp -d)
              export CCDASH_SQL_LOG
            '';
            postCheck = ''
              cargoWithProfile test --locked --features ts every_statement_is_run_by_a_test -- --ignored
            '';
            # NOTE: the workspace sync's tests drive real repositories, the terminal's a real tmux
            nativeCheckInputs = [
              git
              tmux
            ];
          }
        );

        clippy = craneLib.cargoClippy (
          common
          // {
            inherit cargoArtifacts;
            cargoClippyExtraArgs = "--all-targets -- -D warnings";
          }
        );
      };
    };

    meta = {
      inherit (cargoToml.package) description;
      homepage = "https://github.com/tsandrini/ccdash";
      license = lib.licenses.eupl12;
      platforms = lib.platforms.linux;
      mainProgram = "ccdash";
    };
  }
)
