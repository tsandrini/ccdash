{
  config,
  inputs,
  lib,
  ...
}:
let
  inherit (config) flake-root;
in
{
  perSystem =
    {
      pkgs,
      config,
      system,
      ...
    }:
    let
      # NOTE: crane takes its toolchain and cross setup from the package set
      ccdashFor =
        pkgs':
        pkgs'.callPackage ./ccdash.nix {
          inherit flake-root;
          craneLib = inputs.crane.mkLib pkgs';
        };
    in
    {
      packages = {
        default = config.packages.ccdash;

        ccdash = ccdashFor pkgs;
        ccdash-web = pkgs.callPackage ./ccdash-web.nix { inherit flake-root; };
      }
      // lib.optionalAttrs (system == "x86_64-linux") {
        # The hub for the Pi, cross-compiled here at native speed: building it
        # on the Pi or under QEMU takes a quarter of an hour, this takes a
        # minute. The panel is static files, so the x86_64 build serves it.
        ccdash-aarch64-linux = ccdashFor pkgs.pkgsCross.aarch64-multiplatform;
      };

      checks = {
        # NOTE: svelte-check, eslint and prettier over web/ without a local node_modules
        ccdash-web-lint = config.packages.ccdash-web.lint;
      }
      # NOTE: `cargo test` and clippy, kept out of the package so a deploy does not run them
      // lib.mapAttrs' (name: lib.nameValuePair "ccdash-${name}") config.packages.ccdash.tests;

      # `nix run .#demo`: the panel on a made-up workspace (`ccdash demo`)
      apps.demo = {
        type = "app";
        program = "${pkgs.writeShellScript "ccdash-demo" ''
          export CCDASH_WEB_DIR="''${CCDASH_WEB_DIR:-${config.packages.ccdash-web}}"
          exec ${lib.getExe config.packages.ccdash} demo "$@"
        ''}";
        meta.description = "A ccdash hub on a made-up workspace, to try the panel";
      };
    };
}
