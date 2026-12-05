# The project's own commands in the dev shell, from a declaration each:
# `script`, a file of the checkout run as it is (its shebang decides the
# interpreter; nothing is built, so a broken script breaks only itself),
# or `installable`, an output of one of the project's flakes run with
# `nix run` (built on the first call, evaluated again when the tree changed;
# a broken build breaks only that command). Each gets a line in `menu`.
#
#   perSystem.conventions.commands = {
#     secrets = {
#       script = "deploy/setup.py";
#       help = "the nodes' secrets: setup (default), status, check-r2, ...";
#       runtimeInputs = [ pkgs.openssh ];
#     };
#     enroll = {
#       installable = "#enroll";   # of the flake in the project's directory; "nix#x": of nix/
#       help = "the enroll CLI (`enroll list`)";
#     };
#   };
#
# The project's directory is CONVENTIONS_PROJECT_ROOT, which the shell sets
# on entering (core: the checkout's root plus `conventions.projectPath`);
# outside the shell the wrappers compute the same. `dir` is for a shell that
# carries another project's commands (a monorepo's root shell with
# `dir = "app"`).
#
# The flake output `commandInstallables.<system>.<name> = { flake; attr; }`
# names each `installable` command's output, for CI to build for each system
# (such as a monorepo's root flake that collects them): `flake` the flake's
# directory relative to the repository's root, `attr` the attribute.
{
  core,
  module,
  completions,
}:
{ lib, flake-parts-lib, ... }:
let
  inherit (lib) mkOption types;
