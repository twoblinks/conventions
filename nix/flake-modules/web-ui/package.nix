# pkgs.buildWebUi (overlays.web-ui): a web UI built with npm, such as
# Svelte or TypeScript with Vite, from its package.json and
# package-lock.json. flakeModules.web-ui uses it for the UIs of a
# repository; a project flake with sources of its own calls it directly.
#
# The UI's package.json has the scripts `build` (writes `dist/`), `check`
# (type checks), `test` and `lint`. The package is `dist/`; its build runs
# `npm run check` and `npm test` after `npm run build`. `passthru`:
#
# - `lint`: `npm run lint` (e.g. ESLint and `prettier --check`).
# - `licenses`: every package in package-lock.json, dev dependencies too,
#   has an allowed license (./licenses.py: permissive and weak copyleft).
#   Not local directory packages (`file:`), taken as the repository's own
#   code.
#
# The npm packages come from package-lock.json (importNpmLock: no hash). A
# `file:` dependency on a directory of the repository is copied into the
# store as a whole: an evaluation that may only read some of the
# repository must be allowed to read that directory.
{
  lib,
  buildNpmPackage,
  importNpmLock,
  nodejs_24,
  python3,
  runCommand,
  writeText,
  brotli,
}:
{
  pname,
  # The UI's directory, with package.json and package-lock.json: a path,
  # or the string of one in the store (`"${self}/ui"` in a flake).
  src,
  # The files and directories of `src` that the build reads, relative to it.
  # null: all of `src` but node_modules/, dist/, Markdown and Nix files.
  files ? null,
  # Packages whose package.json names no license, by `<name>@<version>`
  # (so that an update is looked at again): the license their LICENSE files
  # give, as an SPDX expression.
  licenseExceptions ? { },
  # Whether the package's text files and WebAssembly modules over 1 KiB
  # also have their Brotli form, `<file>.br` next to them, for a server that
  # sends it to browsers that take it (`Content-Encoding: br`). Only where
  # it is smaller.
  precompress ? false,
  nodejs ? nodejs_24,
}:
let
  # lib.fileset takes paths only (as run-stub.nix).
  root = if builtins.isPath src then src else /. + builtins.unsafeDiscardStringContext (toString src);
  fileset =
    if files == null then
      lib.fileset.difference root (
        lib.fileset.unions [
          (lib.fileset.maybeMissing (root + "/node_modules"))
          (lib.fileset.maybeMissing (root + "/dist"))
          (lib.fileset.fileFilter (file: file.hasExt "md" || file.hasExt "nix") root)
        ]
      )
    else
      lib.fileset.unions (map (file: root + "/${file}") files);
  common = {
    version = "0";
    inherit nodejs;
    src = lib.fileset.toSource { inherit root fileset; };
    npmDeps = importNpmLock { npmRoot = root; };
    inherit (importNpmLock) npmConfigHook;
  };
  # The lock file alone, not all of `src`.
  lock = builtins.path {
    path = root + "/package-lock.json";
    name = "package-lock.json";
  };
  exceptions = writeText "${pname}-license-exceptions.json" (builtins.toJSON licenseExceptions);
in
buildNpmPackage (
  common
  // {
    inherit pname;
    nativeBuildInputs = lib.optional precompress brotli;
    postBuild = ''
      npm run check
      npm test
    '';
    installPhase = ''
      runHook preInstall
      cp -r dist "$out"
    ''
    + lib.optionalString precompress ''
      find "$out" -type f -size +1k \( -name '*.html' -o -name '*.js' -o -name '*.css' \
        -o -name '*.json' -o -name '*.svg' -o -name '*.txt' -o -name '*.wasm' \) \
        -print0 | while IFS= read -r -d "" file; do
          brotli --best --keep "$file"
          [ "$(stat -c %s "$file.br")" -lt "$(stat -c %s "$file")" ] || rm "$file.br"
        done
    ''
    + ''
      runHook postInstall
    '';
    passthru = {
      lint = buildNpmPackage (
        common
        // {
          pname = "${pname}-lint";
          npmBuildScript = "lint";
          installPhase = "touch $out";
        }
      );
      licenses = runCommand "${pname}-licenses" { nativeBuildInputs = [ python3 ]; } ''
        python3 ${./licenses.py} --exceptions ${exceptions} ${lock}
        touch $out
      '';
    };
  }
)
