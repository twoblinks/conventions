# Home Manager: Neovim for one user.
{ config, lib, ... }:
let
  cfg = config.conventions.neovim;
in
{
  imports = [ ./options.nix ];
  config = lib.mkIf cfg.enable {
    home.packages = [ cfg.package ];
    home.sessionVariables = lib.mkIf cfg.defaultEditor {
      EDITOR = "nvim";
      VISUAL = "nvim";
    };
  };
}
