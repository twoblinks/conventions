# A command that runs a package of the conventions flake with `nix run`,
# built on first use rather than with the dev shell: a change to its
# source (tools/) does not rebuild the shell, and a broken build breaks
# only the command. It runs the conventions source the shell was
# evaluated from, with that source's own flake.lock (the same pins while
# the locks are kept in step): the fetched conventions repository, or in
# a monorepo a copy of its conventions directory alone. The shell keeps that source from
# garbage collection; the built package has no root of its own.
#
#   (import ./run-stub.nix conventions) { inherit pkgs system; attr = "devc"; }
#
# `null` when the flake lacks the package (fetched with `path:./nix`: those
# built from the Rust workspace).
conventions:
{
  pkgs,
  system,
  attr,
  name ? attr,
}:
let
  inherit (pkgs) lib;
  fetched = conventions.sourceInfo.outPath;
  # The flake's directory, `<repository>/nix`. Its outPath may hold `..`
  # (a relative input in a monorepo: `app/nix/../../conventions/nix`); a
  # path value is normalized.
  flakeDir = /. + builtins.unsafeDiscardStringContext (toString conventions.outPath);
  ref =
    # Fetched alone (`path:./nix`).
    if toString flakeDir == toString fetched then
      "path:${fetched}#${attr}"
    # The conventions repository (`?dir=nix`).
    else if toString (dirOf flakeDir) == toString fetched then
      "path:${fetched}?dir=nix#${attr}"
    # A directory of a larger repository: a copy of it alone.
    else
      "path:${
        builtins.path {
          path = dirOf flakeDir;
          name = "conventions-source";
        }
      }?dir=${baseNameOf flakeDir}#${attr}";
in
if conventions.packages.${system} ? ${attr} then
  pkgs.writeShellApplication {
    inherit name;
    text = builtins.replaceStrings [ "@ref@" ] [ (lib.escapeShellArg ref) ] (
      builtins.readFile ./run-stub.sh
    );
    meta.mainProgram = name;
  }
else
  null
