---
name: rust-workspace
description: Set up a Cargo workspace with the standard lint policy, toolchain pin, cargo-deny and Nix checks, or bring an existing one in line.
---

# Rust workspace

Policies are in the rule `rust`. `template/` next to this file is a complete
minimal workspace (lint policy in `Cargo.toml`, `deny.toml`,
`rust-toolchain.toml`, one crate); the conventions repo checks it with the
Nix checks below.

1. Nix dev shell with the `rust` feature (skill `nix-devshell`).
2. Copy `template/` into the repo root (`cp -rL`; merge `.gitignore`), or
   for an existing workspace, copy the `[workspace.lints]` and `[profile]`
   blocks and the other files.
3. Customize:
   - `crates/example`: rename the directory and `name`, replace the code.
     Further crates go next to it, each with `[lints] workspace = true`.
   - `rust-toolchain.toml`: `channel` is the dev shell's `rustc --version`.
4. `cargo generate-lockfile`, then the checks of the rule `rust`.

Cargo cannot combine `[lints] workspace = true` with per-crate overrides;
crate-specific exceptions are `#![expect(...)]` at the crate root.

## Nix checks

The `rust` flake module checks the workspace when the flake is evaluated
with the whole repo (`nix flake check "git+file:$PWD?dir=nix"`):
`rust-lint` (fmt, `cargo deny` without advisories, and clippy when no
crate2nix clippy checks exist), `rust-test` (`cargo test`, without a
`Cargo.nix`; programs for tests via `conventions.rust.workspace.testInputs`)
and `rust-toolchain`. With a committed `Cargo.nix` (crate2nix), each member
is a package and gets the checks `crate-<name>` (its build),
`crate-<name>-test` (its tests; programs via `testInputs` and
`crateTestInputs.<name>`) and `crate-<name>-clippy`, and `cargo-nix` fails
when `Cargo.nix` lags behind `Cargo.lock`. The members' builds share their
dependencies, whose features are resolved for all members together, as
`cargo build` at the workspace root does (skill `rust-build`, "Features"). Advisories
need the network; CI checks them separately.
