# NixOS and nix-darwin: Neovim for every user.
{ config, lib, ... }:
let
  cfg = config.conventions.neovim;
in
{
  imports = [ ./options.nix ];
  config = lib.mkIf cfg.enable {
    environment.systemPackages = [ cfg.package ];
    environment.variables = lib.mkIf cfg.defaultEditor {
      EDITOR = "nvim";
      VISUAL = "nvim";
    };
  };
}
