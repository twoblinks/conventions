# Dev containers: an image with the common tools (nix/devcontainer/image.nix),
# its .devcontainer/devcontainer.json, and `devc`, which builds the image,
# loads it into Docker or Podman and starts or enters the container from the
# host's dev shell. In the container, a repository's commands appear when
# direnv loads its shell, as on the host. The container's /nix is a volume:
# what a shell downloads stays when the container is recreated. With
# `mountParent`, the container sees the checkouts next to this one. Claude
# Code and Codex are in it, with the host's logins.
# docs/devcontainer.md.
{
  core,
  module,
  conventions,
}:
{
  lib,
  flake-parts-lib,
  ...
}:
let
  runStub = import ./run-stub.nix conventions;
in
{
  key = "conventions/devcontainer";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption (
    {
      config,
      pkgs,
      system,
      ...
    }:
    let
      inherit (lib) mkOption types;
    in
    {
      options.conventions.devcontainer = {
        enable = lib.mkEnableOption "the dev container image, its devcontainer.json and `devc`" // {
          default = true;
        };
        name = mkOption {
          type = types.str;
          default = "devcontainer";
          example = "app";
          description = "Name of the image (tagged `<name>:latest`) and the dev container.";
        };
        storePaths = mkOption {
          type = types.listOf types.package;
          default = [ ];
          description = "Further store paths for the image, not on PATH.";
        };
        packages = mkOption {
          type = types.listOf types.package;
          default = [ ];
          example = lib.literalExpression "[ pkgs.neovim ]";
          description = "Packages on PATH everywhere in the container, also outside a repository. Next to Nix, git, direnv, ssh and the basic tools.";
        };
        agents = mkOption {
          type = types.listOf types.package;
          # From llm-agents.nix, updated daily.
          default = with conventions.inputs.llm-agents.packages.${system}; [
            claude-code
            codex
          ];
          defaultText = lib.literalExpression "with llm-agents.packages.\${system}; [ claude-code codex ]";
          description = "The coding agents' CLIs, on PATH in the container. Their state is in the /nix volume, where `devc build` copies the host's logins of Claude Code and Codex. `[ ]`: none.";
        };
        nixVolume = mkOption {
          type = types.nullOr types.str;
          default = "${config.conventions.devcontainer.name}-nix";
          defaultText = lib.literalExpression ''"''${name}-nix"'';
          description = "The volume mounted at /nix, which keeps the store when the container is recreated; `devc build` copies the image's store paths into it. `null`: the image's store, which loses what was added with the container.";
        };
        user = mkOption {
          type = types.str;
          default = "dev";
          description = "The container's user. The dev container tools give it the host user's UID.";
        };
        mountParent = mkOption {
          type = types.bool;
          default = false;
          description = "Mount the directory that holds the checkout as /workspaces, so that the checkouts next to it are in the container too: for images with the shells of several repositories.";
        };
        trustedDirs = mkOption {
          type = types.listOf types.str;
          default = [ "/workspaces" ];
          description = "direnv loads the `.envrc` files below these directories without `direnv allow`. An empty list: as everywhere else.";
        };
        knownHosts = mkOption {
          type = types.lines;
          default = ''
            github.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl
          '';
          description = "/etc/ssh/ssh_known_hosts of the image.";
        };
        nixConf = mkOption {
          type = types.lines;
          default = "";
          description = "Further lines of the image's /etc/nix/nix.conf.";
        };
        cli.enable =
          lib.mkEnableOption "the dev container CLI (Node.js) in the dev shell, which `devc` uses"
          // {
            default = true;
          };
        devc.package = mkOption {
          type = types.nullOr types.package;
          # Built on first use; missing when the conventions flake is
          # fetched with `path:`.
          default = runStub {
            inherit pkgs system;
            attr = "devc";
          };
          defaultText = lib.literalMD "`devc` of the conventions flake, built on first use (run-stub.nix); `null` without it";
          description = "Package providing `devc` (tools/crates/devc of the conventions repo). `null`: no `devc`.";
        };
        flakeDir = mkOption {
          type = types.str;
          default = "nix";
          example = "app/nix";
          description = "Directory of this flake from the repository's root, which is the container's workspace, for `devc` and devcontainer.json's `initializeCommand`.";
        };
        vscodeExtensions = mkOption {
          type = types.listOf types.str;
          default = [ ];
          description = "VS Code extensions in the container, next to direnv's and Nix's.";
        };
        settings = mkOption {
          inherit (pkgs.formats.json { }) type;
          default = { };
          description = "devcontainer.json, on top of the defaults (image, initializeCommand, extensions, mounts).";
        };
      };
    }
  );

  config.perSystem =
    {
      config,
      pkgs,
      moduleCheck,
      system,
      ...
    }:
    let
      inherit (config.conventions) src;
      cfg = config.conventions.devcontainer;
      json = pkgs.formats.json { };
      devcontainerJson = json.generate "devcontainer.json" cfg.settings;
      # initializeCommand on a host without Nix (VS Code's "Clone Repository
      # in Container Volume"): `devc build` in a container of Nix's image.
      # Its store's volume is named for the image, whose /nix it starts from.
      nixImageVersion = "2.36.0";
      initializeScript = pkgs.replaceVars ../devcontainer/initialize.sh {
        flakeDir = lib.escapeShellArg cfg.flakeDir;
        # By digest: it runs with Docker's socket.
        nixImage = "nixos/nix:${nixImageVersion}@sha256:746280551ddc1c72177d1a597c05eacac86dfaa18d5d649bf86411278bcd5470";
        builderVolume = "${cfg.name}-devc-builder-${nixImageVersion}";
        # llm-agents.nix's cache of the agents' builds, which the builder
        # does not take from that flake. Always: whether the image has
        # agents would evaluate them, and their flake, here.
        builderNixConfig = lib.concatStringsSep "\n" [
          "extra-experimental-features = nix-command flakes"
          "extra-substituters = https://cache.numtide.com"
          "extra-trusted-public-keys = niks3.numtide.com-1:DTx8wZduET09hRmMtKdQDxNNthLQETkc/yaX7M4qK0g="
        ];
      };

      image = pkgs.callPackage ../devcontainer/image.nix {
        inherit (cfg)
          name
          packages
          agents
          storePaths
          user
          trustedDirs
          knownHosts
          nixConf
          ;
        prompt = pkgs.callPackage ../prompt/package.nix { };
      };
      ref = "${image.imageName}:${image.imageTag}";
      # The image script and its reference, which `devc build` loads unless
      # the runtime has it.
      imagePackage =
        pkgs.runCommand "${cfg.name}-devcontainer" { passthru = { inherit image ref tarball; }; }
          ''
            mkdir $out
            ln -s ${image} $out/stream
            echo ${ref} > $out/ref
          '';
      # For hosts that cannot run the script, such as a Mac: the image, built
      # by a Linux builder. Its store paths are data, not references (as in
      # nixpkgs' initrds): the host gets the file alone. `devc` evaluates
      # `ref` and builds this only when the runtime lacks the image.
      tarball =
        pkgs.runCommand "${cfg.name}-devcontainer-tarball"
          {
            nativeBuildInputs = [ pkgs.zstd ];
            __structuredAttrs = true;
            unsafeDiscardReferences.out = true;
          }
          ''
            mkdir $out
            ${image} | zstd -q -T0 -o $out/image.tar.zst
          '';

      volumeFlag = lib.optionalString (
        cfg.nixVolume != null
      ) "--set DEVC_VOLUME ${lib.escapeShellArg cfg.nixVolume}";
      # devc with this flake's settings.
      devc =
        pkgs.runCommand "devc"
          {
            nativeBuildInputs = [ pkgs.makeWrapper ];
            meta.mainProgram = "devc";
            passthru.config = devcontainerJson;
          }
          ''
            makeWrapper ${cfg.devc.package}/bin/devc $out/bin/devc \
              --set DEVC_NAME ${lib.escapeShellArg cfg.name} \
              --set DEVC_FLAKE ${lib.escapeShellArg cfg.flakeDir} \
              --set DEVC_ATTR devcontainer \
              --set DEVC_CONFIG ${devcontainerJson} \
              --set DEVC_INITIALIZE ${initializeScript} \
              --set DEVC_MOUNT_PARENT ${lib.boolToString cfg.mountParent} \
              ${volumeFlag} \
              ${lib.optionalString cfg.cli.enable "--prefix PATH : ${lib.makeBinPath [ pkgs.devcontainer ]}"}
          '';
    in
    lib.mkMerge [
      (lib.mkIf cfg.enable {
        conventions.devcontainer.settings = {
          name = lib.mkDefault cfg.name;
          image = lib.mkDefault "${cfg.name}:latest";
          # On the host, before VS Code or `devcontainer up` creates the
          # container: builds and loads the image, and copies its store paths
          # into the volume. With git, as `devc`: the flake's relative inputs
          # elsewhere in the repository are there. Without Nix, the same in a
          # container of Nix's image (initialize.sh).
          initializeCommand = lib.mkDefault (
            "if command -v nix > /dev/null; "
            + "then nix run \"git+file:\${localWorkspaceFolder}?dir=${cfg.flakeDir}#devc\" -- build; "
            + "else sh \"\${localWorkspaceFolder}/.devcontainer/initialize.sh\" \"\${localWorkspaceFolder}\"; fi"
          );
          customizations.vscode.extensions = [
            "mkhl.direnv"
            "jnoortheen.nix-ide"
          ]
          ++ cfg.vscodeExtensions;
          mounts = lib.mkIf (cfg.nixVolume != null) [
            "source=${cfg.nixVolume},target=/nix,type=volume"
          ];
          workspaceMount = lib.mkIf cfg.mountParent "source=\${localWorkspaceFolder}/..,target=/workspaces,type=bind";
          workspaceFolder = lib.mkIf cfg.mountParent "/workspaces/\${localWorkspaceFolderBasename}";
        };

        packages =
          lib.optionalAttrs (cfg.devc.package != null) {
            inherit devc;
          }
          // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
            devcontainer = imagePackage;
          };
        devshell.packages =
          lib.optional (cfg.devc.package != null) devc ++ lib.optional cfg.cli.enable pkgs.devcontainer;
        devshell.commands = lib.mkIf (cfg.devc.package != null) {
          devc = "the dev container: devc [shell|up|build|exec|stop|rm|init]";
        };

        checks =
          # The committed devcontainer.json is the generated one. With the
          # whole repository only: `path:./nix` has just the flake's directory.
          lib.optionalAttrs (src != null && builtins.pathExists "${src}/${cfg.flakeDir}") {
            devcontainer-json = pkgs.runCommand "devcontainer-json" { } ''
              if ! diff -u ${src}/.devcontainer/devcontainer.json ${devcontainerJson} \
                || ! diff -u ${src}/.devcontainer/initialize.sh ${initializeScript}; then
                echo ".devcontainer/ differs from the generated files: run 'devc init'" >&2
                exit 1
              fi
              touch $out
            '';
          }
          # The image builds, and CI's cache has its paths.
          // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
            devcontainer = imagePackage;
          };
      })

      # devc is built from the Rust workspace: not with `path:`.
      (lib.mkIf (conventions.packages.${system} ? devc) {
        checks.module-devcontainer = moduleCheck {
          name = "devcontainer";
          # The built command: a stub cannot `nix run` in the sandbox.
          config.perSystem.conventions.devcontainer.devc.package = conventions.packages.${system}.devc;
          modules = [
            module
            {
              perSystem =
                { pkgs, ... }:
                {
                  conventions.devcontainer = {
                    name = "test";
                    mountParent = true;
                    packages = [ pkgs.hello ];
                  };
                };
            }
          ];
          script = ''
            jq=${lib.getExe pkgs.jq}
            devc --help > help
            grep -q '^  init ' help
            devc config > config.json
            [ "$($jq -r .image config.json)" = test:latest ]
            [ "$($jq -r .workspaceFolder config.json)" = '/workspaces/''${localWorkspaceFolderBasename}' ]
            $jq -e '.customizations.vscode.extensions | index("mkhl.direnv")' config.json > /dev/null
            [ "$($jq -r '.mounts[0]' config.json)" = source=test-nix,target=/nix,type=volume ]
            mkdir repo
            cd repo
            devc init 2> /dev/null
            diff -u ../config.json .devcontainer/devcontainer.json
            grep -q 'source=test-devc-builder-' .devcontainer/initialize.sh
            if grep -qE '@[A-Za-z]+@' .devcontainer/initialize.sh; then exit 1; fi
            $jq -r .initializeCommand ../config.json | grep -q '/.devcontainer/initialize.sh'
          '';
        };
      })

      # The image's own files and Nix database, from its last layer.
      (lib.mkIf pkgs.stdenv.hostPlatform.isLinux {
        checks.module-devcontainer-image =
          let
            image = pkgs.callPackage ../devcontainer/image.nix {
              name = "test";
              packages = [ pkgs.hello ];
              agents = [ pkgs.cowsay ];
              storePaths = [ pkgs.emptyDirectory ];
              prompt = pkgs.callPackage ../prompt/package.nix { };
            };
          in
          pkgs.runCommand "module-devcontainer-image"
            {
              nativeBuildInputs = [
                pkgs.jq
                pkgs.sqlite
              ];
            }
            ''
              ${image} > image.tar
              mkdir image layer
              tar -xf image.tar -C image
              last=image/$(jq -r '.[0].Layers | last' image/manifest.json)
              tar -xf "$last" -C layer
              # Modes and owners from the listing: tar applies neither here.
              tar -tvf "$last" --numeric-owner > listing
              grep -q '^dev:x:1000:1000::/home/dev:/bin/bash$' layer/etc/passwd
              [ -L layer/bin/devcontainer-sync-store ] && [ -L layer/bin/devcontainer-gc ]
              [ -L layer/bin/cowsay ] && [ -L layer/bin/devcontainer-agent-logins ]
              config=image/$(jq -r '.[0].Config' image/manifest.json)
              # In the database, which devcontainer-sync-store copies: also
              # the paths of the files, the settings and storePaths.
              for path in ${pkgs.hello} ${pkgs.emptyDirectory} ${pkgs.nix-ld} \
                $({ readlink layer/etc/ssl/certs/ca-bundle.crt; jq -r '.config.Env[]' "$config"; } \
                  | grep -o '/nix/store/[^/]*' | sort -u); do
                [ "$(sqlite3 layer/nix/var/nix/db/db.sqlite "select count(*) from ValidPaths where path = '$path'")" = 1 ]
              done
              grep -q '^drwxrwxrwt 0/0 .* \./nix/store/$' listing
              grep -q '^-rw-rw-rw- 1000/1000 .* \./nix/var/nix/db/db.sqlite$' listing
              grep -q '^drwxr-xr-x 1000/1000 .* \./home/dev/$' listing
              # The agents' state, the user's alone.
              grep -q '^drwx------ 1000/1000 .* \./nix/var/devcontainer/agents/codex/$' listing
              jq -e '.config.Env | index("CLAUDE_CONFIG_DIR=/nix/var/devcontainer/agents/claude")' "$config"
              jq -e '.config.Env | index("CODEX_HOME=/nix/var/devcontainer/agents/codex")' "$config"
              jq -e '.config.Labels["devc.agent-logins"] == "true"' "$config"
              [ -L layer/lib64/ld-linux-x86-64.so.2 ] || [ -L layer/lib/ld-linux-aarch64.so.1 ]
              [ "$(jq -r .config.User "$config")" = dev ]
              jq -r '.config.Labels["devcontainer.metadata"]' "$config" | jq -e '.[0].remoteUser == "dev"'
              jq -r '.config.Labels["devcontainer.metadata"]' "$config" \
                | jq -e '.[0].postStartCommand | startswith("devcontainer-gc ")'

              # The host's logins into a volume at volume/nix.
              logins() {
                ${image.agentLogins}/bin/devcontainer-agent-logins "$PWD/volume" "$(id -u)" "$(id -g)"
              }
              homes=volume/nix/var/devcontainer/agents
              echo '{"claude": {"credentials": {"claudeAiOauth": {"expiresAt": 2}},
                "account": {"emailAddress": "a@b"}}, "codex": {"auth": {"last_refresh": "2026-01-02T00:00:00Z"}}}' \
                | logins
              [ "$(jq .claudeAiOauth.expiresAt $homes/claude/.credentials.json)" = 2 ]
              jq -e '.hasCompletedOnboarding and .oauthAccount.emailAddress == "a@b"' $homes/claude/.claude.json
              [ "$(stat -c %a $homes) $(stat -c %a $homes/codex/auth.json)" = "700 600" ]
              # An older login leaves the one refreshed in the container,
              # with its account; a newer one replaces it. Claude Code's
              # settings stay.
              jq '.projects = {}' $homes/claude/.claude.json > settings
              cp settings $homes/claude/.claude.json
              echo '{"claude": {"credentials": {"claudeAiOauth": {"expiresAt": 1}},
                "account": {"emailAddress": "c@d"}}, "codex": {"auth": {"last_refresh": "2026-01-03T00:00:00Z"}}}' \
                | logins
              [ "$(jq .claudeAiOauth.expiresAt $homes/claude/.credentials.json)" = 2 ]
              [ "$(jq -r .last_refresh $homes/codex/auth.json)" = 2026-01-03T00:00:00Z ]
              jq -e '.projects == {} and .oauthAccount.emailAddress == "a@b"' $homes/claude/.claude.json
              echo '{"claude": {"credentials": {"claudeAiOauth": {"expiresAt": 3}},
                "account": {"emailAddress": "c@d"}}, "codex": {"auth": null}}' | logins
              jq -e '.projects == {} and .oauthAccount.emailAddress == "c@d"' $homes/claude/.claude.json
              # Without the times (an API key): the host's, when it differs.
              # An account without credentials stays out.
              echo '{"claude": {"credentials": null, "account": {"emailAddress": "x@y"}},
                "codex": {"auth": {"OPENAI_API_KEY": "k1", "last_refresh": null}}}' | logins
              jq -e '.oauthAccount.emailAddress == "c@d"' $homes/claude/.claude.json
              echo '{"claude": {"credentials": null, "account": null},
                "codex": {"auth": {"OPENAI_API_KEY": "k2", "last_refresh": null}}}' | logins > out
              [ "$(jq -r .OPENAI_API_KEY $homes/codex/auth.json)" = k2 ] && grep -q copied out
              echo '{"claude": {"credentials": null, "account": null},
                "codex": {"auth": {"OPENAI_API_KEY": "k2", "last_refresh": null}}}' | logins > out
              ! grep -q copied out
              # Settings that are not JSON: anew.
              echo '{' > $homes/claude/.claude.json
              rm $homes/claude/.credentials.json
              echo '{"claude": {"credentials": {"claudeAiOauth": {"expiresAt": 1}},
                "account": {"emailAddress": "e@f"}}, "codex": {"auth": null}}' | logins
              jq -e '.oauthAccount.emailAddress == "e@f"' $homes/claude/.claude.json
              # Missing ones change nothing.
              echo '{"claude": {"credentials": null, "account": null}, "codex": {"auth": null}}' | logins
              [ "$(jq .claudeAiOauth.expiresAt $homes/claude/.credentials.json)" = 1 ]
              [ "$(find $homes -type f | wc -l)" = 3 ]
              touch $out
            '';
      })
    ];
}
