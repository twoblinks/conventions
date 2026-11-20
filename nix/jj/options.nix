# Options shared by the NixOS, nix-darwin and Home Manager modules.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.conventions.jj;
in
{
  options.conventions.jj = {
    enable = lib.mkEnableOption "the jj aliases of the conventions flake" // {
      default = true;
    };
    shellIntegration =
      lib.mkEnableOption "the `jj` and `jt` shell functions for bash and zsh, which change to the workspace of `jj wt` and `jj wr`, and the completion of their names"
      // {
        default = true;
      };
    asession = {
      enable =
        lib.mkEnableOption "the command `asession NAME [AGENT]`: to the tmux window or iTerm2 tab NAME, or a new one that runs `jt NAME` and the agent (default `claude`), with its zsh completion"
        // {
          default = cfg.shellIntegration;
          defaultText = lib.literalExpression "config.conventions.jj.shellIntegration";
        };
      package = lib.mkOption {
        type = lib.types.package;
        description = "The asession package.";
      };
    };
    branchPrefix = lib.mkOption {
      type = lib.types.nullOr lib.types.str;
      default = null;
      example = "jdoe/";
      description = "Prefix of the names of new branches, as CONVENTIONS_BRANCH_PREFIX: `jj pr` and agents (rule `pull-requests`) put it in front, and so does `jj git push -c` (jj's `templates.git_push_bookmark` in `configFile`). For repositories whose CI trusts a person's own branches.";
    };
    package = lib.mkOption {
      type = lib.types.package;
      description = "The jjx package that the aliases run.";
    };
    jujutsu = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = null;
      description = "jj itself, installed with the aliases (the flake's modules: its latest release). `null` leaves jj to the rest of the configuration.";
    };
    configFile = lib.mkOption {
      type = lib.types.path;
      readOnly = true;
      default = pkgs.callPackage ./config.nix {
        jjx = cfg.package;
        inherit (cfg) branchPrefix;
      };
      defaultText = lib.literalMD "the aliases (and with `branchPrefix` the push bookmarks' names) as TOML";
      description = "The jj config file with the aliases and, with `branchPrefix`, `templates.git_push_bookmark`, linked into a `jj/conf.d` directory.";
    };
  };
}
