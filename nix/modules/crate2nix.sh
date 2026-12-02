# The dev shell's `crate2nix`: nix-community/crate2nix at a commit of its
# default branch whose Cargo.nix takes `featureUnification`, which this
# workspace passes (nixpkgs' crate2nix, the released 0.15.0, writes
# Cargo.nix without it). Built on first use.
exec nix --extra-experimental-features 'nix-command flakes' run @ref@ -- "$@"
