# jj from its release binaries (nix/jujutsu): packages.jujutsu, the jj of the
# dev shells (flakeModules.jj) and of the jj modules, and
# packages.jujutsu-update for the `Update jj` workflow.
#
# The tools of this repository run with that jj, and with nixpkgs' jj where
# a system installs that one: while their versions differ, gitjj's tests
# also run with nixpkgs' jj (and jjx's, flake.nix).
{ lib, ... }:
{
  perSystem =
    { config, pkgs, ... }:
    let
      gitjj =
        jujutsu:
        pkgs.python3.pkgs.callPackage ../gitjj/package.nix {
          inherit jujutsu;
          withTests = true;
        };
    in
    {
      packages.jujutsu = pkgs.callPackage ../jujutsu/package.nix { };
      packages.jujutsu-update = pkgs.callPackage ../jujutsu/update.nix { };
      checks = {
        jujutsu = config.packages.jujutsu;
        jujutsu-update = config.packages.jujutsu-update;
        gitjj = gitjj config.packages.jujutsu;
      }
      // lib.optionalAttrs (pkgs.jujutsu.version != config.packages.jujutsu.version) {
        gitjj-jj-nixpkgs = gitjj pkgs.jujutsu;
      };
    };
}
