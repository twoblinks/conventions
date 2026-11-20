# jj from the release binaries of the jj project (static musl on Linux),
# pinned in release.json. nixpkgs' jujutsu reaches nixos-unstable days after
# a release, and flake.lock takes it up to a week later; the `Update jj`
# workflow pins a new release within hours. No build: the binary is
# downloaded.
{
  lib,
  stdenvNoCC,
  fetchurl,
  installShellFiles,
  versionCheckHook,
}:
let
  release = lib.importJSON ./release.json;
  inherit (stdenvNoCC.hostPlatform) system;
  asset = release.assets.${system} or (throw "jujutsu: no release binary for ${system}");
in
stdenvNoCC.mkDerivation {
  pname = "jujutsu";
  inherit (release) version;
  src = fetchurl { inherit (asset) url hash; };
  sourceRoot = ".";
  nativeBuildInputs = [ installShellFiles ];
  dontConfigure = true;
  dontBuild = true;
  dontStrip = true;
  installPhase = ''
    runHook preInstall
    install -Dm755 jj "$out/bin/jj"
    mkdir -p "$out/share/man"
    "$out/bin/jj" util install-man-pages "$out/share/man"
    installShellCompletion --cmd jj \
      --bash <(COMPLETE=bash "$out/bin/jj") \
      --fish <(COMPLETE=fish "$out/bin/jj") \
      --zsh <(COMPLETE=zsh "$out/bin/jj")
    runHook postInstall
  '';
  doInstallCheck = true;
  nativeInstallCheckInputs = [ versionCheckHook ];
  versionCheckProgram = "${placeholder "out"}/bin/jj";
  meta = {
    description = "Git-compatible DVCS that is both simple and powerful (release binary)";
    homepage = "https://jj-vcs.dev/";
    changelog = "https://github.com/jj-vcs/jj/blob/v${release.version}/CHANGELOG.md";
    license = lib.licenses.asl20;
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
    platforms = lib.attrNames release.assets;
    mainProgram = "jj";
  };
}
