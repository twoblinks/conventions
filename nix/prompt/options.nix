# Options shared by the NixOS and nix-darwin modules.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.conventions.prompt;
in
{
  options.conventions.prompt = {
    enable = lib.mkEnableOption "the starship prompt of the conventions flake" // {
      default = true;
    };
    location = lib.mkOption {
      type = lib.types.enum [
        "local"
        "dedicated"
        "cloud"
      ];
      # No defaults here and for platform: a wrong guess would show the
      # wrong kind of machine.
      description = ''
        Where the machine runs: at hand, on rented hardware, or in a cloud.
        Sets the colour and the leading symbol. Required. `MACHINE_LOCATION`
        in the environment overrides it.
      '';
    };
    platform = lib.mkOption {
      type = lib.types.enum [
        "host"
        "vm"
      ];
      description = "Whether the machine is a VM. Required. Kubernetes pods are detected by themselves.";
    };
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ./package.nix { inherit (cfg) location platform; };
      defaultText = lib.literalExpression "the prompt package for `location` and `platform`";
      description = "The prompt package; its share/prompt/init.sh is sourced by the shells.";
    };
    init = lib.mkOption {
      type = lib.types.lines;
      readOnly = true;
      default = ". ${cfg.package}/share/prompt/init.sh";
      description = "Shell code that starts the prompt.";
    };
  };
}
