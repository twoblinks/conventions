# Home Manager: jj and the aliases in ~/.config/jj/conf.d, next to the user's own
# config.toml. The shell functions for bash and zsh, their completion, and
# `asession`.
{ config, lib, ... }:
let
  cfg = config.conventions.jj;
in
{
  imports = [ ./options.nix ];
  config = lib.mkIf cfg.enable {
    home.packages =
      lib.optional (cfg.jujutsu != null) cfg.jujutsu
      ++ lib.optional cfg.asession.enable cfg.asession.package;
    xdg.configFile."jj/conf.d/conventions.toml".source = cfg.configFile;
    home.sessionVariables = lib.optionalAttrs (cfg.branchPrefix != null) {
      CONVENTIONS_BRANCH_PREFIX = cfg.branchPrefix;
    };
    programs.bash.initExtra = lib.mkIf cfg.shellIntegration ''
      . ${./shell.sh}
      . ${./shell.bash}
    '';
    programs.zsh.initContent = lib.mkIf cfg.shellIntegration ''
      . ${./shell.sh}
      . ${./shell.zsh}
    '';
  };
}
