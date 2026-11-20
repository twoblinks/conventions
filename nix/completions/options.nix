# Options shared by the NixOS, nix-darwin and Home Manager modules.
{ lib, ... }:
{
  options.conventions.completions.enable =
    lib.mkEnableOption "zsh completion for the commands of dev shells that direnv loads (shell.zsh)"
    // {
      default = true;
    };
}
