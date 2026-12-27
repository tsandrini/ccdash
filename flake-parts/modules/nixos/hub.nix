# The ccdash hub: the one process that keeps every machine's Claude Code
# history and state (sessions, the prompt history: `sync.directory`), the
# workspace repositories (`workspace.enable`: one bare repository per unit,
# served over git smart HTTP at `/git/`), serves the web UI and API, and
# sends Web Push notifications (the VAPID key pair is generated into the
# state directory on first start). Collectors (the home-manager module)
# connect to its `/collect`, `/sync/` and `/git/` endpoints, each with its
# own token. Reports sessions publish (`report_publish`) are kept as plain
# files under `reports.directory` and served to the panel in a sandboxed
# frame. Tokens the module manages (the bootstrap one without `tokenFile`,
# the local collector's) are generated once by `ccdash-hub-tokens`.
{ localFlake }:
{
  config,
  options,
  lib,
  pkgs,
  ...
}:
let
  inherit (lib)
    getExe
    literalExpression
    mkDefault
    mkEnableOption
    mkIf
    mkMerge
    mkOption
    optionalAttrs
    optionalString
    showFiles
    types
    ;

  cfg = config.services.ccdash-hub;
  toml = pkgs.formats.toml { };
  settingsFile = toml.generate "ccdash-hub.toml" cfg.settings;
  # NOTE: `runCommandLocal`: a check of one small file is never worth a remote builder
  configFile =
    if cfg.checkConfig then
      pkgs.runCommandLocal "ccdash-hub.toml" { } ''
        ${exe} config check hub ${settingsFile}
        cp ${settingsFile} $out
      ''
    else
      settingsFile;
  exe = getExe cfg.package;
  stateDir = "/var/lib/ccdash-hub";
  # The files that list workspaces, by either option; not this one, which passes the one on.
  listsWorkspaces =
    let
      opts = options.services.ccdash-hub;
      own = map toString opts.workspaces.declarations;
      inSettings = lib.filter (def: def.value ? workspaces) opts.settings.definitionsWithLocations;
    in
    lib.subtractLists own (
      map toString (
        lib.optionals (cfg.workspaces != [ ]) opts.workspaces.files ++ map (def: def.file) inSettings
      )
    );
  webDir = "/etc/ccdash/web";
  proxyEndpoint = "127.0.0.1:${toString cfg.port}";
  attachmentBodyMb =
    1
    + lib.foldl' lib.max 0 (
      with cfg.attachments;
      [
        maxImageMb
        maxAudioMb
        maxVideoMb
        maxFileMb
      ]
    );
  # NOTE: the workspace sync and worktrees alone keep the same repositories
  repositories = cfg.workspace.enable || cfg.worktrees.sync;
  local = cfg.localCollector;
  uiTokenFile = if cfg.tokenFile != null then cfg.tokenFile else "${stateDir}/ui-token";
  # NOTE: the home-manager module's `hub.local` reads this path too
  localTokenDir = "/var/lib/ccdash-hub-local";
  localTokenFile = "${localTokenDir}/collector.token";
  generated =
    lib.optional (cfg.tokenFile == null) uiTokenFile ++ lib.optional local.enable localTokenFile;
