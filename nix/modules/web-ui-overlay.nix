# overlays.web-ui: pkgs.buildWebUi (flake-modules/web-ui/package.nix), a
# web UI built with npm and its lint and license checks, for flakes that
# do not use flakeModules.web-ui.
{
  config.flake.overlays.web-ui = final: _: {
    buildWebUi = final.callPackage ../flake-modules/web-ui/package.nix { };
  };
}
