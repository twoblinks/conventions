# rustfmt, clippy and cargo deny (licenses, bans, sources) on a Cargo
# workspace, offline with the crates vendored from Cargo.lock. Advisories need
# the network; CI checks them outside the sandbox. Without `withClippy`,
# rustfmt and cargo deny alone: the crate2nix checks `crate-<m>-clippy` lint
# then (flake-modules/crate2nix-workspace.nix). `sourceRoot` and `lockFile` for a
# source rooted above the workspace. `outputHashes`: the hashes of the git
# dependencies, as importCargoLock takes them (crate2nixWorkspace passes
# those of crate-hashes.json).
{
  lib,
  stdenv,
  makeRustPlatform,
  cargo-deny,
  rustToolchain,
  src,
  sourceRoot ? null,
  lockFile ? "${src}/Cargo.lock",
  withClippy ? true,
  outputHashes ? { },
}:
let
  rustPlatform = makeRustPlatform {
    cargo = rustToolchain;
    rustc = rustToolchain;
  };
in
stdenv.mkDerivation (
  {
    name = "rust-lint";
    inherit src;
    # The lock's contents, not its path: a path below a source such as
    # `${src}/Cargo.lock` brings all of that source into the vendor
    # directory, which then changes with every file there, a README too.
    cargoDeps = rustPlatform.importCargoLock {
      lockFileContents = builtins.readFile lockFile;
      inherit outputHashes;
    };
    nativeBuildInputs = [
      rustPlatform.cargoSetupHook
      rustToolchain
      cargo-deny
    ];
    buildPhase = ''
      runHook preBuild
      export HOME=$TMPDIR
      cargo fmt --check
      ${lib.optionalString withClippy "cargo clippy --locked --offline --all-targets -- -D warnings"}
      cargo deny --offline --locked check licenses bans sources
      runHook postBuild
    '';
    installPhase = "touch $out";
  }
  // lib.optionalAttrs (sourceRoot != null) { inherit sourceRoot; }
)
