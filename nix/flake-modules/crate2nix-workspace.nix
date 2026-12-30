# pkgs.crate2nixWorkspace (overlays.rust): a Cargo workspace from its
# committed Cargo.nix (crate2nix), built with the overlay's buildRustCrate,
# or with pkgs.buildRustCrateForProfiles and Cargo's release profile
# (`applyCargoProfiles`, below).
# It gives the members' packages, each member's tests and clippy as
# derivations of their own, the cargo-based lint and the check that
# Cargo.nix is current. flakeModules.rust uses it for the workspace of a
# repository; a project flake with sources of its own calls it directly.
# See the skill `rust-build`.
#
# `featureUnification = "workspace"` (the default where Cargo.nix has the
# setting) resolves the features of the dependencies for all members
# together, as `cargo build` at the workspace root does: the members'
# packages share one derivation of each dependency. The test and clippyTests
# graphs share a second feature set, which adds the features that the
# members' dev-dependencies enable; a dependency whose features, and whose
# dependencies' features, they do not change is the package's derivation,
# so it compiles once. The member itself, and a member it depends on,
# compiles again with the test flags (and clippy-driver for the one
# linted). With "package", each member's graph has the features that
# member needs, as `cargo build -p <member>`.
#
# crate2nix runs the tests and checks the regular and test targets with
# clippy-driver. The regular Clippy check uses the package graph, and
# clippyTests uses the test graph with dev-dependencies. Both emit metadata.
#
# `repository` remaps the source paths of every crate of both graphs
# (`file!()`, so panic locations, tracing's call sites and debug info).
# buildRustCrate compiles with paths relative to the crate (`src/main.rs`),
# which its own `--remap-path-prefix` of the build directory does not
# touch. The remap is a crateOverride of every crate, applied after the
# crate's own (its final `src` decides), in the same way in all graphs, so
# that they share the dependencies' derivations. Its flags go to
# `EXTRA_RUSTC_FLAGS`, which build-rust-crate's lib.sh passes to
# every rustc call of the library, binaries and tests (not to build.rs);
# buildRustCrate does not set it itself. A local crate's Cargo.toml must be
# at the top of its source, or at its `workspace_member`: its build fails
# where buildRustCrate builds it in another directory (a `src` rooted above
# the crate with `workspace_member = null`), whose path in the repository
# would be wrong.
#
# With `applyCargoProfiles`, by default on when the root Cargo.toml has a
# `[profile.release]` table, the crates build with that profile, nearly
# as `cargo build --release` does (the exception below): Cargo.nix gets
# `applyCargoProfiles = true`, `cargoProfileDefaults = true` and
# `cargoProfile = "release"`, so crate2nix passes the flags cargo passes
# (cargo's defaults for what the profile leaves out, `-C
# embed-bitcode=no` without LTO), and the crates build with
# pkgs.buildRustCrateForProfiles: the overlay's toolchain and docs-free
# sources, none of its rustLocalCrateSettings or bitcode handling. The
# profile must be the standard one (../lib/cargo-release-profile.nix):
# the check `cargo-profile` compares it with Cargo.toml's and with the
# one Cargo.nix was generated with, and fails when Cargo.nix was generated
# from another `[profile.release]`. Build scripts and proc macros get the
# profile's settings too, opt-level 3: crate2nix does not apply cargo's
# implicit `build-override` defaults (opt-level 0 for them). The members'
# tests build with the profile `ci-test` (`conventionsModule`); clippy
# appends its flags after the profile's, so they win.
#
# A Cargo.nix that takes `crate2nixConfig` gets the settings above as a
# module (`conventionsModule`) and the workspace's modules
# (`crate2nixConfig`) with it, and, where it takes `crate2nixLib`,
# pkgs.cargoNixLib and pkgs.crate2nixConfigLib (skill `rust-build`,
# "crate2nixConfig").
{ pkgs, lib }:
{
  # Directory with Cargo.toml, Cargo.lock and Cargo.nix: a path or a store
  # path.
  root,
  # `{ <crate name> = attrs: { ... }; }`, merged over
  # pkgs.defaultCrateOverrides for the packages and the tests (a member's
  # `src` as a fileset, a `-sys` crate's inputs).
  crateOverrides ? { },
  # Merged over `crateOverrides` for the test and clippy graphs only, e.g. a
  # member's `src` with the README a test reads.
  testCrateOverrides ? { },
  # Explicit lint table for workspaces whose manifest is elsewhere.
  # By default crate2nix reads each member's resolved Cargo lints.
  lints ? null,
  # The lock the lint vendors and `cargoNixCurrent` compares with Cargo.nix.
  lockFile ? root + "/Cargo.lock",
  # The `[profile.release]` table of Cargo.toml, which the check
  # `cargo-profile` compares with the standard and with Cargo.nix's
  # (`applyCargoProfiles`). For tests.
  releaseProfile ? (lib.importTOML (root + "/Cargo.toml")).profile.release or { },
  # Every rustc call of the packages, tests and clippy derivations prints,
  # after rustc exits, one line to stderr with its wall and CPU time, peak
  # memory and blocks read and written (./rustc-timed.rs; the CPU times and
  # peak memory cover the linker that rustc runs, too):
  # `@tb-rustc {"crate":"greet","type":"lib","wall":0.310,...}`, also for
  # the probes a build script compiles (autocfg's `probe0`, ...). The build
  # log then carries it, for CI to collect. Same outputs, but every
  # crate's derivation changes, so turning it on rebuilds the workspace.
  timeRustc ? false,
  # `{ root = <path of the repository's root>; url = "https://github.com/<owner>/<repo>"; }`:
  # `file!()` of a local crate (its `src` a path or made from one, as
  # crate2nix writes for the members and path dependencies) is its path
  # relative to `root` (`app/crates/web/src/main.rs`), of any other
  # crate `/<name>-<version>/src/de.rs`, never a path in the repository.
  # Local crates get `CRATE_REPOSITORY_URL` (`url`) and
  # `CRATE_PATH_IN_REPOSITORY` (their directory relative to `root`) in their
  # build's environment, for `option_env!`; their Cargo.toml must be at the
  # top of their source (or its `workspace_member`). Every crate's
  # derivation changes; null builds as without it.
  repository ? null,
  # How crate2nix resolves the features of the dependencies (crate2nix's
  # `featureUnification`): "workspace", for all members together, so that
  # their packages share one derivation of each dependency, and their
  # tests and clippyTests a second one; "package", for each member on its own.
  # null: "workspace" where Cargo.nix has the setting (an option of
  # `crate2nixConfig`, or an argument of a Cargo.nix of crate2nix before
  # nix-community/crate2nix#631), "package" for one that has neither
  # (written by the released crate2nix 0.15.0, nixpkgs' crate2nix).
  # "workspace" fails evaluation for a Cargo.nix without it.
  featureUnification ? null,
  # Build with Cargo's profiles instead of the overlay's settings (above):
  # `release`, which must be the standard, for the packages, tests and
  # clippy, and the check `cargo-profile` in `checks`. Needs a Cargo.nix
  # that takes `crate2nixConfig` or `applyCargoProfiles`. Every crate's
  # derivation changes.
  # null: on when the root Cargo.toml has a `[profile.release]` table.
  applyCargoProfiles ? null,
  # crate2nix's `crate2nixConfig`: a module or a list of modules, merged
  # with the workspace's crate2nix-config.nix and the conventions' module
  # (below), e.g. `{ pkgs, ... }: { crates.foo.buildInputs = [ pkgs.zlib ]; }`.
  # Needs a Cargo.nix that takes `crate2nixConfig`.
  crate2nixConfig ? [ ],
}:
assert lib.assertOneOf "crate2nixWorkspace: featureUnification" featureUnification [
  null
  "package"
  "workspace"
];
assert lib.assertMsg (
  applyCargoProfiles == null || builtins.isBool applyCargoProfiles
) "crate2nixWorkspace: applyCargoProfiles must be null, true or false";
assert lib.assertMsg (repository == null || builtins.isPath repository.root or null)
  "crate2nixWorkspace: repository.root must be a path (e.g. ./.), not ${
    lib.generators.toPretty { } (repository.root or null)
  }";
