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
# and `cargo-nix`. With `workspace.repository`, their `file!()` paths are
# relative to the repository (crate2nixWorkspace's `repository`).
{
  core,
  module,
  conventions,
}:
{ lib, flake-parts-lib, ... }:
let
  # fenix's stable with `components`, rust-lld wrapped on Linux.
  fenixStable = pkgs: pkgs.callPackage ./rust-toolchain.nix { inherit (conventions.inputs) fenix; };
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
        toolchain = lib.mkOption {
          type = lib.types.package;
          default = fenixStable pkgs [
            "cargo"
            "clippy"
            "rust-analyzer"
            "rust-src"
            "rustc"
            "rustfmt"
          ];
          defaultText = lib.literalMD "fenix's latest stable with cargo, clippy, rust-analyzer, rust-src, rustc and rustfmt (`rust-toolchain.nix`)";
          description = "Rust toolchain for the dev shell and builds, e.g. crate2nix's `buildRustCrate`.";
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
              # `clippySupported` of pkgs.crate2nixWorkspace.
              default = lib.versionAtLeast pkgs.lib.trivial.release "26.11";
              defaultText = lib.literalMD "whether nixpkgs' `buildRustCrate` has clippy (26.11 and later)";
            };
          repository = lib.mkOption {
            type = lib.types.nullOr (
              lib.types.submodule {
                options = {
                  root = lib.mkOption {
                    type = lib.types.path;
                    description = "The repository's root as a path; `conventions.projectPath` below it is the workspace.";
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
            description = "The repository of the crate2nix builds: local crates' `file!()` relative to its root, `TWOBLINKS_REPOSITORY_URL` and `TWOBLINKS_CRATE_PATH` in their builds (pkgs.crate2nixWorkspace's `repository`, skill `rust-build`).";
          };
          timeRustc = lib.mkEnableOption "an `@tb-rustc` line in the build log for every rustc call of the crate2nix packages, tests and clippy (pkgs.crate2nixWorkspace's `timeRustc`; skill `rust-build`)";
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
      # overlays.rust with this module's toolchain, also for the lint and
      # clippy: clippy-driver and the rustc of the rlibs it reads are one
      # derivation then.
      rustPkgs = (pkgs.extend conventions.overlays.rust).extend (
        _: _: {
          rustToolchain = cfg.toolchain;
          rustLintToolchain = cfg.toolchain;
        }
      );
      # With a repository, the workspace is read from below its root, not
      # from `conventions.src`: that is a copy in the store, whose crates
      # crate2nixWorkspace could not place in the repository. The
      # assertion checks that both are the same workspace.
      workspaceRoot =
        if ws.repository == null then
          src
        else
          let
            root =
              if config.conventions.projectPath == "" then
                ws.repository.root
              else
                lib.path.append ws.repository.root config.conventions.projectPath;
          in
          assert lib.assertMsg
            (
              builtins.hashFile "sha256" (root + "/Cargo.toml") == builtins.hashFile "sha256" "${src}/Cargo.toml"
            )
            "conventions.rust.workspace.repository: ${toString root} (root and conventions.projectPath) is not the workspace of conventions.src";
          root;
      workspace = rustPkgs.crate2nixWorkspace {
        root = workspaceRoot;
        inherit (ws)
          crateOverrides
          testCrateOverrides
          timeRustc
          repository
          ;
      };
      crate2nixClippy = ws.crate2nix && ws.crate2nixClippy;
    in
    lib.mkIf cfg.enable (
      lib.mkMerge [
        {
          devshell.packages = [
            cfg.toolchain
            pkgs.cargo-deny
            # Linker for crates; mkShellNoCC has no compiler.
            pkgs.stdenv.cc
          ]
          # Rust's std links libiconv on macOS; the cc wrapper adds `-L` for
          # the shell's packages only.
          ++ lib.optional pkgs.stdenv.hostPlatform.isDarwin pkgs.libiconv;
          devshell.env.RUST_SRC_PATH = "${cfg.toolchain}/lib/rustlib/src/rust/library";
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
            };
          }
          // lib.optionalAttrs (builtins.pathExists toolchainFile) {
            # rust-toolchain.toml (for rustup users) names the same version.
            rust-toolchain =
              let
                wanted = (lib.importTOML toolchainFile).toolchain.channel;
              in
              pkgs.runCommand "rust-toolchain" { } ''
                have=$(${cfg.toolchain}/bin/rustc --version | cut -d" " -f2)
                if [ "$have" != "${wanted}" ]; then
                  echo "rust-toolchain.toml wants ${wanted}, the Nix toolchain is $have" >&2
                  exit 1
                fi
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
            tests = ws.crate2nixTests;
            clippy = ws.crate2nixClippy;
          };
        })
      ]
    );
}
