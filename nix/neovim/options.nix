# Options shared by the NixOS, nix-darwin and Home Manager modules.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.conventions.neovim;
  language =
    tools:
    lib.mkEnableOption "${tools} in Neovim, used where a dev shell has none"
    // {
      default = cfg.full;
      defaultText = lib.literalExpression "config.conventions.neovim.full";
    };
in
{
  options.conventions.neovim = {
    enable = lib.mkEnableOption "Neovim with the config of the conventions flake" // {
      default = true;
    };
    defaultEditor = lib.mkEnableOption "Neovim as `EDITOR` and `VISUAL`" // {
      default = true;
    };
    vimAlias = lib.mkEnableOption "`vi` and `vim` commands that start Neovim";
    full = lib.mkEnableOption ''
      the language servers and formatters of all languages, for developer
      machines. Without, Neovim has the config and the tree-sitter
      grammars, and uses the servers and formatters of a dev shell
    '';
    languages = {
      nix.enable = language "nixd and nixfmt";
      rust.enable = language "rust-analyzer";
      python.enable = language "ty and ruff";
      starlark.enable = language "starpls";
      markdown.enable = language "marksman";
    };
    package = lib.mkOption {
      type = lib.types.package;
      default = pkgs.callPackage ./package.nix {
        inherit (cfg) vimAlias;
        languages = lib.attrNames (lib.filterAttrs (_: language: language.enable) cfg.languages);
      };
      defaultText = lib.literalMD "Neovim with the tools of the enabled languages";
      description = "The Neovim package.";
    };
  };
}
