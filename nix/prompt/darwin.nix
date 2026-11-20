# nix-darwin: the prompt in zsh, for every user, with a Nerd Font for its
# symbols and iTerm2's shell integration.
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
  imports = [ ./options.nix ];

  options.conventions.prompt = {
    font = lib.mkOption {
      type = lib.types.nullOr lib.types.package;
      default = pkgs.nerd-fonts.meslo-lg;
      defaultText = lib.literalExpression "pkgs.nerd-fonts.meslo-lg";
      description = ''
        A font with the prompt's symbols, installed for the terminals; select
        it there (default: "MesloLGS Nerd Font Mono"). The symbols need
        Nerd Fonts 3: older patched fonts such as "MesloLGS NF" lack them.
        `null` installs none.
      '';
    };
    iterm2.enable = lib.mkEnableOption "iTerm2's shell integration in zsh" // {
      default = true;
    };
  };

  config = lib.mkIf cfg.enable {
    fonts.packages = lib.optional (cfg.font != null) cfg.font;

    programs.zsh.promptInit = lib.mkMerge [
      cfg.init
      # From the app, so it matches its version: marks each prompt and
      # command output (Cmd-Shift-A selects the last output). After the
      # prompt, which it wraps; it does nothing in other terminals.
      #
      # The script skips tmux unless the variable is set. With it, iTerm2
      # gets the marks in tmux integration (tmux -CC), and plain tmux (3.4
      # and later) uses them for next-prompt and previous-prompt in copy
      # mode. Set to the empty string, it keeps the script out of tmux.
      (lib.mkIf cfg.iterm2.enable (
        lib.mkAfter ''
          ITERM_ENABLE_SHELL_INTEGRATION_WITH_TMUX=''${ITERM_ENABLE_SHELL_INTEGRATION_WITH_TMUX-1}
          if [[ -r /Applications/iTerm.app/Contents/Resources/iterm2_shell_integration.zsh ]]; then
            source /Applications/iTerm.app/Contents/Resources/iterm2_shell_integration.zsh
          fi
        ''
      ))
    ];
  };
}
