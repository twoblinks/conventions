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
        pkgs.crate2nix
        # For the conventions tool's tests.
        pkgs.direnv
        pkgs.git
      ];
    };
}
