# Home Manager: the completion hook in the user's zsh.
{ config, lib, ... }:
{
  imports = [ ./options.nix ];
  config = lib.mkIf config.conventions.completions.enable {
    programs.zsh.initContent = ". ${./shell.zsh}";
  };
}
