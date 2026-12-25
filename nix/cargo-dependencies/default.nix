# pkgs.withCargoDependencies: a derivation that builds with cargo (nixpkgs'
# cargoSetupHook), with its dependencies compiled in a derivation of their
# own, `passthru.cargoDependencies`. That one sees the manifests and the lock
# alone, so a change to the workspace's sources compiles the workspace's
# crates again and nothing else. For what crate2nix's graphs, which have a
# derivation for each crate, do not build: another target, a `--cfg` for all
# crates.
#
#   pkgs.withCargoDependencies {
#     commands = "cargo test --no-run --offline --locked --lib";
#   } (pkgs.stdenv.mkDerivation { ... })
#
# - `commands`: the cargo commands of the build, with the same target, profile
#   and features, but running nothing. They get stubs of the workspace's
#   crates (./stubs.py). Something compiled with other flags is not
#   used: the build compiles it again.
# - `src` of the derivation is a source of lib.sources or lib.fileset,
#   `sourceRoot` the workspace's directory in it.
#
# What cargo compiled of the workspace's own crates, the stubs, is deleted:
# the build cannot take a stub for a crate.
{
  lib,
  python3,
}:
{ commands }:
drv:
let
  # A directory without a manifest below it is not in this source.
  manifests = lib.fileset.toSource {
    root = drv.src.origSrc;
    fileset = lib.fileset.intersection (lib.fileset.fromSource drv.src) (
      lib.fileset.fileFilter (f: f.name == "Cargo.lock" || f.name == "Cargo.toml") drv.src.origSrc
    );
  };
  dependencies = drv.overrideAttrs (old: {
    name = "${lib.getName drv}-dependencies";
    src = manifests;
    outputs = [ "out" ];
    nativeBuildInputs = old.nativeBuildInputs or [ ] ++ [ python3 ];
    postPatch = ''
      chmod -R u+w "$NIX_BUILD_TOP/source"
      python3 ${./stubs.py} "$NIX_BUILD_TOP/source"
    '';
    buildPhase = ''
      runHook preBuild
      export HOME=$TMPDIR
      ${commands}
      python3 ${./forget-members.py}
      runHook postBuild
    '';
    installPhase = ''
      runHook preInstall
      mkdir $out
      mv target $out/
      runHook postInstall
    '';
    dontFixup = true;
  });
in
drv.overrideAttrs (old: {
  # The files get one time, now: cargo compiles again what is older than the
  # vendored sources, which cargoSetupHook has just copied, or than something
  # it depends on.
  preBuild = ''
    cp -r --no-preserve=mode,timestamps ${dependencies}/target target
    find target -type f -path '*/build/*' -exec chmod u+x {} +
    find target -exec touch -h -d "@$(date +%s)" {} +
  ''
  + old.preBuild or "";
  passthru = old.passthru or { } // {
    cargoDependencies = dependencies;
  };
})
