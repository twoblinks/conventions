# NixOS and nix-darwin: jj and the aliases in /etc/jj/conf.d, for every
# user. User configs override them. The shell functions for bash and zsh, their
# completion, and `asession`: in the system profile, an older shell finds it
# after its dev shell's store paths are collected.
{ config, lib, ... }:
let
  cfg = config.conventions.jj;
in
{
  imports = [ ./options.nix ];
  config = lib.mkIf cfg.enable {
    environment.systemPackages =
      lib.optional (cfg.jujutsu != null) cfg.jujutsu
      ++ lib.optional cfg.asession.enable cfg.asession.package;
    environment.etc."jj/conf.d/conventions.toml".source = cfg.configFile;
    environment.variables = lib.optionalAttrs (cfg.branchPrefix != null) {
      CONVENTIONS_BRANCH_PREFIX = cfg.branchPrefix;
    };
    environment.interactiveShellInit = lib.mkIf cfg.shellIntegration ''
      . ${./shell.sh}
      if [ -n "''${ZSH_VERSION-}" ]; then . ${./shell.zsh}; fi
      if [ -n "''${BASH_VERSION-}" ]; then . ${./shell.bash}; fi
    '';
  };
}
