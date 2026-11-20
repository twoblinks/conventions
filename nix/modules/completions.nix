# zsh completion for dev shell commands (nix/completions, docs/completions.md):
# nixosModules.completions, darwinModules.completions and
# homeModules.completions source the hook; the check runs it in a bare zsh.
{ ... }:
{
  flake.nixosModules.completions = ../completions/system.nix;
  flake.darwinModules.completions = ../completions/system.nix;
  flake.homeModules.completions = ../completions/home.nix;

  perSystem =
    { pkgs, ... }:
    {
      checks.completions-hook =
        pkgs.runCommand "completions-hook"
          {
            nativeBuildInputs = [ pkgs.zsh ];
            SHELL_ZSH = ../completions/shell.zsh;
          }
          ''
            export HOME=$TMPDIR
            cd "$TMPDIR"
            bash ${../completions/check.sh}
            touch "$out"
          '';
    };
}
