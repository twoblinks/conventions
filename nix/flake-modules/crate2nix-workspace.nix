# pkgs.crate2nixWorkspace (overlays.rust): a Cargo workspace from its
# committed Cargo.nix (crate2nix), built with the overlay's buildRustCrate.
# It gives the members' packages, each member's tests and clippy as
# derivations of their own, the cargo-based lint and the check that
# Cargo.nix is current. flakeModules.rust uses it for the workspace of a
# repository; a project flake with sources of its own calls it directly.
# See the skill `rust-build`.
#
# `featureUnification = "workspace"` (the default where Cargo.nix takes
# the argument) resolves the features of the dependencies for all members
# together, as `cargo build` at the workspace root does: the members'
# packages share one derivation of each dependency. The test and clippy
# graphs share a second feature set, which adds the features that the
# members' dev-dependencies enable; a dependency whose features, and whose
# dependencies' features, they do not change is the package's derivation,
# so it compiles once. The member itself, and a member it depends on,
# compiles again with the test flags (and clippy-driver for the one
# linted). With "package", each member's graph has the features that
# member needs, as `cargo build -p <member>`.
#
# buildRustCrate reads `useClippy`, `clippy`, `rust` and `buildTests` from
# the crate's own attributes, not from `crateOverrides` (nixpkgs'
# build-rust-crate/default.nix, the defaults block), so the clippy variant
# sets them through crate2nix's `buildRustCrateForPkgsFunc`, and takes the
# graph with the dev-dependencies from `internal.builtRustCratesWithFeatures`
# (crate2nix's private API, as `cargoNixCurrent` does with
# `internal.crates`; check them after a crate2nix upgrade).
#
# `repository` remaps the source paths of every crate of the three graphs
# (`file!()`, so panic locations, tracing's call sites and debug info).
# buildRustCrate compiles with paths relative to the crate (`src/main.rs`),
# which its own `--remap-path-prefix` of the build directory does not
# touch. The remap is a crateOverride of every crate, applied after the
# crate's own (its final `src` decides), in the same way in all graphs, so
# that they share the dependencies' derivations. Its flags go to
# `EXTRA_RUSTC_FLAGS`, which nixpkgs' build-rust-crate/lib.sh passes to
# every rustc call of the library, binaries and tests (not to build.rs);
# buildRustCrate does not set it itself. A local crate's Cargo.toml must be
# at the top of its source, or at its `workspace_member`: its build fails
# where buildRustCrate builds it in another directory (a `src` rooted above
# the crate with `workspace_member = null`), whose path in the repository
# would be wrong.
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
  # The `[workspace.lints]` table of Cargo.toml, as flags of the clippy
  # derivations (buildRustCrate's `lints`).
  lints ? (lib.importTOML (root + "/Cargo.toml")).workspace.lints or { },
  # The lock the lint vendors and `cargoNixCurrent` compares with Cargo.nix.
  lockFile ? root + "/Cargo.lock",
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
  # Local crates get `TWOBLINKS_REPOSITORY_URL` (`url`) and
  # `TWOBLINKS_CRATE_PATH` (their directory relative to `root`) in their
  # build's environment, for `option_env!`; their Cargo.toml must be at the
  # top of their source (or its `workspace_member`). Every crate's
  # derivation changes; null builds as without it.
  repository ? null,
  # How crate2nix resolves the features of the dependencies (the
  # `featureUnification` argument of Cargo.nix): "workspace", for all
  # members together, so that their packages share one derivation of each
  # dependency, and their tests and clippy a second one; "package", for
  # each member on its own. null: "workspace" where Cargo.nix takes the
  # argument, "package" for one that does not (written by the released
  # crate2nix 0.15.0, nixpkgs' crate2nix). "workspace" fails evaluation
  # for a Cargo.nix without it.
  featureUnification ? null,
}:
assert lib.assertOneOf "crate2nixWorkspace: featureUnification" featureUnification [
  null
  "package"
  "workspace"
];
assert lib.assertMsg (repository == null || builtins.isPath repository.root or null)
  "crate2nixWorkspace: repository.root must be a path (e.g. ./.), not ${
    lib.generators.toPretty { } (repository.root or null)
  }";
