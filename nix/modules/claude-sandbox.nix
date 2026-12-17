# Claude Code's sandbox settings (nix/claude-sandbox/): darwinModules.claude-sandbox
# and its check. The hook and sysv-shm-gc are built from the Rust workspace
# (tools/crates/agent-hook, tools/crates/sysv-shm-gc), so the module works
# only when the whole repository is fetched, as the jj module. See
# docs/claude-sandbox.md.
{ lib, self, ... }:
{
  flake.darwinModules.claude-sandbox =
    { pkgs, ... }:
    {
      imports = [ ../claude-sandbox/darwin.nix ];
      conventions.claudeSandbox =
        let
          packages = self.packages.${pkgs.stdenv.hostPlatform.system};
        in
        {
          hook = lib.mkDefault packages.agent-hook;
          shmGc = lib.mkDefault packages.sysv-shm-gc;
        };
    };

  perSystem =
    { config, pkgs, ... }:
    let
      inherit (config.conventions) src;
    in
    lib.mkIf (src != null && builtins.pathExists "${src}/tools/crates/agent-hook") {
      checks.claude-sandbox =
        let
          # The module with only the options it sets or reads, as stubs; `jj`
          # stands in for the jj module's options.
          eval =
            settings: jj:
            (lib.evalModules {
              modules = [
                ../claude-sandbox/darwin.nix
                {
                  options = lib.foldl' lib.recursiveUpdate { } (
                    map
                      (
                        option:
                        lib.setAttrByPath option (
                          lib.mkOption {
                            type = lib.types.anything;
                            default = null;
                          }
                        )
                      )
                      [
                        [
                          "environment"
                          "systemPackages"
                        ]
                        [
                          "environment"
                          "etc"
                        ]
                        [
                          "environment"
                          "variables"
                        ]
                        [
                          "launchd"
                          "daemons"
                        ]
                        [
                          "system"
                          "activationScripts"
                        ]
                        [
                          "conventions"
                          "jj"
                        ]
                      ]
                  );
                  config = {
                    _module.args.pkgs = pkgs;
                    # nix-darwin's (security.pki).
                    environment.variables.NIX_SSL_CERT_FILE = "/etc/ssl/certs/ca-certificates.crt";
                    conventions.claudeSandbox = settings // {
                      hook = config.packages.agent-hook;
                      shmGc = config.packages.sysv-shm-gc;
                    };
                    conventions.jj = jj;
                  };
                }
              ];
            }).config;
          onSettings = {
            enable = true;
            projectDirs = [ "~/src" ];
            allowedDomains = [ "example.org" ];
            ops.claude = "claude-default";
          };
          on = eval onSettings { enable = false; };
          jjx = pkgs.writeShellScriptBin "jjx" "";
          withJj = eval onSettings {
            enable = true;
            package = jjx;
            jujutsu = config.packages.jujutsu;
            branchPrefix = null;
          };
          off = eval { } { enable = false; };
          demoPlugin = pkgs.writeTextDir ".claude-plugin/plugin.json" (builtins.toJSON { name = "demo"; });
          withPlugins = eval (onSettings // { plugins.demo = demoPlugin; }) { enable = false; };
          # A name that is no kebab-case is refused when the settings are made.
          badName = builtins.tryEval (
            builtins.unsafeDiscardStringContext (
              settingsOf (eval (onSettings // { plugins."../x" = demoPlugin; }) { enable = false; })
            )
          );
          # The installed file, from the activation script.
          settingsOf =
            config:
            lib.head (
              lib.filter (w: lib.hasSuffix "-claude-sandbox.json" w) (
                lib.splitString " " config.system.activationScripts.extraActivation.text
              )
            );
          activation = on.system.activationScripts.extraActivation.text;
          claudeOps = lib.head on.environment.systemPackages;
          shmGc = config.packages.sysv-shm-gc;
        in
        assert lib.hasInfix "managed-settings.d/50-conventions-sandbox.json" activation;
        assert !badName.success;
        assert lib.hasInfix "rm -f" off.system.activationScripts.extraActivation.text;
        assert off.environment.systemPackages == null;
        assert off.launchd.daemons == null;
        assert
          withJj.environment.systemPackages == [
            claudeOps
            shmGc
            jjx
          ];
        assert
          on.launchd.daemons.sysv-shm-gc.serviceConfig.ProgramArguments == [ "${shmGc}/bin/sysv-shm-gc" ];
        assert lib.hasPrefix "/var/log/sysv-shm-gc.log "
          on.environment.etc."newsyslog.d/sysv-shm-gc.conf".text;
        pkgs.runCommand "claude-sandbox"
          {
            nativeBuildInputs = [ pkgs.jq ];
          }
          ''
            s=${settingsOf on}
            jq -e '.sandbox.filesystem.allowWrite | index("~/src") and index("~/.cache/nix")' "$s"
            jq -e '.sandbox.network.allowedDomains | index("example.org") and index("github.com")
              and index("productionresultssa0.blob.core.windows.net")
              and index("productionresultssa19.blob.core.windows.net")
              and (index("productionresultssa20.blob.core.windows.net") | not)' "$s"
            # gh in the sandbox, with the CA file instead of trustd.
            jq -e '.env.SSL_CERT_FILE == "/etc/ssl/certs/ca-certificates.crt"' "$s"
            jq -e '.sandbox.filesystem.denyWrite
              | index("~/src/**/.git/hooks/**") and index("~/src/.jj/repo/config.toml")
                and index("~/src/**/.claude/settings.local.json")
                and index("~/src/**/.claude/settings.json")' "$s"
            # Workspaces in .claude/worktrees stay writable, their own
            # .claude/settings.json not (the `**/` patterns above).
            jq -e '[.sandbox.filesystem.denyWrite[] | select(contains("worktrees") and (contains(".git/worktrees/") | not))] == []' "$s"
            jq -e '.sandbox.network.allowUnixSockets == ["/nix/var/nix/daemon-socket/socket"]' "$s"
            jq -e '.sandbox.excludedCommands | (index("gh") | not) and (index("gh *") | not) and index("gh auth *") and index("jj push") and (index("jj wt") | not) and (index("ssh *") | not)' "$s"
            # Without the jj module: no jjx, only jj's own command.
            jq -e '.sandbox.excludedCommands | (index("jjx wt") | not) and index("jj workspace add *")' "$s"
            # Without the jj module: the hook checks only temporary paths.
            jq -e '.hooks.PreToolUse[0].hooks[0].command | endswith("/bin/agent-hook")' "$s"
            # Not set: a managed Boolean would override every session's.
            jq -e '.sandbox | has("enabled") | not' "$s"

            # Plugins: none by default; given ones from a directory
            # marketplace in the store, turned on.
            jq -e 'has("extraKnownMarketplaces") or has("enabledPlugins") | not' "$s"
            p=${settingsOf withPlugins}
            jq -e '.enabledPlugins == {"demo@conventions-managed": true}' "$p"
            jq -e '.extraKnownMarketplaces["conventions-managed"].source.source == "directory"' "$p"
            m=$(jq -er '.extraKnownMarketplaces["conventions-managed"].source.path' "$p")
            jq -e '.name == "conventions-managed" and .plugins == [{"name": "demo", "source": "./demo"}]' \
              "$m/.claude-plugin/marketplace.json"
            jq -e '.name == "demo"' "$m/demo/.claude-plugin/plugin.json"

            j=${settingsOf withJj}
            jq -e '.sandbox.excludedCommands | index("jjx wt *") and index("jjx wr") and (index("jj workspace add") | not)' "$j"
            jq -e '.sandbox.excludedCommands | index("jj rebase") and index("jj rebase *")
              and index("jj edit *") and index("jj new *") and index("jj workspace update-stale *")
              and index("jj restore *") and index("jj abandon *") and index("jj op restore *")
              and (index("jj") | not) and (index("jj *") | not)
              and (index("jj config *") | not) and (index("jj bookmark *") | not)' "$j"
            jq -e --arg jj "${lib.getExe config.packages.jujutsu}" \
              '.hooks.PreToolUse[0].hooks[0].command | endswith("/bin/agent-hook --jj-workspaces --jj " + $jj)' "$j"
            jq -e '.hooks.PreToolUse[0].matcher | split("|") | index("Bash") and index("Write") and index("EnterWorktree")' "$j"
            hook=$(jq -er '.hooks.PreToolUse[] | select(.matcher | startswith("Bash|")) | .hooks[0].command' "$j")
            # Exit status of the hook for a tool call (the unit tests cover
            # the cases; this runs the installed command).
            status() {
              $hook 2>/dev/null <<<"$1" && echo 0 || echo $?
            }
            bashCall() {
              jq -nc --arg c "$1" '{tool_name: "Bash", tool_input: {command: $c}}'
            }
            [ "$(status "$(bashCall 'jjx wt topic')")" = 0 ]
            [ "$(status "$(bashCall 'cd .. && jjx wt topic')")" = 2 ]
            [ "$(status "$(bashCall 'jj rebase -r @ -d main@origin')")" = 0 ]
            [ "$(status "$(bashCall 'cd .. && jj rebase -r @ -d main@origin')")" = 2 ]
            [ "$(status "$(bashCall 'jj -R /repo workspace update-stale')")" = 2 ]
            [ "$(status "$(bashCall 'env -u NAME jj edit @-')")" = 2 ]
            [ "$(status "$(bashCall 'jj log -r main@origin')")" = 0 ]
            [ "$(status "$(bashCall 'gh pr create --body-file /tmp/pr.md')")" = 2 ]
            [ "$(status '{"tool_name": "Write", "tool_input": {"file_path": "/tmp/pr.md"}}')" = 2 ]
            [ "$(status '{"tool_name": "Write", "tool_input": {"file_path": "/w/.scratch/pr.md"}}')" = 0 ]
            # EnterWorktree into a jj workspace as `jjx wt` makes it: allowed
            # on main's head, not on an old commit of main or one off main;
            # also in `.worktrees`, where `jjx wt` made them before.
            export HOME=$(mktemp -d) JJ_CONFIG=$(mktemp)
            printf '%s\n' 'user.name = "t"' 'user.email = "t@example.org"' \
              'revset-aliases."trunk()" = "main"' > "$JJ_CONFIG"
            r=$(mktemp -d)/repo
            jj="${lib.getExe config.packages.jujutsu} --quiet"
            $jj git init --no-colocate "$r"
            (
              cd "$r"
              JJ_TIMESTAMP=2020-01-01T00:00:00Z $jj describe -m old
              $jj new -m recent
              $jj bookmark create main -r @
              $jj new -m side 'description(substring:old)'
              mkdir -p .claude/worktrees .worktrees
              for w in topic:main stale:'description(substring:old)' side:'description(substring:side)'; do
                $jj workspace add --name "''${w%%:*}" -r "''${w#*:}" ".claude/worktrees/''${w%%:*}"
                echo "gitdir: x" > ".claude/worktrees/''${w%%:*}/.git"
              done
              $jj workspace add --name before -r main .worktrees/before
              echo "gitdir: x" > .worktrees/before/.git
            )
            wts=$r/.claude/worktrees
            enter() {
              jq -nc --arg p "$1" --arg cwd "''${2:-$r}" '{tool_name: "EnterWorktree", tool_input: {path: $p}, cwd: $cwd}' | ''${3:-$hook}
            }
            enter "$wts/topic" | jq -e '.hookSpecificOutput.permissionDecision == "allow"'
            enter "$r/.worktrees/before" | jq -e '.hookSpecificOutput.permissionDecision == "allow"'
            # For age and for trunk, as jj answers the hook.
            answer() {
              $jj --ignore-working-copy -R "$wts/$1" log --no-graph -r @- \
                -T 'self.contained_in("::trunk()") ++ " " ++ committer.timestamp().format("%s")'
            }
            [ "$(answer stale)" = "true 1577836800" ]
            [ "$(answer side | cut -d' ' -f1)" = false ]
            [ -z "$(enter "$wts/stale")" ]
            [ -z "$(enter "$wts/side")" ]
            [ -z "$(enter "$r")" ]
            # Not from outside the repository, nor without the jj module.
            [ -z "$(enter "$wts/topic" /)" ]
            [ -z "$(enter "$wts/topic" "$r" "$(jq -er '.hooks.PreToolUse[0].hooks[0].command' "$s")")" ]

            ops=$(sed -n 's/.*--settings \([^ ]*\) .*/\1/p' ${claudeOps}/bin/claude-ops)
            grep -q '^exec claude-default --settings ' ${claudeOps}/bin/claude-ops
            jq -e '.sandbox.excludedCommands | index("ssh *") and index("kubectl")' "$ops"
            jq -e '.env.CONVENTIONS_CLAUDE_OPS == "1"' "$ops"
            # No matcher: also after /clear, a resume or a compaction.
            jq -e '.hooks.SessionStart[0] | has("matcher") | not' "$ops"
            # The hook's output is the note the agent gets.
            note=$(sh -c "$(jq -er '.hooks.SessionStart[0].hooks[0].command' "$ops")")
            grep -q 'This is a claude-ops session: ssh, scp, rsync, kubectl run outside' <<<"$note"
            touch $out
          '';
    };
}
