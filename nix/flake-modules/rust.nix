# Rust toolchain from fenix (latest stable at the locked fenix revision): cargo,
# rustc, clippy, rustfmt, rust-src and rust-analyzer. Bump with
# `nix flake update fenix`.
#
# When the source (`conventions.src`) is a Cargo workspace, also checks it:
# `rust-lint` (fmt, cargo deny, and clippy unless the crate2nix checks lint),
# `rust-test` (cargo test, when `workspace.cargoTest`) and, with a
# rust-toolchain.toml, `rust-toolchain`. With a committed Cargo.nix
# (crate2nix), every workspace member is a package and gets the checks of
# pkgs.crate2nixWorkspace: `crate-<m>`, `crate-<m>-test`, `crate-<m>-clippy`
# and `cargo-nix`, with the features of the
# dependencies resolved for all members together where Cargo.nix allows
# it (`workspace.featureUnification`). With
# `workspace.repository`, their `file!()` paths are relative to the
# repository (crate2nixWorkspace's `repository`). When the root Cargo.toml
# has a `[profile.release]` (or with `workspace.applyCargoProfiles =
# true`), they build with it, which must be the standard, and get the
# check `cargo-profile` (crate2nixWorkspace's `applyCargoProfiles`).
# The crates build with overlays.rust's toolchain on the flake's nixpkgs,
# not with `toolchain`, so that they are the same derivations as in other
# flakes (skill `rust-build`).
{
  core,
  module,
  conventions,
}:
{ lib, flake-parts-lib, ... }:
let
  # fenix's stable with `components`, rust-lld wrapped on Linux.
  fenixStable =
    pkgs: targets:
    pkgs.callPackage ./rust-toolchain.nix {
      inherit (conventions.inputs) fenix;
      inherit targets;
    };
  # The dev shell's components.
  components = [
    "cargo"
    "clippy"
    "rust-analyzer"
    "rust-src"
    "rustc"
    "rustfmt"
  ];
  crateOverridesOption =
    description:
    lib.mkOption {
      type = lib.types.attrsOf (lib.types.functionTo lib.types.attrs);
      default = { };
      example = lib.literalExpression "{ web = _: { src = lib.fileset.toSource { ... }; }; }";
      inherit description;
    };
