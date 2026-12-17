# nix-darwin: Claude Code's Bash sandbox for the conventions' tooling, as a
# managed-settings drop-in that applies to every user and config directory,
# and `claude-ops` for sessions that may reach remote hosts, and a hook
# (`agent-hook`) that points agents from shared temporary directories to
# their workspace's `.scratch/` and, with the jj module, lets them enter a
# jj workspace on a recent trunk revision with `EnterWorktree` without
# asking. With the jj module, also jjx on PATH,
# `jjx wt` and `jjx wr` outside the sandbox with the hook for their form,
# and with its `branchPrefix` CONVENTIONS_BRANCH_PREFIX for agents. A
# daemon removes the shared memory that PostgreSQL leaves in the sandbox,
# and SSL_CERT_FILE lets Go programs such as gh verify TLS in the sandbox.
# Plugins given as folders are turned on for every session, from the store.
# See docs/claude-sandbox.md.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.conventions.claudeSandbox;
  dropIns = "/Library/Application Support/ClaudeCode/managed-settings.d";
  # The jj module's, if it is imported and on (rule `pull-requests`).
  jj = config.conventions.jj or { enable = false; };
  branchPrefix = if jj.enable then jj.branchPrefix else null;

  # Files below a project directory whose content a program run later
  # outside the sandbox would obey: git and jj config and hooks, Claude
  # Code's settings and hooks. Claude Code protects them in the session's
  # own project; the other project directories need the same. The `**/`
  # patterns cover jj workspaces too, also those in `.claude/worktrees/`,
  # which stays writable.
  protectedFiles = [
    ".git/config"
    ".git/config.worktree"
    ".git/worktrees/*/config.worktree"
    ".jj/repo/config.toml"
    ".jj/workspace-config.toml"
    ".claude/settings.json"
    ".claude/settings.local.json"
  ];
  protectedDirs = [
    ".git/hooks"
    ".claude/hooks"
  ];
  protect =
    dir:
    lib.concatMap
      (path: [
        "${dir}/${path}"
        "${dir}/**/${path}"
      ])
      (
        protectedFiles
        ++ lib.concatMap (d: [
          d
          "${d}/**"
        ]) protectedDirs
      );

  # The plugins as one directory marketplace in the store. A plugin listed
  # by a relative path there is read from that folder in place, so a new
  # store path takes effect at the next session start. Read-only, unlike a
  # plugin folder in a project directory: a sandboxed command could change
  # that code, which Claude Code runs outside the sandbox.
  marketplace = "conventions-managed";
  # Each name is a folder, a relative source and part of an
  # `enabledPlugins` key: kebab-case, as Claude Code names plugins.
  plugins = lib.mapAttrs (
    name: src:
    lib.throwIfNot (builtins.match "[a-z0-9]+(-[a-z0-9]+)*" name != null)
      "conventions.claudeSandbox.plugins.${name}: the name must be kebab-case, as in its plugin.json"
      src
  ) cfg.plugins;
  marketplaceJson = pkgs.writeText "marketplace.json" (
    builtins.toJSON {
      name = marketplace;
      owner.name = "conventions";
      plugins = lib.mapAttrsToList (name: _: {
        inherit name;
        source = "./${name}";
      }) plugins;
    }
  );
  pluginDir = pkgs.runCommand "claude-plugins" { nativeBuildInputs = [ pkgs.jq ]; } ''
    mkdir -p $out/.claude-plugin
    cp ${marketplaceJson} $out/.claude-plugin/marketplace.json
    ${lib.concatStrings (
      lib.mapAttrsToList (name: src: ''
        cp -R ${lib.escapeShellArg "${src}"} "$out"/${lib.escapeShellArg name}
        jq -e --arg n ${lib.escapeShellArg name} '.name == $n' \
          "$out"/${lib.escapeShellArg "${name}/.claude-plugin/plugin.json"} >/dev/null || {
          echo ${lib.escapeShellArg "claude-sandbox: plugins.${name}: no .claude-plugin/plugin.json, or its name is not ${name}"} >&2
          exit 1
        }
      '') plugins
    )}
  '';

  # A command and its arguments; `excludedCommands` matches by pattern.
  withArgs = lib.concatMap (c: [
    c
    "${c} *"
  ]);

  settings = {
    # Also for sessions that no shell started, such as the desktop app's.
    # Go programs such as gh verify TLS with this file instead of asking
    # trustd, which the sandbox blocks (OSStatus -26276). Allowing trustd
    # (enableWeakerNetworkIsolation) would not do: it fetches the URLs in
    # a certificate it is given, past the proxy. nix-darwin sets the
    # variable unless security.pki.installCACerts is off.
    env =
      lib.optionalAttrs (config.environment.variables ? NIX_SSL_CERT_FILE) {
        SSL_CERT_FILE = config.environment.variables.NIX_SSL_CERT_FILE;
      }
      // lib.optionalAttrs (branchPrefix != null) {
        CONVENTIONS_BRANCH_PREFIX = branchPrefix;
      };
    sandbox = {
      filesystem = {
        allowWrite = cfg.projectDirs ++ cfg.cacheDirs;
        # cargo deny's advisory database is a git checkout that it fetches
        # into outside the sandbox too; fetches leave its config alone,
        # a clone (the first fetch) needs to run outside.
        denyWrite = lib.concatMap protect (cfg.projectDirs ++ [ "~/.cargo/advisory-dbs" ]);
      };
      network = {
        # Untrusted users only (nix.settings.trusted-users): a trusted
        # client may set daemon options that run as root.
        allowUnixSockets = [ "/nix/var/nix/daemon-socket/socket" ];
        allowLocalBinding = true;
        allowedDomains = cfg.allowedDomains;
      };
      excludedCommands = withArgs cfg.excludedCommands;
    };
    # Paths in shared temporary directories (rule `scratch-files`); with
    # the jj module also the jj workspace commands that fail in the
    # sandbox, with the form that runs outside it (`jjx wt`, `jjx wr`).
    # With the jj module, `EnterWorktree` into a jj workspace of the
    # session's repository under `.claude/worktrees/` (as `jjx wt` makes
    # them; Claude Code does not ask there anyway, on any revision) or
    # `.worktrees/` (where `jjx wt` made them before)
    # runs without a prompt when its working copy's parents are on trunk
    # and at most 7 days old; the hook asks the module's jj (`--jj`), not
    # one from PATH, and without it makes no such decision.
    hooks.PreToolUse = [
      {
        matcher = "Bash|Write|Edit|MultiEdit|NotebookEdit|EnterWorktree";
        hooks = [
          {
            type = "command";
            command =
              "${lib.getExe cfg.hook}"
              + lib.optionalString jj.enable " --jj-workspaces"
              + lib.optionalString (jj.enable && jj.jujutsu != null) " --jj ${lib.getExe jj.jujutsu}";
          }
        ];
      }
    ];
  }
  // lib.optionalAttrs (cfg.plugins != { }) {
    extraKnownMarketplaces.${marketplace}.source = {
      source = "directory";
      path = "${pluginDir}";
    };
    enabledPlugins = lib.mapAttrs' (
      name: _: lib.nameValuePair "${name}@${marketplace}" true
    ) cfg.plugins;
  };
  settingsFile = pkgs.writeText "claude-sandbox.json" (builtins.toJSON settings);

  # Tells the agent at the start of the session, and again after /clear,
  # a resume or a compaction, that it is in one: skill `claude-sandbox`
  # otherwise has it ask for a `claude-ops` session.
  opsNote = pkgs.writeText "claude-ops-note.txt" ''
    This is a claude-ops session: ${lib.concatStringsSep ", " cfg.ops.excludedCommands} run outside the sandbox here, for work on remote hosts. Do not ask the user to start a claude-ops session; use these commands directly (CONVENTIONS_CLAUDE_OPS=1 in Bash confirms it).
  '';
  opsSettingsFile = pkgs.writeText "claude-ops.json" (
    builtins.toJSON {
      env.CONVENTIONS_CLAUDE_OPS = "1";
      sandbox.excludedCommands = withArgs cfg.ops.excludedCommands;
      hooks.SessionStart = [
        {
          hooks = [
            {
              type = "command";
              command = "${pkgs.coreutils}/bin/cat ${opsNote}";
            }
          ];
        }
      ];
    }
  );
  claudeOps = pkgs.writeShellScriptBin "claude-ops" ''
    exec ${cfg.ops.claude} --settings ${opsSettingsFile} "$@"
  '';
