# Starts the full Neovim headless on files with errors and bad formatting:
# diagnostics of the language servers, formatting on save (neovim.lua). The
# base Neovim, without servers and formatters, only cleans up.
{
  runCommand,
  neovim,
  neovim-full,
}:
runCommand "neovim-check" { } ''
  export HOME=$TMPDIR
  cd "$TMPDIR"
  printf '{ a = 1;\n' > bad.nix
  printf '{a=1;}\n' > f.nix
  printf 'import os\n\nx: int = "s"\n' > bad.py
  printf 'import sys\nimport os\nx=[1,2 ,3]\nprint(os, sys)\n' > f.py
  printf 'def f(:\n    pass\n' > bad.star
  printf 'foo(name = "x")\n' > BUILD.bazel
  printf '# T\n' > f.md
  printf 'a  \nb\t\n\n\n' > f.txt

  ${neovim-full}/bin/nvim --headless -c 'luafile ${./neovim.lua}'
  printf '{ a = 1; }\n' | diff - f.nix
  printf 'import os\nimport sys\n\nx = [1, 2, 3]\nprint(os, sys)\n' | diff - f.py
  printf 'a\nb\n' | diff - f.txt

  printf '{a=1;}  \n\n' > base.nix
  ${neovim}/bin/nvim --headless base.nix \
    -c 'lua if vim.fn.executable("nixd") == 1 or vim.v.errmsg ~= "" then vim.cmd.cquit(1) end' \
    -c 'lua if not vim.treesitter.highlighter.active[vim.fn.bufnr()] then vim.cmd.cquit(1) end' \
    -c 'w' -c 'qa!'
  printf '{a=1;}\n' | diff - base.nix

  aliases=${neovim.override { vimAlias = true; }}/bin
  test -x $aliases/vi
  test -x $aliases/vim
  touch $out
''
