# Neovim

Neovim for the terminal, from `nix/neovim/`: muted colours, clear
diagnostics, language servers and formatting on save. It starts in about
50 ms; nothing is downloaded at runtime.

Two builds, with the same config:

- **Base** (servers): plugins and the tree-sitter grammars of all
  languages. It uses the language servers and formatters it finds on
  `PATH`, from a dev shell; without them it highlights and cleans up.
- **Full** (developer machines): also bundles the servers and formatters,
  per language. About 600 MiB more on macOS; marksman alone needs .NET.

## Languages

| Language | Server | On save |
|---|---|---|
| Nix | nixd | nixfmt |
| Rust | rust-analyzer, `check` runs clippy | rustfmt (through rust-analyzer) |
| Python | ty (types, hover, navigation), ruff (lints, fixes) | ruff: sort imports, format |
| Starlark | starpls | cleanup |
| Markdown | marksman | cleanup |

Other files get cleanup on save: trailing whitespace and trailing blank
lines are removed. `:FormatDisable` turns formatting on save off,
`:FormatDisable!` only for the buffer, `:FormatEnable` back on;
`:noautocmd w` saves once without. `gq` formats a range.

Bundled servers and formatters come after `PATH`, so a dev shell's
versions win: rust-analyzer, rustfmt and clippy from the project's
toolchain, ruff and ty in the project's versions. rustfmt and clippy always
come from there. A missing server is only noted in `lsp.log`; a missing
formatter means cleanup instead.

direnv.vim loads `.envrc` for the directory of `:cd`.

Starlark in a Bazel workspace (`MODULE.bazel`, `WORKSPACE`) gets Bazel's
builtins and labels. Elsewhere (`*.star`, Tiltfiles, `BUILD` files outside
a workspace) it is plain Starlark: starpls does not run Bazel there.

## Keys

Vim's, with Neovim's LSP defaults:

| Key | Does |
|---|---|
| `K` | Hover documentation |
| `CTRL-]` | Go to definition (`CTRL-T` back) |
| `grn` | Rename |
| `gra` | Code action, e.g. a quick fix |
| `grr` | References |
| `gri` | Implementation |
| `[d`, `]d` | Previous, next diagnostic |
| `CTRL-W d` | Diagnostics of the line in a float |

Completion pops up while typing: `CTRL-N`/`CTRL-P` select, `CTRL-Y`
accepts, `CTRL-E` closes, `CTRL-Space` opens it, `CTRL-K` toggles the
signature.

## Look

zenbones: few hues, structure by contrast and bold. Light or dark follows
the terminal's background. Diagnostics stand out against it: a curly
underline, the line number in red (error) or yellow (warning), and the
message of errors and warnings at the end of the line. The terminal needs
true colour and undercurl (iTerm2, kitty, WezTerm, Ghostty; in tmux
`set -as terminal-features ',*:RGB:usstyle'`).

## Use it

NixOS, nix-darwin (for every user) or Home Manager:

```nix
imports = [ conventions.nixosModules.neovim ];   # or darwinModules, homeModules
conventions.neovim.full = true;                   # developer machines
conventions.neovim.vimAlias = true;               # vi and vim start it
```

| Option | Default | |
|---|---|---|
| `enable` | on | Install `nvim`. |
| `defaultEditor` | on | Set `EDITOR` and `VISUAL` to `nvim`. |
| `vimAlias` | off | `vi` and `vim` start it too. |
| `full` | off | Bundle the servers and formatters of all languages. |
| `languages.<name>.enable` | `full` | Bundle those of one language: `nix` (nixd, nixfmt), `rust` (rust-analyzer), `python` (ty, ruff), `starlark` (starpls), `markdown` (marksman). |
| `package` | | The resulting package. |

Without a module: `nix run 'git+https://github.com/twoblinks/conventions?dir=nix#neovim-full' -- file`
(or `#neovim`), or `conventions-neovim` from `conventions.overlays.neovim`, with
`.override { languages = [ "nix" "python" ]; vimAlias = true; }`.

The config is built into the package; `~/.config/nvim/init.lua` is not
read. `~/.config/nvim/local.lua` is, after it, for personal additions; the
rest of `~/.config/nvim` (`after/ftplugin/`, `spell/`) works as usual.
