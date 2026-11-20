# Flake outputs for modules that flake-parts does not declare, so that
# several feature modules can add to them.
{ lib, flake-parts-lib, ... }:
let
  modules =
    kind:
    lib.mkOption {
      type = lib.types.lazyAttrsOf lib.types.deferredModule;
      default = { };
      description = "${kind} modules.";
    };
in
{
  options.flake = flake-parts-lib.mkSubmoduleOptions {
    darwinModules = modules "nix-darwin";
    homeModules = modules "Home Manager";
  };
}
