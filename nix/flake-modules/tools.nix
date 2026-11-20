# The `conventions` command (init/sync of shared agent conventions), built
# on first use (run-stub.nix), not with the dev shell.
{
  core,
  module,
  conventions,
}:
{ lib, flake-parts-lib, ... }:
let
  runStub = import ./run-stub.nix conventions;
in
{
  key = "conventions/tools";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption (
    { pkgs, system, ... }:
    {
      options.conventions.tools = {
        enable = lib.mkEnableOption "the conventions command" // {
          default = true;
        };
        package = lib.mkOption {
          type = lib.types.package;
          default = runStub {
            inherit pkgs system;
            attr = "conventions";
          };
          defaultText = lib.literalMD "`conventions` of the conventions flake, built on first use (run-stub.nix)";
          description = "Package providing the conventions command.";
        };
      };
    }
  );
  config.perSystem =
    {
      config,
      system,
      moduleCheck,
      ...
    }:
    let
      cfg = config.conventions.tools;
    in
    lib.mkIf cfg.enable {
      devshell.packages = [ cfg.package ];
      devshell.commands.conventions = "link the shared agent conventions (init, sync)";
      # With the built command: a stub cannot `nix run` in the sandbox.
      checks.module-tools = moduleCheck {
        name = "tools";
        modules = [ module ];
        config.perSystem.conventions.tools.package = conventions.packages.${system}.conventions;
        script = "conventions --help";
      };
    };
}
