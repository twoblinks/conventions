# Dev shell of this repo. The `conventions` tool is developed with cargo in
# tools/, so the packaged command is off here; tofu-sops with uv.
{ inputs, ... }:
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
      # The dev shell's crate2nix (packages.crate2nix) writes Cargo.nix
      # with the setting: fail on one without it.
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
      # crate2nix built from the locked source of the `crate2nix` input,
      # whose Nix library (pkgs.cargoNixLib, pkgs.crate2nixConfigLib) reads
      # the Cargo.nix it writes, with this flake's nixpkgs (crate2nix's own
      # default.nix, as its flake builds it). Its wrapper puts cargo, nix and
      # nix-prefetch-git on crate2nix's PATH (after the caller's) and, on
      # Linux only, patchelfs libsecret into the binary, so all of them are
      # in its closure: cargo is overlays.rust's rustToolchain, the one the
      # crates build with, rather than a second rustc and LLVM from nixpkgs.
      # For repositories that use the conventions, whose dev shells run it
      # with `nix run` (`<conventions>/nix#crate2nix`), built on first use
      # and not part of the shell.
      packages.crate2nix = pkgs.callPackage "${inputs.crate2nix}/crate2nix/default.nix" {
        cargo = (pkgs.extend inputs.self.overlays.rust).rustToolchain;
      };
      # A check of every system, so that a CI that builds a system's checks
      # puts it in the binary cache for the shells' `nix run`; on a system
      # whose checks no CI builds, the first `nix run` builds it.
      checks.crate2nix = config.packages.crate2nix;
      devshell.commands.crate2nix = "crate2nix at the `crate2nix` input, built on first use: `crate2nix generate` after a change to Cargo.lock";
      devshell.packages = [
        # `crate2nix generate` after a change to Cargo.lock (crate2nix.sh):
        # packages.crate2nix of this checkout, run with `nix run`.
        (pkgs.writeShellApplication {
          name = "crate2nix";
          text = builtins.readFile ./crate2nix.sh;
        })
        # For the conventions tool's tests.
        pkgs.direnv
        pkgs.git
      ];
    };
}