let
  # Whether the profiles apply: `applyCargoProfiles`, or for a Cargo.nix
  # with `crate2nixConfig`, what the modules made of it. Null, which leaves
  # it to Cargo.nix, is refused: the builder and the checks must know.
  profilesOn =
    if takesConfig then
      let
        value = cargoNix.crate2nixConfig.applyCargoProfiles;
      in
      assert lib.assertMsg (value != null) ''
        crate2nixWorkspace: ${toString root}: a crate2nixConfig module sets applyCargoProfiles to null;
        set it to true or false.'';
      value
    else
      profilesRequested;
  # `applyCargoProfiles`, with null resolved from Cargo.toml.
  profilesRequested =
    if applyCargoProfiles != null then
      applyCargoProfiles
    else
      let
        manifest = root + "/Cargo.toml";
      in
      builtins.pathExists manifest && (lib.importTOML manifest).profile or { } ? release;
  baseOverrides = pkgs.defaultCrateOverrides // crateOverrides;
  buildOverrides = withRepository baseOverrides;

  # `overrides` with the remap of `repository` after each crate's own.
  withRepository =
    overrides:
    if repository == null then
      overrides
    else
      overrides
      // lib.genAttrs crateNames (
        name: attrs:
        let
          overridden = (overrides.${name} or (_: { })) attrs;
        in
        overridden // repositoryAttrs (attrs // overridden)
      );
  crateNames = lib.unique (lib.mapAttrsToList (_: c: c.crateName) cargoNix.internal.crates);
  repositoryAttrs =
    crate:
    let
      # As isLocal of modules/rust-overlay.nix.
      local = crate ? src && !lib.isDerivation crate.src;
      dir = localDir crate;
      target =
        if local then lib.optionalString (dir != "") "${dir}/" else "/${crate.crateName}-${crate.version}/";
    in
    # lib.sh splits EXTRA_RUSTC_FLAGS into words and expands globs.
    assert lib.assertMsg (builtins.match "[A-Za-z0-9._+/-]*" target != null) ''
      crate2nixWorkspace: crate ${crate.crateName}: its directory ${target} has a character
      other than letters, digits and ._+-/, which the remap of `repository` cannot pass to rustc.'';
    lib.optionalAttrs (target != "" || local) {
      preConfigure =
        (crate.preConfigure or "")
        + lib.optionalString local (localCheck crate dir)
        + lib.optionalString (target != "") (remapScript target);
    }
    // lib.optionalAttrs local {
      CRATE_REPOSITORY_URL = repository.url;
      CRATE_PATH_IN_REPOSITORY = dir;
    };
  # A local crate's directory relative to `repository.root`, from the path
  # its source was made from (`origSrc` of lib.cleanSourceWith and
  # lib.fileset.toSource), and its `workspace_member`, which
  # configure-crate.nix changes into (buildRustCrate's default `.`: the top
  # of the source).
  localDir =
    crate:
    let
      orig = if builtins.isPath crate.src then crate.src else crate.src.origSrc or null;
      member = crate.workspace_member or null;
    in
    if !builtins.isPath orig then
      throw ''
        crate2nixWorkspace: the source of the local crate ${crate.crateName} is not a path nor made
        from one (`origSrc` of lib.cleanSourceWith or lib.fileset.toSource), so `repository` cannot
        place it in the repository.''
    else if !lib.path.hasPrefix repository.root orig then
      throw ''
        crate2nixWorkspace: the local crate ${crate.crateName} (${toString orig}) is not below
        repository.root (${toString repository.root}).''
    else
      # Joined by hand: lib.path.subpath.join gives `./a/b`, file!() has no `./`.
      lib.concatStringsSep "/" (
        lib.path.subpath.components (lib.path.removePrefix repository.root orig)
        ++ lib.optionals (member != null) (lib.path.subpath.components member)
      );
  # configure-crate.nix changes into the crate's `workspace_member`
  # (buildRustCrate's default `.`), or, where a crateOverride sets it to
  # null, into the directory of a Cargo.toml with the crate's name, which
  # `dir` does not know: the build fails when that is not the top of the
  # source.
  localCheck =
    crate: dir:
    let
      member = crate.workspace_member or null;
      expected = if member == null then "." else member;
    in
    ''

      if [ "$(pwd -P)" != "$(cd "$NIX_BUILD_TOP/$sourceRoot" && cd ${lib.escapeShellArg expected} && pwd -P)" ]; then
        echo "crate2nixWorkspace: the local crate "${lib.escapeShellArg crate.crateName}" builds in $PWD, not in "${lib.escapeShellArg expected}" of its source, so its directory in the repository is not "${lib.escapeShellArg dir}". Give it a source that starts at the crate." >&2
        exit 1
      fi
    '';
  # In preConfigure, after configure-crate.nix changed into the crate's
  # directory: rustc gets the paths relative to it. One remap per top-level
  # entry (`src`, `tests`, `build.rs`, or `lib.rs` at the top and its
  # sibling modules), never of the empty prefix, which would match the
  # absolute paths too and, given last, override buildRustCrate's remap of
  # the build directory.
  remapScript = target: ''

    remapTarget=${lib.escapeShellArg target}
    for entry in * .[!.]* ..?*; do
      [ -e "$entry" ] || [ -L "$entry" ] || continue
      # lib.sh passes EXTRA_RUSTC_FLAGS unquoted, split into words and with
      # globs expanded: skip a name that would not stay one flag.
      [[ $entry =~ ^[A-Za-z0-9._+-]+$ ]] || continue
      EXTRA_RUSTC_FLAGS="''${EXTRA_RUSTC_FLAGS:+$EXTRA_RUSTC_FLAGS }--remap-path-prefix=$entry=$remapTarget$entry"
    done
    export EXTRA_RUSTC_FLAGS
  '';

  # buildRustCrate with `f crate` merged into every crate's attributes. It
  # keeps `override`, which Cargo.nix uses to set `defaultCrateOverrides`.
  withCrateAttrs = f: buildRustCrate: {
    __functor = _: crate: buildRustCrate (crate // f crate);
    override = args: withCrateAttrs f (buildRustCrate.override args);
  };

  # `toolchain` with bin/rustc timed (./rustc-timed.rs, built with the
  # toolchain's own rustc). It stays a full toolchain: clippy-driver and the
  # rest are the same files, and rustc finds its sysroot from the real
  # binary, so clippy-driver's sysroot is still the rustc it wraps.
  timedToolchain =
    p: toolchain:
    p.buildPackages.symlinkJoin {
      name = "${toolchain.name}-timed";
      paths = [ toolchain ];
      nativeBuildInputs = [ p.buildPackages.stdenv.cc ];
      postBuild = ''
        rm $out/bin/rustc
        TB_RUSTC_TOOLCHAIN=${toolchain} ${toolchain}/bin/rustc \
          --edition 2024 -C opt-level=2 -o $out/bin/rustc ${./rustc-timed.rs}
      '';
    };
  # buildRustCrate with the rustc it would use timed: its `rustc` argument
  # (the default of a crate's `rust`), and a crate's own `rust` (clippy's).
  buildRustCrateForPkgs = buildRustCrateForPkgsWith profilesRequested;
  buildRustCrateForPkgsWith =
    profiles: p:
    let
      buildRustCrate = if profiles then p.buildRustCrateForProfiles else p.buildRustCrate;
    in
    withCrateAttrs
      (
        crate:
        let
          rust = if crate.useClippy or false then p.rustLintToolchain else crate.rust or null;
        in
        lib.optionalAttrs (rust != null) {
          rust = if timeRustc then timedToolchain p rust else rust;
        }
      )
      (
        if timeRustc then
          buildRustCrate.override (old: {
            rustc = timedToolchain p old.rustc;
          })
        else
          buildRustCrate
      );

  cargoNixFunction = import (root + "/Cargo.nix");
  cargoNixArgs = builtins.functionArgs cargoNixFunction;
  # The released crate2nix 0.15.0 writes a Cargo.nix without it, one of
  # crate2nix after nix-community/crate2nix#631 has it only as an option
  # of `crate2nixConfig`.
  takesUnification = cargoNixArgs ? featureUnification;
  # A Cargo.nix of crate2nix with `crate2nixConfig` gets the settings
  # below as a module instead of as arguments, which would beat every
  # module, the workspace's included (and which a Cargo.nix after
  # nix-community/crate2nix#631 no longer takes).
  takesConfig = cargoNixArgs ? crate2nixConfig;
  # One generated without crate2nix's library takes it
  # (`"crate2nixLibDefault": false` in crate2nix-generate.json: no default).
  takesLib = cargoNixArgs ? crate2nixLib;
  configModules = lib.toList crate2nixConfig;
  unification =
    if featureUnification != null then
      featureUnification
    else if takesUnification then
      "workspace"
    else
      "package";
  unificationArgs =
    assert lib.assertMsg (takesUnification || unification == "package") ''
      crate2nixWorkspace: ${toString root}/Cargo.nix has neither `crate2nixConfig` nor a
      `featureUnification` argument (the released crate2nix 0.15.0, nixpkgs', writes it so).
      Regenerate it with a crate2nix whose Cargo.nix takes `crate2nixConfig`, or pass
      featureUnification = "package".'';
    lib.optionalAttrs takesUnification { featureUnification = unification; };
  profileArgs = lib.optionalAttrs profilesRequested (
    assert lib.assertMsg ((builtins.functionArgs cargoNixFunction) ? applyCargoProfiles) ''
      crate2nixWorkspace: ${toString root}/Cargo.nix has neither `crate2nixConfig` nor an `applyCargoProfiles` argument. Regenerate
      it with a crate2nix that supports Cargo profiles, or keep the build without them:
      applyCargoProfiles = false (crate2nixWorkspace, crate2nixMembers { root; applyCargoProfiles; },
      or conventions.rust.workspace.applyCargoProfiles of flakeModules.rust).'';
    {
      applyCargoProfiles = true;
      cargoProfileDefaults = true;
      cargoProfile = "release";
    }
  );
  # The settings of `unificationArgs`, `profileArgs` and
  # `buildRustCrateForPkgs` as definitions of priority 1100: they beat
  # crate2nix's base config (1200) and the defaults of Cargo.nix's
  # arguments, and lose to every module of the workspace, also with
  # `lib.mkDefault` (1000). A value passed to crate2nixWorkspace has
  # priority 1050: it beats the fallbacks, and a module's `lib.mkDefault`
  # beats it.
  conventionsModule =
    { config, options, ... }:
    let
      fallback = lib.mkOverride 1100;
      passed = lib.mkOverride 1050;
    in
    {
      _file = "the conventions' crate2nixWorkspace";
      featureUnification =
        if featureUnification != null then passed featureUnification else fallback "workspace";
      applyCargoProfiles =
        if applyCargoProfiles != null then passed applyCargoProfiles else fallback profilesRequested;
      # Cargo's release profile with cargo's defaults, wherever a module
      # turns the profiles on; nothing while they are off.
      cargoProfileDefaults = fallback true;
      cargoProfile = fallback "release";
      # The tests build with `ci-test` (below) where the profiles apply,
      # else with the packages' settings (null: cargoProfile's), not the
      # base config's "test", which would rebuild every dependency at
      # opt-level 0. A profile while they are off would turn them on for
      # the tests alone and change every dependency's derivation.
      testCargoProfile = lib.mkIf (options ? testCargoProfile) (
        fallback (if config.applyCargoProfiles == true then ciTestProfile else null)
      );
      # The packages' profile (`cargoProfile`, release by default), with
      # what `cargo test`'s dev profile checks and its opt-level 0 (most
      # tests wait more than they compute, and compile much faster than at
      # 1; where a member's tests compute a lot, set
      # `cargoProfiles.ci-test.package.<member>.opt-level = 1`, also for
      # the members it spends the time in) for each member alone
      # (`package.<member>`): the dependencies, path dependencies outside
      # the workspace included, and the build scripts and proc macros keep
      # the packages' settings, so the tests share their derivations with
      # the packages (sts' check `crate2nix-test-shares-dependencies`).
      # Not `package."*"` with release's values restored: it would have to
      # repeat each of them (release's overflow-checks is on) and comes
      # after `build-override`. A workspace's module changes any of it.
      cargoProfiles = lib.mkIf (config.applyCargoProfiles == true) {
        ${ciTestProfile} = {
          inherits = fallback (if config.cargoProfile == null then "release" else config.cargoProfile);
          package = lib.genAttrs memberNames (_: {
            opt-level = fallback 0;
            debug-assertions = fallback true;
            overflow-checks = fallback true;
          });
        };
      };
      localCrates = {
        # Without the profiles: the same flags for the members only, after
        # buildRustCrate's.
        test.build.overrideBuildRustCrateArgs = lib.mkIf (config.applyCargoProfiles != true) (
          crate:
          lib.optionalAttrs (workspaceMembers ? ${crate.crateName}) {
            extraRustcOpts = (crate.extraRustcOpts or [ ]) ++ testFlags ++ [ "-C opt-level=0" ];
          }
        );
        lints = fallback (
          if lints == null then
            "cargo"
          else
            builtins.intersectAttrs {
              rust = null;
              clippy = null;
            } lints
        );
        checks.tests.enable = fallback true;
        checks.clippy = {
          enable = fallback true;
          tests = fallback true;
          args = lib.mkAfter (
            testFlags
            ++ [
              "-D warnings"
              "-C opt-level=0"
            ]
          );
        };
      };
      # The workspace's own .cargo/config.toml (or the legacy
      # .cargo/config, which cargo prefers), not those of the directories
      # above it up to the repository's root, which the base config's
      # `true` reads too: a parent directory's file (in a monorepo,
      # another project's), which a published copy lacks, would change
      # the build without changing the workspace's source.
      dotCargoConfig = fallback (
        let
          legacy = root + "/.cargo/config";
          file = root + "/.cargo/config.toml";
        in
        if builtins.pathExists legacy then
          lib.importTOML legacy
        else if builtins.pathExists file then
          lib.importTOML file
        else
          false
      );
      # The builder follows the profiles in effect.
      buildRustCrateForPkgs = fallback (
        p:
        assert lib.assertMsg (config.applyCargoProfiles != null)
          "crate2nixWorkspace: a crate2nixConfig module sets applyCargoProfiles to null; set it to true or false.";
        buildRustCrateForPkgsWith config.applyCargoProfiles p
      );
    };
  configArgs = {
    crate2nixConfig = [ conventionsModule ] ++ configModules;
  }
  // lib.optionalAttrs takesLib {
    # `crate2nixConfigLib` for a Cargo.nix generated with a base config,
    # `cargoNixLib` for one generated with `"embedLib": false`.
    crate2nixLib = {
      inherit (pkgs) crate2nixConfigLib;
    }
    // lib.optionalAttrs ((pkgs.cargoNixLib or null) != null) { inherit (pkgs) cargoNixLib; };
  };
  importCargoNix =
    overrides:
    assert lib.assertMsg (takesConfig || configModules == [ ]) ''
      crate2nixWorkspace: ${toString root}/Cargo.nix has no `crate2nixConfig` argument. Regenerate it
      with a crate2nix that has it, or leave crate2nixConfig out.'';
    cargoNixFunction (
      {
        inherit pkgs;
        defaultCrateOverrides = overrides;
      }
      // (
        if takesConfig then
          configArgs
        else
          unificationArgs
          // profileArgs
          // lib.optionalAttrs (timeRustc || profilesRequested) { inherit buildRustCrateForPkgs; }
      )
    );
  cargoNix = importCargoNix buildOverrides;
  inherit (cargoNix) workspaceMembers;
  memberNames = lib.attrNames workspaceMembers;
  member =
    name:
    workspaceMembers.${name}
      or (throw "crate2nixWorkspace: no workspace member ${name}; members: ${toString memberNames}");

  # The profile of the members' tests where the profiles apply
  # (`conventionsModule`).
  ciTestProfile = "ci-test";
  # Without the profiles, the members' tests build with the packages'
  # settings plus what `cargo test`'s dev profile checks; clippy adds them
  # too.
  testFlags = [
    "-C debug-assertions=on"
    "-C overflow-checks=on"
  ];
  # Only a caller supplying arbitrary nixpkgs overrides (e.g. a source
  # with extra fixtures) needs a separate import. They apply after the
  # overlay filters the source, unlike crate2nixConfig's test.build.src.
  testMembers =
    if testCrateOverrides == { } then
      workspaceMembers
    else
      (importCargoNix (withRepository (baseOverrides // testCrateOverrides))).workspaceMembers;

  members = lib.mapAttrs (_: m: m.build) workspaceMembers;

  # A member's tests. `kinds` is crate2nix's `runTests`: true for all
  # kinds, or a list of "lib", "bins", "integration" and "doc". With crate2nix's
  # buildRustCrate, a list compiles and runs only those kinds, as cargo
  # does: `[ "lib" ]` neither the library as an rlib nor the binaries.
  # `targets`: the names of the only targets to run, of those kinds
  # (`[ "api" ]` for tests/api.rs); one that the member does not have is
  # an error. The test build is then that of all kinds, shared with
  # the member's tests without `kinds`.
  test =
    name:
    {
      inputs ? [ ],
      env ? { },
      kinds ? true,
      targets ? null,
    }:
    let
      m = testMembers.${name};
      # A member's runTests selects what runs. build.override also
      # limits compilation to the requested kinds and their dependencies.
      selected =
        (m.build.override {
          runTests = kinds;
          testInputs = inputs;
        }).test;
    in
    if targets != null then
      assert lib.assertMsg (m ? runTests)
        "crate2nixWorkspace: `targets` of the tests of ${name} needs a newer Cargo.nix: run `crate2nix generate`.";
      m.runTests (
        {
          inherit inputs env targets;
        }
        // lib.optionalAttrs (kinds != true) { inherit kinds; }
      )
    else if kinds != true || !(m ? runTests) then
      if env == { } then
        selected
      else
        selected.overrideAttrs (old: {
          env = (old.env or { }) // env;
        })
    else if inputs == [ ] && env == { } && m ? checks.tests && !(m ? checks.testTargets) then
      m.checks.tests
    else
      m.runTests { inherit inputs env; };

  clippyMember =
    name:
    let
      m = testMembers.${name};
      inherit (m.checks) clippy clippyTests;
    in
    assert lib.assertMsg (m ? checks.clippy && m ? checks.clippyTests)
      "crate2nixWorkspace: ${name} needs checks.clippy.enable and checks.clippy.tests. Check its crate2nixConfig or regenerate Cargo.nix with a current crate2nix.";
    pkgs.linkFarm "clippy-${name}" { inherit clippy clippyTests; } // { inherit clippy clippyTests; };

  # The hashes of the git dependencies, for vendoring them (`lint`): from
  # crate2nix's crate-hashes.json, named `<name>-<version>` as
  # importCargoLock wants them. A dependency on a branch, a tag or the
  # default branch is keyed `<name> <version> (<source>)`, with the lock's
  # `source` and so its `#<commit>`; one pinned with `rev` by its Cargo
  # package id, `<source>#<name>@<version>`, or `<source>#<version>` where
  # the name is the repository's, `<source>` without the `#<commit>`.
  # String splitting, not a URL parser: all are Cargo's notation, and the
  # keys repeat the lock's source verbatim.
  gitOutputHashes =
    let
      hashesFile = root + "/crate-hashes.json";
      hashes = if builtins.pathExists hashesFile then lib.importJSON hashesFile else { };
      gitPackages =
        lib.filter (p: lib.hasPrefix "git+" (p.source or ""))
          (lib.importTOML lockFile).package;
      hashOf =
        p:
        let
          source = lib.head (lib.splitString "#" p.source);
        in
        # Only a pinned dependency's hash stays valid under its package id;
        # crate2nix ignores such keys for the others, as stale.
        if builtins.match ".*[?&]rev=.*" source != null then
          hashes."${p.name} ${p.version} (${p.source})" or hashes."${source}#${p.name}@${p.version}"
            or hashes."${source}#${p.version}" or null
        else
          hashes."${p.name} ${p.version} (${p.source})" or null;
    in
    lib.listToAttrs (
      lib.concatMap (
        p:
        let
          hash = hashOf p;
        in
        lib.optional (hash != null) (lib.nameValuePair "${p.name}-${p.version}" hash)
      ) gitPackages
    );

  # Cargo.nix lists the packages of Cargo.lock, by name and version, and
  # each member's tests and binaries that Cargo finds in its directory: it
  # was regenerated after the last change to the lock and to the members'
  # targets. A new `tests/*.rs` or `src/bin/*.rs` changes neither the lock
  # nor a Cargo.toml, and without its target in Cargo.nix the test silently
  # never runs. Cargo's discovery, from the member's directory
  # (`localCrate.src`, after `localCratesSrc`): `tests/*.rs` and
  # `tests/*/main.rs` unless `autotests = false`; `src/main.rs`,
  # `src/bin/*.rs` and `src/bin/*/main.rs` unless `autobins = false`, as
  # far as no declared target takes its name or path. Each must be the
  # path of a target in Cargo.nix (`testTargets`, `crateBin`), and each
  # such path a file; declared targets are left to crate2nix. Crates of an older Cargo.nix without `localCrate`
  # are not compared.
  cargoNixCurrent =
    let
      key = p: "${p.name} ${p.version}";
      locked = map key (lib.importTOML lockFile).package;
      generated = lib.mapAttrsToList (
        _: c:
        key {
          name = c.crateName;
          inherit (c) version;
        }
      ) cargoNix.internal.crates;
      missing = lib.subtractLists generated locked;
      extra = lib.subtractLists locked generated;

      entries = dir: if builtins.pathExists dir then builtins.readDir dir else { };
      # Cargo's inferred targets under `dir`: `<prefix>/<name>.rs` and
      # `<prefix>/<name>/main.rs`, each with its target name; not dotfiles.
      discovered =
        dir: prefix:
        lib.concatLists (
          lib.mapAttrsToList (
            name: type:
            if lib.hasPrefix "." name then
              [ ]
            else if type == "regular" && lib.hasSuffix ".rs" name then
              [
                {
                  name = lib.removeSuffix ".rs" name;
                  path = "${prefix}/${name}";
                }
              ]
            else if type == "directory" && builtins.pathExists (dir + "/${name}/main.rs") then
              [
                {
                  inherit name;
                  path = "${prefix}/${name}/main.rs";
                }
              ]
            else
              [ ]
          ) (entries dir)
        );
      targetProblems =
        name: crate:
        let
          dir = crate.localCrate.src;
          manifest = lib.importTOML (dir + "/Cargo.toml");
          package = manifest.package or { };
          paths = targets: map (t: t.path) targets;
          # Cargo infers a target only where no declared one (`[[test]]`,
          # `[[bin]]`) has its name or path, and not at all for a kind that
          # declares one in edition 2015. A declared one is crate2nix's to
          # list (`test = false` ones it leaves out of testTargets).
          inferred =
            declared: auto: found:
            let
              names = map (t: t.name or null) declared;
              declaredPaths = map (t: t.path or null) declared;
            in
            if !auto || ((crate.edition or "2015") == "2015" && declared != [ ]) then
              [ ]
            else
              map (t: t.path) (lib.filter (t: !lib.elem t.name names && !lib.elem t.path declaredPaths) found);
          compare =
            kind: found: listed:
            let
              notListed = lib.subtractLists listed found;
              gone = lib.filter (path: !builtins.pathExists (dir + "/${path}")) listed;
            in
            lib.optional (notListed != [ ]) "  ${name}: ${kind} not in Cargo.nix: ${toString notListed}"
            ++ lib.optional (gone != [ ]) "  ${name}: ${kind} in Cargo.nix without its file: ${toString gone}";
        in
        compare "tests" (inferred (manifest.test or [ ]) (package.autotests or true) (
          discovered (dir + "/tests") "tests"
        )) (paths (crate.testTargets or [ ]))
        ++ compare "binaries" (inferred (manifest.bin or [ ]) (package.autobins or true) (
          lib.optional (builtins.pathExists (dir + "/src/main.rs")) {
            name = package.name or name;
            path = "src/main.rs";
          }
          ++ discovered (dir + "/src/bin") "src/bin"
        )) (paths (crate.crateBin or [ ]));
      targets = lib.concatLists (
        lib.mapAttrsToList (
          name: m:
          let
            crate = cargoNix.internal.crates.${m.packageId} or { };
          in
          lib.optionals (crate ? localCrate.src) (targetProblems name crate)
        ) workspaceMembers
      );
    in
    assert lib.assertMsg (missing == [ ] && extra == [ ]) ''
      Cargo.nix does not match Cargo.lock; run `crate2nix generate` in the workspace (${toString root}).
        only in Cargo.lock: ${toString missing}
        only in Cargo.nix: ${toString extra}'';
    assert lib.assertMsg (targets == [ ]) ''
      Cargo.nix does not list the members' targets as Cargo finds them; run `crate2nix generate` in the workspace (${toString root}).
      ${lib.concatStringsSep "\n" targets}'';
    pkgs.runCommand "cargo-nix" { } "touch $out";

  # The workspace's `[profile.release]` (`releaseProfile`, from Cargo.toml)
  # and the one Cargo.nix was generated with have the standard values
  # (other keys may exist), and are the same table, `package` and
  # `build-override` included (Cargo.nix is not stale). Fails to build,
  # not to evaluate, naming what differs; the message names no path, so
  # that the derivation does not change with the rest of the source.
  cargoProfileStandard =
    let
      standard = import ../lib/cargo-release-profile.nix;
      show = v: if v == null then "unset" else builtins.toJSON v;
      differences =
        source: profile:
        lib.concatMap (
          key:
          let
            have = profile.${key} or null;
          in
          lib.optional (
            have != standard.${key}
          ) "  ${source}: ${key} = ${show have}, expected ${show standard.${key}}"
        ) (lib.attrNames standard);
      generated = cargoNix.internal.profilesFromCargoToml.release or { };
      found =
        differences "Cargo.toml" releaseProfile
        ++ differences "Cargo.nix" generated
        ++ lib.optional (releaseProfile != generated) "  Cargo.nix is stale: run `crate2nix generate`";
      message = ''
        The workspace's [profile.release] is not as expected (skill `rust-workspace`, "Release profile"):
        ${lib.concatStringsSep "\n" found}'';
    in
    pkgs.runCommand "cargo-profile" { } (
      if found == [ ] then
        "touch $out"
      else
        ''
          echo ${lib.escapeShellArg message} >&2
          exit 1
        ''
    );
in
{
  inherit
    members
    test
    cargoNixCurrent
    cargoProfileStandard
    # For other checks that vendor the crates from Cargo.lock with
    # importCargoLock, as `lint` does.
    gitOutputHashes
    ;
  clippy = clippyMember;

  # A member's package as the program `pname`: the same derivation as
  # `members.<package>` with `meta.mainProgram` merged in (lib.addMetaAttrs
  # would go through overrideAttrs, a second derivation to build). A
  # variant made with `override` or `overrideAttrs` is named the same way.
  binary =
    {
      package,
      pname ? package,
    }:
    let
      named =
        drv:
        drv
        // {
          meta = (drv.meta or { }) // {
            mainProgram = pname;
          };
          override = args: named (drv.override args);
          overrideAttrs = f: named (drv.overrideAttrs f);
        };
    in
    named (member package).build;

  # Checks of every member: `crate-<m>` (the package), `crate-<m>-test`
  # (its tests, with `testInputs.<m>` on PATH, of the kinds
  # `testKinds.<m>`, all by default; when `tests`),
  # `crate-<m>-clippy` (when `clippy`), `cargo-nix` and, when the profiles
  # apply (`applyCargoProfiles`), `cargo-profile`.
  checks =
    {
      testInputs ? { },
      testKinds ? { },
      tests ? true,
      clippy ? true,
    }:
    lib.concatMapAttrs (
      name: m:
      {
        "crate-${name}" = m.build;
      }
      // lib.optionalAttrs tests {
        "crate-${name}-test" = test name {
          inputs = testInputs.${name} or [ ];
          kinds = testKinds.${name} or true;
        };
      }
      // lib.optionalAttrs clippy { "crate-${name}-clippy" = clippyMember name; }
    ) workspaceMembers
    // {
      cargo-nix = cargoNixCurrent;
    }
    // lib.optionalAttrs profilesOn { cargo-profile = cargoProfileStandard; };

  # rustfmt, cargo deny and, with `withClippy`, clippy with cargo on `src`
  # (checks/rust-lint.nix). `sourceRoot` for a source rooted above the
  # workspace, e.g. "source/app" when a sibling project's crate is a
  # path dependency.
  lint =
    {
      src,
      sourceRoot ? null,
      withClippy ? false,
    }:
    pkgs.callPackage ../checks/rust-lint.nix {
      inherit
        src
        sourceRoot
        lockFile
        withClippy
        ;
      outputHashes = gitOutputHashes;
      rustToolchain = pkgs.rustLintToolchain;
    };
}