in
{
  options.services.ccdash-hub = {
    enable = mkEnableOption "the ccdash hub";

    package = mkOption {
      type = types.package;
      default = localFlake.packages.${pkgs.stdenv.hostPlatform.system}.ccdash;
      defaultText = literalExpression "ccdash.packages.\${system}.ccdash";
      description = "The ccdash package.";
    };

    webPackage = mkOption {
      type = types.package;
      default = localFlake.packages.${pkgs.stdenv.hostPlatform.system}.ccdash-web;
      defaultText = literalExpression "ccdash.packages.\${system}.ccdash-web";
      description = ''
        The built panel the hub serves at `/`, linked at
        {file}`/etc/ccdash/web` (`http.web_dir`). The hub reads its files on
        every request, so a new panel is served without a restart.
      '';
    };

    port = mkOption {
      type = types.port;
      default = 7837;
      description = ''
        Loopback port of the HTTP API and web UI; put a TLS reverse proxy
        in front of it ({option}`nginx`).
      '';
    };

    tokenFile = mkOption {
      type = types.nullOr types.str;
      default = null;
      example = "/run/agenix/ccdash-ui-token";
      description = ''
        File holding the bootstrap bearer token of the web UI and API,
        readable by the `ccdash` user; `null` generates one once into
        {file}`/var/lib/ccdash-hub/ui-token`. Devices paired through a link
        (`ccdash url --hub`) get tokens of their own (Settings › Devices);
        the hub accepts this one alongside them, so changing it signs out
        only the devices still on it.
      '';
    };

    # NOTE: deprecated and not `mkRemovedOptionModule`, which fails the build: a hub that is
    # updated from before protocol 38 has to find its list once more to take it over
    workspaces = mkOption {
      type = types.listOf types.str;
      default = [ ];
      visible = false;
      description = ''
        Deprecated: workspaces are managed in the panel (System ›
        Workspaces) and kept in the hub's database. A hub that is updated
        takes the ones listed here over at its first start; a new hub does
        not read them.
      '';
    };

    localCollector = {
      enable = mkEnableOption ''
        a collector on this machine too (a single node: the hub and a
        workstation in one). Generates its token once into
        {file}`/var/lib/ccdash-hub-local/collector.token`, readable by
        {option}`user` and the hub, and lists it under {option}`host`; the
        home-manager module's `services.ccdash.hub.local` picks it up
      '';

      user = mkOption {
        type = types.str;
        example = "alice";
        description = "The user whose collector runs on this machine.";
      };

      host = mkOption {
        type = types.str;
        default = config.networking.hostName;
        defaultText = literalExpression "config.networking.hostName";
        description = "The host name that collector announces (the kernel's host name by default).";
      };
    };

    collectors = mkOption {
      type = types.attrsOf types.str;
      default = { };
      example = literalExpression ''
        {
          desk = "/run/agenix/ccdash-collector-desk";
          laptop = "/run/agenix/ccdash-collector-laptop";
        }
      '';
      description = ''
        Collector token files by host name: the name each collector
        announces, and the file holding the token it must send. Readable
        by the `ccdash` user.
      '';
    };

    settings = mkOption {
      inherit (toml) type;
      default = { };
      example = literalExpression ''
        {
          store.text_days = 365;
          reports.max_mb = 32;
        }
      '';
      description = ''
        Hub configuration beyond the options here, written to the TOML the
        daemon reads. Unset keys keep their built-in defaults.
      '';
    };

    checkConfig = mkOption {
      type = types.bool;
      default = pkgs.stdenv.buildPlatform.canExecute pkgs.stdenv.hostPlatform;
      defaultText = literalExpression "pkgs.stdenv.buildPlatform.canExecute pkgs.stdenv.hostPlatform";
      description = ''
        Whether to run `ccdash config check hub` on the generated
        configuration when the system is built. A key the hub does not know
        (a typo, a key in the wrong table, one of another version of ccdash)
        then fails the build; without the check it is a warning in the log
        of the running hub and on the panel's Machines page. The check runs
        {option}`package`, so the machine that builds has to be able to run
        it.
      '';
    };

    nginx = {
      enable = mkEnableOption ''
        an nginx virtual host proxying to the hub, WebSocket and
        server-sent events included. Listening addresses, TLS and access
        control are yours to add on
        {option}`services.nginx.virtualHosts.<domain>`
      '';

      domain = mkOption {
        type = types.str;
        example = "ccdash.example.org";
        description = "The virtual host's name, also the hub's public URL.";
      };
    };

    sync.directory = mkOption {
      type = types.str;
      default = "${stateDir}/claude";
      description = ''
        Where the hub keeps the collectors' Claude Code state (sessions,
        rewind checkpoints, plans, tasks, pasted content), as plain files.
        Not in the nightly database copies ({option}`backup`): put it in a
        file-level backup of its own.
      '';
    };

    reports = {
      directory = mkOption {
        type = types.str;
        default = "${stateDir}/reports";
        description = ''
          Where the hub keeps the HTML reports sessions publish, as plain
          files (`<workspace>/<slug>.html`), outside the database and its
          nightly copies ({option}`backup`): put it in a file-level backup
          of its own.
        '';
      };

      maxMb = mkOption {
        type = types.ints.positive;
        default = 32;
        description = ''
          The largest report taken, in MiB; also sizes nginx's body limit
          on `/reports/`.
        '';
      };
    };

    attachments = {
      enable = mkOption {
        type = types.bool;
        default = true;
        description = ''
          Whether the panel can attach files to prompts (photos, recordings,
          documents): the hub keeps them as plain files until a session's
          machine fetches them, within the bounds below. Off, the panel
          offers no attaching and its Files area is gone.
        '';
      };

      directory = mkOption {
        type = types.str;
        default = "${stateDir}/attachments";
        description = ''
          Where the hub keeps attached files, outside the database and its
          nightly copies.
        '';
      };

      maxImageMb = mkOption {
        type = types.ints.positive;
        default = 25;
        description = "The largest picture taken, in MiB.";
      };

      maxAudioMb = mkOption {
        type = types.ints.positive;
        default = 50;
        description = "The largest sound recording taken, in MiB.";
      };

      maxVideoMb = mkOption {
        type = types.ints.positive;
        default = 300;
        description = "The largest video taken, in MiB.";
      };

      maxFileMb = mkOption {
        type = types.ints.positive;
        default = 50;
        description = "The largest file of any other kind taken, in MiB.";
      };

      quotaMb = mkOption {
        type = types.ints.unsigned;
        default = 5120;
        description = ''
          All attachments together, in MiB: over it the oldest ones not
          marked Keep go first. 0 sets no quota.
        '';
      };

      retentionDays = mkOption {
        type = types.ints.unsigned;
        default = 30;
        description = ''
          The first value of the panel's setting "Files are dropped after"
          (`attachments.keep_days`): read once, when a hub that has the
          setting first starts, and without effect after that. 0 keeps
          files until the quota or the owner removes them.
        '';
      };
    };

    workspace = {
      enable = mkEnableOption ''
        the workspace sync: every collector's workspace root (its
        repositories and plain directories) kept in step through bare
        repositories under `sync.directory/workspace/`, pushed and fetched
        over git smart HTTP at `/git/` with the collector tokens. Adds git to
        the hub's closure, the nginx location with unlimited bodies, and a
        nightly `git gc` over the repositories (next to the database copy
        when {option}`backup.enable` is on)
      '';

      gcOnCalendar = mkOption {
        type = types.str;
        default = "*-*-* 03:30:00";
        description = "When to run `git gc` over the repositories (`systemd.time(7)`).";
      };
    };

    worktrees = {
      sync = mkEnableOption ''
        worktrees travelling between the machines: the worktrees of
        sessions (`<repository>/.claude/worktrees/<name>`) that the
        collectors with `services.ccdash.worktrees.sync` offer become
        units of their own, each with a bare repository here that borrows
        its repository's objects. With {option}`workspace.enable` they
        travel next to their repositories; without it they are all that
        travels, and the same git, nginx location and nightly `git gc`
        are set up for them
      '';
    };

    backup = {
      enable = mkEnableOption ''
        a nightly copy of the database through SQLite's backup API, checked
        with `PRAGMA integrity_check`, kept in {option}`directory` for a
        file-level backup tool (restic, say) to pick up
      '';

      directory = mkOption {
        type = types.str;
        default = "${stateDir}/backups";
        description = "Where the copies go.";
      };

      keep = mkOption {
        type = types.ints.positive;
        default = 7;
        description = "How many daily copies to keep.";
      };

      onCalendar = mkOption {
        type = types.str;
        default = "*-*-* 03:30:00";
        description = "When to copy (`systemd.time(7)`).";
      };
    };
  };

  config = mkIf cfg.enable (mkMerge [
    {
      services.ccdash-hub.settings = {
        http = {
          listen = mkDefault [ proxyEndpoint ];
          token_file = mkDefault uiTokenFile;
          public_url = mkIf cfg.nginx.enable (mkDefault "https://${cfg.nginx.domain}");
          web_dir = mkDefault webDir;
        };
        collect.tokens = cfg.collectors // optionalAttrs local.enable { ${local.host} = localTokenFile; };
        store.path = mkDefault "${stateDir}/ccdash.db";
        push.key_file = mkDefault "${stateDir}/vapid.p8";
        sync.dir = mkDefault cfg.sync.directory;
        workspace.enable = mkDefault cfg.workspace.enable;
        worktrees.sync = mkDefault cfg.worktrees.sync;
        reports.dir = mkDefault cfg.reports.directory;
        reports.max_mb = mkDefault cfg.reports.maxMb;
        attachments = {
          enable = mkDefault cfg.attachments.enable;
          dir = mkDefault cfg.attachments.directory;
          max_image_mb = mkDefault cfg.attachments.maxImageMb;
          max_audio_mb = mkDefault cfg.attachments.maxAudioMb;
          max_video_mb = mkDefault cfg.attachments.maxVideoMb;
          max_file_mb = mkDefault cfg.attachments.maxFileMb;
          quota_mb = mkDefault cfg.attachments.quotaMb;
          retention_days = mkDefault cfg.attachments.retentionDays;
        };
      }
      # NOTE: no key at all without the option: `listsWorkspaces` goes by it
      // optionalAttrs (cfg.workspaces != [ ]) { workspaces.dirs = mkDefault cfg.workspaces; };

      users.users.ccdash = {
        isSystemUser = true;
        group = "ccdash";
        description = "ccdash hub";
      };
      users.groups.ccdash = { };

      environment = {
        systemPackages = [ cfg.package ];
        etc = {
          "ccdash/hub.toml".source = configFile;
          # NOTE: a path that stays: a new panel swaps this link, and neither the
          # hub's configuration nor its unit changes, so nothing restarts
          "ccdash/web".source = cfg.webPackage;
        };
      };

      warnings = lib.optional (cfg.settings.workspaces.dirs or [ ] != [ ]) ''
        The option `services.ccdash-hub.workspaces' (`services.ccdash-hub.settings.workspaces.dirs')
        defined in ${showFiles (lib.unique listsWorkspaces)} is deprecated.

        What changed: since protocol 38 (December 2026) the hub keeps its workspaces in its
        database, and they are made, renamed, archived and deleted in the panel, under
        System › Workspaces. This list no longer says which ones there are: changing it changes
        nothing.

        What to do:
        - The hub ran an older version until now: leave the list for this one deployment. The hub
          takes it over when it starts and says so in its log. Look at System › Workspaces, then
          delete the option.
        - The hub is new, or has taken the list over already: delete the option.
      '';

      assertions = [
        {
          assertion = !local.enable || config.users.users ? ${local.user};
          message = "services.ccdash-hub.localCollector.user: no user ${local.user} on this machine.";
        }
        {
          assertion = !(local.enable && cfg.collectors ? ${local.host});
          message = "services.ccdash-hub: ${local.host} is in collectors and is the localCollector's host.";
        }
      ];

      systemd.services.ccdash-hub-tokens = mkIf (generated != [ ]) {
        description = "ccdash hub: tokens the module manages";
        requiredBy = [ "ccdash-hub.service" ];
        before = [ "ccdash-hub.service" ];
        serviceConfig = {
          Type = "oneshot";
          RemainAfterExit = true;
          UMask = "0077";
        };
        script = ''
          # NOTE: once only: an existing token is kept, its owner and mode put right
          gen() {
            if [ ! -s "$1" ]; then
              head -c 32 /dev/urandom | od -An -tx1 | tr -d ' \n' > "$1.new"
              mv "$1.new" "$1"
            fi
            chown "$2" "$1"
            chmod "$3" "$1"
          }
          ${optionalString (cfg.tokenFile == null) ''
            install -d -m 0700 -o ccdash -g ccdash ${stateDir}
            gen ${uiTokenFile} ccdash:ccdash 0400
          ''}
          ${optionalString local.enable ''
            install -d -m 0755 ${localTokenDir}
            gen ${localTokenFile} ${local.user}:ccdash 0440
          ''}
        '';
      };

      systemd.services.ccdash-hub = {
        description = "ccdash hub";
        wantedBy = [ "multi-user.target" ];
        after = [ "network-online.target" ] ++ lib.optional (generated != [ ]) "ccdash-hub-tokens.service";
        wants = [ "network-online.target" ];
        restartTriggers = [ configFile ];
        # NOTE: the hub spawns `git http-backend` and the pre-receive guard
        path = lib.optional repositories pkgs.git;
        serviceConfig = {
          ExecStart = "${exe} hub --config ${configFile}";
          User = "ccdash";
          Group = "ccdash";
          StateDirectory = "ccdash-hub";
          StateDirectoryMode = "0700";
          ReadWritePaths =
            lib.optional (!lib.hasPrefix "${stateDir}/" cfg.sync.directory) cfg.sync.directory
            ++ lib.optional (!lib.hasPrefix "${stateDir}/" cfg.reports.directory) cfg.reports.directory
            ++ lib.optional (
              cfg.attachments.enable && !lib.hasPrefix "${stateDir}/" cfg.attachments.directory
            ) cfg.attachments.directory;
          Restart = "on-failure";
          RestartSec = 2;
          # hardening
          NoNewPrivileges = true;
          PrivateTmp = true;
          PrivateDevices = true;
          ProtectSystem = "strict";
          ProtectHome = true;
          ProtectKernelTunables = true;
          ProtectKernelModules = true;
          ProtectControlGroups = true;
          # NOTE: AF_NETLINK for getifaddrs: the hub matches a machine's network to its own to wake it
          RestrictAddressFamilies = [
            "AF_INET"
            "AF_INET6"
            "AF_NETLINK"
            "AF_UNIX"
          ];
          LockPersonality = true;
          MemoryDenyWriteExecute = true;
        };
      };
    }
    (mkIf cfg.nginx.enable {
      services.nginx.enable = true;
      services.nginx.virtualHosts.${cfg.nginx.domain}.locations = {
        "/" = {
          proxyPass = "http://${proxyEndpoint}";
          proxyWebsockets = true;
          # NOTE: SSE streams and collector links stay open for hours; the
          # client's address tells the hub which machine a panel sits on
          extraConfig = ''
            proxy_buffering off;
            proxy_read_timeout 1h;
            proxy_send_timeout 1h;
            proxy_set_header X-Real-IP $remote_addr;
            proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
          '';
        };
        # NOTE: collectors move files in pieces of up to 8 MiB
        "/sync/" = {
          proxyPass = "http://${proxyEndpoint}";
          extraConfig = ''
            client_max_body_size 16m;
            proxy_request_buffering off;
            proxy_read_timeout 5m;
            proxy_send_timeout 5m;
          '';
        };
        # NOTE: an attachment is one body of up to the largest cap, streamed to disk
        "= /api/v1/attachments" = mkIf cfg.attachments.enable {
          proxyPass = "http://${proxyEndpoint}";
          extraConfig = ''
            client_max_body_size ${toString attachmentBodyMb}m;
            proxy_request_buffering off;
            proxy_read_timeout 10m;
            proxy_send_timeout 10m;
          '';
        };
        # NOTE: view links and the collectors' fetch and put: a video goes as it is read
        "/attachments/" = mkIf cfg.attachments.enable {
          proxyPass = "http://${proxyEndpoint}";
          extraConfig = ''
            client_max_body_size ${toString attachmentBodyMb}m;
            proxy_request_buffering off;
            proxy_buffering off;
            proxy_read_timeout 10m;
            proxy_send_timeout 10m;
          '';
        };
        # NOTE: a report arrives as one JSON body around its HTML
        "/reports/" = {
          proxyPass = "http://${proxyEndpoint}";
          extraConfig = ''
            client_max_body_size ${toString (cfg.reports.maxMb * 2 + 1)}m;
            proxy_request_buffering off;
            proxy_read_timeout 5m;
            proxy_send_timeout 5m;
          '';
        };
        # NOTE: git pushes stream a pack of any size; a seed takes minutes
        "/git/" = mkIf repositories {
          proxyPass = "http://${proxyEndpoint}";
          extraConfig = ''
            client_max_body_size 0;
            proxy_http_version 1.1;
            proxy_request_buffering off;
            proxy_buffering off;
            proxy_read_timeout 30m;
            proxy_send_timeout 30m;
          '';
        };
      };
    })
    (mkIf repositories {
      systemd.services.ccdash-hub-gc = {
        description = "ccdash hub: git gc over the workspace repositories";
        after = [ "ccdash-hub.service" ];
        path = [ pkgs.git ];
        script = "${exe} gc --config ${configFile}";
        serviceConfig = {
          Type = "oneshot";
          User = "ccdash";
          Group = "ccdash";
          StateDirectory = "ccdash-hub";
          StateDirectoryMode = "0700";
          ReadWritePaths = mkIf (!lib.hasPrefix "${stateDir}/" cfg.sync.directory) [
            cfg.sync.directory
          ];
          Nice = 10;
          IOSchedulingClass = "idle";
        };
      };
      systemd.timers.ccdash-hub-gc = {
        wantedBy = [ "timers.target" ];
        timerConfig = {
          OnCalendar = cfg.workspace.gcOnCalendar;
          Persistent = true;
          RandomizedDelaySec = "20m";
        };
      };
    })
    (mkIf cfg.backup.enable {
      systemd.services.ccdash-hub-backup = {
        description = "ccdash hub database copy";
        after = [ "ccdash-hub.service" ];
        path = [ pkgs.findutils ];
        script = ''
          dir=${lib.escapeShellArg cfg.backup.directory}
          mkdir -p "$dir"
          ${exe} backup --config ${configFile} "$dir/ccdash-$(date +%F).db"
          find "$dir" -name 'ccdash-*.db' -type f -printf '%T@ %p\n' | sort -rn \
            | tail -n +$((${toString cfg.backup.keep} + 1)) | cut -d' ' -f2- | xargs -r rm --
          # NOTE: earlier copies left WAL side files and were world-readable
          find "$dir" -name 'ccdash-*.db.partial-*' -type f -delete
          chmod -R go-rwx "$dir"
        '';
        serviceConfig = {
          Type = "oneshot";
          User = "ccdash";
          Group = "ccdash";
          StateDirectory = "ccdash-hub";
          # NOTE: the hub's mode; without it each run resets the state dir to 0755
          StateDirectoryMode = "0700";
          UMask = "0077";
        };
      };
      systemd.timers.ccdash-hub-backup = {
        wantedBy = [ "timers.target" ];
        timerConfig = {
          OnCalendar = cfg.backup.onCalendar;
          Persistent = true;
          RandomizedDelaySec = "10m";
        };
      };
    })
  ]);
}
