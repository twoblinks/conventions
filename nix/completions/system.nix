# NixOS and nix-darwin: the completion hook in every user's interactive zsh.
{ config, lib, ... }:
{
  imports = [ ./options.nix ];
  config = lib.mkIf config.conventions.completions.enable {
    environment.interactiveShellInit = ''
      if [ -n "''${ZSH_VERSION-}" ]; then . ${./shell.zsh}; fi
    '';
  };
}