in
{
  key = "conventions/rust";
  imports = [ core ];
  options.perSystem = flake-parts-lib.mkPerSystemOption (
    { config, pkgs, ... }:
    let
      inherit (config.conventions) src;
      isWorkspace = src != null && builtins.pathExists "${src}/Cargo.toml";
      ws = config.conventions.rust.workspace;
    in
    {
      options.conventions.rust = {
        enable =
          lib.mkEnableOption "Rust tooling (cargo, rustc, clippy, rustfmt, rust-analyzer, cargo-deny)"
          // {
            default = true;
          };
        targets = lib.mkOption {
          type = lib.types.listOf lib.types.str;
          default = [ ];
          example = [ "wasm32-unknown-unknown" ];
          description = "Compile targets besides the host's whose standard library `targetToolchain` (the dev shell's) has, e.g. for wasm.";
        };
        toolchain = lib.mkOption {
          type = lib.types.package;
          default = fenixStable pkgs [ ] components;
          defaultText = lib.literalMD "fenix's latest stable with cargo, clippy, rust-analyzer, rust-src, rustc and rustfmt (`rust-toolchain.nix`)";
          description = "Rust toolchain of the dev shell (with `targetToolchain`) and of `rust-test`. Without `targets`, so that adding one rebuilds nothing for the host. The crate2nix packages, tests, clippy and the lint build with overlays.rust's `rustToolchain` and `rustLintToolchain` instead, also when this is set.";
        };
        targetToolchain = lib.mkOption {
          type = lib.types.package;
          default =
            if config.conventions.rust.targets == [ ] then
              config.conventions.rust.toolchain
            else
              fenixStable pkgs config.conventions.rust.targets components;
          defaultText = lib.literalMD "`toolchain` with the standard library of `targets`";
          description = "Rust toolchain of the dev shell, and for builds for `targets` (e.g. a crate2nix workspace built for wasm).";
        };
        workspace = {
          enable =
            lib.mkEnableOption "the checks of the Cargo workspace at the root of `conventions.src`"
            // {
              default = isWorkspace;
              defaultText = lib.literalMD "whether `conventions.src` has a `Cargo.toml`";
            };
          src = lib.mkOption {
            type = lib.types.path;
            default = pkgs.callPackage ../checks/rust-source.nix { } src;
            defaultText = lib.literalMD "`conventions.src` without `nix/`, `.github/` and build outputs";
            description = "Source of the lint and test checks. Cargo.nix and rust-toolchain.toml are read from `conventions.src`.";
          };
          testInputs = lib.mkOption {
            type = lib.types.listOf lib.types.package;
            default = [ ];
            example = lib.literalExpression "[ pkgs.git ]";
            description = "Programs on PATH for the tests: `cargo test` and every member's crate2nix test.";
          };
          crateTestInputs = lib.mkOption {
            type = lib.types.attrsOf (lib.types.listOf lib.types.package);
            default = { };
            example = lib.literalExpression "{ web = [ pkgs.postgresql ]; }";
            description = "Programs on PATH for one member's crate2nix test, by member.";
          };
          crateTestKinds = lib.mkOption {
            type = lib.types.attrsOf (
              lib.types.nonEmptyListOf (
                lib.types.enum [
                  "lib"
                  "bins"
                  "integration"
                  "doc"
                ]
              )
            );
            default = { };
            example = lib.literalExpression ''{ web = [ "lib" ]; }'';
            description = "The kinds of tests one member's crate2nix test runs, by member (crate2nix's `runTests`); a member not listed runs all.";
          };
          crate2nix =
            lib.mkEnableOption "packages and checks of the workspace members from the committed Cargo.nix"
            // {
              default = isWorkspace && builtins.pathExists "${src}/Cargo.nix";
              defaultText = lib.literalMD "whether `conventions.src` has a `Cargo.nix`";
            };
          crateOverrides = crateOverridesOption "Per-crate attributes for the crate2nix builds and tests, merged over `pkgs.defaultCrateOverrides` (skill `rust-build`).";
          testCrateOverrides = crateOverridesOption "Per-crate attributes for the crate2nix tests and clippy alone, merged over `crateOverrides`.";
          crate2nixTests =
            lib.mkEnableOption "a `crate-<member>-test` check per member, the member's unit and integration tests from Cargo.nix"
            // {
              default = true;
            };
          crate2nixClippy =
            lib.mkEnableOption "a `crate-<member>-clippy` check per member against the built dependencies; `rust-lint` then skips clippy"
            // {
              # overlays.rust gives buildRustCrate clippy on a nixpkgs
              # without it.
              default = true;
            };
          repository = lib.mkOption {
            type = lib.types.nullOr (
              lib.types.submodule {
                options = {
                  root = lib.mkOption {
                    type = lib.types.path;
                    description = "The repository's root as a path; `path` below it is the workspace.";
                  };
                  path = lib.mkOption {
                    type = lib.types.nullOr lib.types.str;
                    default = null;
                    example = "";
                    description = "The workspace's directory below `root` (\"\" for `root` itself); null: `conventions.projectPath`. Set it for a project that is published as a repository of its own from a larger one, whose `root` is then the project wherever its flake is fetched from.";
                  };
                  url = lib.mkOption {
                    type = lib.types.str;
                    description = "The repository's web URL.";
                  };
                };
              }
            );
            default = null;
            example = lib.literalExpression ''{ root = ../..; url = "https://github.com/<owner>/<repo>"; }'';
            description = "The repository of the crate2nix builds: local crates' `file!()` relative to its root, `CRATE_REPOSITORY_URL` and `CRATE_PATH_IN_REPOSITORY` in their builds (pkgs.crate2nixWorkspace's `repository`, skill `rust-build`).";
          };
          featureUnification = lib.mkOption {
            type = lib.types.nullOr (
              lib.types.enum [
                "package"
                "workspace"
              ]
            );
            default = null;
            description = "How the crate2nix builds resolve the features of the dependencies: \"workspace\" for all members together (as `cargo build` at the workspace root), so that the packages share one derivation of each dependency and the tests and clippyTests a second one; \"package\" for each member on its own; null for \"workspace\" where Cargo.nix has the setting (`crate2nixConfig`, or the argument of an older one) and \"package\" otherwise (pkgs.crate2nixWorkspace's `featureUnification`, skill `rust-build`).";
          };
          timeRustc = lib.mkEnableOption "an `@tb-rustc` line in the build log for every rustc call of the crate2nix packages, tests and clippy (pkgs.crate2nixWorkspace's `timeRustc`; skill `rust-build`)";
          applyCargoProfiles = lib.mkOption {
            type = lib.types.nullOr lib.types.bool;
            default = null;
            description = "Whether the crate2nix packages, tests and clippy build with the root Cargo.toml's `[profile.release]`, which must be the standard, with the check `cargo-profile`; null: when Cargo.toml has a `[profile.release]` table (pkgs.crate2nixWorkspace's `applyCargoProfiles`; skill `rust-workspace`, \"Release profile\").";
          };
          crate2nixConfig = lib.mkOption {
            type = lib.types.deferredModule;
            description = "Optional: crate2nix's `crate2nixConfig` module for the crate2nix builds, merged with the workspace's crate2nix-config.nix, for the packages, tests and clippy of this module (not pkgs.crate2nixMembers); definitions from several modules merge, e.g. `{ pkgs, ... }: { crates.foo.buildInputs = [ pkgs.zlib ]; }` (pkgs.crate2nixWorkspace's `crate2nixConfig`, skill `rust-build`).";
          };
          cargoTest =
            lib.mkEnableOption "the `rust-test` check, `cargo test` of the whole workspace: the only check that runs doc tests"
            // {
              default = !(ws.crate2nix && ws.crate2nixTests);
              defaultText = lib.literalMD "unless the members' crate2nix tests run";
            };
        };
      };
    }
  );
  config.perSystem =
    {
      config,
      options,
      pkgs,
      moduleCheck,
      ...
    }:
    let
      cfg = config.conventions.rust;
      ws = cfg.workspace;
      # Files are read from `conventions.src`, not the filtered `ws.src`:
      # `nix flake check --no-build` evaluates read-only, so a filtered
      # source is not in the store and reading from it fails ("path ... is
      # not valid") until something has built it.
      inherit (config.conventions) src;
      toolchainFile = "${src}/rust-toolchain.toml";
      # overlays.rust with its own toolchains (`rustToolchain`, and
      # `rustLintToolchain` for the lint and clippy), not the dev shell's
      # `toolchain`: a crate is then the same derivation as in every other
      # flake that builds it alike on the same nixpkgs.
      rustPkgs = pkgs.extend conventions.overlays.rust;
      # With a repository, the workspace is read from below its root, not
      # from `conventions.src`: that is a copy in the store, whose crates
      # crate2nixWorkspace could not place in the repository. The
      # assertion checks that both are the same workspace.
      workspaceRoot =
        if ws.repository == null then
          src
        else
          let
            path = if ws.repository.path == null then config.conventions.projectPath else ws.repository.path;
            root = if path == "" then ws.repository.root else lib.path.append ws.repository.root path;
          in
          assert lib.assertMsg
            (
              builtins.hashFile "sha256" (root + "/Cargo.toml") == builtins.hashFile "sha256" "${src}/Cargo.toml"
            )
            "conventions.rust.workspace.repository: ${toString root} (root and path) is not the workspace of conventions.src";
          root;
      # A set `toolchain` does not reach the crates nor the lint: say so
      # where they are built rather than ignore it silently.
      toolchainSet = options.conventions.rust.toolchain.highestPrio < (lib.mkOptionDefault null).priority;
      workspace =
        lib.warnIf toolchainSet
          "conventions.rust.toolchain is set, but the crate2nix crates, their clippy and the lint build with overlays.rust's toolchains (skill `rust-build`, \"One toolchain for all crates\"); it applies to the dev shell and `rust-test` only"
          (
            rustPkgs.crate2nixWorkspace {
              root = workspaceRoot;
              inherit (ws)
                crateOverrides
                testCrateOverrides
                timeRustc
                featureUnification
                applyCargoProfiles
                ;
              repository = if ws.repository == null then null else { inherit (ws.repository) root url; };
              # Only when defined: a Cargo.nix without the argument takes none.
              crate2nixConfig = lib.optional options.conventions.rust.workspace.crate2nixConfig.isDefined ws.crate2nixConfig;
            }
          );
      crate2nixClippy = ws.crate2nix && ws.crate2nixClippy;
    in
    lib.mkIf cfg.enable (
      lib.mkMerge [
        {
          devshell.packages = [
            cfg.targetToolchain
            pkgs.cargo-deny
            # Linker for crates; mkShellNoCC has no compiler.
            pkgs.stdenv.cc
          ]
          # Rust's std links libiconv on macOS; the cc wrapper adds `-L` for
          # the shell's packages only.
          ++ lib.optional pkgs.stdenv.hostPlatform.isDarwin pkgs.libiconv;
          devshell.env.RUST_SRC_PATH = "${cfg.targetToolchain}/lib/rustlib/src/rust/library";
          # The cc wrapper's hardening without fortify (nor fortify3):
          # cargo's dev profile compiles C with `-O0`, where glibc warns
          # that _FORTIFY_SOURCE needs optimization, and configure checks
          # with `-Werror` fail (tikv-jemalloc-sys). Applies to all C built
          # in the shell; Nix builds keep it.
          devshell.env.NIX_HARDENING_ENABLE = lib.concatStringsSep " " (
            lib.subtractLists [ "fortify" "fortify3" ] pkgs.stdenv.cc.defaultHardeningFlags
          );
          checks.module-rust = moduleCheck {
            name = "rust";
            modules = [ module ];
            script = ''
              cargo new --quiet --vcs none hello
              cd hello
              cargo fmt --check
              cargo clippy --quiet --offline -- -D warnings
              [ "$(cargo run --quiet --offline)" = "Hello, world!" ]
              [ -f "$RUST_SRC_PATH/core/src/lib.rs" ]
              rust-analyzer --version
              # C at -O0 with -Werror, as cargo's dev profile builds it.
              printf '#include <stdio.h>\nint main(void) { return 0; }\n' \
                | cc -O0 -Werror -x c -c -o /dev/null -
            '';
          };
          # `targets`: the toolchain builds for wasm, linked by its own
          # rust-lld.
          checks.module-rust-targets = moduleCheck {
            name = "rust-targets";
            modules = [
              module
              { perSystem.conventions.rust.targets = [ "wasm32-unknown-unknown" ]; }
            ];
            script = ''
              cargo new --quiet --vcs none hello
              cd hello
              cargo build --quiet --offline --target wasm32-unknown-unknown
              [ -f target/wasm32-unknown-unknown/debug/hello.wasm ]
            '';
          };
        }
        (lib.mkIf ws.enable {
          checks = {
            rust-lint = workspace.lint {
              inherit (ws) src;
              withClippy = !crate2nixClippy;
            };
          }
          // lib.optionalAttrs ws.cargoTest {
            rust-test = pkgs.callPackage ../checks/rust-test.nix {
              inherit (ws) src testInputs;
              rustToolchain = cfg.toolchain;
              outputHashes = workspace.gitOutputHashes;
            };
          }
          // lib.optionalAttrs (builtins.pathExists toolchainFile) {
            # rust-toolchain.toml (for rustup users) names the same version
            # as the dev shell's toolchain and the one that builds the crates.
            rust-toolchain =
              let
                wanted = (lib.importTOML toolchainFile).toolchain.channel;
              in
              pkgs.runCommand "rust-toolchain" { } ''
                for tc in ${cfg.toolchain} ${rustPkgs.rustToolchain}; do
                  have=$("$tc/bin/rustc" --version | cut -d" " -f2)
                  if [ "$have" != "${wanted}" ]; then
                    echo "rust-toolchain.toml wants ${wanted}, the Nix toolchain $tc is $have" >&2
                    exit 1
                  fi
                done
                touch "$out"
              '';
          };
        })
        (lib.mkIf (ws.enable && ws.crate2nix) {
          packages = workspace.members;
          checks = workspace.checks {
            testInputs = lib.mapAttrs (
              member: _: ws.testInputs ++ ws.crateTestInputs.${member} or [ ]
            ) workspace.members;
            testKinds = ws.crateTestKinds;
            tests = ws.crate2nixTests;
            clippy = ws.crate2nixClippy;
          };
        })
      ]
    );
}
