# Nix tooling: formatter, dead-code finder, language server, and
# `flake-update` (all flake.locks of the repository, through a pull request;
# needs gh, which the shell also has; built on first use, run-stub.nix).
# With a source (`conventions.src`), the check `lint-nix` runs nixfmt and
# deadnix on it.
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
  key = "conventions/nix";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption (
    { pkgs, system, ... }:
    {
      options.conventions.nix = {
        enable = lib.mkEnableOption "Nix tooling (nixfmt, deadnix, nil, flake-update, gh)" // {
          default = true;
        };
        flakeUpdate = lib.mkOption {
          type = lib.types.package;
          default = runStub {
            inherit pkgs system;
            attr = "flake-update";
          };
          defaultText = lib.literalMD "`flake-update` of the conventions flake, built on first use (run-stub.nix)";
          description = "Package providing the flake-update command.";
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
      ...
    }:
    let
      inherit (config.conventions) src;
      cfg = config.conventions.nix;
      jujutsu = conventions.packages.${system}.jujutsu or pkgs.jujutsu;
      flakeUpdate = pkgs.callPackage ../flake-update/package.nix { inherit jujutsu; };
    in
    lib.mkIf cfg.enable {
      devshell.packages = [
        pkgs.nixfmt
        pkgs.deadnix
        pkgs.nil
        cfg.flakeUpdate
        pkgs.gh
      ];
      devshell.commands.flake-update = "update every flake.lock, merged through a pull request";
      checks.lint-nix = lib.mkIf (src != null) (pkgs.callPackage ../checks/lint-nix.nix { inherit src; });
      # With the built command: a stub cannot `nix run` in the sandbox, whose
      # `nix` the script replaces.
      checks.module-nix = moduleCheck {
        name = "nix";
        modules = [ module ];
        config.perSystem.conventions.nix.flakeUpdate = flakeUpdate;
        script = ''
          printf '{ a, ... }:\n{\n  b = a;\n}\n' > ok.nix
          nixfmt --check ok.nix
          deadnix --fail ok.nix
          nil --version

          # flake-update finds the locks and evaluates the flakes; nix is a
          # stub that logs the first line of its arguments.
          mkdir -p repo/nix repo/other stub
          cd repo
          git=${lib.getExe pkgs.git}
          $git init --quiet
          touch flake.nix flake.lock nix/flake.nix nix/flake.lock other/flake.lock
          $git add .
          printf '#!/bin/sh\necho "$*" | head -n 1 >> %s/nix.log\n' "$PWD/.." > ../stub/nix
          chmod +x ../stub/nix
          PATH="$PWD/../stub:$PATH" flake-update --no-pr
          root="git+file:$(pwd -P)"
          cat > ../expected.log <<EOF
          flake update --flake $root?shallow=1
          flake update --flake $root?shallow=1&dir=nix
          eval --json --impure --expr let
          flake check --no-build --all-systems $root?shallow=1
          eval --json --impure --expr let
          flake check --no-build --all-systems $root?shallow=1&dir=nix
          EOF
          diff -u ../expected.log ../nix.log

          # In a colocated jj workspace (`.git` is a file), nix gets the
          # workspace itself.
          jj=${lib.getExe jujutsu}
          # jj runs git to add the workspace's git worktree.
          export PATH="${lib.getBin pkgs.git}/bin:$PATH"
          export JJ_CONFIG="$TMPDIR/jj.toml"
          printf '[user]\nname = "t"\nemail = "t@example.com"\n' > "$JJ_CONFIG"
          $jj git init --colocate .
          $jj commit -m init
          $jj workspace add ../ws
          cd ../ws
          [ -f .git ]
          rm ../nix.log
          PATH="$PWD/../stub:$PATH" flake-update --no-pr
          root="git+file:$(pwd -P)"
          [ "$(grep -c "^flake update --flake $root?shallow=1" ../nix.log)" = 2 ]
          [ "$(grep -c "^flake check --no-build --all-systems $root?shallow=1" ../nix.log)" = 2 ]
        '';
      };
    };
}
