# Reusable flake-parts modules, exported as `flakeModules`.
# Each feature module imports `core`, so consumers import only what they need.
{
  importApply,
  flake-parts,
  conventions,
}:
let
  core = importApply ./core.nix { inherit flake-parts; };
  # `module` lets a feature pass itself to `moduleCheck`.
  feature =
    file:
    let
      module = importApply file { inherit core module conventions; };
    in
    module;
  nix = feature ./nix.nix;
  shell = feature ./shell.nix;
  completions = feature ./completions.nix;
  # Its wrappers' completion files go through `completions`.
  commands =
    let
      module = importApply ./commands.nix {
        inherit
          core
          module
          completions
          ;
      };
    in
    module;
  jj = feature ./jj.nix;
  # Its check runs the recipes of these two.
  just =
    let
      module = importApply ./just.nix {
        inherit
          core
          module
          nix
          shell
          ;
      };
    in
    module;
in
{
  inherit
    commands
    completions
    core
    jj
    just
    nix
    shell
    ;
  devcontainer = feature ./devcontainer.nix;
  python = feature ./python.nix;
  rust = feature ./rust.nix;
  tofu = feature ./tofu.nix;
  tools = feature ./tools.nix;
  web-ui = feature ./web-ui.nix;
  workflows = feature ./workflows.nix;
}
