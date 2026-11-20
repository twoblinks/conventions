# NixOS: the prompt in bash and zsh, for every user.
{ config, lib, ... }:
let
  cfg = config.conventions.prompt;
in
{
  imports = [ ./options.nix ];
  config = lib.mkIf cfg.enable {
    programs.bash.promptInit = cfg.init;
    programs.zsh.promptInit = cfg.init;
  };
}
