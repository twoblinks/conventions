# A package of the conventions flake, built on first use (run-stub.nix).
exec nix --extra-experimental-features 'nix-command flakes' run @ref@ -- "$@"
