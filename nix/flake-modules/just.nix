# just, with the standard recipes `fmt`, `lint`, `test` and `check` made
# from the shell's features: linked as `.direnv/standard.just` on entering
# the shell, which the project's `justfile` imports in its first line
# (`import? '.direnv/standard.just'`), before its own recipes. `menu` lists
# them all.
#
# - `fmt` reformats and `lint` checks what each feature's tools cover (nix:
#   nixfmt, deadnix; shell: shfmt, shellcheck; python: ruff; rust: cargo
#   fmt, clippy, cargo deny; workflows: zizmor), on the tracked
#   and untracked files under the project's directory that git does not
#   ignore. `test` runs the tests (rust: cargo test). Python and Rust lines
#   run only where a pyproject.toml or Cargo.toml is, the workflow lines
#   where .github is, so the same recipes serve every project.
# - `check` is the CI result on this machine: `check-flakes`, nix-fast-build
#   over the checks of the project's flakes (nix/ and, where there is one,
#   the project's own), for this system (`ciChecks` or `localChecks` where
#   a flake has `ciChecks`; x86_64-linux, CI's, where it has neither for
#   it); checks whose outputs a cache already has are neither built nor
#   downloaded. Tracked files only. `check-flakes --ci` builds what CI
#   builds.
#
# A project adds to a recipe with `conventions.just.recipes.<name>.commands`
# (its lines run after the features'), replaces a feature's lines with
# `conventions.just.<feature>.<recipe>`, and defines its own recipes in its
# justfile. A project that makes no use of a standard recipe leaves it: it
# is listed with nothing to do.
{
  core,
  module,
  nix,
  shell,
}:
{ lib, flake-parts-lib, ... }:
let
  inherit (lib) mkOption types;
  lines = mkOption {
    type = types.listOf types.str;
    default = [ ];
    description = "Lines of the recipe, each a shell command.";
  };
  # The project's files by git pathspecs (`*` also matches `/`), through
  # `project-files` below.
  xargs = patterns: command: "project-files ${patterns} | xargs -0 -r ${command}";
