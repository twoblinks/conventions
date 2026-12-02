# Web UIs built with npm (Svelte, TypeScript, Vite and the like): Node.js in
# the dev shell, and for each UI in `conventions.web-ui.uis` its package and
# checks, built with pkgs.buildWebUi (./web-ui/package.nix, also
# `overlays.web-ui` for flakes without this module).
#
#   perSystem.conventions.web-ui.uis.<name> = {
#     dir = "ui";             # relative to `conventions.src`
#     files = [ ... ];        # optional: what the build reads
#     licenseExceptions = { "<pkg>@<version>" = "MIT"; };   # optional
#   };
#
# gives `packages.<name>` (`dist/`, after `npm run check` and `npm test`)
# and the checks `<name>` (the same), `<name>-lint` (`npm run lint`) and
# `<name>-licenses` (the licenses in package-lock.json). The UI's
# package.json must have the scripts `build`, `check`, `test` and `lint`
# (`"test": "true"` where there are none).
#
# `dir` is relative to the project's directory (`conventions.src`, the
# parent of nix/). Where only nix/ is fetched (`path:./nix`, direnv), a UI
# outside it has no package and checks; they exist in the evaluation of
# the whole tree (`git+file:...?dir=<project>/nix`, CI). There, a `dir`
# without package.json fails the evaluation.
{
  core,
  module,
  conventions,
}:
{ lib, flake-parts-lib, ... }:
let
  inherit (lib) mkOption types;
in
{
  key = "conventions/web-ui";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption (
    { pkgs, ... }:
    {
      options.conventions.web-ui = {
        enable = lib.mkEnableOption "Node.js and the web UIs' packages and checks" // {
          default = true;
        };
        nodejs = mkOption {
          type = types.package;
          default = pkgs.nodejs_24;
          defaultText = lib.literalExpression "pkgs.nodejs_24";
          description = "Node.js for the dev shell and the UIs' builds.";
        };
        uis = mkOption {
          default = { };
          example = lib.literalExpression ''{ web-ui = { dir = "ui"; pname = "app-web-ui"; }; }'';
          description = "The web UIs, by name: the name of their package and checks.";
          type = types.attrsOf (
            types.submodule (
              { name, ... }:
              {
                options = {
                  dir = mkOption {
                    type = types.str;
                    example = "ui";
                    description = "The UI's directory (package.json, package-lock.json), relative to `conventions.src`.";
                  };
                  pname = mkOption {
                    type = types.str;
                    default = name;
                    defaultText = lib.literalMD "the UI's name";
                    description = "The package's name; the checks' derivations add `-lint` and `-licenses`.";
                  };
                  files = mkOption {
                    type = types.nullOr (types.listOf types.str);
                    default = null;
                    example = [
                      "package.json"
                      "package-lock.json"
                      "index.html"
                      "src"
                    ];
                    description = "The files and directories of `dir` that the build reads, relative to it, so that a change to others rebuilds nothing. null: all but node_modules/, dist/, Markdown and Nix files.";
                  };
                  licenseExceptions = mkOption {
                    type = types.attrsOf types.str;
                    default = { };
                    example = {
                      "union@0.5.0" = "MIT";
                    };
                    description = "Packages whose package.json names no license, by `<name>@<version>`: the license their LICENSE files give, as an SPDX expression.";
                  };
                };
              }
            )
          );
        };
      };
    }
  );
  config.perSystem =
    {
      config,
      pkgs,
      moduleFlake,
      system,
      ...
    }:
    let
      cfg = config.conventions.web-ui;
      inherit (config.conventions) src;
      # The builder of overlays.web-ui, without a second nixpkgs (`extend`).
      inherit (conventions.overlays.web-ui pkgs pkgs) buildWebUi;
      # The project's directory with nix/ in it: the whole tree, not
      # `path:./nix` alone. A flake without nix/flake.nix (one at the
      # repository root) cannot tell the two apart, so a wrong `dir` there
      # gives no package rather than an error.
      wholeTree = src != null && builtins.pathExists (src + "/nix/flake.nix");
      present =
        name: ui:
        let
          found = src != null && builtins.pathExists (src + "/${ui.dir}/package.json");
        in
        if !found && wholeTree then
          throw "conventions.web-ui.uis.${name}.dir: ${ui.dir}/package.json is not in the project's directory (conventions.src)"
        else
          found;
      built = lib.mapAttrs (
        _: ui:
        buildWebUi {
          inherit (ui) pname files licenseExceptions;
          # A string where `conventions.src` is one, as in a flake;
          # buildWebUi takes either.
          src = src + "/${ui.dir}";
          inherit (cfg) nodejs;
        }
      ) (lib.filterAttrs present cfg.uis);
      # The fixture UI (checks/web-ui: no npm dependencies) through the
      # module, and licenses.py on lock files made up for it. A string
      # source, as a flake's.
      fixture = moduleFlake {
        name = "web-ui";
        modules = [ module ];
        config.perSystem.conventions = {
          src = "${../checks/web-ui}";
          web-ui.uis.fixture.dir = "ui";
        };
      };
      licenses = ../checks/web-ui/licenses;
    in
    lib.mkMerge [
      (lib.mkIf cfg.enable {
        devshell.packages = [ cfg.nodejs ];
        packages = built;
        checks = lib.concatMapAttrs (name: ui: {
          ${name} = ui;
          "${name}-lint" = ui.lint;
          "${name}-licenses" = ui.licenses;
        }) built;
      })
      # Also where this flake turns the feature off (the conventions flake).
      {
        checks.module-web-ui =
          let
            checks = fixture.checks.${system};
          in
          assert lib.assertMsg (
            lib.attrNames fixture.packages.${system} == [ "fixture" ]
          ) "flakeModules.web-ui: no package of the fixture UI";
          pkgs.runCommand "module-web-ui"
            {
              nativeBuildInputs = [ pkgs.python3 ];
              inherit (checks) fixture fixture-lint fixture-licenses;
            }
            ''
              [ "$(cat "$fixture/index.html")" = '<p>fixture</p>' ]
              python3 ${./web-ui/licenses.py} ${licenses}/allowed.json
              python3 ${./web-ui/licenses.py} --exceptions ${licenses}/exceptions.json ${licenses}/unnamed.json
              for lock in unnamed gpl local-gpl; do
                if python3 ${./web-ui/licenses.py} ${licenses}/$lock.json; then
                  echo "licenses.py allows $lock.json" >&2
                  exit 1
                fi
              done
              touch $out
            '';
      }
    ];
}
