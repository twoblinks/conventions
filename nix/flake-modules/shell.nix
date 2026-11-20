# Shell script linting and formatting. With a source (`conventions.src`), the
# check `lint-shell` runs shellcheck and shfmt on it.
{ core, module, ... }:
{ lib, flake-parts-lib, ... }:
{
  key = "conventions/shell";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption {
    options.conventions.shell.enable = lib.mkEnableOption "shell tooling (shellcheck, shfmt)" // {
      default = true;
    };
  };
  config.perSystem =
    {
      config,
      pkgs,
      moduleCheck,
      ...
    }:
    let
      inherit (config.conventions) src;
    in
    lib.mkIf config.conventions.shell.enable {
      devshell.packages = [
        pkgs.shellcheck
        pkgs.shfmt
      ];
      checks.lint-shell = lib.mkIf (src != null) (
        pkgs.callPackage ../checks/lint-shell.nix { inherit src; }
      );
      checks.module-shell = moduleCheck {
        name = "shell";
        modules = [ module ];
        script = ''
          printf '#!/bin/sh\necho "$1"\n' > ok.sh
          shellcheck ok.sh
          shfmt -d ok.sh
        '';
      };
    };
}
