---
name: nix-devshell
description: Add the standard Nix dev shell (flake in nix/, flake-parts, auto-imported modules, direnv) to a repository, or add a feature to it.
---

# Nix dev shell

The conventions flake (`nix/` of the conventions repo) provides a template,
reusable flake-parts modules and helpers. Flake reference:
`git+https://github.com/twoblinks/conventions?dir=nix&shallow=1`.

Reference GitHub inputs as `git+https://github.com/<owner>/<repo>?shallow=1`
(or `git+ssh://` for private repos), not `github:`. Cloud sessions cannot
download GitHub archives of repos outside the session.

## Add to a repository

1. From the repo root:
   `nix flake init -t 'git+https://github.com/twoblinks/conventions?dir=nix&shallow=1#devshell'`
   This creates `.envrc`, `nix/flake.nix`, `nix/modules/devshell.nix` and
   `nix/modules/.gitignore` (ignores `*-local.nix`). In a monorepo that
   holds the conventions, set `conventions.url` to the relative `path:`
   of its `conventions/nix` and write `.envrc` the way its README says.
2. In `nix/modules/devshell.nix`, import the features the repo needs from
   `inputs.conventions.flakeModules`: `jj` (colocates jj in a git
   checkout or jj workspace on entering the shell, and lets jj write its
   repository from Claude Code's sandbox, `conventions claude-sandbox`),
   `devcontainer` (a dev container image with the common tools and a /nix
   volume, devcontainer.json and `devc`; docs/devcontainer.md of the conventions
   repo), `just` (the standard recipes, below), `nix`, `python`, `rust`,
   `shell`, `tofu` (OpenTofu with an encrypted state, `tofu-sops`),
   `tools`, `web-ui` (Node and npm-built web UIs, below), `workflows`,
   `commands` (the project's own commands, below).
3. Project-specific packages: a new module, e.g. `nix/modules/docs.nix`:
   `{ perSystem = { pkgs, ... }: { devshell.packages = [ pkgs.mdbook ]; }; }`
   The project's own scripts and programs: `commands`, below.
4. `nix flake lock path:./nix` (in such a monorepo: its lock tool), then
   `direnv allow`. nixpkgs and
   flake-parts follow the conventions flake's pins; do not add own inputs
   for them (rule `nix`). Add `.direnv/` to
   `.gitignore`. Commit `nix/flake.lock`.
5. Verify: `nix flake check path:./nix` (dev shell and module checks), and
   `nix flake check "git+file:$PWD?dir=nix"` (changes staged), which also
   runs the features' checks on the whole repo: `lint-nix`, `lint-shell`
   and, for a Cargo workspace, the Rust checks (skill `rust-workspace`).
   CI runs the second. In such a monorepo, use `git+file:` of its root
   with `dir=<project>/nix` for both.

## Rules

- Everything under `nix/`; `.envrc` keeps `use flake path:./nix` (in
  such a monorepo: the one it writes).
- One module per feature. Expensive dependencies get an `enable` option.
  Local overrides go in `nix/modules/<name>-local.nix`.
- A feature module declares a check with `moduleCheck` (see the
  conventions `nix/flake-modules/*.nix` for examples). If a feature is
  useful beyond this repo, add it to the conventions flake instead.
- Packages of the repo itself: build them in the flake and add them to
  `checks`. Rust workspaces get this from the `rust` feature (crate2nix,
  skill `rust-workspace`).
- Every dev shell, also extra ones (`devShells.<name>`), is a check
  `devshell-<name>` (core module): CI builds only checks.
- Nothing built from the project's own source goes into its dev shell: a
  broken build would break the shell, and every change would rebuild it.
  Project programs are `commands` with `installable` (below).

## Commands

Every script or program a person runs is a command of the dev shell,
declared in `nix/modules/commands.nix` with the `commands` feature; `menu`
lists them, and docs name the command, never the file's path. Two kinds:

```nix
{
  perSystem =
    { pkgs, ... }:
    {
      conventions.commands = {
        # A file of the checkout, run as it is: its shebang decides
        # (`#!/usr/bin/env -S uv run --quiet` for Python, rule `python`).
        # Nothing is built; editing it reloads no shell.
        secrets = {
          script = "deploy/secrets.py";
          help = "the nodes' secrets: setup (default), status, check";
          runtimeInputs = [ pkgs.openssh ];   # on PATH before the shell's
        };
        # A flake output, run with `nix run`: built on the first call,
        # evaluated again when the tree changed (about a second), cached
        # otherwise. `#x` is of the flake in the project's directory,
        # `nix#x` of the one in nix/.
        enroll = {
          installable = "#enroll";
          help = "the enroll CLI (`enroll list`)";
        };
      };
    };
}
```

The wrappers find the project through `CONVENTIONS_PROJECT_ROOT`, which the
shell sets from `conventions-project-root`: the checkout's root plus the
project's path in it when the flake was fetched with `?dir=<project>/nix`,
else the nearest directory upwards with a `nix/flake.nix` or an `.envrc`
(so `nix develop` from a subdirectory works too); `dir = "../app"`
carries another project's commands into this shell. `args` go before the
caller's. Keep the files where they belong: `deploy/` for scripts that
span the project, next to the module for one that belongs to it.

Each binary the project builds for people to run (a CLI, an app) is a
command `<binary>-dev` with `installable`, the output that builds it:

```nix
{
  perSystem.conventions.commands.mytool-dev = {
    installable = "#mytool";
    help = "mytool of this checkout, built by Nix; `mytool` is the installed one";
  };
}
```

The suffix keeps the command from hiding an installed `mytool` on PATH,
so both stay reachable and the name says which one runs; give it also
while nothing installs the binary yet. In a monorepo, a shared module can
give every project's shell the commands of its main binaries.

A program of another project is such a command too (`installable` with
`dir`), never a package the shell builds through a flake input: the shell
then neither evaluates nor builds the other project. The features' own
programs (`conventions`, `flake-update`, `tofu-sops`, `devc`) work the
same way: `nix run` of the conventions source the shell was evaluated
from, built on first use (`run-stub.nix` of the conventions flake).

## Web UIs

The `web-ui` feature puts Node (`conventions.web-ui.nodejs`, default
`nodejs_24`) in the dev shell and builds each UI of
`conventions.web-ui.uis` with npm, e.g. Svelte and TypeScript with Vite:

```nix
{
  perSystem.conventions.web-ui.uis.web-ui = {
    dir = "ui";   # in the project's directory: package.json, package-lock.json
    files = [ "package.json" "package-lock.json" "index.html" "vite.config.ts" "src" ];
    licenseExceptions."union@0.5.0" = "MIT";   # names no license in package.json
  };
}
```

`dir` is relative to the project's directory, the parent of `nix/`
(`conventions.src`; in a monorepo e.g. `app/`). A UI outside `nix/`
has no package and checks where only `nix/` is evaluated (`path:./nix`,
direnv); they exist in the evaluation of the whole tree
(`git+file:...?dir=<project>/nix`, CI, `just check`), where a `dir`
without package.json fails the evaluation.

The UI's package.json must have the scripts `build` (writes `dist/`),
`check`, `test` and `lint`; one with nothing to run is `"true"` (e.g.
`"test": "true"`). That gives `packages.web-ui` (`dist/`; its build runs
`npm run check` and `npm test`) and the checks `web-ui`, `web-ui-lint`
(`npm run lint`) and `web-ui-licenses` (every package in
package-lock.json permissive or weak copyleft, rule `dependencies`). The
npm packages come from package-lock.json (`importNpmLock`, no hash).
Local directory packages (`file:`) are not license-checked, as the
repository's own code; the evaluation must be allowed to read their
directory.
`files` (optional) keeps unrelated files from rebuilding the UI;
`pname` names the derivations. A flake without flake-parts uses the same
builder from `overlays.web-ui`: `pkgs.buildWebUi { pname; src; files;
licenseExceptions; }`, with `.lint` and `.licenses`
(`nix/flake-modules/web-ui/package.nix`).

## Completion

zsh completes the shell's commands when the hook of
`darwinModules.completions` (or `nixosModules`, `homeModules`) is in the
user's shell (docs/completions.md of the conventions repo). Packages that
ship `share/zsh/site-functions/_*` need nothing; a wrapper or a tool that
generates its completion gets a file through `conventions.completions`
(`generate.<cmd>`, `files.<cmd>`) or a command's `completion` attribute.

## just

With the `just` feature, the shell links the standard recipes as
`.direnv/standard.just`, made from the shell's features, and the project's
`justfile` starts with:

```just
import? '.direnv/standard.just'   # fmt, lint, test, check: the dev shell's standard recipes
```

The check `justfile` fails without that line. `just fmt` reformats and
`just lint` checks the files the features' tools cover (nix: nixfmt,
deadnix; shell: shfmt, shellcheck; python: ruff, and `ty check` once the
project adds it to `conventions.just.python.lint`; rust: cargo fmt, clippy,
cargo deny; workflows: zizmor), `just test` runs the
tests (rust: cargo test), `just check` builds the project's flake checks
as CI does (`check-flakes`: nix-fast-build over nix/ and the project's own
flake, skipping checks a cache already has; tracked files only; for
this system, a flake's `ciChecks` where it has them, else its
`localChecks` (systems CI does not build, so CI does not evaluate them),
else x86_64-linux; `check-flakes --ci` builds what CI builds). A project
adds lines to a standard recipe with
`conventions.just.recipes.<name>.commands`, replaces a feature's lines with
`conventions.just.<feature>.<recipe>`, and puts its own recipes, such as
a shortcut with arguments, in the justfile after the import. A recipe that
only aliases a command is not needed: the command is already in the shell.
