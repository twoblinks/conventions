# zsh completion in dev shells

Tab completion for the commands of a dev shell that direnv loads, in zsh.
Two parts, each useful alone:

- **The hook** (`nix/completions/shell.zsh`), sourced by the modules
  `darwinModules.completions`, `nixosModules.completions` and
  `homeModules.completions`, next to the jj modules
  ([jj.md](jj.md#use-it)):

  ```nix
  imports = [ conventions.darwinModules.completions ];   # or nixosModules, homeModules
  ```

  zsh registers completions once, when `compinit` runs from the startup
  files; direnv loads a dev shell later, from a `precmd` hook, so
  `compinit` never sees its packages, and they are on `XDG_DATA_DIRS` (every
  package's `share/`), never on `fpath`. The hook runs after direnv's at
  every prompt and directory change: while `XDG_DATA_DIRS` is unchanged it
  compares one string and returns; when it changed, it puts the new
  `zsh/site-functions` directories on `fpath`, reads each `_*` file's
  `#compdef` line and registers it (`autoload`, `compdef`; no second
  `compinit`) for the commands that have no completion yet, and when a
  directory leaves it removes those again. A command that the startup files
  completed already (jj, with the conventions' `_jj_conventions`) is left
  alone. `conventions.completions.enable = false` turns it off.

- **Files for commands that have none** (the flake module `completions`,
  in every dev shell with `commands` or `jj`): packages such as sops, uv, ruff, gh
  and fluxcd ship `share/zsh/site-functions/_*` and need nothing. A
  wrapper of the dev shell (a `kubectl` that sets its kubeconfig) and a
  tool that only generates its completion at run time get a file in the shell's package `devshell-zsh-completions`:

  ```nix
  perSystem.conventions.completions = {
    generate.kubectl = { command = "kubectl completion zsh"; packages = [ pkgs.kubectl ]; };
    files.flux = "${pkgs.fluxcd}/share/zsh/site-functions/_flux";
  };
  # A command of `conventions.commands`:
  perSystem.conventions.commands.flux.completion = "${pkgs.fluxcd}/share/zsh/site-functions/_flux";
  ```

Not covered: a project's own scripts (`conventions.commands` with
`script`), which run from the checkout, so their completion cannot be built
in Nix; `tofu` (bash `complete -C` only); bash. The hook adds to what
`compinit` registered and runs after direnv's hook whatever the order of
the startup files, since direnv puts its own hook first; the check
`completions-hook` runs it in a bare zsh.
