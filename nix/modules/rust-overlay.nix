# overlays.rust: the conventions' Rust toolchain (fenix's latest stable at
# the locked revision, the dev shell's rustc) and build settings for Nix
# builds, e.g. a NixOS module that builds a crate with the host's pkgs. See
# the skill `rust-build`.
#
# - pkgs.rustToolchain: rustc and cargo (flake-modules/rust-toolchain.nix),
#   with the standard library of `pkgs.rustTargets` besides the host's
#   (default none; an overlay of your own, applied after this one, sets
#   e.g. `[ "wasm32-unknown-unknown" ]`). In the build-platform set of a
#   cross or static set (its `buildPackages`), the native set's.
# - pkgs.rustLintToolchain: the same with clippy and rustfmt, for the lint
#   and the clippy derivations.
# - pkgs.buildRustCrate, which crate2nix's Cargo.nix uses: crate2nix's
#   buildRustCrate (its copy of nixpkgs' build-rust-crate, at the
#   `crate2nix` input) with the given nixpkgs' packages, in place of
#   nixpkgs' own: it evaluates faster and has clippy-driver (`useClippy`)
#   on every nixpkgs, so the clippy checks compile against the same
#   dependency derivations as the packages. Builds with the overlay's
#   toolchain, compiles the repository's own crates with
#   pkgs.rustLocalCrateSettings, and every crate without bitcode in its
#   rlib unless pkgs.rustEmbedBitcode (on with LTO). An update of the
#   `crate2nix` input that changes its copy rebuilds all crates. Needs
#   nixpkgs 26.11 or later.
# - pkgs.buildRustCrateForProfiles: the same buildRustCrate (toolchain,
#   clippy, docs-free sources of local crates) without the settings above:
#   no rustLocalCrateSettings and no `-C embed-bitcode=no` of its own. For
#   a Cargo.nix that passes the flags of Cargo's profiles
#   (crate2nixWorkspace's `applyCargoProfiles`, on for a workspace whose
#   Cargo.toml has a `[profile.release]`).
# - pkgs.crate2nixWorkspace { root; ... }: a workspace from its committed
#   Cargo.nix: the members' packages, each member's tests and clippy, the
#   lint, and the check that Cargo.nix is current
#   (flake-modules/crate2nix-workspace.nix). flakeModules.rust builds with it.
# - pkgs.crate2nixConfigLib: crate2nix's `crate2nixConfig` library, and
#   pkgs.cargoNixLib: crate2nix's whole Nix library (null for a crate2nix
#   without it), which crate2nixWorkspace passes to a Cargo.nix that takes
#   them.
# - pkgs.crate2nixMembers src (or `{ root; applyCargoProfiles ? null; }`):
#   its `members`, `{ <member> = package; }`.
# - pkgs.rustToolchainPlatform: rustPlatform (buildRustPackage) with it, for
#   Rust packages we build ourselves with cargo. Its cargoSetupHook brings
#   pkgs.rustBuildDirHook.
# - pkgs.defaultCrateOverrides: nixpkgs' with fixes for registry crates
#   that do not build reproducibly or do not cross-compile (crateFixes
#   below), and with the
#   overlay's cargo where one names nixpkgs' (proc-macro-crate patches in
#   the path of `buildPackages.cargo`), so that building the crates does
#   not also fetch or build nixpkgs' rustc and cargo.
# - pkgs.rustBuildDirHook: maps the build directory to /build in the
#   binaries (./rust-build-dir-hook.sh), so that a build with and one without
#   Nix's sandbox give the same bytes. For cargo builds with a toolchain of
#   their own: add it to nativeBuildInputs. buildRustCrate maps it to / by
#   itself (build-rust-crate's build-crate.nix).
# - pkgs.withCargoDependencies { commands; } drv: a derivation that builds
#   with cargo, its dependencies compiled in a derivation of their own
#   (../cargo-dependencies).
#
# nixpkgs' own rustc and rustPlatform stay: replacing them would rebuild
# every Rust package of nixpkgs instead of taking it from the binary cache.
{ inputs, lib, ... }:
let
  # A crate whose source is not fetched (a path or cleaned source, as
  # crate2nix writes for the workspace and path dependencies); crates from a
  # registry (fetchurl, or fetchCrate without `src`) or git (fetchgit) are
  # dependencies.
  isLocal = crate: crate ? src && !lib.isDerivation crate.src;
  # Without Markdown, so that a change to a crate's README leaves it cached.
  # A crate that reads its README (`include_str!`) sets its `src` in
  # `crateOverrides`, which apply after this.
  inherit (import ../lib { inherit lib; }) withoutDocs;
  localAttrs =
    settings: crate:
    let
      release = crate.release or true;
      hasBin = (crate.crateBin or [ ]) != [ ] && !(crate.procMacro or false);
    in
    {
      src = withoutDocs crate.src;
      codegenUnits = crate.codegenUnits or settings.codegenUnits;
      # buildRustCrate passes `-C opt-level=3` first; rustc takes the last.
      extraRustcOpts =
        (crate.extraRustcOpts or [ ])
        ++ lib.optional (release && settings.optLevel != null) "-C opt-level=${toString settings.optLevel}"
        ++ lib.optional (release && hasBin && settings.lto != null) "-C lto=${settings.lto}";
    };
  # `-C embed-bitcode=no` for crates local or not: the bitcode in an rlib
  # is read only by LTO, which needs it in every rlib the binary links.
  # First, so that a crate's own `-C embed-bitcode=yes` wins (rustc takes
  # the last). The flag reaches the crate's library, binaries and tests;
  # rustc embeds bitcode only when it writes an rlib. buildRustCrate applies
  # `crateOverrides` after this, so an override that replaces
  # `extraRustcOpts` instead of appending to `attrs.extraRustcOpts` drops
  # the flag for its crate, and a proc macro with
  # `extraRustcOptsForProcMacro` does not get it (it builds no rlib).
  bitcodeAttrs =
    embedBitcode: crate:
    lib.optionalAttrs (!embedBitcode) {
      extraRustcOpts = [ "-C embed-bitcode=no" ] ++ (crate.extraRustcOpts or [ ]);
    };
  # pkgs.buildRustCrate is a functor with `override` (callPackage); Cargo.nix
  # uses it to set `defaultCrateOverrides`, so the wrapper keeps it.
  withSettings =
    {
      settings,
      embedBitcode,
    }@args:
    buildRustCrate: {
      __functor =
        _: crate:
        let
          withBitcode = crate // bitcodeAttrs embedBitcode crate;
        in
        assert lib.assertMsg (embedBitcode || settings.lto == null) ''
          overlays.rust: rustLocalCrateSettings.lto = "${toString settings.lto}" needs the bitcode of every rlib,
          but rustEmbedBitcode is false. Leave rustEmbedBitcode at its default.'';
        buildRustCrate (withBitcode // lib.optionalAttrs (isLocal crate) (localAttrs settings withBitcode));
      override = overrideArgs: withSettings args (buildRustCrate.override overrideArgs);
    };
  # buildRustCrate with the docs-free source of local crates alone.
  withDocsFreeSources = buildRustCrate: {
    __functor =
      _: crate:
      buildRustCrate (crate // lib.optionalAttrs (isLocal crate) { src = withoutDocs crate.src; });
    override = overrideArgs: withDocsFreeSources (buildRustCrate.override overrideArgs);
  };
  # crate2nix's buildRustCrate (its copy of nixpkgs' build-rust-crate, at
  # the `crate2nix` input), called with the given nixpkgs' packages. It
  # evaluates faster than nixpkgs' and builds the same on every nixpkgs,
  # with clippy-driver (`useClippy`); its rustc and cargo do not matter:
  # the overlay replaces both. It sets `CARGO_CFG_TARGET_ENV` from the
  # platform's `rust.platform.env` (Rust's `target_env`), which nixpkgs'
  # lib has from 26.11 on, the oldest nixpkgs the overlay supports.
  buildRustCrateOfCrate2nix = import "${inputs.crate2nix}/nix/build-rust-crate" { };
  buildRustCrateWithClippy =
    final: _prev:
    assert lib.assertMsg (
      final.stdenv.hostPlatform.rust.platform ? env
    ) "overlays.rust needs nixpkgs 26.11 or later: this nixpkgs' lib has no `rust.platform.env`.";
    buildRustCrateOfCrate2nix.buildRustCrateForPkgs final;
  # buildRustCrate with the overlay's toolchains, before its settings.
  toolchainBuildRustCrate =
    final: prev:
    (buildRustCrateWithClippy final prev).override {
      rustc = final.rustToolchain;
      cargo = final.rustToolchain;
      # clippy-driver for `useClippy`, with the toolchain's sysroot.
      clippy = final.rustLintToolchain;
      # Build scripts get CARGO_CFG_TARGET_HAS_ATOMIC and
      # CARGO_CFG_TARGET_FEATURE from `rustc --print cfg`, as with cargo.
      # Cargo.nix picks dependencies under `cfg(target_has_atomic = ...)`
      # like cargo, so a build script that reads them (wgpu's) must agree.
      defaultTargetCfgFromRustc = true;
    };
  # Fixes for registry crates whose builds are not reproducible or do not
  # cross-compile, merged into pkgs.defaultCrateOverrides (a workspace's
  # `crateOverrides` for the same crate replace them).
  #
  # multiversion-macros 0.8 collects the targets of
  # `#[multiversion(targets(...))]` into a HashMap and writes the `cfg`
  # lists of the dispatcher in its iteration order, which changes from run
  # to run. rustc hashes those attributes into the crate hash of the crate
  # that uses the macro (exr), so its rlib differs between builds, and a
  # crate built on one build fails to link with the other ("can't find
  # crate", E0463/E0460). 0.9 uses a BTreeMap; exr 1.74 requires 0.8.
  crateFixes = final: {
    # aws-lc-sys 0.42 and later links nixpkgs' aws-lc, which does not
    # cross-compile when static: its symbol pass runs `go run` with
    # `-linkmode=external`, so Go links the build platform's tool with the
    # target's C compiler. Cross builds use the AWS-LC that aws-lc-sys
    # bundles, built with CMake, as nixpkgs does for aws-lc-sys before 0.42.
    aws-lc-sys =
      _:
      lib.optionalAttrs (!lib.systems.equals final.stdenv.buildPlatform final.stdenv.hostPlatform) {
        buildInputs = [ ];
        nativeBuildInputs = [ final.buildPackages.cmake ];
        env = {
          AWS_LC_SYS_USE_SYSTEM = 0;
          AWS_LC_SYS_CMAKE_BUILDER = 1;
        };
      };
    multiversion-macros =
      attrs:
      lib.optionalAttrs (lib.versionAtLeast attrs.version "0.8" && lib.versionOlder attrs.version "0.9") {
        postPatch = (attrs.postPatch or "") + ''
          substituteInPlace src/dispatcher.rs \
            --replace-fail 'use std::collections::HashMap;' 'use std::collections::BTreeMap;' \
            --replace-fail '.collect::<HashMap<_, _>>()' '.collect::<BTreeMap<_, _>>()'
        '';
      };
  };
  # pkgs.defaultCrateOverrides: nixpkgs' with the overlay's cargo as
  # `buildPackages.cargo`, the only Rust tool they name, and crateFixes.
  crateOverrides =
    final: prev:
    let
      nixpkgs = prev.defaultCrateOverrides.override {
        buildPackages = final.buildPackages // {
          cargo = final.buildPackages.rustToolchain;
        };
      };
    in
    nixpkgs
    // lib.mapAttrs (
      name: fix: attrs:
      let
        base = (nixpkgs.${name} or (_: { })) attrs;
      in
      base // fix (attrs // base)
    ) (crateFixes final);
  # In a package set that runs on the build platform but targets another
  # (`pkgsStatic.buildPackages`, `pkgsCross.<x>.buildPackages`), the native
  # set's toolchain: it builds proc macros and build scripts, which run
  # where they are built. Built in that set itself, fenix's rustc would
  # take its suffixSalt from the set's target platform and be a toolchain
  # of its own, so those crates would not be the native build's.
  toolchain =
    final: name: components:
    let
      inherit (final.stdenv) buildPlatform hostPlatform targetPlatform;
      inherit (final.lib.systems) equals;
    in
    if equals buildPlatform hostPlatform && !equals hostPlatform targetPlatform then
      final.pkgsBuildBuild.${name}
    else
      final.callPackage ../flake-modules/rust-toolchain.nix {
        inherit (inputs) fenix;
        targets = final.rustTargets;
      } components;
