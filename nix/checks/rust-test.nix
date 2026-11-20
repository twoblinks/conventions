# `cargo test` on a Cargo workspace (unit, integration and doc tests), offline
# with the crates vendored from Cargo.lock. `testInputs` go on PATH.
{
  lib,
  stdenv,
  makeRustPlatform,
  rustToolchain,
  testInputs ? [ ],
  src,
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
  cargoDeps = rustPlatform.importCargoLock { lockFile = "${src}/Cargo.lock"; };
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
