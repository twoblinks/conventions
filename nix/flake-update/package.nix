# flake-update: updates every flake.lock of a repository, evaluates the
# flakes and merges the new locks through a pull request. Uses the nix of
# the environment; brings git, jj and gh.
{
  lib,
  stdenvNoCC,
  makeWrapper,
  python3,
  ruff,
  git,
  jujutsu,
  gh,
}:
let
  gitjj = python3.pkgs.callPackage ../gitjj/package.nix { inherit jujutsu; };
  python = python3.withPackages (p: [
    p.rich
    gitjj
  ]);
in
stdenvNoCC.mkDerivation {
  pname = "flake-update";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./flake_update.py
      ./ruff.toml
    ];
  };
  nativeBuildInputs = [ makeWrapper ];
  doCheck = true;
  nativeCheckInputs = [ ruff ];
  checkPhase = ''
    runHook preCheck
    ruff check --no-cache .
    ruff format --no-cache --check .
    runHook postCheck
  '';
  installPhase = ''
    runHook preInstall
    install -Dm644 flake_update.py "$out/libexec/flake_update.py"
    makeWrapper ${lib.getExe python} "$out/bin/flake-update" \
      --add-flags "$out/libexec/flake_update.py" \
      --suffix PATH : ${
        lib.makeBinPath [
          git
          jujutsu
          gh
        ]
      }
    runHook postInstall
  '';
  meta = {
    description = "Update all flake.locks, evaluate the flakes and merge the new locks through a pull request";
    mainProgram = "flake-update";
  };
}
