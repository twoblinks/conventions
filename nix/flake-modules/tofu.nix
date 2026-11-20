# OpenTofu with an encrypted state whose passphrase is in sops:
# opentofu, sops, age and tofu-sops (tools/tofu-sops/README.md), the last
# built on first use (run-stub.nix).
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
  key = "conventions/tofu";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption (
    { pkgs, system, ... }:
    {
      options.conventions.tofu = {
        enable = lib.mkEnableOption "OpenTofu with tofu-sops" // {
          default = true;
        };
        package = lib.mkOption {
          type = lib.types.package;
          default = runStub {
            inherit pkgs system;
            attr = "tofu-sops";
          };
          defaultText = lib.literalMD "`tofu-sops` of the conventions flake, built on first use (run-stub.nix)";
          description = "Package providing the tofu-sops command.";
        };
        opentofu = lib.mkOption {
          type = lib.types.package;
          default = pkgs.opentofu;
          defaultText = lib.literalExpression "pkgs.opentofu";
          description = "OpenTofu, e.g. with providers from `withPlugins`.";
        };
      };
    }
  );
  config.perSystem =
    {
      config,
      pkgs,
      system,
      moduleCheck,
      ...
    }:
    let
      cfg = config.conventions.tofu;
    in
    lib.mkIf cfg.enable {
      devshell.packages = [
        cfg.opentofu
        cfg.package
        pkgs.sops
        pkgs.age
      ];
      devshell.commands.tofu-sops = "OpenTofu with the state's passphrase from sops";
      # With the built command: a stub cannot `nix run` in the sandbox.
      checks.module-tofu = moduleCheck {
        name = "tofu";
        modules = [ module ];
        config.perSystem.conventions.tofu.package = conventions.packages.${system}.tofu-sops;
        script = ''
          tofu-sops --help > /dev/null
          tofu version
        '';
      };
    };
}
