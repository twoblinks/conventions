# `cargo test` on a Cargo workspace (unit, integration and doc tests), offline
# with the crates vendored from Cargo.lock. `testInputs` go on PATH.
# `outputHashes`: the hashes of the git dependencies, as importCargoLock
# takes them (crate2nixWorkspace's `gitOutputHashes`).
{
  lib,
  stdenv,
  makeRustPlatform,
  rustToolchain,
  testInputs ? [ ],
  src,
  outputHashes ? { },
}:
let
  rustPlatform = makeRustPlatform {
    cargo = rustToolchain;
    rustc = rustToolchain;
  };
in
stdenv.mkDerivation {
  name = "rust-test";
  inherit src;
  # The lock's contents, not its path: a path below `src` brings all of
  # it into the vendor directory, which then changes with every file.
  cargoDeps = rustPlatform.importCargoLock {
    lockFileContents = builtins.readFile "${src}/Cargo.lock";
    inherit outputHashes;
  };
  nativeBuildInputs = [
    rustPlatform.cargoSetupHook
    rustToolchain
  ]
  ++ testInputs;
  buildPhase = ''
    runHook preBuild
    export HOME=$TMPDIR
    cargo test --locked --offline --workspace
    runHook postBuild
  '';
  installPhase = "touch $out";
  meta.description = "cargo test of ${lib.removePrefix "/nix/store/" (toString src)}";
}
