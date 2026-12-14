# Conventions repo

This repo holds shared conventions for coding agents. These instructions are
for working on this repo itself. Projects use it through the `conventions`
tool, see [docs/including.md](docs/including.md).

## Layout

One layer, `general/`, in two kinds.

|  | `rules/` | `skills/` |
|---|---|---|
| `general/` | always relevant, for anyone | procedures and references, for anyone |

twoblinks' internal layer is not here: it lives in the private monorepo
this repository is published from.

- **Rule**: short, applies whenever the agent works. With `paths:`
  frontmatter it only applies to matching files (YAML list of globs).
- **Skill**: `skills/<name>/SKILL.md` in Agent Skills format (`name`,
  `description` frontmatter). Loaded only when the description matches. A
  skill may link to further files in its directory.

Tooling:

- Rust workspace: `Cargo.toml`, `Cargo.lock`, `Cargo.nix` (crate2nix) at
  the root; `rust-toolchain.toml` and `deny.toml` are symlinks to the
  `rust-workspace` skill's template, which a flake check builds. Crates in
  `tools/crates/`. `tools/crates/conventions` is the `conventions` tool
  (`init`, `sync`, `claude-sandbox`). It links the directories of a clone
  (`--url`) or of directories of the checkout (`--source`, in a monorepo:
  edits reach its sessions directly); it parses no rule
  content. For Claude Code it also adds jj's paths to the sandbox settings
  and exports the direnv environment
  ([docs/including.md](docs/including.md#claude-code-sandbox-and-dev-shell)).
  `tools/crates/jjx` runs the jj aliases. `tools/crates/devc` is the dev
  container command of `flakeModules.devcontainer`.
  `tools/crates/agent-hook` is the Claude Code hook of
  `darwinModules.claude-sandbox`.
- `nix/`: dev shell, reusable flake-parts modules (`flakeModules`) with
  their checks (`nix/checks/`), `lib` and the template `devshell`. The
  `rust` module builds the `conventions` package
  (crate2nix) and checks the workspace.
- Python: a uv workspace (root `pyproject.toml`, `uv.lock`) of
  `tools/tofu-sops` and `nix/gitjj`. `gitjj` puts git and jj behind one
  interface for `tofu-sops` and `nix/flake-update`; it lives in `nix/` so
  that `flake-update` builds from `path:./nix`.
- `nix/prompt/`: the shell prompt (starship). `nix/modules/prompt.nix`
  exports it as `nixosModules.prompt`, `darwinModules.prompt` and
  `packages.prompt`, with its checks. See [docs/prompt.md](docs/prompt.md).
- `nix/neovim/`: Neovim with language servers and formatting.
  `nix/modules/neovim.nix` exports it as `nixosModules.neovim`,
  `darwinModules.neovim`, `homeModules.neovim`, `packages.neovim` (base:
  config and grammars) and `packages.neovim-full` (with the language
  servers), with its checks. See [docs/neovim.md](docs/neovim.md).
- `nix/devcontainer/`: the dev container image, which
  `flakeModules.devcontainer` (`nix/flake-modules/devcontainer.nix`)
  provides with a generated devcontainer.json and `devc`
  (`tools/crates/devc`). See
  [docs/devcontainer.md](docs/devcontainer.md).
- `nix/jj/`: jj aliases (`on`, `push`, `pr`, `sync`, `pull`, `tidy`, ...), most of
  them running `tools/crates/jjx`. `nix/modules/jj.nix` exports them as
  `nixosModules.jj`, `darwinModules.jj` and `homeModules.jj`, which also
  install `asession` (`nix/asession/`, `packages.asession`). See
  [docs/jj.md](docs/jj.md).
- `nix/claude-sandbox/`: Claude Code's sandbox settings on a Mac and
  `claude-ops`, as `darwinModules.claude-sandbox`
  (`nix/modules/claude-sandbox.nix`, with its check). See
  [docs/claude-sandbox.md](docs/claude-sandbox.md).

- `nix/flake.lock` pins nixpkgs, a NixOS release; flakes that use these
  modules follow its `nixpkgs` input (rule `nix`). `nixpkgs-stable` is
  kept, as a follows of `nixpkgs`, for compatibility with flakes that
  follow it.

## Editing

- Follow the content rules in [README.md](README.md#content-rules).
- State the rule, then one line of reason if it is not obvious.
- One topic per file. Edit existing rules rather than adding near-duplicates.
- Keep unscoped rules short: they are printed into every session.

## Checks

Run everything in the dev shell: `direnv allow`, or prefix commands with
`direnv exec .`.

- Rust: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test`, `cargo deny check`.
- After changing `Cargo.lock`: `crate2nix generate`, the dev shell's
  (`nix/modules/dev.nix`), whose Cargo.nix takes `crate2nixConfig`.
  The workspace sets `featureUnification = "workspace"`, so a Cargo.nix
  without the setting (such as nixpkgs' crate2nix writes) fails
  evaluation.
- Nix modules: `nix flake check path:./nix`.
- Everything incl. the package and the Rust, Nix and shell checks of the
  flake modules (changes must be staged):
  `nix flake check "git+file:$PWD?dir=nix"`.
- Nix and shell lint: `nixfmt --check`, `deadnix --fail`, `shellcheck`.

CI runs in the private monorepo this repository is published from; it
builds this flake's checks and runs the cargo-deny advisories. This
repository has no workflows of its own.
