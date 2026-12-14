---
paths:
  - "**/*.nix"
  - "**/flake.lock"
  - "**/.envrc"
---
# Nix

- Dev shell flake lives in `nix/`, built with flake-parts. `.envrc` uses
  `use flake path:./nix`, so only `nix/` is copied to the store; in a
  monorepo whose shells read sibling directories, its README says how it
  writes the `.envrc`.
- `nix/modules/*.nix` are imported automatically. `*-local.nix` files there
  are gitignored local overrides; they still load via `path:`.
- One module per feature, self-contained. Put expensive dependencies behind
  an `enable` option (default may be true) so a `*-local.nix` can turn them
  off.
- Each feature module declares its own check: `moduleCheck` evaluates the
  module with defaults (plus optional overrides, never `-local.nix`) and
  runs commands with its dev shell packages in the sandbox.
- Checks of the project's own files (lint, build, test) read
  `conventions.src`: the whole repo under `git+file:.?dir=nix`, only `nix/`
  under `path:./nix`.
- A derivation's source is only what it reads: a fileset or a filter
  without docs (Markdown) and other projects' files, so that a README edit
  rebuilds nothing. A string path below a source (`"${src}/sub"`, a lock
  file as `"${root}/Cargo.lock"`) depends on all of that source: give the
  derivation `builtins.path { path = ...; }` of the part it needs, or the
  file's contents (`builtins.readFile` carries no dependency). Evaluation
  keeps reading from the original path: a filtered copy is not in the
  store when evaluating read-only (`nix flake check --no-build`).
- Reusable modules come from the conventions flake (`flakeModules`, `lib`).
  Add new general features there, not in a project.
- The project's own scripts and programs are dev shell commands
  (`conventions.commands`: a file of the checkout run as it is, or a flake
  output run with `nix run`), never packages built into the shell. Docs
  name the command. `just fmt|lint|test|check` are the standard recipes
  (skill `nix-devshell`).
- Each binary the project builds for people to run is a command
  `<binary>-dev`: the checkout's build, with `installable`. Reason: the
  suffix keeps it from hiding an installed copy under the plain name and
  says which one runs (skill `nix-devshell`, "Commands").
- nixpkgs comes from the conventions flake too, never from an own input:
  every flake sets `nixpkgs.follows = "conventions/nixpkgs"` (the NixOS
  release, for dev shells, hosts and builds alike), and its other inputs
  follow that `nixpkgs`. No second nixpkgs (such as nixos-unstable): all
  repositories then build from one revision and share binary cache
  entries, also of Rust crates (skill `rust-build`, "One toolchain for
  all crates"). `nix flake update conventions`
  moves to the current pins; in a monorepo with the conventions as a
  relative input, its lock tool keeps the copies of the locks instead.
- `flake-update` (dev shell, feature `nix`) updates every `flake.lock` of
  the repository, evaluates the flakes for all systems and, on a clean
  tree, merges the new locks through an auto-merging pull request. Not
  where locks copy each other (a monorepo with relative inputs): it
  updates them in directory order, not dependency order.
- Python that Nix runs (NixOS test scripts, writers) goes in its own
  `.py` file, not a Nix string (rule `python`, section "Python in Nix").
  Shell that Nix packages (`writeShellApplication`, setup hooks, the
  shells' init files) likewise goes in its own `.sh` file next to the
  module, read with `builtins.readFile` or `substitute`; a value from Nix
  is a `@name@` placeholder. Reason: an editor, shellcheck and shfmt see
  it. Test scripts of a check may stay inline.
- Flakes declare the systems `x86_64-linux`, `aarch64-linux` and
  `aarch64-darwin`. No `x86_64-darwin`: there are no Intel Macs to use or
  test it on.
