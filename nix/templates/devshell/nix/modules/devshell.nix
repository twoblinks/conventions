# Features from the conventions flake: jj, just, nix, shell (also: commands,
# python, rust, tofu, tools, web-ui, workflows; skill nix-devshell). Each adds
# to the default dev shell and has an enable option; disable one locally in e.g.
# jj-local.nix:
#   { perSystem.conventions.jj.enable = false; }
{ inputs, ... }:
{
  imports = with inputs.conventions.flakeModules; [
    jj
    just
    nix
    shell
  ];
}