let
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
      TWOBLINKS_REPOSITORY_URL = repository.url;
      TWOBLINKS_CRATE_PATH = dir;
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
  buildRustCrateForPkgs =
    p:
    if timeRustc then
      withCrateAttrs (crate: lib.optionalAttrs (crate ? rust) { rust = timedToolchain p crate.rust; }) (
        p.buildRustCrate.override (old: {
          rustc = timedToolchain p old.rustc;
        })
      )
    else
      p.buildRustCrate;

  cargoNixFunction = import (root + "/Cargo.nix");
  # The released crate2nix 0.15.0 writes a Cargo.nix without it.
  takesUnification = (builtins.functionArgs cargoNixFunction) ? featureUnification;
  unification =
    if featureUnification != null then
      featureUnification
    else if takesUnification then
      "workspace"
    else
      "package";
  unificationArgs =
    assert lib.assertMsg (takesUnification || unification == "package") ''
      crate2nixWorkspace: ${toString root}/Cargo.nix has no `featureUnification` argument
      (the released crate2nix 0.15.0, nixpkgs', writes it so). Regenerate it with a crate2nix whose
      Cargo.nix takes the argument, or pass featureUnification = "package".'';
    lib.optionalAttrs takesUnification { featureUnification = unification; };
  cargoNix = cargoNixFunction (
    {
      inherit pkgs;
      defaultCrateOverrides = buildOverrides;
    }
    // unificationArgs
    // lib.optionalAttrs timeRustc { inherit buildRustCrateForPkgs; }
  );
  inherit (cargoNix) workspaceMembers;
  memberNames = lib.attrNames workspaceMembers;
  member =
    name:
    workspaceMembers.${name}
      or (throw "crate2nixWorkspace: no workspace member ${name}; members: ${toString memberNames}");

  # Tests build with the release settings of the packages, plus what
  # `cargo test`'s dev profile checks.
  testFlags = [
    "-C debug-assertions=on"
    "-C overflow-checks=on"
  ];
  testOverrides = withRepository ownTestOverrides;
  ownTestOverrides =
    let
      base = baseOverrides // testCrateOverrides;
    in
    base
    // lib.genAttrs memberNames (
      name: attrs:
      let
        overridden = (base.${name} or (_: { })) attrs;
        crate = attrs // overridden;
        # Tests read fixtures through `env!("CARGO_MANIFEST_DIR")`, which
        # buildRustCrate sets to the build directory of the compile: a path
        # that the derivation running the tests does not have (without
        # Nix's sandbox, the CI runners, not even the same one). The
        # crate's source in the store is the same path in both, with and
        # without the sandbox. After build.rs, which keeps cargo's view.
        manifestDir = "${crate.src}${
          lib.optionalString (crate ? workspace_member) "/${crate.workspace_member}"
        }";
      in
      overridden
      // {
        extraRustcOpts = (crate.extraRustcOpts or [ ]) ++ testFlags;
        postConfigure = (crate.postConfigure or "") + ''

          export CARGO_MANIFEST_DIR=${manifestDir}
        '';
      }
    );
  testBuildRustCrate =
    p: (buildRustCrateForPkgs p).override { defaultCrateOverrides = testOverrides; };

  members = lib.mapAttrs (_: m: m.build) workspaceMembers;

  test =
    name:
    {
      inputs ? [ ],
      env ? { },
    }:
    let
      run =
        ((member name).build.override {
          runTests = true;
          testInputs = inputs;
          crateOverrides = testOverrides;
        }).test;
    in
    if env == { } then
      run
    else
      run.overrideAttrs (old: {
        env = (old.env or { }) // env;
      });

  clippyMember =
    name:
    let
      inherit (member name) packageId;
      config = cargoNix.internal.crates.${packageId};
      # This member alone compiles with clippy-driver, lib, bins and tests
      # (`buildTests`), every lint as an error. rustc and clippy-driver of
      # the crate come from one toolchain (pkgs.rustLintToolchain), so
      # clippy-driver's sysroot is the rustc it wraps; the dependencies'
      # rlibs, built with pkgs.rustToolchain, link all the same: both
      # toolchains hold fenix's one rustc component.
      lintAttrs =
        crate:
        lib.optionalAttrs (crate.crateName == config.crateName && crate.version == config.version) {
          # buildRustCrate would name it `-test`.
          name = "rust_${crate.crateName}-${crate.version}-clippy";
          useClippy = true;
          clippy = pkgs.rustLintToolchain;
          rust = pkgs.rustLintToolchain;
          buildTests = true;
          # cargo passes rustdoc's lints to rustdoc alone.
          lints = lib.filterAttrs (
            tool: _:
            lib.elem tool [
              "rust"
              "clippy"
            ]
          ) lints;
          # Without a lints table buildRustCrate caps lints at "allow";
          # "forbid" is no cap.
          capLints = "forbid";
          # Lints run before code generation, so opt-level 0 finds the
          # same, and no one runs what it builds: the optimizer would take
          # most of the time. rustc takes the last `-C opt-level`, after
          # buildRustCrate's 3 (and pkgs.rustLocalCrateSettings' optLevel,
          # which rust-overlay.nix appends after these when it is set).
          extraRustcOpts = (crate.extraRustcOpts or [ ]) ++ [
            "-D warnings"
            "-C opt-level=0"
          ];
        };
    in
    (cargoNix.internal.builtRustCratesWithFeatures {
      inherit packageId;
      features = [ "default" ];
      runTests = true;
      # lintAttrs' `rust` first, so that timeRustc times it.
      buildRustCrateForPkgsFunc = p: withCrateAttrs lintAttrs (testBuildRustCrate p);
    }).crates.${packageId}.overrideAttrs
      (old: {
        # Works around nixpkgs' build-crate.nix, which compiles the binaries
        # (with `buildTests`, their unit tests) in subshells of make, which
        # see only exported variables, and does not export its
        # RUSTC_DRIVER: they would compile with rustc. Its assignment after
        # preBuild keeps the export. On the derivation, so that an override
        # of preBuild in `crateOverrides` keeps it. Remove once nixpkgs
        # exports RUSTC_DRIVER.
        preBuild = (old.preBuild or "") + "\nexport RUSTC_DRIVER\n";
      });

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

  # Cargo.nix lists the packages of Cargo.lock, by name and version: it was
  # regenerated after the last change to the lock.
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
    in
    assert lib.assertMsg (missing == [ ] && extra == [ ]) ''
      Cargo.nix does not match Cargo.lock; run `crate2nix generate` in the workspace (${toString root}).
        only in Cargo.lock: ${toString missing}
        only in Cargo.nix: ${toString extra}'';
    pkgs.runCommand "cargo-nix" { } "touch $out";

  # FIXME: remove `featureDifferences` and `unifiedFeatures`. They copy
  # crate2nix's internal feature resolution (its `workspaceMemberIds`,
  # `splitHostFeatures`, `makeDefaultTarget`, `mergePackageFeaturesByKind`,
  # `filterEnabledDependencies`, `expandAndEnableFeatures`,
  # `dependencyFeatures` and `workspaceMergedFeatures`), break on every
  # crate2nix upgrade, and crate2nix's own tests cover that resolution.
  # No check and nothing in this repository uses them any more.
  #
  # With "workspace", the shared feature sets must be what the members
  # resolve on their own, unified as cargo does: the union of the members'
  # package sets (for the tests, of their test and package sets), with
  # each crate's features propagated to its dependencies again. That adds
  # what weak dependency features bring: `d?/f` of a crate whose optional
  # dependency `d` some member enables gives `d` the feature `f` (and what
  # `f` enables), also where no member has both. Anything beyond is a bug
  # of crate2nix's resolution. With cargo's feature resolver "2" or later
  # (`internal.splitHostFeatures`), the crates built for the build
  # platform (build dependencies, proc macros and their dependencies) have
  # sets of their own, `host` next to `target`, and are compared apart.
  # Compared as buildRustCrate passes features to rustc (nixpkgs'
  # build-rust-crate drops them): without crate2nix's `dep:x` and `x/y`
  # entries, which only steer the resolution.
  featureDifferences =
    let
      inherit (cargoNix) internal;
      memberIds = internal.workspaceMemberIds;
      split = internal.splitHostFeatures;
      # Without `split`, crate2nix's `host` is `target`: only `target` is
      # propagated.
      kinds = [ "target" ] ++ lib.optional split "host";
      targetFor =
        runTests:
        internal.makeDefaultTarget pkgs.stdenv.hostPlatform
        // {
          test = runTests;
        };
      hostTarget = internal.makeDefaultTarget pkgs.stdenv.buildPlatform;
      # `{ target; host; }`, as crate2nix's workspaceMergedFeatures.
      resolve =
        runTests: packageId:
        internal.mergePackageFeaturesByKind {
          inherit packageId runTests hostTarget;
          features = [ "default" ];
          target = targetFor runTests;
        };
      unionOf = sets: lib.zipAttrsWith (_: vs: lib.unique (lib.concatLists vs)) sets;
      unionByKind = sets: lib.genAttrs kinds (kind: unionOf (map (s: s.${kind}) sets));
      # Propagates each crate's features to its enabled dependencies, as
      # crate2nix's resolution does, until nothing changes: a dependency
      # gets the features its dependents ask for (its default, those named
      # in the dependency, `d/f` and, once `d` is enabled, weak `d?/f`),
      # expanded with its feature map, and the optional dependencies these
      # enable. Into `host` where crate2nix puts it: the dependencies of a
      # `host` crate, and with `split` build dependencies and proc macros.
      propagate =
        runTests: sets:
        let
          incomingOf =
            kind: id:
            let
              config = internal.crates.${id};
              forHost = kind == "host";
              features = sets.${kind}.${id};
              enabled =
                dependencyTarget: dependencies:
                internal.filterEnabledDependencies {
                  inherit dependencies features;
                  target = dependencyTarget;
                  featureMap = config.features or { };
                };
              normal =
                map
                  (dependency: {
                    inherit dependency;
                    kind =
                      if forHost || (split && internal.crates.${dependency.packageId}.procMacro or false) then
                        "host"
                      else
                        "target";
                  })
                  (
                    enabled (if forHost then hostTarget else targetFor runTests) (
                      (config.dependencies or [ ])
                      ++ lib.optionals (runTests && !forHost && lib.elem id memberIds) (config.devDependencies or [ ])
                    )
                  );
              build =
                map
                  (dependency: {
                    inherit dependency;
                    kind = if forHost || split then "host" else "target";
                  })
                  (
                    enabled (if forHost || split then hostTarget else targetFor runTests) (
                      config.buildDependencies or [ ]
                    )
                  );
              forDependency =
                { dependency, kind }:
                let
                  target = internal.crates.${dependency.packageId};
                in
                {
                  inherit kind;
                  id = dependency.packageId;
                  features = internal.expandAndEnableFeatures (target.features or { }) (
                    (target.dependencies or [ ]) ++ (target.buildDependencies or [ ])
                  ) (internal.dependencyFeatures features dependency);
                };
            in
            map forDependency (normal ++ build);
          incoming = lib.concatMap (kind: lib.concatMap (incomingOf kind) (lib.attrNames sets.${kind})) kinds;
          next = lib.foldl' (
            acc: c:
            acc
            // {
              ${c.kind} = acc.${c.kind} // {
                ${c.id} = lib.unique ((acc.${c.kind}.${c.id} or [ ]) ++ c.features);
              };
            }
          ) sets incoming;
        in
        if next == sets then sets else propagate runTests next;
      byKind = sets: sets // lib.optionalAttrs (!split) { host = sets.target; };
      builds = map (resolve false) memberIds;
      expected = {
        build = byKind (propagate false (unionByKind builds));
        test = byKind (propagate true (unionByKind (builds ++ map (resolve true) memberIds)));
      };
      rustcFeatures = builtins.filter (f: !(lib.hasInfix "/" f || lib.hasPrefix "dep:" f));
      differences =
        graph: kind:
        let
          have = internal.workspaceMergedFeatures.${graph}.${kind};
          want = expected.${graph}.${kind};
          ids = lib.unique (lib.attrNames have ++ lib.attrNames want);
          diff =
            id:
            let
              haveFeatures = rustcFeatures (have.${id} or [ ]);
              wantFeatures = rustcFeatures (want.${id} or [ ]);
              extra = lib.subtractLists wantFeatures haveFeatures;
              missing = lib.subtractLists haveFeatures wantFeatures;
            in
            lib.optional (extra != [ ] || missing != [ ])
              "${graph}${lib.optionalString (kind == "host") " host"} ${id}: ${
                lib.concatStringsSep " " (
                  lib.optional (extra != [ ]) "+${lib.concatStringsSep "," extra}"
                  ++ lib.optional (missing != [ ]) "-${lib.concatStringsSep "," missing}"
                )
              }";
        in
        lib.concatMap diff ids;
    in
    lib.optionals (unification == "workspace") (
      lib.concatMap (graph: differences graph "target" ++ lib.optionals split (differences graph "host"))
        [
          "build"
          "test"
        ]
    );
  unifiedFeatures =
    assert lib.assertMsg (featureDifferences == [ ]) ''
      crate2nixWorkspace: with featureUnification = "workspace", crate2nix resolves features in
      ${toString root} beyond what the members resolve on their own, unified as cargo does (+),
      or fewer (-):
        ${lib.concatStringsSep "\n  " featureDifferences}
      Pass featureUnification = "package" until crate2nix resolves them as cargo does.'';
    pkgs.runCommand "feature-unification" { } "touch $out";
in
{
  inherit
    members
    test
    cargoNixCurrent
    unifiedFeatures
    featureDifferences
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
  # (its tests, with `testInputs.<m>` on PATH; when `tests`),
  # `crate-<m>-clippy` (when `clippy`) and `cargo-nix`.
  checks =
    {
      testInputs ? { },
      tests ? true,
      clippy ? true,
    }:
    lib.concatMapAttrs (
      name: m:
      {
        "crate-${name}" = m.build;
      }
      // lib.optionalAttrs tests {
        "crate-${name}-test" = test name { inputs = testInputs.${name} or [ ]; };
      }
      // lib.optionalAttrs clippy { "crate-${name}-clippy" = clippyMember name; }
    ) workspaceMembers
    // {
      cargo-nix = cargoNixCurrent;
    };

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