in
{
  key = "conventions/just";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption (
    { config, pkgs, ... }:
    let
      has = feature: config.conventions ? ${feature} && config.conventions.${feature}.enable;
      only = file: command: "test ! -e ${file} || { ${command}; }";
      recipe =
        name: description:
        mkOption {
          type = types.submodule {
            options = {
              description = mkOption {
                type = types.str;
                default = description;
                description = "The recipe's comment, which `just --list` shows.";
              };
              commands = lines;
            };
          };
          default = { };
          description = "The standard recipe `${name}`, after the features' lines.";
        };
    in
    {
      options.conventions.just = {
        enable = lib.mkEnableOption "just with the standard recipes" // {
          default = true;
        };
        recipes = {
          fmt = recipe "fmt" "Reformat the project's files";
          lint = recipe "lint" "Lint and check the formatting of the project's files";
          test = recipe "test" "Run the project's tests";
          check = recipe "check" "Build the project's flake checks as CI does (check-flakes; tracked files only)";
        };
        nix = {
          fmt = lines // {
            default = lib.optionals (has "nix") [
              (xargs "'*.nix' ':!*Cargo.nix'" "nixfmt")
            ];
          };
          lint = lines // {
            default = lib.optionals (has "nix") [
              (xargs "'*.nix' ':!*Cargo.nix'" "nixfmt --check")
              (xargs "'*.nix' ':!*Cargo.nix'" "deadnix --fail")
            ];
          };
        };
        shell = {
          fmt = lines // {
            default = lib.optionals (has "shell") [ (xargs "'*.sh'" "shfmt -w") ];
          };
          lint = lines // {
            default = lib.optionals (has "shell") [
              (xargs "'*.sh' '.envrc' '*/.envrc'" "shellcheck -s bash")
              (xargs "'*.sh'" "shfmt -d")
            ];
          };
        };
        python = {
          fmt = lines // {
            default = lib.optionals (has "python") [
              (only "pyproject.toml" "ruff check --fix . && ruff format .")
            ];
          };
          # ruff only: a project adds `ty check` once its Python is ty-clean
          # (`conventions.just.python.lint`).
          lint = lines // {
            default = lib.optionals (has "python") [
              (only "pyproject.toml" "ruff check . && ruff format --check .")
            ];
          };
        };
        rust = {
          fmt = lines // {
            default = lib.optionals (has "rust") [ (only "Cargo.toml" "cargo fmt") ];
          };
          lint = lines // {
            default = lib.optionals (has "rust") [
              (only "Cargo.toml" "cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo deny check")
            ];
          };
          test = lines // {
            default = lib.optionals (has "rust") [ (only "Cargo.toml" "cargo test") ];
          };
        };
        # zizmor, as the check `lint-workflows`; actionlint is in the shell
        # for a look by hand (its shellcheck findings are not enforced).
        workflows.lint = lines // {
          default = lib.optionals (has "workflows") [
            (only ".github" "zizmor --offline --no-progress --config ${../checks/zizmor.yml} .github")
          ];
        };
        package = mkOption {
          type = types.package;
          default = pkgs.just;
          defaultText = lib.literalExpression "pkgs.just";
          description = "Package providing just.";
        };
      };
    }
  );
  config.perSystem =
    {
      config,
      pkgs,
      moduleCheck,
      ...
    }:
    let
      cfg = config.conventions.just;
      inherit (config.conventions) src;
      features = [
        cfg.nix
        cfg.shell
        cfg.python
        cfg.rust
        cfg.workflows
      ];
      body = name: lib.concatMap (f: f.${name} or [ ]) features ++ cfg.recipes.${name}.commands;
      render = name: commands: ''
        # ${cfg.recipes.${name}.description}
        ${name}:
        ${lib.concatMapStrings (line: "    ${line}\n") commands}'';
      standard = pkgs.writeText "standard.just" ''
        # The standard recipes of the dev shell (the conventions' flake module
        # `just`), made from its features; the project's justfile imports it.
        # Edit the dev shell's modules, not this file.

        # A failing command in a pipeline fails the line (the settings apply
        # to the importing justfile too).
        set shell := ["bash", "-euo", "pipefail", "-c"]

        ${render "fmt" (body "fmt")}
        ${render "lint" (body "lint")}
        ${render "test" (body "test")}
        ${render "check" ([ "check-flakes" ] ++ cfg.recipes.check.commands)}'';
      # The recipes' file lists and `just check` (just/*.sh).
      projectFiles = pkgs.writeShellApplication {
        name = "project-files";
        runtimeInputs = [ pkgs.gitMinimal ];
        text = builtins.readFile ./just/project-files.sh;
      };
      checkFlakes = pkgs.writeShellApplication {
        name = "check-flakes";
        # nix-fast-build runs nix-eval-jobs from PATH; nixpkgs' 2.x leaves it out.
        runtimeInputs = [
          pkgs.nix-fast-build
          pkgs.nix-eval-jobs
          pkgs.gitMinimal
        ];
        text = builtins.readFile ./just/check-flakes.sh;
      };
      imports = "import? '.direnv/standard.just'";
    in
    lib.mkIf cfg.enable {
      devshell.packages = [
        cfg.package
        checkFlakes
        projectFiles
      ];
      devshell.commands = {
        check-flakes = "build the project's flake checks as CI does (nix-fast-build; `just check`)";
        project-files = "the project's files by git pathspec, NUL-separated (`project-files '*.nix' | xargs -0 ...`)";
      };
      devshell.env.CONVENTIONS_STANDARD_JUST = "${standard}";
      # Next to the project's justfile (core sets CONVENTIONS_PROJECT_ROOT).
      devshell.shellHook = ''
        mkdir -p "$CONVENTIONS_PROJECT_ROOT/.direnv" \
          && ln -sfn "$CONVENTIONS_STANDARD_JUST" "$CONVENTIONS_PROJECT_ROOT/.direnv/standard.just"
      '';
      # The project's justfile imports the standard recipes. Only where the
      # source is the project (with `path:./nix` it is nix/ alone).
      # Read while evaluating: `${src}/justfile` in the build would make all
      # of the project its input, so that it ran again for every file.
      checks =
        lib.optionalAttrs (src != null && builtins.pathExists "${src}/.envrc") {
          justfile =
            let
              file = "${src}/justfile";
              problem =
                if !builtins.pathExists file then
                  "no justfile: add one with the line  ${imports}"
                else if !lib.any (lib.hasPrefix imports) (lib.splitString "\n" (builtins.readFile file)) then
                  "the justfile lacks the line  ${imports}"
                else
                  null;
            in
            pkgs.runCommand "justfile" { } (
              if problem == null then
                ''touch "$out"''
              else
                ''
                  echo ${lib.escapeShellArg problem} >&2
                  exit 1
                ''
            );
        }
        // {
          module-just = moduleCheck {
            name = "just";
            modules = [
              module
              nix
              shell
            ];
            config.perSystem.conventions.just.recipes.lint.commands = [ "echo project-lint" ];
            script = ''
                  mkdir project && cd project
                  ${lib.getExe pkgs.gitMinimal} init --quiet .
                  printf '%s   # a comment\n' "${imports}" > justfile
                  printf '#!/bin/sh\necho "$1"\n' > ok.sh
                  printf '{ a, ... }:\n{\n  b = a;\n}\n' > ok.nix
                  printf 'echo bad\n' > bad.sh
                  mkdir -p .direnv && ln -sfn "$CONVENTIONS_STANDARD_JUST" .direnv/standard.just
                  # (just panics on a closed pipe: grep files, not pipes.)
                  just --list > list
                  grep -q 'fmt *# Reformat' list
                  grep -q 'check *# Build' list
                  just --show lint > lint
                  grep -q 'shellcheck' lint
                  grep -q 'echo project-lint' lint
                  # A git-ignored file is not linted, nor a tracked one that is
              # gone; a bad one fails lint; fmt fixes it.
              echo bad.sh > .gitignore
              printf 'echo bad\n' > gone.sh
              ${lib.getExe pkgs.gitMinimal} add gone.sh
              rm gone.sh
              just lint > out 2> /dev/null
              grep -q project-lint out
                  printf '   echo "x"\n' > ugly.sh
                  ! just lint > /dev/null 2>&1
                  just fmt
                  just lint > /dev/null
                  [ "$(cat ugly.sh)" = 'echo "x"' ]
                  menu > menu.out
                  grep -q '^Recipes of the justfile' menu.out
                  grep -q 'check-flakes' menu.out
                  grep -q 'lint  *Lint' menu.out
            '';
          };
        };
    };
}