in
{
  key = "conventions/commands";
  imports = [
    core
    completions
  ];
  config.transposition.commandInstallables = { };
  options.perSystem = flake-parts-lib.mkPerSystemOption {
    options.commandInstallables = mkOption {
      type = types.attrsOf (
        types.submodule {
          options = {
            flake = mkOption {
              type = types.str;
              description = "The flake's directory, relative to the repository's root.";
            };
            attr = mkOption {
              type = types.str;
              description = "The attribute that `nix run` runs.";
            };
          };
        }
      );
      default = { };
      description = "The flake outputs that the commands with `installable` run (set by the module).";
    };
    options.conventions.commands = mkOption {
      type = types.attrsOf (
        types.submodule {
          options = {
            help = mkOption {
              type = types.str;
              description = "One line for `menu`.";
            };
            script = mkOption {
              type = types.nullOr types.str;
              default = null;
              example = "deploy/setup.py";
              description = "An executable file of the project, relative to its directory, run as it is.";
            };
            installable = mkOption {
              type = types.nullOr types.str;
              default = null;
              example = "#enroll";
              description = "A flake output to `nix run`: `#<attr>` of the flake in the project's directory, `<dir>#<attr>` of the one in a subdirectory.";
            };
            args = mkOption {
              type = types.listOf types.str;
              default = [ ];
              example = [
                "--hosts-dir"
                "hosts"
              ];
              description = "Arguments before the caller's; `@project@` in one stands for the project's directory.";
            };
            runtimeInputs = mkOption {
              type = types.listOf types.package;
              default = [ ];
              description = "Packages on PATH for the command, before the shell's.";
            };
            dir = mkOption {
              type = types.str;
              default = ".";
              example = "../app";
              description = "The project's directory, relative to the one the shell is entered in.";
            };
            completion = mkOption {
              type = types.nullOr types.path;
              default = null;
              example = lib.literalExpression ''"''${pkgs.fluxcd}/share/zsh/site-functions/_flux"'';
              description = "The command's zsh completion function (`#compdef` first), for the dev shell's completion files (`completions`).";
            };
          };
        }
      );
      default = { };
      description = "The project's commands in the dev shell.";
    };
  };
  config.perSystem =
    {
      config,
      pkgs,
      moduleCheck,
      moduleFlake,
      system,
      ...
    }:
    let
      inherit (config.conventions) commands projectPath;
      quote = lib.escapeShellArg;
      # An installable's flake directory (relative to the project's) and
      # attribute.
      parseInstallable =
        name: cmd:
        let
          parts = lib.splitString "#" cmd.installable;
          attr = lib.last parts;
        in
        assert lib.assertMsg (
          lib.length parts == 2 && attr != ""
        ) "conventions.commands.${name}: `installable` is `#<attr>` or `<dir>#<attr>`";
        {
          flakeDir = lib.head parts;
          inherit attr;
        };
      wrapper =
        name: cmd:
        assert lib.assertMsg (
          (cmd.script == null) != (cmd.installable == null)
        ) "conventions.commands.${name}: give `script` or `installable`, not both";
        pkgs.writeShellApplication {
          inherit name;
          inherit (cmd) runtimeInputs;
          # commands/wrapper.sh with the command filled in.
          text =
            let
              project = if cmd.dir == "." then "$root" else "$root/${cmd.dir}";
              # An argument with `@project@`: double-quoted, the placeholder
              # expanded by the shell; the others as they are.
              arg =
                a:
                if lib.hasInfix "@project@" a then
                  ''"${lib.replaceStrings [ "@project@" ] [ project ] (lib.escape [ "\"" "\\" "$" "`" ] a)}"''
                else
                  quote a;
              command =
                if cmd.script != null then
                  ''"${project}/${cmd.script}"''
                else
                  let
                    inherit (parseInstallable name cmd) flakeDir attr;
                  in
                  # No dirty-tree warning: a jj workspace nearly always is.
                  ''nix run --option warn-dirty false "${project}${
                    lib.optionalString (flakeDir != "") "/${flakeDir}"
                  }#${attr}" --'';
            in
            builtins.replaceStrings
              [
                "@git@"
                "@projectSuffix@"
                "@command@"
                "@args@"
              ]
              [
                (lib.getExe pkgs.gitMinimal)
                (lib.optionalString (projectPath != "") "/${projectPath}")
                command
                (lib.concatMapStringsSep " " arg cmd.args)
              ]
              (builtins.readFile ./commands/wrapper.sh);
        };
      # A relative path without `.`, `..` and empty parts.
      normalize =
        path:
        lib.concatStringsSep "/" (
          lib.foldl' (
            parts: part:
            if part == "" || part == "." then
              parts
            else if part == ".." then
              assert lib.assertMsg (parts != [ ]) "conventions.commands: `${path}` leaves the repository";
              lib.init parts
            else
              parts ++ [ part ]
          ) [ ] (lib.splitString "/" path)
        );
      installableOf =
        name: cmd:
        let
          inherit (parseInstallable name cmd) flakeDir attr;
        in
        {
          flake = normalize "${projectPath}/${cmd.dir}/${flakeDir}";
          inherit attr;
        };
    in
    {
      commandInstallables = lib.mapAttrs installableOf (
        lib.filterAttrs (_: cmd: cmd.installable != null) commands
      );
      devshell.packages = lib.mapAttrsToList wrapper commands;
      devshell.commands = lib.mapAttrs (_: cmd: cmd.help) commands;
      conventions.completions.files = lib.mapAttrs (_: cmd: cmd.completion) (
        lib.filterAttrs (_: cmd: cmd.completion != null) commands
      );
      # The installables, by the repository's root: `dir` and the flake's
      # directory after the project's path, normalized; an installable
      # without `#` or one that leaves the repository fails.
      checks.module-commands-installables =
        let
          installables =
            projectPath: commands:
            (moduleFlake {
              name = "commands-installables";
              modules = [
                module
                {
                  perSystem.conventions = { inherit projectPath commands; };
                }
              ];
            }).commandInstallables.${system};
          fails = value: !(builtins.tryEval (builtins.deepSeq value value)).success;
          cases = [
            {
              got = installables "apps/project" {
                script.script = "hello.sh";
                script.help = "not built";
                own.installable = "nix#thing";
                own.help = "of the project's nix/";
                other.installable = "#tool";
                other.dir = "../other";
                other.help = "of another project";
              };
              want = {
                own = {
                  flake = "apps/project/nix";
                  attr = "thing";
                };
                other = {
                  flake = "apps/other";
                  attr = "tool";
                };
              };
            }
            {
              # A leading `./`, `dir = ".."`.
              got = installables "./apps/project" {
                up.installable = "#a";
                up.dir = "..";
                up.help = "of the parent";
              };
              want.up = {
                flake = "apps";
                attr = "a";
              };
            }
            {
              # The project is the repository.
              got = installables "" {
                root.installable = "#b";
                root.help = "of the root flake";
                sub.installable = "nix#c";
                sub.help = "of nix/";
              };
              want = {
                root = {
                  flake = "";
                  attr = "b";
                };
                sub = {
                  flake = "nix";
                  attr = "c";
                };
              };
            }
          ];
        in
        assert lib.all (
          c: lib.assertMsg (c.got == c.want) "commandInstallables: ${builtins.toJSON c.got}"
        ) cases;
        assert lib.assertMsg (fails (
          installables "" {
            bad.installable = "nix";
            bad.help = "no attribute";
          }
        )) "commandInstallables: an installable without `#` evaluated";
        assert lib.assertMsg (fails (
          installables "" {
            out.installable = "#x";
            out.dir = "..";
            out.help = "outside";
          }
        )) "commandInstallables: an installable outside the repository evaluated";
        pkgs.runCommand "module-check-commands-installables" { } "touch $out";
      checks.module-commands = moduleCheck {
        name = "commands";
        modules = [
          module
          {
            # As fetched with `?dir=project/nix`.
            perSystem.conventions.projectPath = "project";
            perSystem.conventions.commands = {
              hello = {
                script = "tools/hello.sh";
                args = [
                  "--flag"
                  "@project@/data"
                ];
                help = "says hello";
                runtimeInputs = [ pkgs.hello ];
              };
              other = {
                script = "hello.sh";
                dir = "../other";
                help = "another project's";
              };
              built = {
                installable = "nix#thing";
                help = "a flake output";
                completion = pkgs.writeText "_built" "#compdef built\n_files\n";
              };
            };
          }
        ];
        script = ''
          mkdir -p project/tools project/sub other
          printf '#!/bin/sh\necho "hello $*"\n' > project/tools/hello.sh
          printf '#!/bin/sh\necho "other $*"\n' > other/hello.sh
          chmod +x project/tools/hello.sh other/hello.sh

          # In the shell: the project from CONVENTIONS_PROJECT_ROOT, from any
          # directory; `dir` reaches another project; runtimeInputs on PATH.
          export CONVENTIONS_PROJECT_ROOT=$PWD/project
          cd project/sub
          [ "$(hello a b)" = "hello --flag $CONVENTIONS_PROJECT_ROOT/data a b" ]
          [ "$(other x)" = "other x" ]
          printf '#!/bin/sh\ncommand -v hello\n' > ../tools/hello.sh
          hello | grep -q ${pkgs.hello}

          # Without it, the repository's root plus the project's path.
          unset CONVENTIONS_PROJECT_ROOT
          cd "$TMPDIR"
          ${lib.getExe pkgs.gitMinimal} init --quiet .
          printf '#!/bin/sh\necho "hello $*"\n' > project/tools/hello.sh
          cd project/sub
          [ "$(hello c)" = "hello --flag $TMPDIR/project/data c" ]

          # `menu` lists them with their help.
          menu | grep -q 'hello  *says hello'
          menu | grep -q 'built  *a flake output'
          # The built command runs `nix run` on the project's nix/ flake.
          grep -q 'nix run --option warn-dirty false "\$root/nix#thing"' "$(command -v built)"
          # Its completion file is in the shell's completions package.
          for d in ''${XDG_DATA_DIRS//:/ }; do
            if [ -f "$d/zsh/site-functions/_built" ]; then found=$d; fi
          done
          [ -n "''${found-}" ]
        '';
      };
    };
}
