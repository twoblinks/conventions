# The shell prompt (nix/prompt/): nixosModules.prompt, darwinModules.prompt,
# packages.prompt, overlays.prompt and its checks.
{
  inputs,
  lib,
  flake-parts-lib,
  ...
}:
{
  config.flake.nixosModules.prompt = ../prompt/nixos.nix;
  config.flake.darwinModules.prompt = ../prompt/darwin.nix;
  # pkgs.prompt, built with the consumer's nixpkgs, e.g. for container images.
  config.flake.overlays.prompt = final: _: {
    prompt = final.callPackage ../prompt/package.nix { };
  };

  options.perSystem = flake-parts-lib.mkPerSystemOption {
    options.conventions.prompt.enable = lib.mkEnableOption "the prompt package and its checks" // {
      default = true;
    };
  };

  config.perSystem =
    { config, pkgs, ... }:
    let
      prompt = pkgs.callPackage ../prompt/package.nix { };
    in
    lib.mkIf config.conventions.prompt.enable {
      packages.prompt = prompt;
      checks = {
        prompt = pkgs.callPackage ../checks/prompt.nix { inherit prompt; };
      }
      # A NixOS system needs Linux packages.
      // lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
        # The module puts init.sh into the shells' startup files.
        prompt-nixos =
          let
            nixos = inputs.nixpkgs.lib.nixosSystem {
              modules = [
                ../prompt/nixos.nix
                {
                  nixpkgs.pkgs = pkgs;
                  # Only evaluated, never booted: as a container, the system
                  # needs no boot loader or file systems to pass evaluation.
                  boot.isContainer = true;
                  system.stateVersion = "26.05";
                  programs.zsh.enable = true;
                  conventions.prompt.location = "dedicated";
                  conventions.prompt.platform = "host";
                }
              ];
            };
            # hasInfix matches with a regular expression, and Nix refuses
            # regular expressions that contain store paths. The comparison
            # only needs the text.
            init = builtins.unsafeDiscardStringContext nixos.config.conventions.prompt.init;
            etc = nixos.config.environment.etc;
          in
          assert lib.hasInfix init etc.bashrc.text;
          assert lib.hasInfix init etc.zshrc.text;
          pkgs.writeText "prompt-nixos" init;
      };
    };
}
