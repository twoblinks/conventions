# gitjj (nix/gitjj): git and jj behind one interface, for flake-update and
# tofu-sops. With `withTests`, its build runs the tests (real git and jj)
# and the linters: the checks `gitjj` and `gitjj-jj-nixpkgs`
# (modules/jujutsu.nix); the package of the dev shells' tools is built
# without, so that a failing test breaks no shell. Call it with
# `python3.pkgs.callPackage`. Depot's ci/uv-locks.py (TESTS) runs the
# tests with uv.lock's packages too.
{
  lib,
  withTests ? false,
  buildPythonPackage,
  hatchling,
  pytestCheckHook,
  pytest,
  python,
  git,
  jujutsu,
  ruff,
  ty,
}:
buildPythonPackage {
  pname = "gitjj";
  version = "0.1.0";
  pyproject = true;
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./pyproject.toml
      ./src
      ./tests
    ];
  };
  build-system = [ hatchling ];
  doCheck = withTests;
  nativeCheckInputs = [
    pytestCheckHook
    git
    jujutsu
    ruff
    ty
  ];
  preCheck = ''
    ruff check --no-cache .
    ruff format --no-cache --check .
    ty check --python ${python.withPackages (_: [ pytest ])} --extra-search-path src src tests
  '';
  # git and jj come from the PATH of the tool using it.
  pythonImportsCheck = [ "gitjj" ];
  meta.description = "Git and jj behind one interface, for tools that commit and push";
}
