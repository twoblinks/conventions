# jujutsu-update: pins the latest jj release in release.json (update.py).
{
  lib,
  stdenvNoCC,
  makeWrapper,
  python3,
  ruff,
}:
stdenvNoCC.mkDerivation {
  pname = "jujutsu-update";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./update.py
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
    install -Dm644 update.py "$out/libexec/update.py"
    makeWrapper ${lib.getExe python3} "$out/bin/jujutsu-update" \
      --add-flags "$out/libexec/update.py"
    runHook postInstall
  '';
  meta = {
    description = "Pin the latest jj release in release.json";
    mainProgram = "jujutsu-update";
  };
}
