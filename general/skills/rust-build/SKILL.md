---
name: rust-build
description: How Nix builds Rust with the conventions' toolchain and settings - nixpkgs packages, programs built with cargo (buildRustPackage), crate2nix workspaces (codegen units, opt-level, LTO, bitcode in rlibs, per-crate overrides, features unified across members), Cargo profiles, the linker (rust-lld, RUNPATH), the build directory in binaries (same bytes with and without the sandbox, and what the remap misses), source paths relative to the repository (`file!()`) and the toolchain version. Use when packaging Rust with Nix or changing how it compiles.
---

# Rust builds

The conventions flake's `overlays.rust` holds the shared toolchain and
settings. `flakeModules.rust` applies it to the workspace's crate2nix
packages and checks, so a repository picks up changes with
`nix flake update conventions`. Elsewhere (a NixOS module, a package
function of the host's `pkgs`, a project flake with sources of its own):
`rustPkgs = pkgs.extend conventions.overlays.rust`, then
`rustPkgs.crate2nixWorkspace { root = ./.; }` (below),
`rustPkgs.crate2nixMembers ./.` for the packages alone (`{ root = ./.;
applyCargoProfiles = false; }` keeps a build without Cargo's profiles,
"Release profile" below), or
`rustPkgs.rustToolchainPlatform.buildRustPackage { ... }`.

## Which rustc

| What | How |
|---|---|
| A nixpkgs package, unpatched (`pkgs.ripgrep`) | Leave it alone: it comes from the binary cache. |
| A program we build with cargo (patched or vendored upstream) | `pkgs.rustToolchainPlatform.buildRustPackage` (overlay): our rustc, nixpkgs' `rustPlatform` API. |
| Our own workspace | crate2nix: `pkgs.crate2nixWorkspace { root; }` (overlay) or `flakeModules.rust`. |
| Crates of it that crate2nix's graphs do not have (built for WebAssembly with cargo, with a `--cfg` for all crates) | A derivation with `cargoSetupHook`, in `pkgs.withCargoDependencies { commands; }` (overlay): the dependencies are a derivation of their own, and a change to the sources compiles only the workspace's crates. |

Never override `pkgs.rustc`, `pkgs.cargo` or `pkgs.rustPlatform`: every
Rust package of nixpkgs would be rebuilt instead of taken from the cache.

Other compile targets (wasm): `conventions.rust.targets = [
"wasm32-unknown-unknown" ]` adds their standard library to the dev
shell's toolchain (`conventions.rust.targetToolchain`, also for builds
for those targets); the host's crates keep the overlay's
`pkgs.rustToolchain`, so that adding a target rebuilds no crate. With
the overlay alone, an overlay of your own applied after it sets
`rustTargets` (that changes
`rustToolchain`, so every crate built with it rebuilds). A crate2nix
workspace builds for such a target with a cross package set whose
platform names the rustc target (`crossSystem.rust.rustcTarget`).
The overlay's buildRustCrate gives build scripts the target's atomics and
features (`CARGO_CFG_TARGET_HAS_ATOMIC`, `CARGO_CFG_TARGET_FEATURE`) from
`rustc --print cfg`, as cargo does (crate2nix's
`defaultTargetCfgFromRustc`); they replace values a crate override
exports in `preConfigure`. It tells build scripts the target is `unix`
(`CARGO_CFG_TARGET_FAMILY`, `CARGO_CFG_UNIX`) after `preConfigure`, where
it cannot be corrected.

## One toolchain for all crates

A crate that several workspaces build is one derivation, built and
cached once, only when they build it alike: the same toolchain
derivation, nixpkgs, crate version, features and settings. A toolchain
of its own (another nixpkgs, the dev shell's toolchain, untimed beside
timed) builds every crate again. So, in every crate2nix workspace:

- Build with the overlay's `pkgs.rustToolchain` and
  `pkgs.rustLintToolchain` (crate2nixWorkspace and `flakeModules.rust`
  do; `flakeModules.rust` ignores `conventions.rust.toolchain` for
  crates). Do not override them in a flake.
- Take nixpkgs from the conventions' `nixpkgs` (rule `nix`).
- Turn on `timeRustc` ("Workspaces" below) and set `repository`
  ("Source paths"): with it every dependency gets the same
  `--remap-path-prefix`, whatever the repository.
- Keep the `Cargo.lock` files of workspaces that build the same crates
  at the same versions, above all of workspaces that depend on each other
  by path: they share crates only where all of the above match. A
  monorepo checks that its locks agree.

## Linker

