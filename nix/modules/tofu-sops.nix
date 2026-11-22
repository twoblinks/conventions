# The tofu-sops command (tools/tofu-sops): packages.tofu-sops and
# apps.tofu-sops. Its source is outside nix/, so they exist only when the
# whole repository is fetched (git+ssh://...?dir=nix), not with path:./nix.
{ lib, ... }:
{
  perSystem =
    { config, pkgs, ... }:
    let
      inherit (config.conventions) src;
      dir = "${src}/tools/tofu-sops";
    in
    lib.mkIf (src != null && builtins.pathExists dir) {
      packages.tofu-sops = pkgs.callPackage ../tofu-sops/package.nix {
        inherit (config.packages) jujutsu;
        inherit ((lib.importTOML "${dir}/pyproject.toml").project) version;
        # Tracked files only: the flake's source is the git tree. A copy of
        # the directory alone: `dir`, a path below `src`, would bring all of
        # the repository into the build, which then changed with every file.
        src = builtins.path {
          path = dir;
          name = "tofu-sops";
        };
      };
      # The tests: the package built again, with them (package.nix says why
      # the dev shells' build has none). Depot's ci/uv-locks.py (TESTS)
      # runs them with uv.lock's packages too.
      checks.tofu-sops-test = config.packages.tofu-sops.overridePythonAttrs {
        pname = "tofu-sops-test";
        doCheck = true;
      };
      checks.tofu-sops-lint =
        let
          python = pkgs.python3.withPackages (p: [
            (p.callPackage ../gitjj/package.nix { inherit (config.packages) jujutsu; })
            p.blake3
            p.boto3
            p.keyring
            p.opentelemetry-proto
            p.rfc8785
            p.rich
            p.moto
            p.pytest
          ]);
        in
        pkgs.runCommand "tofu-sops-lint"
          {
            nativeBuildInputs = [
              pkgs.ruff
              pkgs.ty
            ];
          }
          ''
            cp -r ${config.packages.tofu-sops.src} src && chmod -R u+w src && cd src
            ruff check --no-cache .
            ruff format --no-cache --check .
            ty check --python ${python} --extra-search-path src src tests
            touch "$out"
          '';
      apps.tofu-sops = {
        type = "app";
        program = lib.getExe config.packages.tofu-sops;
        meta.description = "Run OpenTofu with a state encrypted by a passphrase from sops";
      };
    };
}
