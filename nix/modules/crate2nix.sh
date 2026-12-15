# The dev shell's `crate2nix`: packages.crate2nix of the checkout's nix/
# flake, crate2nix at the `crate2nix` input, so that the Cargo.nix it writes
# takes that input's Nix library (pkgs.cargoNixLib, pkgs.crate2nixConfigLib).
# Built on first use, not part of the shell.
root=${CONVENTIONS_PROJECT_ROOT:-$(conventions-project-root)}
exec nix --extra-experimental-features 'nix-command flakes' run --option warn-dirty false "$root/nix#crate2nix" -- "$@"