in
{
  config.flake.overlays.rust = final: prev: {
    rustTargets = [ ];
    rustToolchain = toolchain final "rustToolchain" [
      "cargo"
      "rustc"
    ];
    rustLintToolchain = toolchain final "rustLintToolchain" [
      "cargo"
      "clippy"
      "rustc"
      "rustfmt"
    ];
    # How buildRustCrate compiles local crates; dependencies keep nixpkgs'
    # defaults (opt-level 3, one codegen unit). Override with an overlay of
    # your own: `rustLocalCrateSettings = prev.rustLocalCrateSettings // { ... }`.
    rustLocalCrateSettings = {
      # Parallel codegen within the crate: rebuilding only the own crates
      # takes a fraction of the time with one unit.
      codegenUnits = 16;
      # null keeps buildRustCrate's 3.
      optLevel = null;
      # `-C lto=` for crates with binaries, e.g. "thin" for cross-crate
      # inlining; null for none.
      lto = null;
    };
    # Whether rlibs carry LLVM bitcode next to the object code, for every
    # crate buildRustCrate builds. Only LTO reads it (generic and
    # `#[inline]` code comes from the crate metadata), so it is on with
    # `rustLocalCrateSettings.lto` and off without. Set it to true where a
    # crate asks for LTO by itself (`-C lto` in its `extraRustcOpts`).
    rustEmbedBitcode = final.rustLocalCrateSettings.lto != null;
    buildRustCrate = withSettings {
      settings = final.rustLocalCrateSettings;
      embedBitcode = final.rustEmbedBitcode;
    } (toolchainBuildRustCrate final prev);
    # Codegen units, opt-level, LTO and bitcode come from the profile that
    # Cargo.nix applies; buildRustCrate's own defaults stay below them.
    buildRustCrateForProfiles = withDocsFreeSources (toolchainBuildRustCrate final prev);
    defaultCrateOverrides = crateOverrides final prev;
    rustBuildDirHook = final.makeSetupHook { name = "rust-build-dir-hook"; } ./rust-build-dir-hook.sh;
    withCargoDependencies = final.callPackage ../cargo-dependencies { };
    rustToolchainPlatform =
      (final.makeRustPlatform {
        rustc = final.rustToolchain;
        cargo = final.rustToolchain;
      }).overrideScope
        (
          _: platform: {
            # buildRustPackage and every build that vendors with it.
            cargoSetupHook = platform.cargoSetupHook.overrideAttrs (old: {
              propagatedBuildInputs = old.propagatedBuildInputs or [ ] ++ [ final.rustBuildDirHook ];
            });
          }
        );
    # crate2nix's `crate2nixConfig` library at the `crate2nix` input: a
    # Cargo.nix generated with a base config and `"crate2nixLibDefault":
    # false` takes it as `crate2nixLib.crate2nixConfigLib`.
    crate2nixConfigLib = import "${inputs.crate2nix}/crate2nix/templates/nix/crate2nix/config.nix";
    # crate2nix's Nix library at the `crate2nix` input: a Cargo.nix
    # generated with `"embedLib": false` takes it as
    # `crate2nixLib.cargoNixLib`. Null for a crate2nix without it.
    cargoNixLib =
      let
        file = "${inputs.crate2nix}/crate2nix/templates/nix/crate2nix/lib.nix";
      in
      if builtins.pathExists file then import file else null;
    crate2nixWorkspace = import ../flake-modules/crate2nix-workspace.nix {
      pkgs = final;
      inherit lib;
    };
    # { <member> = derivation; } of the crate2nix workspace at `src` (a path
    # or store path with Cargo.nix), with Cargo's release profile when its
    # Cargo.toml has one (crate2nixWorkspace's `applyCargoProfiles`).
    # `{ root; applyCargoProfiles ? null; }` in place of `src` passes the
    # option on.
    crate2nixMembers =
      arg:
      let
        args =
          {
            root,
            applyCargoProfiles ? null,
          }:
          {
            inherit root applyCargoProfiles;
          };
        # A source may be an attribute set too (lib.cleanSourceWith, a
        # derivation); those have `outPath`.
        isArgs = builtins.isAttrs arg && !(arg ? outPath);
      in
      (final.crate2nixWorkspace (if isArgs then args arg else { root = arg; })).members;
  };

  config.perSystem =
    { config, pkgs, ... }:
    let
      rustPkgs = pkgs.extend inputs.self.overlays.rust;
      hello = rustPkgs.buildRustCrate {
        crateName = "hello";
        version = "0.1.0";
        src = ../checks/rust-hello;
      };
      # The same crate as a fetched dependency.
      helloDep = rustPkgs.buildRustCrate {
        crateName = "hello";
        version = "0.1.0";
        src = rustPkgs.writeTextDir "src/main.rs" "fn main() {}";
      };
      # A build script that needs the target's atomics and features, as
      # cargo gives them.
      targetCfg = rustPkgs.buildRustCrate {
        crateName = "target-cfg";
        version = "0.1.0";
        build = "build.rs";
        src = rustPkgs.runCommand "target-cfg-src" { } ''
          mkdir -p $out/src
          echo 'fn main() {}' > $out/src/main.rs
          cat > $out/build.rs <<'EOF'
          fn main() {
              let atomics = std::env::var("CARGO_CFG_TARGET_HAS_ATOMIC").unwrap();
              assert!(atomics.split(',').any(|a| a == "64"), "{atomics}");
              let features = std::env::var("CARGO_CFG_TARGET_FEATURE").unwrap();
              assert!(!features.is_empty());
          }
          EOF
        '';
      };
      codegenUnits = drv: lib.hasInfix "-C codegen-units=16" drv.buildPhase;
      noBitcode = drv: lib.hasInfix "-C embed-bitcode=no" drv.buildPhase;
      # With LTO for the binaries of local crates, and with bitcode alone.
      ltoPkgs = rustPkgs.extend (
        _: prev: {
          rustLocalCrateSettings = prev.rustLocalCrateSettings // {
            lto = "thin";
          };
        }
      );
      bitcodePkgs = rustPkgs.extend (_: _: { rustEmbedBitcode = true; });
      # LTO without the bitcode it reads fails evaluation.
      ltoWithoutBitcode =
        builtins.tryEval
          (helloOf (ltoPkgs.extend (_: _: { rustEmbedBitcode = false; }))).drvPath;
      helloOf =
        p:
        p.buildRustCrate {
          crateName = "hello";
          version = "0.1.0";
          src = ../checks/rust-hello;
        };
      ltoFixture = ltoPkgs.crate2nixWorkspace { root = ../checks/rust-workspace; };
      # The build directory is mapped in both kinds of builds.
      mapsBuildDir =
        lib.hasInfix "--remap-path-prefix=$NIX_BUILD_TOP=" hello.buildPhase
        && lib.any (
          hook: lib.elem rustPkgs.rustBuildDirHook (hook.propagatedBuildInputs or [ ])
        ) zlibPackage.nativeBuildInputs;
      # Links zlib from the Nix store, with crate2nix and with cargo.
      zlibCrate = rustPkgs.buildRustCrate {
        crateName = "rust-zlib";
        version = "0.1.0";
        edition = "2024";
        src = ../checks/rust-zlib;
        crateBin = [
          {
            name = "rust-zlib";
            path = "src/main.rs";
          }
        ];
        buildInputs = [ rustPkgs.zlib ];
      };
      zlibPackage = rustPkgs.rustToolchainPlatform.buildRustPackage {
        pname = "rust-zlib";
        version = "0.1.0";
        src = ../checks/rust-zlib;
        cargoLock.lockFile = ../checks/rust-zlib/Cargo.lock;
        buildInputs = [ rustPkgs.zlib ];
      };
      inherit (pkgs.stdenv.hostPlatform) isLinux;
      # rustc links with its rust-lld here (`gcc-ld/ld.lld`), elsewhere
      # with the linker of `cc`.
      selfContainedLld = pkgs.stdenv.hostPlatform.system == "x86_64-linux";

      # crate2nixWorkspace on the fixture ../checks/rust-workspace: the
      # members `hello` and `shout` and their path dependency `greet`, a
      # crate outside the workspace. With rustc timed; `untimed` for comparison.
      fixture = rustPkgs.crate2nixWorkspace {
        root = ../checks/rust-workspace;
        timeRustc = true;
      };
      untimed = rustPkgs.crate2nixWorkspace { root = ../checks/rust-workspace; };
      # ../checks/rust-unification, where crate2nix's "workspace" gives, as
      # cargo does, `x` and `z` (`r`'s `xx`) the feature `std` through `r`'s
      # weak `x?/std` and `xx?/std`, and `y`, which `x`'s `std` turns on,
      # its default, but `r` not its own feature `x` (and with it `extra`)
      # for the dependency `x` that `plain` enables as `dep:x`.
      unification = rustPkgs.crate2nixWorkspace {
        root = ../checks/rust-unification;
        featureUnification = "workspace";
      };
      # The features of each member resolved on its own: `hello` without
      # `greet`'s feature `shout`, which the member `shout` enables.
      perPackage = rustPkgs.crate2nixWorkspace {
        root = ../checks/rust-workspace;
        featureUnification = "package";
      };
      # A workspace module (`crate2nixConfig`): an environment variable for
      # `hello`; a module's `lib.mkDefault` beats the value passed to
      # crate2nixWorkspace, for the packages and the tests' graph alike.
      configured = rustPkgs.crate2nixWorkspace {
        root = ../checks/rust-workspace;
        crate2nixConfig.crates.hello.env.CONVENTIONS_CHECK = "set";
      };
      packageByModule = rustPkgs.crate2nixWorkspace {
        root = ../checks/rust-workspace;
        featureUnification = "workspace";
        crate2nixConfig.featureUnification = lib.mkDefault "package";
      };
      # Null for applyCargoProfiles, which leaves it to Cargo.nix, is refused.
      profilesNull =
        builtins.tryEval
          (rustPkgs.crate2nixWorkspace {
            root = ../checks/rust-workspace;
            crate2nixConfig.applyCargoProfiles = lib.mkForce null;
          }).members.hello.drvPath;
      withoutBaseConfig = rustPkgs.crate2nixWorkspace {
        root = ../checks/rust-workspace;
        crate2nixConfig.baseConfig = lib.mkForce null;
      };
      # A Cargo.nix without `crate2nixConfig` refuses modules.
      configWithoutArgument =
        builtins.tryEval
          (rustPkgs.crate2nixWorkspace {
            root = ../checks/rust-cargo-nix-without-profiles;
            applyCargoProfiles = false;
            crate2nixConfig = { };
          }).members;
      # With `repository`, rooted at conventions/nix: `fetched` and `flat`
      # built from a derivation, as dependencies from a registry are, and
      # `hello` with an override of its own, which the remap must survive.
      repositoryArgs = {
        root = ../checks/rust-workspace;
        timeRustc = true;
        repository = {
          root = ../.;
          url = "https://example.com/fixture";
        };
        crateOverrides = {
          fetched = _: { src = copied ../checks/rust-workspace/fetched; };
          flat = _: { src = copied ../checks/rust-workspace/flat; };
          hello = attrs: {
            extraRustcOpts = (attrs.extraRustcOpts or [ ]) ++ [ "-C debug-assertions=on" ];
            preConfigure = "echo hello: own preConfigure\n";
          };
        };
      };
      repositoryFixture = rustPkgs.crate2nixWorkspace repositoryArgs;
      copied = dir: pkgs.runCommand "copied-source" { } "cp -r ${dir} $out";
      repositoryClippy = (repositoryFixture.clippy "hello").clippyTests;
      nullRepository = rustPkgs.crate2nixWorkspace {
        root = ../checks/rust-workspace;
        repository = null;
      };
      # A local crate outside `repository.root` (greet) fails evaluation.
      outsideRoot =
        builtins.tryEval
          (rustPkgs.crate2nixWorkspace {
            root = ../checks/rust-workspace;
            repository = {
              root = ../checks/rust-workspace/crates;
              url = "https://example.com/fixture";
            };
          }).members.hello.drvPath;
      # greet from a source rooted at the fixture, where buildRustCrate
      # builds in ./greet (`workspace_member = null`): its path in the
      # repository would be wrong, so its build fails. Its dependencies are
      # repositoryFixture's.
      deepSource = pkgs.testers.testBuildFailure (
        depOf "greet"
          (rustPkgs.crate2nixWorkspace (
            repositoryArgs
            // {
              crateOverrides = repositoryArgs.crateOverrides // {
                greet = _: {
                  src = lib.fileset.toSource {
                    root = ../checks/rust-workspace;
                    fileset = ../checks/rust-workspace/greet;
                  };
                  workspace_member = null;
                };
              };
            }
          )).members.hello
      );
      # What `hello --locations` prints.
      repositoryLocations = pkgs.writeText "locations" ''
        hello checks/rust-workspace/crates/hello/src/main.rs
        greet checks/rust-workspace/greet/src/lib.rs
        fetched /fetched-0.1.0/src/lib.rs
        flat /flat-0.1.0/lib.rs
        flat::other /flat-0.1.0/other.rs
        repository https://example.com/fixture
        hello crate checks/rust-workspace/crates/hello
        greet crate checks/rust-workspace/greet
        fetched crate -
        debug assertions true
      '';
      # `drv`, failing to build unless its EXTRA_RUSTC_FLAGS, after
      # configure, are `flags`, in any order.
      withRemaps =
        flags: drv:
        drv.overrideAttrs (old: {
          postConfigure = (old.postConfigure or "") + ''
            printf '%s\n' $EXTRA_RUSTC_FLAGS | LC_ALL=C sort > flags
            printf '%s\n' ${lib.escapeShellArgs flags} | LC_ALL=C sort > want
            diff -u want flags
          '';
        });
      # The `rust` a crate builds with, when timed.
      timedRust =
        drv: lib.findFirst (p: lib.hasSuffix "-timed" (p.name or "")) null (drv.nativeBuildInputs or [ ]);
      helloClippy = (fixture.clippy "hello").clippyTests;
      # rustc-timed.rs compiled with the workspace lints (`-D warnings`),
      # metadata only. conventions' own Cargo.toml, the same as the
      # rust-workspace template's: the .envrc files already watch it.
      lintTimed =
        let
          lints = (lib.importTOML ../../Cargo.toml).workspace.lints;
          flags =
            prefix:
            lib.mapAttrsToList (
              name: v: {
                priority = v.priority or 0;
                flag = "--${v.level or v} ${prefix}${name}";
              }
            );
          sorted = lib.sortOn (f: f.priority) (flags "" lints.rust ++ flags "clippy::" lints.clippy);
        in
        ''
          TB_RUSTC_TOOLCHAIN=${rustPkgs.rustToolchain} ${rustPkgs.rustLintToolchain}/bin/clippy-driver \
            --edition 2024 --crate-type bin --emit metadata -o lint.rmeta \
            ${lib.concatMapStringsSep " " (f: f.flag) sorted} -D warnings \
            ${../flake-modules/rustc-timed.rs}
        '';
      # `drv`, failing to build unless the rustc on its PATH is timed.
      onTimedRustc =
        drv:
        drv.overrideAttrs (old: {
          preBuild = (old.preBuild or "") + ''
            case "$(command -v rustc)" in
              *-timed/bin/rustc) ;;
              *) echo "rustc is not timed: $(command -v rustc)"; exit 1 ;;
            esac
          '';
        });
      helloBinary = fixture.binary {
        package = "hello";
        pname = "greeter";
      };
      helloTest = fixture.test "hello" {
        inputs = [ pkgs.hello ];
        env.GREETING = "hi";
      };
      helloLibTest = fixture.test "hello" { kinds = [ "lib" ]; };
      helloTargetTest = fixture.test "hello" { targets = [ "hello" ]; };
      # The crate `name` among the dependencies of a `hello` derivation.
      depOf = name: drv: lib.findFirst (dep: dep.crateName == name) null drv.dependencies;
      greetOf = depOf "greet";
      # The features of `r`, or of its dependency `name`, in the unification
      # fixture's packages.
      unificationFeatures =
        name:
        let
          r = depOf "r" unification.members.two;
        in
        (if name == "r" then r else depOf name r).crateFeatures;
      # `r`'s features in a graph of `two` as cargo tree prints them: without
      # crate2nix's `dep:x` and `x/y` entries and the `default` it asks for
      # (`r` defines none).
      cargoFeaturesOfR =
        drv:
        lib.sort lib.lessThan (
          lib.filter (f: !(lib.hasPrefix "dep:" f || lib.hasInfix "/" f || f == "default"))
            (depOf "r" drv).crateFeatures
        );
      # The features of `y` that `one` builds for the build platform.
      hostY =
        (lib.findFirst (dep: dep.crateName == "y") null unification.members.one.buildDependencies)
        .crateFeatures;
      has = infix: drv: lib.hasInfix infix drv.buildPhase;
      # The `-C opt-level` rustc takes (the last), or null.
      lastOptLevel =
        drv:
        let
          matches = lib.filter lib.isList (builtins.split "-C opt-level=([0-3sz])" drv.buildPhase);
        in
        if matches == [ ] then null else lib.head (lib.last matches);
      staleLock = builtins.toFile "Cargo.lock" ''
        version = 4

        [[package]]
        name = "greet"
        version = "0.1.0"

        [[package]]
        name = "hello"
        version = "0.1.0"
        dependencies = ["greet", "anyhow"]

        [[package]]
        name = "anyhow"
        version = "1.0.0"
      '';
      staleCargoNix = builtins.tryEval (
        (rustPkgs.crate2nixWorkspace {
          root = ../checks/rust-workspace;
          lockFile = staleLock;
        }).cargoNixCurrent.drvPath
      );
      # Whether cargoNixCurrent evaluates with a member read from another
      # member's directory: `shout` from hello's, which has a binary
      # (src/main.rs) that shout's entry in Cargo.nix lacks (as after adding
      # a test), or `hello` from shout's, which lacks the file of hello's
      # binary. Both must fail; the fixture as it is passes (`cargo-nix` below).
      targetsCurrent =
        from: to:
        (builtins.tryEval
          (rustPkgs.crate2nixWorkspace {
            root = ../checks/rust-workspace;
            crate2nixConfig = {
              localCratesSrc = path: ../checks/rust-workspace + (if path == from then to else path);
            };
          }).cargoNixCurrent.drvPath
        ).success;
      staleTargets = targetsCurrent "/crates/shout" "/crates/hello";
      goneTarget = targetsCurrent "/crates/hello" "/crates/shout";
      # ../checks/rust-profiles with Cargo's profiles: `app` (a binary with
      # a build script), the proc macro `answer` and the dependency `dep`.
      # On without `applyCargoProfiles`: its Cargo.toml has a
      # `[profile.release]`.
      profiles = rustPkgs.crate2nixWorkspace { root = ../checks/rust-profiles; };
      profilesApp = profiles.members.app;
      # Forced off, and on with rustc timed.
      profilesOff = rustPkgs.crate2nixWorkspace {
        root = ../checks/rust-profiles;
        applyCargoProfiles = false;
      };
      profilesTimed = rustPkgs.crate2nixWorkspace {
        root = ../checks/rust-profiles;
        timeRustc = true;
      };
      # A cross build, to x86_64-linux on aarch64-linux, else to
      # aarch64-linux: the app for the target, the proc macro for the build
      # platform, both with the profile's flags.
      crossTarget =
        if pkgs.stdenv.buildPlatform.system == "aarch64-linux" then
          {
            pkgs = rustPkgs.pkgsCross.gnu64;
            rust = "x86_64-unknown-linux-gnu";
          }
        else
          {
            pkgs = rustPkgs.pkgsCross.aarch64-multiplatform;
            rust = "aarch64-unknown-linux-gnu";
          };
      profilesCross = (crossTarget.pkgs.extend inputs.self.overlays.rust).extend (
        _: _: { rustTargets = [ crossTarget.rust ]; }
      );
      profilesCrossApp =
        (profilesCross.crate2nixWorkspace { root = ../checks/rust-profiles; }).members.app;
      # A Cargo.nix without the argument fails evaluation with the
      # profile, and evaluates without it (forced off, or by default
      # without a Cargo.toml, so without `cargo-profile`).
      withoutArgument =
        applyCargoProfiles:
        rustPkgs.crate2nixWorkspace {
          root = ../checks/rust-cargo-nix-without-profiles;
          inherit applyCargoProfiles;
        };
      profilesWithoutArgument = builtins.tryEval (withoutArgument true).members;
      offWithoutArgument = builtins.tryEval (withoutArgument false).members;
      defaultWithoutArgument = builtins.tryEval (lib.attrNames ((withoutArgument null).checks { }));
      # crate2nixMembers, with the profile by default and forced off.
      membersDefault = rustPkgs.crate2nixMembers ../checks/rust-profiles;
      membersOff = rustPkgs.crate2nixMembers {
        root = ../checks/rust-profiles;
        applyCargoProfiles = false;
      };
      # With the overlay's settings for LTO and opt-level 1, which must
      # not reach it.
      profilesOverlaySettings =
        (ltoPkgs.extend (
          _: prev: {
            rustLocalCrateSettings = prev.rustLocalCrateSettings // {
              optLevel = 1;
            };
          }
        )).crate2nixWorkspace
          {
            root = ../checks/rust-profiles;
            applyCargoProfiles = true;
          };
      standardProfile = import ../lib/cargo-release-profile.nix;
      # `cargo-profile` of a Cargo.toml with another opt-level and LTO and
      # without codegen-units, of a Cargo.nix generated without the
      # profile (rust-workspace's), and of one generated before a
      # `build-override` was added.
      wrongProfile =
        pkgs.testers.testBuildFailure
          (rustPkgs.crate2nixWorkspace {
            root = ../checks/rust-profiles;
            applyCargoProfiles = true;
            releaseProfile = removeAttrs standardProfile [ "codegen-units" ] // {
              opt-level = 2;
              lto = "thin";
              panic = "abort";
            };
          }).cargoProfileStandard;
      staleProfile =
        pkgs.testers.testBuildFailure
          (rustPkgs.crate2nixWorkspace {
            root = ../checks/rust-workspace;
            applyCargoProfiles = true;
            releaseProfile = standardProfile;
          }).cargoProfileStandard;
      staleOverride =
        pkgs.testers.testBuildFailure
          (rustPkgs.crate2nixWorkspace {
            root = ../checks/rust-profiles;
            releaseProfile = standardProfile // {
              build-override.opt-level = 0;
            };
          }).cargoProfileStandard;
    in
    {
      # The binaries start without LD_LIBRARY_PATH: on Linux, RUNPATH names
      # zlib, also when rust-lld links (the ld wrapper of rust-toolchain.nix).
      checks.rust-linker = pkgs.runCommand "rust-linker" { nativeBuildInputs = [ pkgs.binutils ]; } ''
        for bin in ${zlibCrate}/bin/rust-zlib ${zlibPackage}/bin/rust-zlib; do
          echo "$bin"
          "$bin" | grep '^zlib ${rustPkgs.zlib.version}$'
          ${lib.optionalString isLinux ''
            readelf -p .comment "$bin" | grep ${lib.optionalString (!selfContainedLld) "-v"} 'Linker: LLD'
            readelf -d "$bin" | grep -E 'RUNPATH.*${lib.getLib rustPkgs.zlib}/lib'
          ''}
        done
        touch $out
      '';

      # The overlay's rustc is the dev shell's, buildRustCrate builds with it
      # and applies the local settings to local crates only; the crate
      # overrides take its cargo, not nixpkgs'; a cross set builds its
      # build-platform crates with the native toolchain; a native build
      # passes no `--target`, to a member nor to its dependency.
      checks.rust-overlay =
        assert lib.assertMsg (
          !has "--target" fixture.members.hello && !has "--target" (greetOf fixture.members.hello)
        ) "overlays.rust: a native build passes --target";
        assert lib.assertMsg (lib.elem rustPkgs.rustToolchain hello.nativeBuildInputs)
          "overlays.rust: buildRustCrate does not use pkgs.rustToolchain";
        assert lib.assertMsg (
          codegenUnits hello && !codegenUnits helloDep
        ) "overlays.rust: rustLocalCrateSettings apply to the wrong crates";
        assert lib.assertMsg (
          rustPkgs.rustToolchainPlatform.rust.rustc == rustPkgs.rustToolchain
        ) "overlays.rust: rustToolchainPlatform does not use pkgs.rustToolchain";
        assert lib.assertMsg mapsBuildDir "overlays.rust: a build does not map the build directory";
        assert lib.assertMsg (lib.hasInfix
          # hasInfix makes a regex of it, which may not refer to a store path.
          (builtins.unsafeDiscardStringContext "${lib.getBin rustPkgs.buildPackages.rustToolchain}/bin/cargo")
          (rustPkgs.defaultCrateOverrides.proc-macro-crate { version = "3.5.0"; }).postPatch or ""
        ) "overlays.rust: defaultCrateOverrides.proc-macro-crate does not use pkgs.rustToolchain's cargo";
        assert lib.assertMsg (
          let
            cross = rustPkgs.pkgsCross.${if isLinux then "musl64" else "aarch64-multiplatform"}.buildPackages;
          in
          cross.rustToolchain.outPath == rustPkgs.rustToolchain.outPath
          && cross.rustLintToolchain.outPath == rustPkgs.rustLintToolchain.outPath
        ) "overlays.rust: a cross set's build-platform toolchain is not the native one";
        rustPkgs.runCommand "rust-overlay" { } ''
          want=$(${config.conventions.rust.toolchain}/bin/rustc --version)
          have=$(${rustPkgs.rustToolchain}/bin/rustc --version)
          if [ "$have" != "$want" ]; then
            echo "overlays.rust has $have, the dev shell $want" >&2
            exit 1
          fi
          ${hello}/bin/hello
          ${targetCfg}/bin/target-cfg
          touch $out
        '';

      # withCargoDependencies: the build compiles the crates of the
      # workspace and beside it, and no dependency; its test, whose path the
      # manifest names, runs with the crates and not their stubs. `cfg-if` is
      # both a path crate, which only a feature turns on, and a dependency
      # from the registry: neither is kept.
      checks.rust-cargo-dependencies =
        let
          app =
            rustPkgs.withCargoDependencies
              { commands = "cargo test --no-run --offline --locked --features app/ours"; }
              (
                rustPkgs.stdenv.mkDerivation {
                  name = "app";
                  src = lib.cleanSource ../checks/rust-cargo-dependencies;
                  sourceRoot = "source/workspace";
                  cargoDeps = rustPkgs.rustToolchainPlatform.importCargoLock {
                    lockFile = ../checks/rust-cargo-dependencies/workspace/Cargo.lock;
                  };
                  nativeBuildInputs = [
                    rustPkgs.rustToolchainPlatform.cargoSetupHook
                    rustPkgs.rustToolchain
                  ];
                  buildPhase = ''
                    runHook preBuild
                    export HOME=$TMPDIR
                    cargo test --offline --locked --features app/ours 2>&1 | tee log
                    runHook postBuild
                  '';
                  installPhase = "cp log $out";
                }
              );
        in
        pkgs.runCommand "rust-cargo-dependencies" { } ''
          [ "$(cd ${app.cargoDependencies}/target/debug/build && echo *)" = itoa ]
          grep -F 'Compiling app v' ${app}
          grep -F 'Compiling outside v' ${app}
          grep -F 'Compiling cfg-if v0.1.0 ' ${app}
          if grep -F 'Compiling itoa' ${app}; then exit 1; fi
          grep -F 'test prints_twice ... ok' ${app}
          touch $out
        '';
      # The fixes of crateFixes still match the sources they patch:
      # multiversion-macros 0.8.1 has no HashMap left in its dispatcher;
      # 0.9, which has the fix upstream, is left alone. aws-lc-sys uses the
      # AWS-LC it bundles in a cross build and nixpkgs' aws-lc natively.
      checks.rust-crate-fixes =
        let
          awsLcSys = p: p.defaultCrateOverrides.aws-lc-sys { version = "0.47.0"; };
          cross = awsLcSys rustPkgs.pkgsCross.aarch64-multiplatform-musl;
          native = awsLcSys rustPkgs;
          version = "0.8.1";
          crate = {
            crateName = "multiversion-macros";
            inherit version;
            src = pkgs.fetchurl {
              name = "multiversion-macros-${version}.tar.gz";
              url = "https://static.crates.io/crates/multiversion-macros/multiversion-macros-${version}.crate";
              sha256 = "1q9mrsfiimiv6m1yrimwa8vndhxhs0p8aif6hwfs5njf7qy0qpm0";
            };
          };
          fixed = crate // rustPkgs.defaultCrateOverrides.multiversion-macros crate;
        in
        assert lib.assertMsg (
          (rustPkgs.defaultCrateOverrides.multiversion-macros (crate // { version = "0.9.2"; })) == { }
        ) "overlays.rust: the multiversion-macros fix applies to 0.9, which needs none";
        assert lib.assertMsg (
          cross.env.AWS_LC_SYS_USE_SYSTEM == 0 && cross.buildInputs == [ ]
        ) "overlays.rust: a cross build of aws-lc-sys links nixpkgs' aws-lc";
        assert lib.assertMsg (
          native.env.AWS_LC_SYS_USE_SYSTEM or null == 1
        ) "overlays.rust: a native build of aws-lc-sys no longer links nixpkgs' aws-lc";
        pkgs.runCommand "rust-crate-fixes" { } ''
          tar xzf ${fixed.src}
          cd multiversion-macros-${version}
          ${fixed.postPatch}
          grep -q 'BTreeMap<_, _>' src/dispatcher.rs
          if grep -n HashMap src/dispatcher.rs; then
            echo "multiversion-macros ${version}: a HashMap is left in the dispatcher" >&2
            exit 1
          fi
          touch $out
        '';

      # Bitcode in rlibs: by default no crate has it, local (greet) or not,
      # and the flag comes before a crate's own options; with
      # `rustLocalCrateSettings.lto` every crate has it and hello's binary
      # is built with LTO over greet's rlib, which fails without its
      # bitcode; `rustEmbedBitcode = true` keeps it without LTO, false with
      # `lto` fails evaluation. The section is looked for in ELF objects,
      # so on Linux only.
      checks.rust-bitcode =
        let
          own = rustPkgs.buildRustCrate {
            crateName = "hello";
            version = "0.1.0";
            src = ../checks/rust-hello;
            extraRustcOpts = [ "-C embed-bitcode=yes" ];
          };
          # Fails unless the rlibs of `drv`'s `lib` output have (`want` 1)
          # or lack (0) the section `.llvmbc`.
          bitcode =
            want: drv:
            lib.optionalString isLinux ''
              for rlib in ${drv.lib}/lib/*.rlib; do
                mkdir members && (cd members && ar x "$rlib")
                have=0
                for member in members/*.o; do
                  if readelf -SW "$member" | grep -qF ' .llvmbc '; then have=1; fi
                done
                rm -r members
                echo "$rlib: bitcode $have, expected ${toString want}"
                [ "$have" = ${toString want} ]
              done
            '';
        in
        assert lib.assertMsg (
          noBitcode hello
          && noBitcode helloDep
          && noBitcode (greetOf untimed.members.hello)
          && lib.hasInfix "-C embed-bitcode=no -C embed-bitcode=yes" own.buildPhase
        ) "overlays.rust: a crate is built with bitcode, or its own flag does not come last";
        assert lib.assertMsg (
          !noBitcode (helloOf ltoPkgs)
          && !noBitcode ltoFixture.members.hello
          && lib.hasInfix "-C lto=thin" ltoFixture.members.hello.buildPhase
          && !noBitcode (greetOf ltoFixture.members.hello)
          && !lib.hasInfix "-C lto" (greetOf ltoFixture.members.hello).buildPhase
        ) "overlays.rust: with `lto`, a crate is built without bitcode or a library with LTO";
        assert lib.assertMsg (
          !noBitcode (helloOf bitcodePkgs) && !lib.hasInfix "-C lto" (helloOf bitcodePkgs).buildPhase
        ) "overlays.rust: rustEmbedBitcode does not keep the bitcode, or turns LTO on";
        assert lib.assertMsg (
          !ltoWithoutBitcode.success
        ) "overlays.rust: `lto` with `rustEmbedBitcode = false` evaluates";
        pkgs.runCommand "rust-bitcode" { nativeBuildInputs = [ pkgs.binutils ]; } ''
          ${bitcode 0 (greetOf untimed.members.hello)}
          ${bitcode 1 (greetOf ltoFixture.members.hello)}
          [ "$(${ltoFixture.members.hello}/bin/hello)" = "$(${untimed.members.hello}/bin/hello)" ]
          touch $out
        '';

      # timeRustc: rustc is timed in the packages and in clippy (on top of
      # its toolchain), not without it, and it is the one the builds of
      # `greet` and of clippy run; the line it prints; rustc's output and
      # exit code as they were; the same binary as the real rustc; the program
      # passes the template's lints.
      checks.rust-timed =
        let
          rustc = "${timedRust fixture.members.hello}/bin/rustc";
          line =
            crate: type:
            ''^@tb-rustc \{"crate":"${crate}","type":"${type}","wall":[0-9.]+,"user":[0-9.]+,"system":[0-9.]+,"maxrss_kb":[0-9]+,"blocks_in":[0-9]+,"blocks_out":[0-9]+\}$'';
        in
        assert lib.assertMsg (
          timedRust fixture.members.hello != null
          && timedRust (greetOf fixture.members.hello) != null
          && timedRust untimed.members.hello == null
          && lib.elem "${rustPkgs.rustLintToolchain}" (map toString (timedRust helloClippy).paths)
        ) "crate2nixWorkspace: timeRustc wraps the wrong rustc";
        pkgs.runCommandCC "rust-timed" { nativeBuildInputs = [ pkgs.diffutils ]; } ''
          : ${onTimedRustc (greetOf fixture.members.hello)}
          : ${onTimedRustc helloClippy}
          # The same program as the real rustc compiles. Not the crates'
          # binaries: buildRustCrate's `-C metadata` hashes the toolchain's
          # store path, so the timed builds' symbols differ.
          echo 'fn main() { println!("hello"); }' > main.rs
          mkdir timed real
          ${rustc} --crate-name main --crate-type bin -C opt-level=2 -o timed/main main.rs 2> err || { cat err; exit 1; }
          grep -E '${line "main" "bin"}' err
          ${rustPkgs.rustToolchain}/bin/rustc --crate-name main --crate-type bin -C opt-level=2 -o real/main main.rs
          cmp timed/main real/main
          # The wrapper's own remap (of the real toolchain) is not tested:
          # without rust-src no path of the toolchain reaches the outputs. It
          # matters for a toolchain with rust-src.
          echo 'pub fn f() {}' > ok.rs
          ${rustc} --crate-name ok --crate-type lib ok.rs 2> err
          grep -E '${line "ok" "lib"}' err
          echo 'pub fn f() { x }' > bad.rs
          rc=0
          ${rustc} --crate-name bad --crate-type lib bad.rs 2> err || rc=$?
          [ "$rc" = 1 ]
          grep -F 'error[E0425]' err
          grep -E '${line "bad" "lib"}' err
          [ "$(${rustc} --version 2>&1)" = "$(${rustPkgs.rustToolchain}/bin/rustc --version)" ]
          ${lintTimed}
          touch $out
        '';

      # crate2nixWorkspace: the checks have their names; the members share
      # `greet` with the features of both (featureUnification), and
      # rust-unification gets cargo's weak features and its build
      # dependency `y` without `a`; the
      # clippy derivation compiles the member's binary and tests with
      # clippy-driver and the toolchain that has it, the workspace lints
      # and the test flags; the test run has its inputs and environment; `binary` is the
      # package's derivation with its program named; the dependency
      # outside the workspace is the package's derivation in every graph
      # (a member compiles again with the test flags; a registry dependency
      # differs where the dev-dependencies change its features, as with
      # cargo); a stale lock fails cargo-nix, and so does a member's target
      # that Cargo.nix lacks. The fixture's test and clippy
      # are built and run too.
      checks.rust-crate2nix =
        assert lib.assertMsg (
          lib.attrNames (fixture.checks { }) == [
            "cargo-nix"
            "crate-hello"
            "crate-hello-clippy"
            "crate-hello-test"
            "crate-shout"
            "crate-shout-clippy"
            "crate-shout-test"
          ]
        ) "crate2nixWorkspace: checks are named differently";
        assert lib.assertMsg
          (
            lib.elem "shout" (greetOf fixture.members.hello).crateFeatures
            && (greetOf fixture.members.hello).drvPath == (greetOf fixture.members.shout).drvPath
            && !lib.elem "shout" (greetOf perPackage.members.hello).crateFeatures
          )
          "crate2nixWorkspace: the members' features are not unified, or are with featureUnification = \"package\"";
        assert lib.assertMsg
          (
            # The packages' set and the tests' and clippy's, as `cargo tree
            # -e no-dev` and `-e normal,build,dev` give them.
            cargoFeaturesOfR unification.members.two == [
              "other"
              "plain"
              "weak"
            ]
            &&
              cargoFeaturesOfR (unification.clippy "two").clippyTests == [
                "other"
                "plain"
                "weak"
              ]
            && !lib.elem "extra" (unificationFeatures "r")
            && lib.elem "std" (unificationFeatures "x")
            && lib.elem "std" (unificationFeatures "z")
            && lib.elem "a" (depOf "y" (depOf "x" (depOf "r" unification.members.two))).crateFeatures
            && !lib.elem "a" hostY
          )
          "crate2nixWorkspace: crate2nix's shared sets miss cargo's weak-feature unification, or enable `r`'s own feature `x` for its dependency `x`";
        assert lib.assertMsg (
          helloClippy.name == "rust_hello-0.1.0-test-clippy"
          && has "--emit=metadata" helloClippy
          && has "--emit=metadata" (fixture.clippy "hello").clippy
          && has ''RUSTC_DRIVER="clippy-driver"'' helloClippy
          && has "CAP_LINTS RUSTC_DRIVER" helloClippy
          && has "\\tbuild_bin_test \"%s\"" helloClippy
          && !has "\\tbuild_bin_test \"%s\"" fixture.members.hello
          && has "-D warnings" helloClippy
          && has "-W clippy::pedantic" helloClippy
          && has "-D unsafe_code" helloClippy
          && has "-C debug-assertions=on" helloClippy
          && lastOptLevel helloClippy == "0"
          && helloClippy.capLints == "forbid"
          && lib.elem rustPkgs.rustLintToolchain helloClippy.nativeBuildInputs
          && !has "clippy-driver" (greetOf helloClippy)
        ) "crate2nixWorkspace: the clippy derivation has the wrong flags";
        assert lib.assertMsg (
          # crate2nix compiles the tests with `CARGO_MANIFEST_DIR` in the
          # store (the fixture's test reads tests/fixtures/name.txt through
          # it), the package with cargo's view.
          # (hasInfix matches a regex, which may not name a store path.)
          lib.hasInfix
            (builtins.unsafeDiscardStringContext "export CARGO_MANIFEST_DIR=${fixture.members.hello.src}")
            (builtins.unsafeDiscardStringContext (helloTest.testCrate.postConfigure or ""))
          && !lib.hasInfix "CARGO_MANIFEST_DIR" (fixture.members.hello.postConfigure or "")
        ) "crate2nixWorkspace: the tests are not compiled with CARGO_MANIFEST_DIR in the store";
        assert lib.assertMsg (
          lastOptLevel helloTest.testCrate == "1"
          && has "-C debug-assertions=on" helloTest.testCrate
          && lastOptLevel (depOf "fetched" helloTest.testCrate) == "3"
        ) "crate2nixWorkspace: the member's test build is not at opt-level 1, or a dependency is";
        assert lib.assertMsg (
          lib.hasInfix "rust_hello-0.1.0-test" helloTest.checkPhase
          && lib.elem pkgs.hello helloTest.nativeBuildInputs
          && lib.hasInfix "GREETING" helloTest.checkPhase
          && helloTest.testCrate.drvPath == (fixture.test "hello" { }).testCrate.drvPath
        ) "crate2nixWorkspace: the test run has the wrong inputs";
        assert lib.assertMsg (
          has "TEST_KINDS_BUILD_LIB" helloLibTest.testCrate && !has "TEST_KINDS_BUILD_LIB" helloTest.testCrate
        ) "crate2nixWorkspace: `kinds` does not reach crate2nix's buildRustCrate";
        assert lib.assertMsg (
          helloTargetTest.testCrate.drvPath == helloTest.testCrate.drvPath
          && !(builtins.tryEval (fixture.test "hello" { targets = [ "nope" ]; }).drvPath).success
        ) "crate2nixWorkspace: `targets` does not reach crate2nix's `runTests`, or builds the tests again";
        assert lib.assertMsg (
          (greetOf fixture.members.hello).drvPath == (greetOf helloClippy).drvPath
        ) "crate2nixWorkspace: the clippy graph builds the dependency again";
        assert lib.assertMsg (
          helloBinary.drvPath == fixture.members.hello.drvPath
          && helloBinary.meta.mainProgram == "greeter"
          &&
            (helloBinary.overrideAttrs (_: {
              postInstall = "true";
            })).meta.mainProgram == "greeter"
        ) "crate2nixWorkspace: binary is a derivation of its own, or a variant loses its name";
        assert lib.assertMsg (
          !staleCargoNix.success
        ) "crate2nixWorkspace: cargoNixCurrent accepts a stale lock";
        assert lib.assertMsg (
          !staleTargets
        ) "crate2nixWorkspace: cargoNixCurrent accepts a Cargo.nix without a member's target";
        assert lib.assertMsg (
          !goneTarget
        ) "crate2nixWorkspace: cargoNixCurrent accepts a target whose file is gone";
        pkgs.linkFarm "rust-crate2nix" (
          {
            cargo-nix = fixture.cargoNixCurrent;
            test = fixture.test "hello" { };
            test-with-inputs = helloTest.overrideAttrs {
              preCheck = ''
                test "$GREETING" = hi
                command -v hello
              '';
            };
            test-lib = helloLibTest;
            test-targets = helloTargetTest;
          }
          // {
            clippy = fixture.clippy "hello";
          }
        );

      # crate2nixWorkspace's `repository`: file!() of the local crates
      # (hello's binary, greet's library) relative to the root, of the
      # others (fetched's library under src/, flat's at the top with a
      # module next to it) under /<name>-<version>/; the variables in the
      # local crates alone; one remap per top-level entry of a crate, none
      # of the empty prefix; hello's own override kept (its flag and
      # preConfigure); the same dependencies and remap in the clippy graph
      # (the tests and clippy build); null changes no derivation; a local
      # crate outside the root fails evaluation, one built below the top of
      # its source fails to build.
      checks.rust-crate2nix-config =
        assert lib.assertMsg (
          (configured.members.hello.CONVENTIONS_CHECK or null) == "set"
        ) "crate2nixWorkspace: a crate2nixConfig module does not reach the crate";
        assert lib.assertMsg
          (
            (packageByModule.members.hello).drvPath == perPackage.members.hello.drvPath
            && (packageByModule.test "hello" { }).drvPath == (perPackage.test "hello" { }).drvPath
            && (packageByModule.clippy "hello").drvPath == (perPackage.clippy "hello").drvPath
          )
          "crate2nixWorkspace: a module's featureUnification does not beat the passed value in the packages and the tests";
        assert lib.assertMsg (
          !configWithoutArgument.success
        ) "crate2nixWorkspace: crate2nixConfig is not refused for a Cargo.nix without the argument";
        assert lib.assertMsg (
          !profilesNull.success
        ) "crate2nixWorkspace: a module's applyCargoProfiles = null is not refused";
        # The base config of crate2nix-config.nix ("0.16-workspace"): the
        # workspace's crates show their warnings, which a module can turn
        # off with the base config.
        assert lib.assertMsg (
          untimed.members.hello.capLints or null == "warn"
          && (greetOf untimed.members.hello).capLints or null == "warn"
          && withoutBaseConfig.members.hello.capLints or null != "warn"
        ) "crate2nixWorkspace: the base config of crate2nix-config.nix does not apply";
        pkgs.runCommand "rust-crate2nix-config" { } "touch $out";
      checks.rust-crate2nix-repository =
        let
          hello = repositoryFixture.members.hello;
          remap = dir: entry: "--remap-path-prefix=${entry}=${dir}/${entry}";
        in
        assert lib.assertMsg (
          nullRepository.members.hello.drvPath == untimed.members.hello.drvPath
          && (nullRepository.test "hello" { }).drvPath == (untimed.test "hello" { }).drvPath
          && (nullRepository.clippy "hello").drvPath == (untimed.clippy "hello").drvPath
        ) "crate2nixWorkspace: `repository = null` changes the derivations";
        assert lib.assertMsg (
          lib.hasPrefix "echo hello: own preConfigure\n" hello.preConfigure
          && has "-C debug-assertions=on" hello
        ) "crate2nixWorkspace: `repository` drops a crate's own override";
        assert lib.assertMsg (
          lib.all (name: (depOf name hello).drvPath == (depOf name repositoryClippy).drvPath) [
            "fetched"
            "flat"
            "greet"
          ]
          && repositoryClippy.preConfigure == hello.preConfigure
          && repositoryClippy.CRATE_PATH_IN_REPOSITORY == hello.CRATE_PATH_IN_REPOSITORY
        ) "crate2nixWorkspace: the clippy graph has other remaps or dependencies";
        assert lib.assertMsg (
          !outsideRoot.success
        ) "crate2nixWorkspace: a local crate outside repository.root evaluates";
        pkgs.runCommand "rust-crate2nix-repository" { nativeBuildInputs = [ pkgs.diffutils ]; } ''
          ${hello}/bin/hello --locations > locations
          diff -u ${repositoryLocations} locations
          : ${
            withRemaps (map (remap "checks/rust-workspace/crates/hello") [
              "Cargo.toml"
              "src"
              "tests"
            ]) hello
          }
          : ${
            withRemaps (map (remap "/flat-0.1.0") [
              "Cargo.toml"
              "lib.rs"
              "other.rs"
            ]) (depOf "flat" hello)
          }
          grep -F 'the local crate greet builds in' ${deepSource.out}/testBuildFailure.log
          : ${repositoryFixture.test "hello" { }}
          : ${repositoryClippy}
          touch $out
        '';

      # crate2nixWorkspace's `applyCargoProfiles`, on by default for a
      # Cargo.toml with `[profile.release]`: `cargo-profile` among the
      # checks; every crate, the dependency, the proc macro and the build
      # script too, gets the standard profile's flags with cargo's 16
      # codegen units and `-C embed-bitcode=no`, and none of the overlay's
      # settings (LTO, opt-level); the local crates' sources lose their
      # Markdown; the program and its build script have overflow checks;
      # tests and clippy build; false forces it off, and rust-workspace
      # (no `[profile.release]`) stays off; it combines with timeRustc and
      # a cross build; a Cargo.nix without the argument fails evaluation;
      # `cargo-profile` passes, and fails naming the keys of a wrong
      # Cargo.toml, a Cargo.nix generated without the profile, or a stale
      # Cargo.nix.
      checks.rust-crate2nix-profiles =
        let
          flags = "-C opt-level=3 -C debuginfo=0 -C debug-assertions=off -C overflow-checks=on";
          profiled =
            drv:
            has "-C codegen-units=16" drv
            && has flags drv
            && has "-C embed-bitcode=no" drv
            && !has "-C strip" drv;
        in
        assert lib.assertMsg (
          lib.attrNames (profiles.checks { }) == [
            "cargo-nix"
            "cargo-profile"
            "crate-answer"
            "crate-answer-clippy"
            "crate-answer-test"
            "crate-app"
            "crate-app-clippy"
            "crate-app-test"
          ]
        ) "crate2nixWorkspace: with applyCargoProfiles, the checks are named differently";
        assert lib.assertMsg (
          profiled profilesApp
          && profiled (depOf "dep" profilesApp)
          && profiled (depOf "answer" profilesApp)
          && lib.hasInfix "--crate-type bin -C opt-level=3 -C codegen-units=16 ${flags} -C codegen-units=16 -C embed-bitcode=no" profilesApp.configurePhase
        ) "crate2nixWorkspace: with applyCargoProfiles, a crate misses the profile's flags";
        assert lib.assertMsg (
          !has "-C lto" profilesOverlaySettings.members.app
          && !has "-C opt-level=1" profilesOverlaySettings.members.app
          && profilesOverlaySettings.members.app.drvPath == profilesApp.drvPath
        ) "crate2nixWorkspace: with applyCargoProfiles, the overlay's settings apply";
        assert lib.assertMsg
          (
            !(profilesOff.checks { } ? cargo-profile)
            && !has "-C overflow-checks=on" profilesOff.members.app
            && !(untimed.checks { } ? cargo-profile)
          )
          "crate2nixWorkspace: applyCargoProfiles = false, or a Cargo.toml without [profile.release], applies the profile";
        assert lib.assertMsg (
          timedRust profilesTimed.members.app != null && profiled profilesTimed.members.app
        ) "crate2nixWorkspace: timeRustc with the profile loses one of them";
        assert lib.assertMsg (
          has "--target ${crossTarget.rust}" profilesCrossApp
          && profiled profilesCrossApp
          && !has "--target" (depOf "answer" profilesCrossApp)
          && profiled (depOf "answer" profilesCrossApp)
        ) "crate2nixWorkspace: a cross build with the profile misses its flags or targets";
        assert lib.assertMsg
          (
            !profilesWithoutArgument.success
            && offWithoutArgument.success
            && defaultWithoutArgument.value or null == [ "cargo-nix" ]
          )
          "crate2nixWorkspace: a Cargo.nix without the argument evaluates with the profile, or fails without it";
        # With the profile's flags in the crate's options: the tests' and
        # clippy's opt-levels still come last.
        assert lib.assertMsg (
          lastOptLevel (profiles.test "app" { }).testCrate == "1"
          && lastOptLevel (profiles.clippy "app").clippyTests == "0"
          && lastOptLevel (profiles.clippy "app").clippy == "0"
          && (depOf "dep" (profiles.test "app" { }).testCrate).drvPath == (depOf "dep" profilesApp).drvPath
        ) "crate2nixWorkspace: with the profile, the test build is not at opt-level 1 or clippy not at 0";
        assert lib.assertMsg (
          membersDefault.app.drvPath == profilesApp.drvPath
          && membersOff.app.drvPath == profilesOff.members.app.drvPath
        ) "crate2nixMembers: the profile does not follow Cargo.toml or applyCargoProfiles";
        pkgs.runCommand "rust-crate2nix-profiles" { } ''
          [ -e ${../checks/rust-profiles/crates/app/README.md} ]
          [ ! -e ${profilesApp.src}/README.md ]
          [ "$(${profilesApp}/bin/app)" = "hello 42
          build script overflow checks true" ]
          if ${profilesApp}/bin/app overflow 2> err; then exit 1; fi
          grep -F 'attempt to add with overflow' err
          : ${profiles.test "app" { }} ${profiles.clippy "app"} ${profiles.cargoProfileStandard}
          log=${wrongProfile}/testBuildFailure.log
          grep -F 'Cargo.toml: codegen-units = unset, expected 16' $log
          grep -F 'Cargo.toml: lto = "thin", expected false' $log
          grep -F 'Cargo.toml: opt-level = 2, expected 3' $log
          [ "$(grep -c 'Cargo\.\(toml\|nix\): ' $log)" = 3 ]
          grep -F 'Cargo.nix is stale: run `crate2nix generate`' $log
          log=${staleProfile}/testBuildFailure.log
          grep -F 'Cargo.nix: overflow-checks = unset, expected true' $log
          grep -F 'Cargo.nix is stale' $log
          if grep -F 'Cargo.toml: ' $log; then exit 1; fi
          log=${staleOverride}/testBuildFailure.log
          grep -F 'Cargo.nix is stale' $log
          if grep 'Cargo\.\(toml\|nix\): ' $log; then exit 1; fi
          touch $out
        '';
    };
}
