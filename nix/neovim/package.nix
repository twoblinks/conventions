# Neovim with the config in init.lua, its plugins, tree-sitter grammars and
# language servers. The servers and formatters come after PATH, so those of
# a dev shell win: rust-analyzer, ruff and ty in the project's versions.
{
  lib,
  wrapNeovimUnstable,
  neovim-unwrapped,
  vimPlugins,
  direnv,
  nixd,
  nixfmt,
  rust-analyzer,
  ruff,
  ty,
  starpls,
  marksman,
  # The languages whose servers and formatters come with the package.
  languages ? [ ],
  # `vi` and `vim` commands.
  vimAlias ? false,
}:
let
  # Per language: tree-sitter grammars and the tools on PATH. rustfmt and
  # clippy come from the project's toolchain, through rust-analyzer.
  support = {
    nix = {
      grammars = p: [ p.nix ];
      tools = [
        nixd
        nixfmt
      ];
    };
    rust = {
      grammars = p: [ p.rust ];
      tools = [ rust-analyzer ];
    };
    python = {
      grammars = p: [ p.python ];
      tools = [
        ruff
        ty
      ];
    };
    starlark = {
      grammars = p: [ p.starlark ];
      tools = [ starpls ];
    };
    markdown = {
      grammars = p: [
        p.markdown
        p.markdown_inline
      ];
      tools = [ marksman ];
    };
  };
  bundled = lib.attrValues (lib.filterAttrs (name: _: lib.elem name languages) support);

  treesitter = vimPlugins.nvim-treesitter.withPlugins (
    p:
    [
      p.bash
      p.diff
      p.gitcommit
      p.jjdescription
      p.json
      p.lua
      p.query
      p.toml
      p.vim
      p.vimdoc
      p.yaml
    ]
    ++ lib.concatMap (language: language.grammars p) (lib.attrValues support)
  );
in
assert lib.all (name: lib.assertOneOf "language" name (lib.attrNames support)) languages;
wrapNeovimUnstable neovim-unwrapped {
  inherit vimAlias;
  viAlias = vimAlias;
  plugins = with vimPlugins; [
    blink-cmp
    conform-nvim
    direnv-vim
    lush-nvim
    nvim-lspconfig
    treesitter
    zenbones-nvim
  ];
  luaRcContent = builtins.readFile ./init.lua;
  wrapperArgs = [
    "--suffix"
    "PATH"
    ":"
    (lib.makeBinPath ([ direnv ] ++ lib.concatMap (language: language.tools) bundled))
  ];
}
