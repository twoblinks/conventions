# The standard `[profile.release]` of a Cargo workspace's root Cargo.toml,
# as `lib.importTOML` reads it. pkgs.crate2nixWorkspace builds with a
# workspace's `[profile.release]` (`applyCargoProfiles`), so that `cargo
# build --release` and the Nix build compile nearly the same way (build
# scripts and proc macros at opt-level 3), and its check `cargo-profile`
# compares the workspace's table with this one. See the skill
# `rust-workspace`.
{
  opt-level = 3;
  debug = false;
  debug-assertions = false;
  # Not cargo's default: arithmetic overflow panics in release builds too.
  overflow-checks = true;
  # Cargo's default: ThinLTO within each crate, none across crates.
  lto = false;
  # Cargo's default, for dependencies too.
  codegen-units = 16;
  # Nix's stdenv strips the binaries.
  strip = "none";
}
