# Pure helpers, exported as `lib` of this flake.
{ lib }:
{
  # The general CLIs (../general-clis.nix): `generalClis { inherit pkgs; }`.
  generalClis = import ../general-clis.nix;

  # The standard `[profile.release]` of a Cargo workspace
  # (./cargo-release-profile.nix), as `lib.importTOML` reads it.
  cargoReleaseProfile = import ./cargo-release-profile.nix;

  # A source without its Markdown, which no check or build reads (rule
  # `nix`), so that a README edit rebuilds nothing, and copies that leave
  # out the Markdown give the same derivations as the checkout:
  # `withoutDocs ./.`.
  withoutDocs =
    src:
    lib.cleanSourceWith {
      inherit src;
      filter = path: type: type != "regular" || !lib.hasSuffix ".md" (baseNameOf path);
    };

  # All `*.nix` files directly in `dir`, sorted, for `imports`.
  # Includes gitignored `*-local.nix` files unless `local = false`.
  # Local files only exist when the flake is evaluated from a `path:` URL
  # (as `.envrc` does); git-based evaluation (CI, consumers) never sees them.
  importModules =
    dir:
    {
      local ? true,
    }:
    let
      isModule =
        name: type:
        type == "regular" && lib.hasSuffix ".nix" name && (local || !lib.hasSuffix "-local.nix" name);
      names = lib.attrNames (lib.filterAttrs isModule (builtins.readDir dir));
    in
    map (name: dir + "/${name}") (lib.sort lib.lessThan names);
}
