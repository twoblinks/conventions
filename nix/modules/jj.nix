# jj (nix/jujutsu), its aliases (nix/jj/) and the jjx command they run
# (tools/crates/jjx): nixosModules.jj, darwinModules.jj, homeModules.jj and
# their checks. jjx is
# built from the Rust workspace, so the modules work only when the whole
# repository is fetched (git+ssh://...?dir=nix), not with path:./nix.
{ lib, self, ... }:
let
  # The module with this flake's jjx and jj as the defaults.
  withPackage =
    file:
    { pkgs, ... }:
    {
      imports = [ file ];
      conventions.jj.package = lib.mkDefault self.packages.${pkgs.stdenv.hostPlatform.system}.jjx;
      conventions.jj.jujutsu = lib.mkDefault self.packages.${pkgs.stdenv.hostPlatform.system}.jujutsu;
      conventions.jj.asession.package =
        lib.mkDefault
          self.packages.${pkgs.stdenv.hostPlatform.system}.asession;
    };
in
{
  flake.nixosModules.jj = withPackage ../jj/system.nix;
  flake.darwinModules.jj = withPackage ../jj/system.nix;
  flake.homeModules.jj = withPackage ../jj/home.nix;

  perSystem =
    { config, pkgs, ... }:
    let
      inherit (config.conventions) src;
    in
    lib.mkIf (src != null && builtins.pathExists "${src}/tools/crates/jjx") {
      checks.jj-aliases =
        let
          # The modules with only the options they set, as stubs, and the
          # host's `settings`.
          evalWith =
            settings: file: stubs:
            (lib.evalModules {
              modules = [
                file
                settings
                {
                  options = lib.foldl' lib.recursiveUpdate { } (
                    map (option: lib.setAttrByPath option (lib.mkOption { type = lib.types.anything; })) stubs
                  );
                  config._module.args.pkgs = pkgs;
                  config.conventions.jj.package = config.packages.jjx;
                  config.conventions.jj.jujutsu = config.packages.jujutsu;
                  config.conventions.jj.asession.package = config.packages.asession;
                }
              ];
            }).config;
          eval = evalWith { };
          systemStubs = [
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
              "interactiveShellInit"
            ]
            [
              "environment"
              "variables"
            ]
          ];
          homeStubs = [
            [
              "home"
              "packages"
            ]
            [
              "xdg"
              "configFile"
            ]
            [
              "programs"
              "bash"
              "initExtra"
            ]
            [
              "programs"
              "zsh"
              "initContent"
            ]
            [
              "home"
              "sessionVariables"
            ]
          ];
          system = eval ../jj/system.nix systemStubs;
          home = eval ../jj/home.nix homeStubs;
          # With a branch prefix: CONVENTIONS_BRANCH_PREFIX for both.
          prefixed = evalWith { conventions.jj.branchPrefix = "jdoe/"; };
          prefixedSystem = prefixed ../jj/system.nix systemStubs;
          prefixedHome = prefixed ../jj/home.nix homeStubs;
          systemInit = pkgs.writeText "jj-shell-init" system.environment.interactiveShellInit;
          configFile = system.conventions.jj.configFile;
          prefixedConfigFile = prefixedSystem.conventions.jj.configFile;
          # Without the shell functions, no `asession`: it types `jt`.
          bare = evalWith { conventions.jj.shellIntegration = false; } ../jj/system.nix systemStubs;
          shellInit = ". ${../jj/shell.sh}";
          # Sources shell.sh, and shell.zsh or shell.bash (for the system:
          # each in its shell only).
          sources =
            file: text:
            let
              lines = lib.splitString "\n" text;
            in
            lib.elem shellInit lines
            && lib.any (line: lib.hasSuffix ". ${file}" (lib.removeSuffix "; fi" line)) lines;
        in
        assert
          system.environment.systemPackages == [
            config.packages.jujutsu
            config.packages.asession
          ];
        assert
          home.home.packages == [
            config.packages.jujutsu
            config.packages.asession
          ];
        assert bare.environment.systemPackages == [ config.packages.jujutsu ];
        assert system.environment.etc."jj/conf.d/conventions.toml".source == configFile;
        assert sources ../jj/shell.zsh system.environment.interactiveShellInit;
        assert sources ../jj/shell.bash system.environment.interactiveShellInit;
        assert home.xdg.configFile."jj/conf.d/conventions.toml".source == configFile;
        assert sources ../jj/shell.bash home.programs.bash.initExtra;
        assert sources ../jj/shell.zsh home.programs.zsh.initContent;
        assert system.environment.variables == { } && home.home.sessionVariables == { };
        assert prefixedSystem.environment.variables == { CONVENTIONS_BRANCH_PREFIX = "jdoe/"; };
        assert prefixedHome.home.sessionVariables == { CONVENTIONS_BRANCH_PREFIX = "jdoe/"; };
        # The aliases through jj, on a clone of a local repository, and the
        # shell functions in bash and zsh.
        pkgs.runCommand "jj-aliases"
          {
            nativeBuildInputs = [
              pkgs.bash
              pkgs.direnv
              pkgs.git
              config.packages.jujutsu
              pkgs.zsh
            ];
          }
          ''
            export HOME=$TMPDIR JJ_USER=t JJ_EMAIL=t@example.com JJ_CONFIG=${configFile}
            cd "$TMPDIR"
            git init -q --bare -b main origin.git
            jj git init --quiet seed
            echo a > seed/a
            jj -R seed commit --quiet -m init
            jj -R seed bookmark create --quiet main -r @-
            jj -R seed git remote add origin "$TMPDIR/origin.git"
            jj -R seed git push --quiet -b main

            jj git clone --quiet origin.git w
            cd w
            jj on
            echo b > b
            jj describe --quiet -m "Add b"
            jj push
            [ "$(git --git-dir ../origin.git log --format=%s main)" = "$(printf 'Add b\ninit')" ]
            # A local bookmark on trunk is no change's own: jj tug leaves it.
            jj nt
            jj bookmark create --quiet stray -r 'trunk()'
            echo s > s
            jj describe --quiet -m "Add s"
            jj tug
            [ "$(jj log --no-graph -r 'stray & trunk()' -T 'description.first_line()')" = "Add b" ]
            jj abandon --quiet @
            jj nt
            echo c > c
            jj commit --quiet -m "Add c"
            jj bookmark create --quiet feat -r @-
            echo d > d
            jj commit --quiet -m "Add d"
            jj tug
            [ "$(jj log --no-graph -r feat -T 'description.first_line()')" = "Add d" ]
            jj sync
            root=$(jj workspace root)
            echo 'export FROM_ENVRC=1' > .envrc
            mkdir sub
            echo 'export FROM_SUB=1' > sub/.envrc
            jj commit --quiet -m "Add .envrc"
            bash -euc '. ${../jj/shell.sh}; jt a -r @-; [ "$PWD" = "$1/.claude/worktrees/a" ]; jj wt; [ "$PWD" = "$1" ]' - "$root"
            # jt allows the .envrc files there, those of subdirectories too.
            [ "$(direnv exec .claude/worktrees/a sh -c 'echo $FROM_ENVRC')" = 1 ]
            [ "$(direnv exec .claude/worktrees/a/sub sh -c 'echo $FROM_SUB')" = 1 ]
            # From a subdirectory to the same one in the other workspace.
            bash -euc '. ${../jj/shell.sh}; cd sub; jt a; [ "$PWD" = "$1/.claude/worktrees/a/sub" ]; jj wt; [ "$PWD" = "$1/sub" ]' - "$root"
            bash -euc '. ${../jj/shell.sh}; cd .claude/worktrees/a/sub; jj wr; [ "$PWD" = "$1/sub" ]' - "$root"
            [ ! -e .claude/worktrees/a ]
            # A workspace in `.worktrees`, where `jj wt` made them before: found
            # and removed.
            mkdir .worktrees
            echo '*' > .worktrees/.gitignore
            jj workspace add --quiet --name old -r @- .worktrees/old
            bash -euc '. ${../jj/shell.sh}; cd sub; jt old; [ "$PWD" = "$1/.worktrees/old/sub" ]; jj wr; [ "$PWD" = "$1/sub" ]' - "$root"
            [ ! -e .worktrees/old ]
            jj workspace add --quiet --name old -r @- .worktrees/old
            # bash completion: workspace names after `jt` and `jj wr`, a
            # revision after `-r`, the rest from jj.
            mkdir -p .claude/worktrees
            jj workspace add --quiet --name named .claude/worktrees/named
            bash -euc '. ${../jj/shell.sh}; . ${../jj/shell.bash}
              c() {
                COMP_WORDS=("$@"); COMP_CWORD=$((''${#COMP_WORDS[@]} - 1)); COMP_TYPE=9; COMPREPLY=()
                _jj_conventions_bash "$1" "''${COMP_WORDS[COMP_CWORD]}" "''${COMP_WORDS[COMP_CWORD - 1]}" || true
                printf "%s\n" "''${COMPREPLY[@]}"
              }
              [ "$(c jt na)" = named ]
              [ "$(c jt ol)" = old ]
              [ "$(c jj wr na)" = named ]
              [ "$(c jt x -r fe)" = feat ]
              [ "$(c jj workspa)" = workspace ]
              complete -p jt | grep -q _jj_conventions_bash'
            # asession's: names it takes, by prefix, without expanding a
            # window name.
            TMUX=1 bash -euc '. ${../asession/asession.bash}
              tmux() { printf "%s\n" "0 \$(touch pwned)" "0 named win" "0 named-w" "1 auto"; }
              claude-x() { :; }
              COMP_WORDS=(asession na); COMP_CWORD=1; _asession
              [ "$(printf "%s|" "''${COMPREPLY[@]}")" = "named|named-w|" ]
              COMP_WORDS=(asession ""); COMP_CWORD=1; _asession
              [ "$(printf "%s|" "''${COMPREPLY[@]}")" = "default|named|named-w|old|" ]
              COMP_WORDS=(asession x claude-); COMP_CWORD=2; _asession
              [ "''${COMPREPLY[*]}" = claude-x ]'
            [ ! -e pwned ]
            jj workspace forget named
            rm -rf .claude/worktrees/named
            bash -euc '. ${../jj/shell.sh}; jj wr old; [ "$PWD" = "$1" ]' - "$root"
            [ ! -e .worktrees/old ]
            # The system's shell init: in bash the bash completion, in zsh
            # not (it has its own).
            bash -euc '. ${systemInit}; complete -p jt | grep -q _jj_conventions_bash'
            zsh -efc '. ${systemInit}; (( $+functions[_jj_conventions] )); (( ! $+functions[_jj_conventions_bash] ))'
            zsh -fc '. ${../jj/shell.sh}; . ${../jj/shell.zsh}; jt b; [ "$PWD" = "$1/.claude/worktrees/b" ]; jj wr; [ "$PWD" = "$1" ]' - "$root"
            [ ! -e .claude/worktrees/b ]
            [ "$(jj workspace list -T 'name ++ "\n"')" = default ]
            jj abandon --quiet 'description("Add .envrc")'
            [ -z "$(jj diff --summary)" ]
            jj tidy

            # With a branch prefix, jj's own `push -c` names the bookmark.
            cd "$TMPDIR"
            jj git clone --quiet origin.git p
            echo e > p/e
            jj -R p commit --quiet -m "Add e"
            JJ_CONFIG=${prefixedConfigFile} jj -R p git push --quiet -c @-
            git --git-dir origin.git for-each-ref --format='%(refname)' | grep -qx 'refs/heads/jdoe/push-[k-z]\{12\}'
            touch $out
          '';
    };
}
