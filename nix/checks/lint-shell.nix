# shellcheck on every *.sh and .envrc of `src`; shfmt on *.sh.
{
  lib,
  runCommand,
  shellcheck,
  shfmt,
  src,
}:
let
  files = lib.cleanSourceWith {
    inherit src;
    name = "shell-files";
    # .editorconfig: shfmt takes the repository's formatting options from it.
    filter =
      path: type:
      type == "directory"
      || lib.hasSuffix ".sh" path
      || lib.elem (baseNameOf path) [
        ".envrc"
        ".editorconfig"
      ];
  };
in
runCommand "lint-shell"
  {
    nativeBuildInputs = [
      shellcheck
      shfmt
    ];
  }
  ''
    cd ${files}
    find . \( -name '*.sh' -o -name .envrc \) -print0 | xargs -0 -r shellcheck -s bash
    find . -name '*.sh' -print0 | xargs -0 -r shfmt -d
    touch $out
  ''
