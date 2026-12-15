# --- flake-parts/shells/dev.nix
{
  lib,
  stdenv,
  mkShell,
  nil,
  statix,
  deadnix,
  nix-output-monitor,
  nixfmt,
  commitizen,
  cz-cli,
  gh,
  markdownlint-cli,
  typos,
  just,
  cargo,
  rustc,
  clippy,
  rustfmt,
  rust-analyzer,
  mold-wrapped,
  nodejs,
  prefetch-npm-deps,
  tmux,
  pre-commit ? null,
}:
let
  # NOTE: mold links ELF only
  useMold = stdenv.hostPlatform.isLinux;
in
mkShell {
  packages =
    (lib.optional (pre-commit != null) pre-commit.settings.enabledPackages)
    ++ lib.optional useMold mold-wrapped # the dev builds' linker, see `env`
    ++ [
      # -- NIX UTILS --
      nil # Yet another language server for Nix
      statix # Lints and suggestions for the nix programming language
      deadnix # Find and remove unused code in .nix source files
      nix-output-monitor # Processes output of Nix commands to show helpful and pretty information
      nixfmt # An opinionated formatter for Nix

      # -- GIT RELATED UTILS --
      commitizen # Tool to create committing rules for projects, auto bump versions, and generate changelogs
      cz-cli # The commitizen command line utility
      gh # GitHub CLI tool

      # -- BASE LANG UTILS --
      markdownlint-cli # Command line interface for MarkdownLint
      typos # Source code spell checker
      just # the checks by tier: `just --list`

      # -- (YOUR) EXTRA PKGS --
      cargo
      rustc
      clippy
      rustfmt
      rust-analyzer
      nodejs # the panel: `npm ci` and `npm run dev` in web/
      prefetch-npm-deps # `npmDepsHash` after a lock file change
      tmux # the terminal's tests run a server of their own
    ];

  # NOTE: the shell's own target only, and not in `.cargo/config.toml`: the Nix
  # packages, the cross builds and Windows keep their linker
  env = lib.optionalAttrs useMold {
    "CARGO_TARGET_${stdenv.hostPlatform.rust.cargoEnvVarTarget}_RUSTFLAGS" =
      "-C link-arg=-fuse-ld=mold";
  };

  shellHook = ''
    ${lib.optionalString (pre-commit != null) pre-commit.settings.shellHook}

    # Welcome splash text
    echo ""; echo -e "\e[1;37;42mWelcome to the ccdash devshell!\e[0m"; echo ""
  '';
}
