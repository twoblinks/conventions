# fenix's latest stable toolchain with `components`, for the dev shell
# (flakeModules.rust) and overlays.rust: `pkgs.callPackage ./rust-toolchain.nix
# { inherit fenix; } components`. `targets` adds the standard library of
# other compile targets (`[ "wasm32-unknown-unknown" ]`); rustc links them
# with its own rust-lld where the target uses it, as wasm does.
#
# On Linux, rustc's bundled linker `gcc-ld/ld.lld` goes through nixpkgs' ld
# wrapper, as in oxalica/rust-overlay. Since Rust 1.90 rustc links
# x86_64-unknown-linux-gnu with it (`cc -fuse-ld=lld -B .../gcc-ld`), which
# skips the ld wrapper of `cc`: binaries got no RUNPATH for the shared
# libraries they use from the Nix store. Drop this when fenix does it
# (nix-community/fenix#258). See the skill `rust-build`.
{
  lib,
  stdenv,
  path,
  runCommand,
  pkgs,
  fenix,
  targets ? [ ],
}:
components:
let
  fenixPkgs = import fenix {
    inherit pkgs;
    inherit (stdenv.hostPlatform) system;
  };
  toolchain = fenixPkgs.stable;
  targetStd = map (target: fenixPkgs.targets.${target}.stable.rust-std) targets;
  inherit (toolchain) rustc-unwrapped;
  wrapper = "${path}/pkgs/build-support";
  inherit (stdenv.cc) bintools;
  # `ld.lld` wrapped like nixpkgs' bintools-wrapper (default.nix) wraps ld,
  # at the same path below `lib/rustlib`. It runs fenix's `ld.lld`, which
  # finds `rust-lld` next to it.
  lldWrapper =
    runCommand "rust-lld-wrapper-${rustc-unwrapped.version}"
      {
        inherit (bintools)
          coreutils_bin
          expandResponseParams
          mktemp
          rm
          shell
          suffixSalt
          wrapperName
          ;
        use_response_file_by_default = 0;
        hardening_unsupported_flags = "";
        # Placeholders of the Darwin-only parts.
        darwinMinVersion = "";
        fallback_sdk = "";
      }
      ''
        mkdir -p $out/nix-support
        substituteAll ${wrapper}/wrapper-common/utils.bash $out/nix-support/utils.bash
        substituteAll ${wrapper}/wrapper-common/darwin-sdk-setup.bash $out/nix-support/darwin-sdk-setup.bash
        substituteAll ${wrapper}/bintools-wrapper/add-flags.sh $out/nix-support/add-flags.sh
        substituteAll ${wrapper}/bintools-wrapper/add-hardening.sh $out/nix-support/add-hardening.sh
        for prog in ${rustc-unwrapped}/lib/rustlib/*/bin/gcc-ld/ld.lld; do
          [ -e "$prog" ] || continue
          dst=$out/''${prog#${rustc-unwrapped}/}
          mkdir -p "$(dirname "$dst")"
          export prog
          substituteAll ${wrapper}/bintools-wrapper/ld-wrapper.sh "$dst"
          chmod +x "$dst"
        done
      '';
in
if stdenv.hostPlatform.isLinux then
  # fenix's withComponents is `combine` of the same components; lndir keeps
  # the first file of a path, so the wrapper replaces fenix's `ld.lld`.
  # combine copies `bin/rustc`, so the sysroot is this toolchain's.
  fenixPkgs.combine ([ lldWrapper ] ++ lib.attrVals components toolchain ++ targetStd)
else if targets == [ ] then
  toolchain.withComponents components
else
  fenixPkgs.combine (lib.attrVals components toolchain ++ targetStd)
