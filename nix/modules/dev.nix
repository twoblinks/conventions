# Dev shell of this repo. The `conventions` tool is developed with cargo in
# tools/, so the packaged command is off here; tofu-sops with uv.
{
  perSystem =
    {
      config,
      lib,
      pkgs,
      ...
    }:
    {
      conventions.tools.enable = false;
      # The dev shell's crate2nix writes Cargo.nix with the argument
      # (crate2nix.sh): fail on one without it.
      conventions.rust.workspace.featureUnification = "workspace";
      # No dev container for this repository; the module's checks still run.
      conventions.devcontainer.enable = false;
      # No web UI here either; the module's check still runs.
      conventions.web-ui.enable = false;
      # tofu-sops is built from tools/, which path:./nix (.envrc) lacks; with
      # the whole repository (CI), the module and its check are on.
      conventions.tofu.enable = lib.mkDefault (config.packages ? tofu-sops);
      # `nix run 'git+ssh://...?dir=nix#flake-update'` without a dev shell.
      packages.flake-update = pkgs.callPackage ../flake-update/package.nix {
        jujutsu = config.packages.jujutsu;
      };
      # The Python here is ty-clean: `just lint` type-checks it too.
      conventions.just.python.lint = [ "ruff check . && ruff format --check . && ty check" ];
      devshell.packages = [
        # `crate2nix generate` after a change to Cargo.lock (crate2nix.sh).
        # Pinned here rather than as a flake input, which would lock
        # crate2nix's own inputs too. TODO: back to pkgs.crate2nix once
        # nixpkgs ships a crate2nix release whose Cargo.nix takes
        # `featureUnification`.
        (pkgs.writeShellApplication {
          name = "crate2nix";
          text =
            builtins.replaceStrings
              [ "@ref@" ]
              [ (lib.escapeShellArg "github:nix-community/crate2nix/4de4bb92dd32f330d0066a43cad3cfc44b4d6382") ]
              (builtins.readFile ./crate2nix.sh);
        })
        # For the conventions tool's tests.
        pkgs.direnv
        pkgs.git
      ];
    };
}
