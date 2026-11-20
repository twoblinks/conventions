# Core: one default dev shell that feature modules add to, the repository
# source for checks, and `moduleCheck` for feature modules to test themselves.
#
# Feature modules set `devshell.packages`, `devshell.env`,
# `devshell.shellHook` and `devshell.commands` inside `perSystem`. `menu`
# lists the commands, and the justfile's recipes; entering the shell prints
# one line that names the shell (`conventions-project-root --name`) and
# `menu` when stderr is a terminal (also on a direnv reload).
{ flake-parts }:
let
  # A function module, so that each flake (also those of `moduleFlake`) sees
  # its own `self`.
  coreModule =
    {
      lib,
      flake-parts-lib,
      self,
      ...
    }:
    let
      inherit (lib) mkOption types;
      # The project: the parent of the flake's directory. That is the whole
      # repository when the flake is fetched with git (`git+file:.?dir=nix`,
      # `git+ssh://...?dir=nix`), and only `nix/` with `path:./nix` as used by
      # `.envrc`. In a repository of several projects (`?dir=app/nix`), the
      # project's directory, copied on its own: its checks then do not change
      # with the other projects. Missing in `moduleCheck` flakes.
      repoRoot =
        let
          root = self.sourceInfo.outPath or null;
          flakeDir = self.outPath or null;
          parent = dirOf flakeDir;
        in
        if root == null || !builtins.pathExists root then
          null
        else if flakeDir == null || flakeDir == root || parent == root then
          root
        else
          builtins.path {
            path = parent;
            name = "source";
          };
      # The project's path in the repository, as fetched (`?dir=app/nix`
      # gives "app"); "" when the project is the repository, or unknown
      # (`path:./nix`, `moduleCheck`).
      projectPath =
        let
          root = self.sourceInfo.outPath or null;
          flakeDir = self.outPath or null;
        in
        if root == null || flakeDir == null || flakeDir == root || dirOf flakeDir == root then
          ""
        else
          # Text alone: with root's context, every derivation that names the
          # path (the dev shell's `conventions-project-root`) took all of the
          # fetched tree as an input and changed with every file in it.
          builtins.unsafeDiscardStringContext (lib.removePrefix "${root}/" (dirOf flakeDir));
    in
    {
      key = "conventions/core";
      options.perSystem = flake-parts-lib.mkPerSystemOption {
        options.conventions.src = mkOption {
          type = types.nullOr types.path;
          default = repoRoot;
          defaultText = lib.literalMD "the flake's source tree: the repository root when fetched with git, `nix/` with `path:`";
          description = "Source that the lint, build and test checks of feature modules work on. `null` disables them.";
        };
        options.conventions.projectPath = mkOption {
          type = types.str;
          default = projectPath;
          defaultText = lib.literalMD "the parent of the flake's directory, relative to the fetched tree; \"\" when that is the tree";
          description = "The project's directory in the repository (\"app\" for `?dir=app/nix`); \"\" when the project is the repository. CONVENTIONS_PROJECT_ROOT in the dev shell is the checkout's root plus this path.";
        };
        options.devshell = {
          packages = mkOption {
            type = types.listOf types.package;
            default = [ ];
            description = "Packages on PATH in the dev shell.";
          };
          env = mkOption {
            type = types.attrsOf types.str;
            default = { };
            description = "Environment variables in the dev shell.";
          };
          shellHook = mkOption {
            type = types.lines;
            default = "";
            description = "Runs when entering the shell. Not run by checks.";
          };
          commands = mkOption {
            type = types.attrsOf types.str;
            default = { };
            example = {
              flake-update = "update every flake.lock, through a pull request";
            };
            description = "The shell's own commands with a line of help each, which `menu` lists.";
          };
          greeting = mkOption {
            type = types.bool;
            default = true;
            description = "Print a line that names the shell (`conventions-project-root --name`) and `menu` on entering it.";
          };
        };
      };

      config.perSystem =
        {
          config,
          pkgs,
          system,
          moduleCheck,
          ...
        }:
        let
          # Evaluates `modules` (plus `config`, e.g. option overrides) in a fresh
          # flake, without the project's own or `-local.nix` modules.
          moduleFlake =
            {
              name,
              modules,
              config ? { },
            }:
            flake-parts.lib.mkFlake
              {
                inputs.self = {
                  outPath = "/module-check/${name}";
                  inputs = { };
                };
              }
              {
                systems = [ system ];
                imports = [ coreModule ] ++ modules ++ [ config ];
                perSystem._module.args.pkgs = pkgs;
              };
          inherit (config.devshell) commands;
          # `menu` (core/menu.py): the commands, then the recipes of a
          # justfile in the working directory if `just` is on PATH.
          menu = pkgs.writeShellApplication {
            name = "menu";
            text = ''
              exec ${lib.getExe pkgs.python3} ${./core/menu.py} ${pkgs.writeText "commands.json" (builtins.toJSON commands)}
            '';
          };
          # `conventions-project-root` (core/project-root.sh): the project's
          # directory in the checkout, for the hooks and the commands that
          # work on it.
          projectRoot = pkgs.writeShellApplication {
            name = "conventions-project-root";
            text =
              builtins.replaceStrings
                [ "@git@" "@projectPath@" ]
                [ (lib.getExe pkgs.gitMinimal) config.conventions.projectPath ]
                (builtins.readFile ./core/project-root.sh);
          };
        in
        {
          devShells.default = pkgs.mkShellNoCC {
            inherit (config.devshell) env;
            packages = config.devshell.packages ++ [
              menu
              projectRoot
            ];
            shellHook = ''
              export CONVENTIONS_PROJECT_ROOT
              CONVENTIONS_PROJECT_ROOT=$(${lib.getExe projectRoot})
            ''
            + config.devshell.shellHook
            + lib.optionalString config.devshell.greeting ''
              if [ -t 2 ]; then
                conventions_shell=$(${lib.getExe projectRoot} --name 2>/dev/null) || conventions_shell=
                conventions_shell=''${conventions_shell:+$conventions_shell }
                if [ -z "''${NO_COLOR-}" ] && [ "''${TERM-}" != dumb ]; then
                  printf 'dev shell %sentered, run \033[1;36mmenu\033[0m for more\n' "$conventions_shell" >&2
                else
                  echo "dev shell ''${conventions_shell}entered, run menu for more" >&2
                fi
                unset conventions_shell
              fi
            '';
            passthru = {
              inherit (config.devshell) env;
              packages = config.devshell.packages ++ [
                menu
                projectRoot
              ];
            };
          };

          # Every dev shell as a check: CI builds checks, not dev shells
          # (e.g. with nix-fast-build).
          checks = lib.mapAttrs' (name: lib.nameValuePair "devshell-${name}") config.devShells // {
            # `menu` lists the commands, aligned and sorted;
            # `conventions-project-root` finds the project.
            module-core = moduleCheck {
              name = "core";
              modules = [
                {
                  perSystem =
                    { pkgs, ... }:
                    {
                      devshell.commands = {
                        b = "second";
                        long-name = "first";
                      };
                      devshell.packages = [ pkgs.just ];
                    };
                }
              ];
              script = ''
                cat > expected <<'EOF'
                Commands
                  b          second
                  long-name  first
                EOF
                menu > actual
                diff -u expected actual

                # The recipes as `just --list` writes them, without the
                # private ones; a name over 24 characters has its help on
                # the next line.
                mkdir recipes
                cat > recipes/justfile <<'EOF'
                x := "a"
                # Says hello
                hello who="world" +rest="r":
                  true
                defaults a=(x + "2") e=env("HOME", "/") $exported="v" p=(x / "b") v=x b=`true` *opt:
                  true
                [private]
                hidden:
                  true
                _under:
                  true
                EOF
                cat > expected <<'EOF'
                Commands
                  b                         second
                  long-name                 first

                Recipes of the justfile (just <recipe>)
                  defaults a=(x + "2") e=env("HOME", "/") $exported="v" p=(x / "b") v=x b=`true` *opt
                  hello who="world" +rest="r"
                                            Says hello
                EOF
                (cd recipes && menu) > actual
                diff -u expected actual

                mkdir -p project/nix project/docs/deep other
                touch project/nix/flake.nix other/.envrc
                [ "$(cd project/docs/deep && conventions-project-root)" = "$TMPDIR/project" ]
                [ "$(cd other && conventions-project-root)" = "$TMPDIR/other" ]
                [ "$(conventions-project-root)" = "$TMPDIR" ]

                # Names: the directory's outside git; in git the path in the
                # repository, or "<main checkout>-root" also from a worktree.
                [ "$(cd other && conventions-project-root --name)" = other ]
                git=${lib.getExe pkgs.gitMinimal}
                mkdir repo && touch repo/.envrc
                $git -C repo init --quiet
                $git -C repo add .envrc
                $git -C repo -c user.name=t -c user.email=t@t commit --quiet -m init
                $git -C repo worktree add --quiet ../wt
                mkdir -p repo/sub && touch repo/sub/.envrc
                [ "$(cd repo && conventions-project-root --name)" = repo-root ]
                [ "$(cd wt && conventions-project-root --name)" = repo-root ]
                [ "$(cd repo/sub && conventions-project-root --name)" = sub ]
                # The dev shell's root when set; a missing one by its name.
                [ "$(cd other && CONVENTIONS_PROJECT_ROOT=$TMPDIR/repo/sub conventions-project-root --name)" = sub ]
                [ "$(CONVENTIONS_PROJECT_ROOT=$TMPDIR/repo/gone conventions-project-root --name)" = gone ]
              '';
            };
            # With a project path: the repository root plus it, from anywhere
            # in the checkout.
            module-core-project-path = moduleCheck {
              name = "core-project-path";
              modules = [ { perSystem.conventions.projectPath = "sub/project"; } ];
              script = ''
                ${lib.getExe pkgs.gitMinimal} init --quiet .
                mkdir -p elsewhere
                [ "$(cd elsewhere && conventions-project-root)" = "$(pwd -P)/sub/project" ]
                [ "$(cd elsewhere && conventions-project-root --name)" = project ]
                mkdir -p sub/project
                [ "$(cd elsewhere && conventions-project-root --name)" = sub/project ]
                [ "$(cd sub/project && conventions-project-root --name)" = sub/project ]
              '';
            };
          };

          _module.args.moduleFlake = moduleFlake;

          # Runs `script` with the dev shell packages and env of `moduleFlake`
          # in the sandbox.
          _module.args.moduleCheck =
            {
              name,
              modules,
              config ? { },
              script,
            }:
            let
              shell = (moduleFlake { inherit name modules config; }).devShells.${system}.default;
            in
            pkgs.runCommand "module-check-${name}"
              {
                nativeBuildInputs = shell.passthru.packages;
                env = shell.passthru.env;
              }
              ''
                export HOME="$TMPDIR"
                cd "$TMPDIR"
                ${script}
                touch "$out"
              '';
        };
    };
in
coreModule
