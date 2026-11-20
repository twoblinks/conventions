# Python with uv, ruff and ty. uv uses the Nix-provided interpreter and
# never downloads one.
{ core, module, ... }:
{ lib, flake-parts-lib, ... }:
{
  key = "conventions/python";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption (
    { pkgs, ... }:
    {
      options.conventions.python = {
        enable = lib.mkEnableOption "Python tooling (python, uv, ruff, ty)" // {
          default = true;
        };
        package = lib.mkOption {
          type = lib.types.package;
          default = pkgs.python3;
          defaultText = lib.literalExpression "pkgs.python3";
          description = "Python interpreter for the dev shell and uv.";
        };
      };
    }
  );
  config.perSystem =
    {
      config,
      pkgs,
      moduleCheck,
      ...
    }:
    let
      cfg = config.conventions.python;
    in
    lib.mkIf cfg.enable {
      devshell.packages = [
        cfg.package
        pkgs.uv
        pkgs.ruff
        pkgs.ty
      ];
      devshell.env = {
        UV_PYTHON = lib.getExe cfg.package;
        UV_PYTHON_DOWNLOADS = "never";
        UV_PYTHON_PREFERENCE = "only-system";
      };
      checks.module-python = moduleCheck {
        name = "python";
        modules = [ module ];
        script = ''
          printf 'def add(a: int, b: int) -> int:\n    return a + b\n\n\nprint(add(1, 2))\n' > ok.py
          ruff check ok.py
          ruff format --check ok.py
          ty check ok.py
          [ "$(python3 ok.py)" = 3 ]
          [ "$(dirname "$(uv python find)")" = "$(dirname "$UV_PYTHON")" ]
        '';
      };
    };
}
