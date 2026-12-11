# The dev shell's `crate2nix`: nix-community/crate2nix at the revision of
# the flake's `crate2nix` input, so that the Cargo.nix it writes takes
# that input's config library (pkgs.crate2nixConfigLib). Built on first
# use.
exec nix --extra-experimental-features 'nix-command flakes' run @ref@ -- "$@"
