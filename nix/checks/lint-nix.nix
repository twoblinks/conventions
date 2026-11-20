# nixfmt and deadnix on every *.nix file of `src`. Cargo.nix is generated.
{
  lib,
  runCommand,
  nixfmt,
  deadnix,
  src,
}:
let
  files = lib.cleanSourceWith {
    inherit src;
    name = "nix-files";
    filter =
      path: type: type == "directory" || lib.hasSuffix ".nix" path && baseNameOf path != "Cargo.nix";
  };
in
runCommand "lint-nix"
  {
    nativeBuildInputs = [
      nixfmt
      deadnix
    ];
  }
  ''
    cd ${files}
    find . -name '*.nix' -print0 | xargs -0 -r nixfmt --check
    find . -name '*.nix' -print0 | xargs -0 -r deadnix --fail
    touch $out
  ''
