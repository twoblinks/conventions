# Fixture of the check `rust-crate2nix` (modules/rust-overlay.nix):
# ../Cargo.nix with the feature `probe` added to `r` in crate2nix's shared
# feature sets, for packages and tests, target and host (where no `r` is),
# which crate2nixWorkspace's `feature-unification` must report.
{
  featureUnification ? "package",
  ...
}@args:
let
  cargoNix = import ../Cargo.nix (args // { inherit featureUnification; });
  withProbe = sets: sets // { r = (sets.r or [ ]) ++ [ "probe" ]; };
in
cargoNix
// {
  internal = cargoNix.internal // {
    workspaceMergedFeatures = builtins.mapAttrs (
      _: kinds: builtins.mapAttrs (_: withProbe) kinds
    ) cargoNix.internal.workspaceMergedFeatures;
  };
}
