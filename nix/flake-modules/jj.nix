# Jujutsu (jj), by default the latest release (nix/jujutsu). On entering
# the dev shell in the root of a plain git checkout, `jj-colocate` turns it
# into a colocated jj repository; git keeps working on it. A jj workspace
# without `.git` becomes colocated too. With the `conventions` command
# (built on first use, run-stub.nix), it also adds the jj repository's
# paths to Claude Code's sandbox settings (`conventions claude-sandbox`,
# docs/including.md), except with CONVENTIONS_CLAUDE_SANDBOX=0. `asession`
# comes with
# the jj modules (nix/jj), not here: an older shell would keep the store path
# of a dev shell that is gone.
{
  core,
  module,
  conventions,
}:
{ lib, flake-parts-lib, ... }:
let
  runStub = import ./run-stub.nix conventions;
in
{
  key = "conventions/jj";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption (
    { pkgs, system, ... }:
    {
      options.conventions.jj = {
        enable = lib.mkEnableOption "jj in the dev shell" // {
          default = true;
        };
        package = lib.mkOption {
          type = lib.types.package;
          default = conventions.packages.${system}.jujutsu or pkgs.jujutsu;
          defaultText = lib.literalExpression "conventions.packages.\${system}.jujutsu";
          description = "Package providing jj.";
        };
        colocate =
          lib.mkEnableOption "on entering the dev shell, `jj git init --colocate` in a git checkout without jj, and `jj git colocation enable` in a jj workspace without `.git`"
          // {
            default = true;
          };
        claudeSandbox = {
          enable =
            lib.mkEnableOption "on entering the dev shell, `conventions claude-sandbox`: the jj repository's paths in `.claude/settings.local.json`, so that jj works in Claude Code's Bash sandbox; skipped when CONVENTIONS_CLAUDE_SANDBOX is 0"
            // {
              default = true;
            };
          package = lib.mkOption {
            type = lib.types.nullOr lib.types.package;
            # Missing when the conventions flake is fetched with `path:`.
            default = runStub {
              inherit pkgs system;
              attr = "conventions";
            };
            defaultText = lib.literalMD "`conventions` of the conventions flake, built on first use (run-stub.nix); `null` without it";
            description = "Package providing the conventions command. `null` skips the step.";
          };
        };
      };
    }
  );
  config.perSystem =
    {
      config,
      pkgs,
      system,
      moduleCheck,
      moduleFlake,
      ...
    }:
    let
      cfg = config.conventions.jj;
      # The check runs the built command: a stub cannot `nix run` in the
      # sandbox.
      builtConventions = conventions.packages.${system}.conventions or null;
      # The shell hook of this module alone, with a `conventions` that
      # records its calls, to source in the check.
      hookShell =
        pkgs.writeText "jj-shell-hook"
          (moduleFlake {
            name = "jj-hook";
            modules = [ module ];
            config.perSystem.conventions.jj = {
              colocate = false;
              claudeSandbox.package = pkgs.writeShellScriptBin "conventions" ''
                echo "$*" >> "$TMPDIR/hook-calls"
              '';
            };
          }).devShells.${system}.default.shellHook;
      # Only in the workspace root, not in CI. A git checkout without jj
      # (a git worktree has a `.git` file instead and stays as it is) becomes
      # a colocated jj repository. A jj workspace without `.git` (made by jj
      # before 0.46, or of a repository without colocation) becomes colocated:
      # the repository's default workspace first, since a workspace converted
      # earlier keeps a `.git` that breaks when the repository's git store
      # moves.
      colocate = pkgs.writeShellApplication {
        name = "jj-colocate";
        # jj runs git to add a workspace's git worktree.
        runtimeInputs = [
          cfg.package
          pkgs.git
        ];
        text = ''
          if [ -n "''${CI-}" ]; then
            exit 0
          fi
          if [ -d .git ] && [ ! -e .jj ]; then
            echo "jj-colocate: jj git init --colocate in $PWD" >&2
            jj git init --colocate . >&2
          elif [ -d .jj ] && [ ! -e .git ]; then
            case "$(jj git root)" in
              */.jj/repo/store/git)
                main=$(jj workspace root --name default)
                echo "jj-colocate: jj git colocation enable in $main" >&2
                jj -R "$main" git colocation enable >&2
                ;;
            esac
            if [ ! -e .git ]; then
              echo "jj-colocate: jj git colocation enable in $PWD" >&2
              jj git colocation enable >&2
            fi
          fi
        '';
      };
      sandbox = cfg.claudeSandbox;
      claudeSandbox = lib.getExe' sandbox.package "conventions";
    in
    lib.mkIf cfg.enable {
      devshell.packages = [
        cfg.package
        colocate
      ];
      # Colocating first: it may create `.jj`. Not in CI, like jj-colocate,
      # nor with CONVENTIONS_CLAUDE_SANDBOX=0: commands that run in a sandbox
      # other than Claude Code's need none of these settings.
      devshell.shellHook = lib.mkMerge [
        (lib.mkIf cfg.colocate ''
          jj-colocate || echo "jj-colocate failed" >&2
        '')
        (lib.mkIf (sandbox.enable && sandbox.package != null) ''
          if [ -z "''${CI-}" ] && [ "''${CONVENTIONS_CLAUDE_SANDBOX-}" != 0 ]; then
            ${claudeSandbox} claude-sandbox || echo "conventions claude-sandbox failed" >&2
          fi
        '')
      ];
      checks.module-jj = moduleCheck {
        name = "jj";
        modules = [ module ];
        script = ''
          export JJ_CONFIG="$TMPDIR/jj.toml"
          printf '[user]\nname = "t"\nemail = "t@example.com"\n' > "$JJ_CONFIG"
          ${lib.getExe pkgs.git} init --quiet repo
          cd repo
          jj-colocate
          [ -d .jj ]
          [ -d .git ]
          jj-colocate 2> again
          [ ! -s again ]

          # A repository without colocation and its second workspace, with a
          # change: entering the workspace converts both, the repository
          # first. The change stays.
          cd "$TMPDIR"
          jj git init --no-colocate plain 2> /dev/null
          cd plain
          jj workspace add --quiet ../ws
          cd ../ws
          echo wip > wip
          jj-colocate
          [ -d ../plain/.git ]
          [ -f .git ]
          [ "$(jj git root)" = "$(cd ../plain/.git && pwd -P)" ]
          ${lib.getExe pkgs.git} status --porcelain | grep -q wip
          [ "$(jj diff --name-only)" = wip ]
          jj-colocate 2> again
          [ ! -s again ]
          ${lib.optionalString (builtConventions != null) ''
            # The paths of the default workspace's .jj, from a second
            # workspace.
            cd "$TMPDIR/plain"
            claudeSandbox=${lib.getExe' builtConventions "conventions"}
            "$claudeSandbox" claude-sandbox
            main_jj=$(cd .jj && pwd -P)
            cd ../ws
            "$claudeSandbox" claude-sandbox
            settings=.claude/settings.local.json
            ${lib.getExe pkgs.jq} -e --arg jj "$main_jj" \
              '.sandbox.filesystem.allowWrite == [$jj]
               and (.sandbox.filesystem.denyWrite | index($jj + "/repo/config.toml"))' \
              "$settings"
            before=$(cat "$settings")
            "$claudeSandbox" claude-sandbox 2> "$TMPDIR/again"
            [ ! -s "$TMPDIR/again" ]
            [ "$(cat "$settings")" = "$before" ]
            # Ignored: not part of the change.
            jj diff --name-only > "$TMPDIR/changed"
            if grep claude "$TMPDIR/changed"; then exit 1; fi

            # Opted out, in a workspace that needs the settings: nothing
            # written, one line that says why.
            cd "$(mktemp -d)"
            jj git init --no-colocate main 2> /dev/null
            cd main
            jj workspace add --quiet ../second
            cd ../second
            CONVENTIONS_CLAUDE_SANDBOX=0 "$claudeSandbox" claude-sandbox 2> "$TMPDIR/off"
            [ ! -e .claude ]
            [ "$(wc -l < "$TMPDIR/off")" -eq 1 ]
            grep -q CONVENTIONS_CLAUDE_SANDBOX=0 "$TMPDIR/off"
            CONVENTIONS_CLAUDE_SANDBOX=1 "$claudeSandbox" claude-sandbox 2> /dev/null
            [ -f .claude/settings.local.json ]
          ''}

          # The shell hook runs `conventions claude-sandbox`, except with
          # CONVENTIONS_CLAUDE_SANDBOX=0 or in CI.
          cd "$(mktemp -d)"
          hook=${hookShell}
          (unset CI CONVENTIONS_CLAUDE_SANDBOX; . "$hook")
          [ "$(cat "$TMPDIR/hook-calls")" = claude-sandbox ]
          (unset CI; CONVENTIONS_CLAUDE_SANDBOX=1; . "$hook")
          [ "$(wc -l < "$TMPDIR/hook-calls")" -eq 2 ]
          (unset CI; CONVENTIONS_CLAUDE_SANDBOX=0; . "$hook")
          (CI=true; unset CONVENTIONS_CLAUDE_SANDBOX; . "$hook")
          [ "$(wc -l < "$TMPDIR/hook-calls")" -eq 2 ]

          export CI=true
          cd "$(mktemp -d)"
          ${lib.getExe pkgs.git} init --quiet .
          jj-colocate
          [ ! -e .jj ]
        '';
      };
    };
}
