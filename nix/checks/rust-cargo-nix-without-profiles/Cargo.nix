# Fixture of the check `rust-crate2nix-profiles` (modules/rust-overlay.nix):
# the arguments of a Cargo.nix written by a crate2nix without Cargo
# profiles, which crate2nixWorkspace must refuse with `applyCargoProfiles`.
{
  pkgs,
  defaultCrateOverrides ? pkgs.defaultCrateOverrides,
}:
{
  workspaceMembers = { };
  internal.crates = { };
}
