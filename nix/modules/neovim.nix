# Neovim (nix/neovim/): nixosModules.neovim, darwinModules.neovim,
# homeModules.neovim, packages.neovim (base) and neovim-full,
# overlays.neovim and its checks.
{ lib, flake-parts-lib, ... }:
{
  config.flake.nixosModules.neovim = ../neovim/system.nix;
  config.flake.darwinModules.neovim = ../neovim/system.nix;
  config.flake.homeModules.neovim = ../neovim/home.nix;
  # pkgs.conventions-neovim, built with the consumer's nixpkgs; the tools of
  # languages with `.override { languages = [ "nix" ]; }`.
  config.flake.overlays.neovim = final: _: {
    conventions-neovim = final.callPackage ../neovim/package.nix { };
  };

  options.perSystem = flake-parts-lib.mkPerSystemOption {
    options.conventions.neovim.enable = lib.mkEnableOption "the Neovim packages and their checks" // {
      default = true;
    };
  };

  config.perSystem =
    { config, pkgs, ... }:
    let
      neovim = pkgs.callPackage ../neovim/package.nix { };
      neovim-full = neovim.override {
        languages = [
          "nix"
          "rust"
          "python"
          "starlark"
          "markdown"
        ];
      };
    in
    lib.mkIf config.conventions.neovim.enable {
      packages = { inherit neovim neovim-full; };
      checks.neovim = pkgs.callPackage ../checks/neovim.nix { inherit neovim neovim-full; };
      checks.neovim-modules =
        let
          # The modules with only the options they set, as stubs (null:
          # not set).
          eval =
            file: settings: stubs:
            (lib.evalModules {
              modules = [
                file
                settings
                {
                  options = lib.foldl' lib.recursiveUpdate { } (
                    map (
                      option:
                      lib.setAttrByPath option (
                        lib.mkOption {
                          type = lib.types.anything;
                          default = null;
                        }
                      )
                    ) stubs
                  );
                  config._module.args.pkgs = pkgs;
                }
              ];
            }).config;
          system = eval ../neovim/system.nix { conventions.neovim.full = true; } [
            [
              "environment"
              "systemPackages"
            ]
            [
              "environment"
              "variables"
            ]
          ];
          home =
            eval ../neovim/home.nix
              {
                conventions.neovim.defaultEditor = false;
                conventions.neovim.languages.python.enable = true;
              }
              [
                [
                  "home"
                  "packages"
                ]
                [
                  "home"
                  "sessionVariables"
                ]
              ];
        in
        assert system.environment.variables.EDITOR == "nvim";
        assert system.environment.systemPackages == [ neovim-full ];
        assert home.home.sessionVariables == null;
        assert
          home.home.packages == [
            (neovim.override { languages = [ "python" ]; })
          ];
        pkgs.writeText "neovim-modules" "";
    };
}