Since Rust 1.90, rustc links `x86_64-unknown-linux-gnu` with its bundled
rust-lld (`cc -fuse-ld=lld -B <sysroot>/lib/rustlib/<target>/bin/gcc-ld`).
That skips the ld wrapper of nixpkgs' `cc`, which adds a RUNPATH entry for
each library it links from the Nix store: binaries linking openssl, Nix's
libraries, jemalloc, ... then fail to start ("cannot open shared object
file"). The conventions' toolchain (`pkgs.rustToolchain`, the dev shell's)
wraps `gcc-ld/ld.lld` with nixpkgs' `ld-wrapper.sh` on Linux, as
oxalica/rust-overlay does, so rust-lld stays the linker and RUNPATH is
right. Check `rust-linker` tests both crate2nix and `buildRustPackage`.
Drop the wrapper (`nix/flake-modules/rust-toolchain.nix`) once fenix wraps
it itself (nix-community/fenix#258).

aarch64-linux links with `cc`'s ld and macOS with ld64, both wrapped by
nixpkgs. Do not work around it with `-Clinker-features=-lld
-Clink-self-contained=-linker`: GNU ld links slower, and the flags are
stable only on `x86_64-unknown-linux-gnu`.

## crate2nix (`buildRustCrate`)

`buildRustCrate` builds one derivation per crate and ignores Cargo's
`[profile]`s (Cargo.nix applies them with `applyCargoProfiles`, below):

- `release = true` (Cargo.nix's default): `-C opt-level=3`; `false`:
  `-C debuginfo=2` at opt-level 0.
- `-C codegen-units=` from the crate's `codegenUnits`, else
  `defaultCodegenUnits` (a `buildRustCrate.override` argument, default 1).
- `extraRustcOpts` come after these flags, and rustc takes the last
  `-C opt-level`. `extraRustcOptsForBuildRs` is for `build.rs`,
  `extraRustcOptsForProcMacro` replaces `extraRustcOpts` for proc macros.
- No `-C lto` and no `-C embed-bitcode=no` by nixpkgs' default: rlibs
  would carry LLVM bitcode next to the object code. The overlay leaves it
  out ("Bitcode in rlibs" below). There is no LTO at all (one codegen unit
  has no local ThinLTO either).

Unless a workspace builds with Cargo's release profile ("Release profile
(`applyCargoProfiles`)" below), the overlay's `buildRustCrate` builds with
`pkgs.rustToolchain`, leaves the bitcode out of the rlibs (below) and applies
`pkgs.rustLocalCrateSettings` to local crates, those whose `src` is not a
derivation: the workspace and path dependencies (crate2nix writes
`lib.cleanSourceWith`). Their sources lose their Markdown files, so a README
change leaves them cached and copies of the sources without Markdown
give the same derivations; a crate that reads its README
(`include_str!`) sets its `src` in `crateOverrides`, which apply after that.
The default lint source (`checks/rust-source.nix`) leaves out Markdown too.
Registry crates (`fetchurl`, with `sha256`) and git crates (`fetchgit`)
keep nixpkgs' defaults.

Measured on a web service (one crate of 8k lines, 261 dependencies) and a
serde_json loop, on 18 cores (Nix `cores = 0`, `max-jobs = 18`):

- Local crates: 16 codegen units. Rebuilding only the service's crate:
  77 s -> 13 s; the serde loop runs ~10% slower.
- Dependencies: one codegen unit. With 16 the full build took 200-235 s
  instead of 170-180 s (the parallel jobs already fill the cores) and the
  binary was 15% bigger.
- `optLevel = null` (3): 2 saves ~1 s per rebuild, 1 makes the serde loop
  13% slower.
- `lto = null`: `"thin"` (binaries of local crates) doubles the rebuild
  (13 s -> 25 s) for a 5% faster loop and a 3% smaller binary.

Change them with an overlay after `overlays.rust`:
`rustLocalCrateSettings = prev.rustLocalCrateSettings // { lto = "thin"; }`.

### Registry crate fixes (`crateFixes`)

The overlay's `pkgs.defaultCrateOverrides` adds fixes for registry crates
whose builds are not reproducible or do not cross-compile (`crateFixes` in
`nix/modules/rust-overlay.nix`, check `rust-crate-fixes`): a crate that
differs between two builds breaks every crate built on the other build
when a cache serves both ("can't find crate", E0463/E0460). Look for one
with `nix build --rebuild` on the crate's derivation. Fixed:
multiversion-macros 0.8 (exr's), whose dispatcher lists its
targets in HashMap order; 0.9 has the fix. aws-lc-sys 0.42 and later,
which nixpkgs links to its aws-lc, whose static build does not
cross-compile: cross builds use the AWS-LC that aws-lc-sys bundles, with
CMake. A workspace's own
`crateOverrides` for such a crate replace the fix: merge it in
(`pkgs.defaultCrateOverrides.<crate> attrs // { ... }`).

nixpkgs' overrides name one Rust tool, `buildPackages.cargo`
(proc-macro-crate patches in its path); the overlay gives them its own
cargo, so a build does not also fetch or build nixpkgs' rustc and cargo
(check `rust-overlay`).

### Bitcode in rlibs (`rustEmbedBitcode`)

Only LTO reads the bitcode in an rlib. Generic and `#[inline]` functions
are compiled in the crate that uses them from the MIR in the rlib's
metadata (`lib.rmeta`), everything else is linked from its object code.
So the overlay's `buildRustCrate` passes `-C embed-bitcode=no` to the
crates, local or not, as cargo does for a profile without LTO: rlibs are
smaller and rustc writes less.

The flag also changes the object code of crates built with one codegen
unit (the dependencies), so binaries are not the same bytes with and
without it: with bitcode, rustc runs LLVM's ThinLTO pre-link pipeline,
takes the bitcode and then runs the module optimization pipeline; without,
the per-module default pipeline, as in cargo's builds.

LTO on a binary needs the bitcode of every rlib it links ("failed to get
bitcode from object file for LTO (Can't find section .llvmbc)" otherwise),
so the switch is one for all crates: `pkgs.rustEmbedBitcode`, by default
`rustLocalCrateSettings.lto != null`. Setting `lto` therefore keeps the
bitcode everywhere and rebuilds every crate once; `lto` with
`rustEmbedBitcode = false` fails evaluation.

- A crate that asks for LTO by itself (`-C lto` in its `extraRustcOpts`):
  set `rustEmbedBitcode = true` in the overlay; rustc refuses `-C lto`
  together with `-C embed-bitcode=no`.
- One crate with bitcode: `-C embed-bitcode=yes` in its `extraRustcOpts`
  (the overlay's flag comes first, rustc takes the last).
- The overlay puts the flag into a crate's `extraRustcOpts` before
  buildRustCrate applies `crateOverrides`. An override must append
  (`extraRustcOpts = (attrs.extraRustcOpts or [ ]) ++ [ ... ]`): one that
  replaces the list drops the flag, and that crate's rlib has bitcode
  again (harmless, only bigger). A proc macro with
  `extraRustcOptsForProcMacro` does not get it either; it builds no rlib.
- The flag goes to a crate's library, binaries and tests
  (`extraRustcOpts`); rustc embeds bitcode only when it writes an rlib,
  so a binary's own compile is the same with it. Build scripts do not get
  it.
- The standard library's rlibs keep their bitcode: they come with the
  toolchain.

Check `rust-bitcode` asserts the flags, builds the fixture with and
without `lto` and, on Linux, looks for the section `.llvmbc` in a built
rlib of each.

Per crate, through the arguments of `Cargo.nix` and its `crate2nixConfig`
(`import ./Cargo.nix { inherit pkgs; ... }`, which crate2nixWorkspace
calls; it also passes `crate2nixLib`, without which a `Cargo.nix`
generated with `"embedLib": false` refuses to evaluate):

- `defaultCrateOverrides`: `{ <crate name> = attrs: { ... }; }` merged
  into that crate's attributes (`codegenUnits`, `extraRustcOpts`,
  `nativeBuildInputs`, `release`, ...). Start from
  `pkgs.defaultCrateOverrides //`, which holds the overrides for `-sys`
  crates.
- `buildRustCrateForPkgs = pkgs: crate: pkgs.buildRustCrate (crate // ...)`
  for a rule over all crates.
- `release = false` for a debug build of everything.
- `crate2nixConfig = { ... }` (a module or a list of modules, merged with
  `crate2nix-config.nix` next to `Cargo.nix`) for the settings of the
  whole build, below, and of each crate ("crate2nixConfig").
  `featureUnification`, `resolverVersion`, the profile settings
  (`cargoProfile`, `cargoProfiles`, `applyCargoProfiles`,
  `cargoProfileDefaults`), `dotCargoConfig`, `localCratesSrc` and
  `localCratesFileset` are options of it only. A `Cargo.nix` of an older
  crate2nix takes them as arguments instead (from before
  nix-community/crate2nix#631; 0.15.0, nixpkgs' crate2nix, has neither
  them nor `crate2nixConfig`): code that imports `Cargo.nix` itself
  passes them where `builtins.functionArgs` has them, else through
  `crate2nixConfig`.
- `featureUnification`: `"package"` (default) resolves the features of
  the dependencies for each member on its own (`cargo build -p <m>`),
  `"workspace"` for all members together (`cargo build` at the workspace
  root).
- `resolverVersion`: cargo's feature resolver, which `crate2nix
  generate` reads from the workspace's Cargo.toml (`resolver`, else the
  root package's edition) as the default. With "2" or later, build
  dependencies, proc macros and their dependencies get features of their
  own, as with cargo; a crate used in both roles with different features
  builds twice. A virtual workspace without `resolver` gets "1".

## Workspaces (`pkgs.crate2nixWorkspace`)

`pkgs.crate2nixWorkspace { root; crateOverrides; testCrateOverrides;
lints; lockFile; timeRustc; repository; featureUnification;
applyCargoProfiles; crate2nixConfig; }` (and `releaseProfile`, for tests) reads `root/Cargo.nix` (and `Cargo.toml`,
`Cargo.lock`) and returns:

| Attribute | What |
|---|---|
| `members` | `{ <member> = package; }` (what `crate2nixMembers` returns). |
| `binary { package; pname ? package; }` | The member's package, the same derivation as in `members`, with `meta.mainProgram` merged in; a variant made with `override` or `overrideAttrs` keeps the name. |
| `test <member> { inputs ? [ ]; env ? { }; kinds ? true; targets ? null; }` | The member's unit and integration tests, compiled at `-C opt-level=0` and run by crate2nix in the crate's source with `inputs` on PATH (their setup hooks run: `pkgs.cacert` sets `SSL_CERT_FILE`) and `env` in the environment. `kinds` is crate2nix's `runTests`: `true` for all, or a list of `lib`, `bins`, `integration` (integration tests) and `doc`; `[ "lib" ]` compiles the library's test executable alone, neither the library as an rlib nor the binaries, as `cargo test --lib`. `targets` names the only targets to run (`[ "api" ]` for `tests/api.rs`), on the test build of all kinds, which the member's tests without `kinds` share. |
| `clippy <member>` | crate2nix's `clippy` and `clippyTests` checks together. They check regular and test targets with the member's Cargo lints, `-D warnings` and `-C opt-level=0`, emitting metadata only. |
| `cargoNixCurrent` | Fails when `Cargo.nix` does not list the packages of `Cargo.lock`, by name and version, or a member's tests and binaries as Cargo infers them in its directory (`tests/*.rs`, `tests/*/main.rs`, `src/main.rs`, `src/bin/*.rs`, `src/bin/*/main.rs`; not with `autotests`/`autobins` off, nor where a declared target takes the name or path), or lists a target whose file is gone: crate2nix builds only the tests `Cargo.nix` lists. |
| `cargoProfileStandard` | Fails when the release profile of `Cargo.toml` or `Cargo.nix` is not the standard, or `Cargo.nix` is stale ("Release profile" below). |
| `checks { testInputs ? { }; testKinds ? { }; tests ? true; clippy ? true; }` | `crate-<m>`, `crate-<m>-test`, `crate-<m>-clippy` for every member, `cargo-nix` and, when the release profile applies, `cargo-profile`. `testInputs.<m>` and `testKinds.<m>` are `test`'s `inputs` and `kinds`. |
| `lint { src; sourceRoot ? null; withClippy ? false; }` | `checks/rust-lint.nix`: rustfmt, cargo deny and, with `withClippy`, clippy with cargo; `pkgs.rustLintToolchain`. It vendors git dependencies with the hashes of crate2nix's `crate-hashes.json`. |

Where the release profile applies, the tests build with the profile
`ci-test` (crate2nix's `testCargoProfile`): the packages' profile
(`release`), with opt-level 0,
debug assertions and overflow checks for each workspace member alone
(`package.<member>`). Where a member's tests compute a lot, set
`cargoProfiles.ci-test.package.<member>.opt-level = 1` in the workspace's
`crate2nixConfig`. It covers that member alone: members it depends on
need their own entry if the time is spent there. Without the profiles,
`localCrates.test.build` adds the same flags to the members, and
`cargoProfiles` has no effect: append `-C opt-level=1` to that member's
flags in `localCrates.test.build.overrideBuildRustCrateArgs` instead.
Dependencies, path dependencies outside the workspace included, keep their release settings and share
derivations with the packages wherever features and dependencies match;
sts' check `crate2nix-test-shares-dependencies` fails when a crate2nix
sync breaks that. Clippy uses opt-level 0 for the targets it checks,
with the same assertions. crate2nix compiles the
tests with `CARGO_MANIFEST_DIR` set to the tested crate's source in the store
(crate2nixConfig's `test.manifestDirInStore`, on by default for local
crates): a test that reads a fixture through
`env!("CARGO_MANIFEST_DIR")` finds it in the derivation that runs the
tests, also without Nix's sandbox (the CI runners), where the build
directory of the compile is gone by then. `crateOverrides` apply to everything,
`testCrateOverrides` on top of them to the test and clippy graphs (a
member's `src` with the README a test reads). The member itself, and a
member it depends on, compiles again with the test flags.

### crate2nixConfig

A `Cargo.nix` of a current crate2nix takes `crate2nixConfig`, crate2nix's
module for the settings of its crates (`crates.<name>.buildInputs`,
`localCrates.env`, ...; crate2nix's docs, "crate2nixConfig"). Generate it
with a `crate2nix-generate.json` next to `Cargo.toml`, with the crate2nix of
the conventions flake's `crate2nix` input (its `packages.crate2nix`, the
dev shell's `crate2nix`):

```json
{ "embedLib": false, "crate2nixLibDefault": false }
```

The file then leaves out crate2nix's Nix library, which
crate2nixWorkspace passes (`pkgs.cargoNixLib` and `pkgs.crate2nixConfigLib`,
from that input;
another crate2nix version can generate a `Cargo.nix` that the library
refuses, naming what to regenerate). For such a `Cargo.nix`,
crate2nixWorkspace gives `featureUnification`, the profile settings and
`buildRustCrateForPkgs` as a module: its own defaults at priority 1100,
values passed to it at 1050. Modules of the workspace (`crate2nixConfig`,
a `crate2nix-config.nix` next to `Cargo.nix`) override both, also with
`lib.mkDefault` (1000). `defaultCrateOverrides` stays an argument, which
no module can change. A setting the module has is better there than in
`crateOverrides`. nixpkgs' overrides of `-sys` crates apply after the
module: the module's `buildInputs`, `nativeBuildInputs`, `extraRustcOpts`
(not a proc macro's, which stays an attribute) and
`extraRustcOptsForBuildRs` reach buildRustCrate as arguments and add to
the override's, but an attribute the override sets itself (a hook such as
`preConfigure`, a variable, `patches`) replaces the module's.
`crate2nixConfig` reaches crate2nixWorkspace only, not
`crate2nixMembers`. The base config, which a `crate2nix-config.nix` next to
`Cargo.toml` chooses (`baseConfig = lib.mkDefault "0.16-workspace";`), applies where
crate2nixWorkspace sets nothing: with "0.16-workspace", the workspace's
own crates compile with the lints of their Cargo.toml
(`localCrates.lints = "cargo"`), capped at "warn"
(`localCrates.capLints`), so their warnings show in the build log and no
lint fails the build. An explicit `lints` table replaces the Cargo lint
default. The default test uses the member's `checks.tests`. With inputs,
environment variables or `targets`, `runTests` passes them to the tests and setup hooks.
Selecting kinds uses `build.override { runTests = kinds; }` so unselected
targets need not compile. This path runs in the build phase, without the
check phase hooks. crate2nixWorkspace applies the workspace's own
`.cargo/config.toml` (its rustflags and `[env]`, and its `[profile.*]`
when the profiles are on), not those of the directories above it nor
`$CARGO_HOME`'s.

The clippy derivation compiles with `pkgs.rustLintToolchain`, the
toolchain with clippy, for rustc and clippy-driver both, so clippy-driver's
sysroot is the rustc it wraps. The dependencies' rlibs come from
`pkgs.rustToolchain`; both toolchains hold fenix's one rustc component, so
they link. `flakeModules.rust` builds with both, not with the dev
shell's `conventions.rust.toolchain`.

The overlay's `buildRustCrate` is crate2nix's (`nix/build-rust-crate` of
the conventions' `crate2nix` input: a copy of nixpkgs' build-rust-crate),
called with the given nixpkgs' packages (stdenv, jq, ...), as nixpkgs'
`all-packages.nix` calls its own. It evaluates faster than nixpkgs' and
has clippy-driver (`useClippy`, `clippy`), so the packages, tests and
clippy of a workspace build on one set of dependency derivations.

- The crates follow the `crate2nix` input: an update of it that changes
  its copy rebuilds every crate, host binaries included.
- Its build commands: a crate's binaries compile in parallel (make), the
  crate's source root is remapped to `/<name>-<version>`, and
  `CARGO_CFG_TARGET_ENV` is the target's `target_env` as rustc reports
  it: `gnu` for a Linux gnu target, `musl` for a static build, empty on
  macOS.
- That value comes from the platform's `rust.platform.env`, which
  nixpkgs' lib has from 26.11 on: the overlay needs nixpkgs 26.11 or
  later.

The binaries' targets compile in subshells of make, which see only
exported variables. crate2nix's build-crate.nix exports `RUSTC_DRIVER`, so
a binary's unit tests compile with clippy-driver too (nixpkgs' builder
does not export it).

`timeRustc = true` (default false) replaces the rustc buildRustCrate
uses in the packages, tests and clippy derivations (its `rustc`, and a
crate's own `rust`, clippy's) with the same toolchain whose `bin/rustc` is
a small std-only Rust program (`flake-modules/rustc-timed.rs`, built with
the toolchain's rustc). It runs the real rustc, and after each compile it
prints one line to stderr, which lands in the build log:

```
@tb-rustc {"crate":"greet","type":"lib","wall":0.044,"user":0.027,"system":0.017,"maxrss_kb":99152,"blocks_in":0,"blocks_out":0}
```

`crate` is `--crate-name` (`build_script_build` for a build script),
`type` the `--crate-type`s joined by commas, `test` with `--test`,
`build-script` for a build script; wall and CPU seconds, peak memory in
KiB, blocks read and written (`getrusage` of the children, so rustc and
the linker it runs: user and system time include linking, peak memory is
the larger of rustc and the linker; blocks are mostly 0: the page cache
serves them). The probes that build scripts compile (autocfg's
`probe0`, ...) print lines too. Calls without `--crate-name` (`rustc -vV`)
are not timed. rustc's output and exit code stay (128 + the signal when a
signal ends it). buildRustCrate maps the timed toolchain's path to
`/rustc`; the program maps the real one the same way. For a toolchain
without rust-src, the timed rustc writes the same bytes as the real one
for the same arguments (check `rust-timed`). The remap of the real
toolchain matters only with rust-src, and no check covers it. A crate
built timed is not the same bytes as one built untimed: buildRustCrate
hashes the toolchain's store path into `-C metadata`, so the symbols
differ. Every crate's derivation changes, so turning it on rebuilds the
workspace once. clippy-driver is not timed:
the linted crate's lib and binaries are missing, its dependencies and
test harnesses are there. A CI step that reads the build logs can turn
the lines into records of compile times.

### Features (`featureUnification`)

crate2nixWorkspace sets `featureUnification = "workspace"` (its
default, `null`), in the module it gives a `Cargo.nix` with
`crate2nixConfig` or as the argument of an older one that takes it: the
features of the dependencies are resolved for all members together, as
`cargo build` and `cargo test` at the workspace root do. buildRustCrate
hashes a crate's features and its dependencies into its derivation, so
with features resolved per member, a dependency that two members use with
different features builds twice, and so does every crate above it.

- The packages of all members share one feature set, so one derivation
  of each dependency.
- The test and `clippyTests` graphs share a second one: the packages' features
  plus those that the dev-dependencies of all members enable. Those reach
  the packages only where a normal dependency enables them too (`tokio`'s
  `test-util`, which a dev-dependency enables, stays in the tests unless
  a normal dependency also enables it). A dependency whose features, and
  whose dependencies' features, the dev-dependencies do not change is the
  package's derivation.
- crate2nix supplies the member checks. `clippy` uses the package graph
  and `clippyTests` uses the test graph with dev-dependencies. Both checks
  are required for `crate-<member>-clippy`. Only workspaces with
  `testCrateOverrides` need a separate Cargo.nix import for those checks
  and the tests.
- Every member's binary is compiled against the union of what the
  members enable. Features that change behaviour, not only add code,
  then reach members that did not ask for them: two rustls crypto
  providers (`ring` and `aws-lc-rs`: rustls no longer picks one, so a
  program installs one explicitly with `install_default`), a switch
  between `openssl` and `rustls`, an allocator, a log level fixed at
  compile time. `cargo build` at the workspace root shows the same.
- The shared sets are the members' own sets unified as cargo does
  (their union, plus what weak dependency features (`d?/f`) add where one
  member enables `d` and another the feature), with one known
  difference: crate2nix enables an optional dependency's implicit
  feature when only target-specific features name it (tokio's
  `windows-sys` on Linux), harmless where the crate's code does not use
  that feature. crate2nix's own tests cover its resolution; no check here
  compares it.
- To compare with cargo itself: `cargo tree --workspace -e no-dev -f
  '{p} {f}' --target <triple> --prefix none` for the packages' set, `-e
  normal,build,dev` for the tests'. With resolver 2 and 3, cargo tree
  lists a crate twice where it is built for the target and the build
  platform with different features, as crate2nix's `host` and `target`
  sets do. crate2nix's lists also hold `dep:x`, `x/y` and the bare
  names of enabled optional dependencies, which cargo tree does not
  print; cargo tree's `{f}` lists an optional dependency's implicit
  feature where the crate does not use `dep:`. Cargo.nix's
  `resolvedDefaultFeatures` is cargo's resolution with the
  dev-dependencies and all platforms, so only an upper bound.
- `featureUnification`: `"package"` resolves each member on its own, like
  `cargo build -p <m>`; `"workspace"` fails evaluation for a Cargo.nix
  without the setting (neither `crate2nixConfig` nor the argument);
  `null` picks `"workspace"` where Cargo.nix has it and `"package"`
  otherwise, silently. `flakeModules.rust`:
  `conventions.rust.workspace.featureUnification`. A repository that
  generates its Cargo.nix with a crate2nix that has the setting passes
  `"workspace"`, so that a Cargo.nix of the released crate2nix fails
  instead of building every member's dependencies on their own.

### Source paths (`repository`)

buildRustCrate compiles in the crate's directory with relative paths, so
`file!()` (panic locations, tracing's call sites, debug info) is
`src/main.rs` in every crate; its remap of the build directory does not
touch them. `repository = { root = ./.; url =
"https://github.com/<owner>/<repo>"; }` (default null: no change) makes
`file!()`:

- of a local crate, the path relative to `root`:
  `app/crates/web/src/main.rs`. Local is a crate whose `src` is a path
  or made from one (`origSrc` of `lib.cleanSourceWith` and
  `lib.fileset.toSource`): crate2nix's members and path dependencies, and
  a `crateOverrides` `src` of that kind. Evaluation fails when one is not
  below `root`. Its Cargo.toml must be at the top of that source (or at
  its `workspace_member`): its build fails where buildRustCrate builds it
  elsewhere (a `src` rooted above the crate with `workspace_member =
  null`), since its path would be wrong.
- of any other crate (crates.io, git, a `src` that is a derivation),
  `/<name>-<version>/src/de.rs`: absolute, so that nothing that turns paths
  into links to the repository takes it for a file there.

Local crates also get `CRATE_REPOSITORY_URL` (`url`) and
`CRATE_PATH_IN_REPOSITORY` (their directory relative to `root`) in their
build's environment, for `option_env!`. A cargo build has neither
unless the repository's `.cargo/config.toml` sets the URL (`[env]`) and a
crate's `build.rs` its path (`cargo:rustc-env=CRATE_PATH_IN_REPOSITORY=...`);
code that reads them treats a missing one as unknown.

It is a crateOverride of every crate, after the crate's own (its final
`src` decides), the same in all three graphs, so that they still share the
dependencies' derivations. In `preConfigure` it appends one
`--remap-path-prefix=<entry>=<dir>/<entry>` per top-level entry of the
crate's source (`src`, `tests`, `build.rs`, a `lib.rs` at the top and its
sibling modules) to `EXTRA_RUSTC_FLAGS`, which buildRustCrate passes to
every rustc call but the build script's. rustc matches the prefix by
path components, so `src` covers `src/a/b.rs`. Never a remap of the empty
prefix: it matches the absolute paths too and, given last, overrides the
remap of the build directory. Entries with characters other than letters,
digits and `._+-` keep their paths (buildRustCrate splits the flags into
words). Every crate's derivation changes, so turning it on rebuilds the
workspace once. Check `rust-crate2nix-repository` (`rust-overlay`) builds
the fixture with it and prints the paths.

A project flake whose sources need shaping (here: a crate of a sibling
project by path, the web UI next to a crate, a README only for
the tests that read it):

```nix
ws = rustPkgs.crate2nixWorkspace {
  root = ./.;
  crateOverrides = {
    ingest = _: { src = crateSource { dir = ./crates/ingest; readme = false; }; };
    shared = _: { src = crateSource { dir = ../shared/crates/shared; readme = false; }; };
  };
  testCrateOverrides.ingest = _: { src = crateSource { dir = ./crates/ingest; readme = true; }; };
};
packages.app-web = ws.binary { package = "web"; pname = "app-web"; };
checks = ws.checks { testInputs.web = [ pkgs.cacert pkgs.postgresql ]; } // {
  # The lint's source is rooted at the repository: `shared` is a path dependency.
  rust-lint = ws.lint { src = repoSource; sourceRoot = "source/app"; };
};
```

With `flakeModules.rust`, the same through `conventions.rust.workspace`:
`crateOverrides`, `testCrateOverrides`, `testInputs` (every test),
`crateTestInputs.<member>`, `crateTestKinds.<member>`, `crate2nixTests`, `crate2nixClippy`,
`timeRustc`, `featureUnification`, `applyCargoProfiles`, `crate2nixConfig`, `repository` (the workspace is then read from
`root` + `conventions.projectPath`, or `root` + `repository.path` where
that is set, which must be `conventions.src`'s files; a project published
as a repository of its own from a larger one sets `root` to itself and
`path = ""`) and `cargoTest` (the cargo `rust-test` check; only it runs doc
tests, unless `crateTestKinds` lists `"doc"`).

### Release profile (`applyCargoProfiles`)

When the workspace's root `Cargo.toml` has a `[profile.release]` table,
`pkgs.crate2nixWorkspace` (and `crate2nixMembers`, `flakeModules.rust`)
builds with it instead of the settings above, so that `cargo build
--release` and the Nix build compile nearly the same way: build scripts
and proc macros compile at opt-level 3 here, at opt-level 0 with cargo
(below). The `rust-workspace` template has the standard profile; to add
it to a workspace, put it in `Cargo.toml` and run `crate2nix generate`
(skill `rust-workspace`, "Release profile";
`nix/lib/cargo-release-profile.nix` of the conventions flake, also its
`lib.cargoReleaseProfile`). `applyCargoProfiles` (default null: decided
by `Cargo.toml`) forces it on with true or off with false.

A workspace that has a `[profile.release]` of its own switches to it, and
its `cargo-profile` check fails unless the profile is the standard. To
keep the build without profiles, pass `applyCargoProfiles = false`:
to `pkgs.crate2nixWorkspace`, as `pkgs.crate2nixMembers { root;
applyCargoProfiles = false; }` (in place of `crate2nixMembers src`), or
with `flakeModules.rust` as `conventions.rust.workspace.applyCargoProfiles
= false`.

- It sets `applyCargoProfiles = true`, `cargoProfileDefaults = true` and
  `cargoProfile = "release"` (crate2nix's "Cargo profiles"
  documentation), in its `crate2nixConfig` module, or as arguments of an
  older `Cargo.nix` without `crate2nixConfig`: crate2nix passes the flags
  cargo passes, with cargo's defaults for what the profile leaves out.
  Evaluation fails for a `Cargo.nix` that has neither.
- The crates build with `pkgs.buildRustCrateForProfiles`: the overlay's
  toolchain, clippy-driver and the docs-free sources of local crates, but
  no `rustLocalCrateSettings`, `rustEmbedBitcode` or `-C
  embed-bitcode=no` of its own. Those overlay settings do not apply.
- Every crate gets the profile's flags: `-C opt-level=3 -C debuginfo=0 -C
  debug-assertions=off -C overflow-checks=on`, 16 codegen units and `-C
  embed-bitcode=no` (no LTO). That includes the dependencies (16 codegen
  units instead of one) and build scripts and proc macros: crate2nix does
  not apply cargo's implicit `build-override` defaults, so they compile at
  opt-level 3, where cargo uses opt-level 0. Overflow checks are on in
  every crate, dependencies included: arithmetic overflow panics.
- No `-C strip`: nixpkgs' stdenv strips the binaries.
- The members' tests build with the profile `ci-test` (`release` with
  `-C opt-level=0 -C debug-assertions=on -C overflow-checks=on` for the
  members only); clippy appends its flags (the same assertions, `-C
  opt-level=0`) after the profile's, so they win.
- `checks` gains `cargo-profile`, which fails when `Cargo.toml`'s
  `[profile.release]`, or the one `Cargo.nix` was generated with, differs
  from the standard in one of its keys, and names them (other keys and
  other profiles may exist), and when the two tables differ, `package`
  and `build-override` included ("Cargo.nix is stale: run `crate2nix
  generate`").
- Every crate's derivation changes, so turning it on rebuilds the
  workspace once. Check `rust-crate2nix-profiles` (`rust-overlay`) builds
  the fixture `nix/checks/rust-profiles` with it.

## cargo (`buildRustPackage`)

Upstream's `[profile.release]` applies; cargo's default is opt-level 3,
16 codegen units and ThinLTO within each crate. Environment variables
override it, e.g. `env.CARGO_PROFILE_RELEASE_LTO = "thin"` for cross-crate
LTO: the service builds in 16 s instead of 14 s, the serde loop runs 4%
faster. Not worth it by default. (cargo builds it about ten times faster
than crate2nix from scratch; crate2nix caches each crate.)

## Build directory

Binaries hold source paths: panic locations, `file!()`, C's `__FILE__`
and debug info. The vendored crates and `OUT_DIR` are below the build
directory, which is `/build` in Nix's sandbox and a new directory in every
build without it (macOS, Linux builders with `sandbox = false`:
`/nix/var/nix/builds/nix-<pid>-<random>`). An input-addressed path then has
different bytes on different machines, and a consumer that hashes them
again fails, e.g. nix2container ("Digest did not match").

- cargo: the overlay's `rustToolchainPlatform` brings
  `pkgs.rustBuildDirHook` (through its `cargoSetupHook`). It maps the build
  directory to `/build`: `--remap-path-prefix` in a
  `[target.'cfg(all())']` table of `$NIX_BUILD_TOP/.cargo/config.toml`
  (cargo joins it with nixpkgs' `[target.<host>]` flags and those of the
  project; `RUSTFLAGS` would replace them all), `-ffile-prefix-map` in
  `NIX_CFLAGS_COMPILE` and, on macOS, ld64's `-oso_prefix` (the object
  paths of the debug map go into `LC_UUID`). A `RUSTFLAGS` attribute of
  the derivation gets the remap appended; a build that exports `RUSTFLAGS`
  in a phase appends `$rustBuildDirFlags` itself.
- A cargo build with a toolchain of its own (wasm targets, nixpkgs'
  `rustPlatform`): `nativeBuildInputs = [ pkgs.rustBuildDirHook ]`.
- crate2nix: its `buildRustCrate` passes
  `--remap-path-prefix=$NIX_BUILD_TOP=/` itself; check `rust-overlay`
  asserts both. The crate's own sources are relative paths, which it does
  not touch (`repository` above).
- cargo hashes the absolute path of a path dependency outside the
  workspace (`path = "../other/crates/x"`) into that crate's `-C metadata`,
  and so into the symbol names of it and every crate above it; the remap
  does not help. In `postPatch`, copy it below the workspace
  (`cp -r ../other .other`), point the dependency there and add
  `exclude = [".other"]` to `[workspace]`.
- The remap covers source paths, not values: `env!("CARGO_MANIFEST_DIR")`
  (buildRustCrate and cargo set it to a directory below the build
  directory) puts the path into the crate as a string, and into its crate
  hash, which every crate built on it names. Two builds of such a crate
  without the sandbox do not fit together: rustc refuses the crate above
  ("can't find crate", E0463) when a cache serves one build's crate and the
  other's dependency. Only the sandbox's fixed `/build` makes them equal,
  so Linux builders that push to a shared cache build in it.

Check it by building twice without the sandbox (macOS, or
`--option sandbox false`): `nix build --rebuild` fails ("may not be
deterministic") when the bytes differ, and `strings` shows the build
directory.

## Cargo profiles (dev shell, `rust-test`)

The release profile, also of crate2nix builds: skill `rust-workspace`,
"Release profile".

The `rust-workspace` template's `Cargo.toml` sets
`[profile.dev] debug = "line-tables-only"` and
`[profile.dev.package."*"] debug = false`: a fresh `cargo test` of the
service compiles in 26 s instead of 29 s. Optimizing dev builds
(`opt-level = 1`, dependencies 2) took 100 s and did not make its tests
faster (21 s either way, they wait on servers); use it only for tests that
compute a lot. Generic code from dependencies is compiled in the calling
crate, at that crate's opt-level.

## Toolchain version

The conventions flake's locked `fenix` is the source: its latest stable
is the dev shell's rustc, `pkgs.rustToolchain`, and through
`conventions.inputs` that of every repository. `rust-toolchain.toml` (for
rustup) repeats the version; the `rust-toolchain` check fails when they
differ. A lock update that brings a new Rust release therefore also needs
`channel` in the template's `rust-toolchain.toml` (the conventions repo
links it), and each workspace that follows the lock updates its
`rust-toolchain.toml` in the same change (in a monorepo: all of them in
the lock update's pull request). `flake-update` does not edit it.

fenix's `fromToolchainFile` would turn this around, but each repository
would then pin its own version, and pure evaluation needs the hash of each
release's manifest.
