# GitHub Actions linting. With a source (`conventions.src`), the check
# `lint-workflows` runs zizmor on its `.github/`.
{ core, module, ... }:
{ lib, flake-parts-lib, ... }:
{
  key = "conventions/workflows";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption {
    options.conventions.workflows.enable =
      lib.mkEnableOption "GitHub Actions tooling (zizmor, actionlint)"
      // {
        default = true;
      };
  };
  config.perSystem =
    {
      config,
      pkgs,
      moduleCheck,
      ...
    }:
    let
      inherit (config.conventions) src;
    in
    lib.mkIf config.conventions.workflows.enable {
      devshell.packages = [
        pkgs.zizmor
        pkgs.actionlint
      ];
      checks.lint-workflows = lib.mkIf (src != null) (
        pkgs.callPackage ../checks/lint-workflows.nix { inherit src; }
      );
      checks.module-workflows = moduleCheck {
        name = "workflows";
        modules = [ module ];
        script = ''
          mkdir -p .github/workflows
          cat > .github/workflows/ok.yml <<'YAML'
          on: push
          permissions: {}
          jobs:
            ok:
              runs-on: ubuntu-latest
              steps:
                - uses: actions/checkout@v5
                  with:
                    persist-credentials: false
          YAML
          zizmor --offline --no-progress --config ${../checks/zizmor.yml} .github
          actionlint -version
        '';
      };
    };
}
