{
  description = "Dev shell and reusable flake-parts modules of the conventions repo";

  inputs = {
    # Flakes of other repositories follow `nixpkgs`, so that dev shells,
    # crate builds and NixOS hosts all build from the same NixOS release
    # (the oldest that overlays.rust supports). `nixpkgs-stable` is kept
    # for compatibility: a follows of `nixpkgs`, for flakes that follow it.
    nixpkgs.url = "git+https://github.com/NixOS/nixpkgs?ref=nixos-26.11&shallow=1";
    nixpkgs-stable.follows = "nixpkgs";
    flake-parts.url = "git+https://github.com/hercules-ci/flake-parts?shallow=1";
    flake-parts.inputs.nixpkgs-lib.follows = "nixpkgs";
    # Rust toolchains. Only its stable channel data is used, not its nightly
    # rust-analyzer.
    fenix.url = "git+https://github.com/nix-community/fenix?shallow=1";
    fenix.inputs.nixpkgs.follows = "nixpkgs";
    fenix.inputs.rust-analyzer-src.follows = "";
    # The coding agents' CLIs (Claude Code, Codex) for the dev container,
    # updated daily: nixpkgs' trail their releases. Built against our
    # nixpkgs, so its binary cache does not have them.
    llm-agents.url = "git+https://github.com/numtide/llm-agents.nix?shallow=1";
    llm-agents.inputs.nixpkgs.follows = "nixpkgs";
    llm-agents.inputs.flake-parts.follows = "flake-parts";
    # crate2nix's Nix library for the committed Cargo.nix (pkgs.cargoNixLib,
    # pkgs.crate2nixConfigLib), and the crate2nix that writes it
    # (packages.crate2nix, the dev shell's). Its source only: consumers'
    # locks get none of crate2nix's own inputs.
    # Pinned to a commit, so that updating every input leaves it: the
    # commit whose tree the monorepo's public/crate2nix holds. A sync of
    # that directory bumps this rev to the synced commit, with
    # `crate2nix generate` in every workspace.
    crate2nix.url = "git+https://github.com/nix-community/crate2nix?shallow=1&rev=408952e5cdd2f38b31de134c6de995908a6a5186";
    crate2nix.flake = false;
  };

  outputs =
    inputs@{
      self,
      flake-parts,
      nixpkgs,
      ...
    }:
    flake-parts.lib.mkFlake { inherit inputs; } (
      { flake-parts-lib, ... }:
      let
        conventionsLib = import ./lib { inherit (nixpkgs) lib; };
        flakeModules = import ./flake-modules {
          inherit (flake-parts-lib) importApply;
          inherit flake-parts;
          conventions = self;
        };
      in
      {
        systems = [
          "x86_64-linux"
          "aarch64-linux"
          "aarch64-darwin"
        ];
        imports = builtins.attrValues flakeModules ++ conventionsLib.importModules ./modules { };

        flake = {
          inherit flakeModules;
          lib = conventionsLib;
          templates.devshell = {
            path = ./templates/devshell;
            description = "Dev shell in nix/ with flake-parts, auto-imported modules and direnv";
          };
        };

        # The Rust workspace (Cargo.toml, Cargo.nix, tools/) and the
        # rust-workspace skill's template are outside nix/: their checks and
        # the `conventions` package exist only when the whole repo is fetched
        # (git+file:.?dir=nix, git+ssh://...?dir=nix), not with path:./nix as
        # used by .envrc (flakeModules.rust).
        perSystem =
          {
            config,
            lib,
            pkgs,
            moduleFlake,
            system,
            ...
          }:
          let
            inherit (config.conventions) src;
            template = "${src}/general/skills/rust-workspace/template";
          in
          lib.mkIf config.conventions.rust.workspace.enable {
            # The skill's template passes the rust module's checks, and its lint
            # policy and profiles are this workspace's.
            checks = {
              rust-workspace-template =
                let
                  flake = moduleFlake {
                    name = "rust-workspace-template";
                    modules = [ flakeModules.rust ];
                    config.perSystem.conventions.src = template;
                  };
                  checks = lib.filterAttrs (
                    name: _: !lib.hasPrefix "module-" name && !lib.hasPrefix "devshell-" name
                  ) flake.checks.${system};
                  lints = file: (lib.importTOML file).workspace.lints;
                  profiles = file: (lib.importTOML file).profile;
                in
                assert
                  lib.attrNames checks == [
                    "rust-lint"
                    "rust-test"
                    "rust-toolchain"
                  ];
                assert lib.assertMsg (
                  lints "${src}/Cargo.toml" == lints "${template}/Cargo.toml"
                ) "[workspace.lints] of Cargo.toml and the rust-workspace template differ";
                assert lib.assertMsg (
                  profiles "${src}/Cargo.toml" == profiles "${template}/Cargo.toml"
                ) "[profile] of Cargo.toml and the rust-workspace template differ";
                pkgs.linkFarm "rust-workspace-template" checks;

              # flakeModules.rust passes `workspace.timeRustc` on to
              # crate2nixWorkspace: the fixture's member has a timed rustc
              # with it and none without it.
              rust-module-time-rustc =
                let
                  timed =
                    on:
                    let
                      flake = moduleFlake {
                        name = "rust-module-time-rustc";
                        modules = [ flakeModules.rust ];
                        config.perSystem.conventions = {
                          src = ./checks/rust-workspace;
                          rust.workspace.timeRustc = on;
                        };
                      };
                    in
                    lib.any (p: lib.hasSuffix "-timed" (p.name or "")) (
                      flake.checks.${system}.crate-hello.nativeBuildInputs or [ ]
                    );
                in
                assert lib.assertMsg (
                  timed true && !timed false
                ) "flakeModules.rust: workspace.timeRustc does not reach crate2nixWorkspace";
                pkgs.writeText "rust-module-time-rustc" "";

              # flakeModules.rust passes `workspace.featureUnification` on to
              # crate2nixWorkspace: `hello` gets `greet`'s feature `shout`,
              # which the member `shout` enables, by default and with
              # "workspace", not with "package".
              rust-module-feature-unification =
                let
                  shouts =
                    featureUnification:
                    let
                      flake = moduleFlake {
                        name = "rust-module-feature-unification";
                        modules = [ flakeModules.rust ];
                        config.perSystem.conventions = {
                          src = ./checks/rust-workspace;
                          rust.workspace = { inherit featureUnification; };
                        };
                      };
                      greet = lib.findFirst (
                        dep: dep.crateName == "greet"
                      ) { } flake.checks.${system}.crate-hello.dependencies;
                    in
                    lib.elem "shout" (greet.crateFeatures or [ ]);
                in
                assert lib.assertMsg (
                  shouts null && shouts "workspace" && !shouts "package"
                ) "flakeModules.rust: workspace.featureUnification does not reach crate2nixWorkspace";
                pkgs.writeText "rust-module-feature-unification" "";

              # flakeModules.rust passes `workspace.repository` on to
              # crate2nixWorkspace, with the workspace at
              # `conventions.projectPath` below its root, or at its `path`.
              rust-module-repository =
                let
                  cratePath =
                    projectPath: repository:
                    let
                      flake = moduleFlake {
                        name = "rust-module-repository";
                        modules = [ flakeModules.rust ];
                        config.perSystem.conventions = {
                          src = ./checks/rust-workspace;
                          inherit projectPath;
                          rust.workspace = { inherit repository; };
                        };
                      };
                    in
                    flake.checks.${system}.crate-hello.CRATE_PATH_IN_REPOSITORY or null;
                  url = "https://example.com/fixture";
                in
                assert lib.assertMsg (
                  cratePath "checks/rust-workspace" {
                    root = ./.;
                    inherit url;
                  } == "checks/rust-workspace/crates/hello"
                  &&
                    cratePath "elsewhere/project" {
                      root = ./checks;
                      path = "rust-workspace";
                      inherit url;
                    } == "rust-workspace/crates/hello"
                  &&
                    cratePath "elsewhere/project" {
                      root = ./checks/rust-workspace;
                      path = "";
                      inherit url;
                    } == "crates/hello"
                  && cratePath "checks/rust-workspace" null == null
                ) "flakeModules.rust: workspace.repository does not reach crate2nixWorkspace";
                pkgs.writeText "rust-module-repository" "";

              # flakeModules.rust passes `workspace.applyCargoProfiles` on to
              # crate2nixWorkspace: by default (null, the fixture's Cargo.toml
              # has a `[profile.release]`) and with true, the fixture's checks
              # have `cargo-profile` and its member the profile's overflow
              # checks; with false, neither.
              rust-module-cargo-profiles =
                let
                  checksWith =
                    applyCargoProfiles:
                    (moduleFlake {
                      name = "rust-module-cargo-profiles";
                      modules = [ flakeModules.rust ];
                      config.perSystem.conventions = {
                        src = ./checks/rust-profiles;
                        rust.workspace = { inherit applyCargoProfiles; };
                      };
                    }).checks.${system};
                  profiled =
                    checks: checks ? cargo-profile && lib.hasInfix "-C overflow-checks=on" checks.crate-app.buildPhase;
                in
                assert lib.assertMsg (
                  profiled (checksWith null)
                  && profiled (checksWith true)
                  && !(checksWith false ? cargo-profile)
                  && !lib.hasInfix "-C overflow-checks=on" (checksWith false).crate-app.buildPhase
                ) "flakeModules.rust: workspace.applyCargoProfiles does not reach crate2nixWorkspace";
                pkgs.writeText "rust-module-cargo-profiles" "";
            }
            # The tests that run jj also with nixpkgs' jj, while it differs
            # (modules/jujutsu.nix). optionalAttrs, not mkIf: checks is
            # lazyAttrsOf, where mkIf false leaves an attribute that fails
            # when accessed.
            // lib.optionalAttrs (pkgs.jujutsu.version != config.packages.jujutsu.version) (
              lib.genAttrs' [ "conventions" "jjx" ] (
                crate:
                lib.nameValuePair "crate-${crate}-test-jj-nixpkgs" (
                  config.checks."crate-${crate}-test".overrideAttrs {
                    buildInputs = [
                      config.conventions.rust.toolchain
                      pkgs.direnv
                      pkgs.git
                      pkgs.jujutsu
                    ];
                  }
                )
              )
            );
            # Every rustc call prints an `@tb-rustc` line into the build log,
            # and `file!()` is relative to this repository's root, wherever
            # the flake is fetched from (skill `rust-build`, "One toolchain
            # for all crates").
            conventions.rust.workspace.timeRustc = true;
            conventions.rust.workspace.repository = {
              root = ../.;
              path = "";
              url = "https://github.com/twoblinks/conventions";
            };
            # cargo: jjx asks it for the build directories of a workspace.
            conventions.rust.workspace.testInputs = [
              config.conventions.rust.toolchain
              pkgs.direnv
              pkgs.git
              config.packages.jujutsu
            ];
            packages.default = config.packages.conventions;
            apps.conventions = {
              type = "app";
              program = "${config.packages.conventions}/bin/conventions";
              meta.description = "Link shared agent conventions into a project";
            };
          };
      }
    );
}