in
{
  # The lists' entries are definitions, not option defaults, so that a
  # host's entries add to them (lib.mkForce replaces them).
  options.conventions.claudeSandbox = {
    enable = lib.mkEnableOption "the Claude Code sandbox settings and claude-ops";
    hook = lib.mkOption {
      type = lib.types.package;
      description = "The `agent-hook` package (tools/crates/agent-hook), Claude Code's PreToolUse hook.";
    };
    shmGc = lib.mkOption {
      type = lib.types.package;
      description = "The `sysv-shm-gc` package (tools/crates/sysv-shm-gc), which removes the shared memory PostgreSQL leaves in the sandbox.";
    };
    fileName = lib.mkOption {
      type = lib.types.str;
      default = "50-conventions-sandbox.json";
      description = "Name of the drop-in in ${dropIns}; drop-ins merge in name order.";
    };
    projectDirs = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      default = [ ];
      example = [ "~/src" ];
      description = ''
        Directories holding the repositories agents work in, writable from
        every session: their jj workspaces, `.git` and `.jj`. Git and jj
        config, hooks and Claude Code settings below them stay read-only.
      '';
    };
    cacheDirs = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      description = "Writable caches of the build tools.";
    };
    allowedDomains = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      description = "Hosts that sandboxed commands may reach.";
    };
    excludedCommands = lib.mkOption {
      type = lib.types.listOf lib.types.str;
      description = "Commands that run outside the sandbox, each with any arguments.";
    };
    plugins = lib.mkOption {
      type = lib.types.attrsOf lib.types.path;
      default = { };
      example = lib.literalExpression "{ my-mod = ./my-mod; }";
      description = ''
        Claude Code plugins (mods too) turned on for every session and user,
        each by the name in its `.claude-plugin/plugin.json`, copied to the
        store. Managed settings: a person cannot turn one off.
      '';
    };
    ops = {
      excludedCommands = lib.mkOption {
        type = lib.types.listOf lib.types.str;
        description = "Commands that `claude-ops` sessions also run outside the sandbox: remote hosts.";
      };
      claude = lib.mkOption {
        type = lib.types.str;
        default = "claude";
        description = "The command `claude-ops` runs.";
      };
    };
  };

  config = lib.mkMerge [
    {
      conventions.claudeSandbox = {
        cacheDirs = [
          "~/.cache/nix"
          "~/.cache/cargo"
          "~/.cache/uv"
          "~/.cargo/registry"
          "~/.cargo/git"
          # cargo deny's advisory database, which it locks to update (its
          # git config and hooks stay read-only: denyWrite).
          "~/.cargo/advisory-dbs"
          # npm's content-addressed cache, not ~/.npm/_npx, whose packages
          # npx runs. As with the other caches, npm outside the sandbox
          # trusts what is in it: a lockfile's hashes pin what `npm ci`
          # takes, an install without one could take a planted package.
          "~/.npm/_cacache"
          # gh's caches: API responses (`gh api --cache`, pull request
          # templates) and run logs.
          "~/.cache/gh"
        ];
        allowedDomains = [
          "github.com"
          "api.github.com"
          "codeload.github.com"
          "objects.githubusercontent.com"
          "raw.githubusercontent.com"
          "release-assets.githubusercontent.com"
          "uploads.github.com"
          # Actions logs and artifacts (`gh run view --log`, `gh run
          # download`): the results service, which sends them from one of
          # its storage accounts.
          # Not *.blob.core.windows.net, which is any Azure account.
          "results-receiver.actions.githubusercontent.com"
        ]
        ++ lib.genList (i: "productionresultssa${toString i}.blob.core.windows.net") 20
        ++ [
          "crates.io"
          "index.crates.io"
          "static.crates.io"
          "pypi.org"
          "files.pythonhosted.org"
          "registry.npmjs.org"
          "cache.nixos.org"
          "channels.nixos.org"
          "releases.nixos.org"
        ];
        excludedCommands = [
          # gh runs in the sandbox (SSL_CERT_FILE), but these write what
          # the sandbox protects: gh's login and git config, `.git/config`
          # (a branch's upstream), a clone outside the project directories.
          "gh auth"
          "gh pr checkout"
          "gh repo clone"
          # git over SSH does not work in the macOS sandbox; the jj aliases
          # that fetch or push run git.
          "git fetch"
          "git pull"
          "git push"
          "jj git fetch"
          "jj git push"
          "jj on"
          "jj pr"
          "jj pull"
          "jj push"
          "jj sync"
          "jj tidy"
        ]
        # A workspace holds committed files that denyWrite protects in the
        # project directories, such as .claude/settings.json: making one
        # checks them out, removing one deletes them. jjx only makes it in
        # .claude/worktrees/NAME and only deletes a workspace's root, unlike
        # `jj workspace add`, which takes any path and option. Not the alias
        # `jj wt`: its shell function also runs `direnv allow` on the
        # workspace's .envrc files.
        ++ (
          if jj.enable then
            [
              "jjx wt"
              "jjx wr"
              # Revision checkouts and rewrites can replace protected
              # tracked files, including in checked-out descendants.
              "jj abandon"
              "jj absorb"
              "jj edit"
              "jj new"
              "jj next"
              "jj prev"
              "jj parallelize"
              "jj rebase"
              "jj restore"
              "jj revert"
              "jj simplify-parents"
              "jj split"
              "jj squash"
              "jj undo"
              "jj redo"
              "jj op restore"
              "jj operation restore"
              "jj workspace update-stale"
            ]
          else
            [ "jj workspace add" ]
        );
        ops.excludedCommands = [
          "ssh"
          "scp"
          "rsync"
          "kubectl"
        ];
      };
    }
    (lib.mkIf cfg.enable {
      # jjx for `jjx wt` and `jjx wr`, which the aliases otherwise run.
      environment.systemPackages = [
        claudeOps
        cfg.shmGc
      ]
      ++ lib.optional jj.enable jj.package;
      # As root, for all users' segments, the Nix build users' included.
      launchd.daemons.sysv-shm-gc.serviceConfig = {
        ProgramArguments = [ "${cfg.shmGc}/bin/sysv-shm-gc" ];
        StartInterval = 60;
        RunAtLoad = true;
        StandardOutPath = "/var/log/sysv-shm-gc.log";
        StandardErrorPath = "/var/log/sysv-shm-gc.log";
      };
      # A line per removal, or per minute for one that keeps failing: at
      # 1 MB, keep 3 compressed (N: no daemon to signal; launchd opens the
      # file anew on each run).
      environment.etc."newsyslog.d/sysv-shm-gc.conf".text = ''
        /var/log/sysv-shm-gc.log 644 3 1024 * NJ
      '';
      system.activationScripts.extraActivation.text = ''
        mkdir -p ${lib.escapeShellArg dropIns}
        install -m 0644 -o root -g wheel ${settingsFile} ${lib.escapeShellArg "${dropIns}/${cfg.fileName}"}
      '';
    })
    (lib.mkIf (!cfg.enable) {
      system.activationScripts.extraActivation.text = ''
        rm -f ${lib.escapeShellArg "${dropIns}/${cfg.fileName}"}
      '';
    })
  ];
}
