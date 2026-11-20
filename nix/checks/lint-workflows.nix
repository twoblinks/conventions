# zizmor on the workflows and actions in `.github/` of `src`, with the
# repository's `.github/zizmor.yml` or else ./zizmor.yml. Among others, it
# requires `persist-credentials: false` on checkouts and limited permissions
# for workflow and GitHub App tokens.
{
  lib,
  runCommand,
  zizmor,
  src,
}:
let
  files = lib.cleanSourceWith {
    inherit src;
    name = "workflow-files";
    filter =
      path: type:
      type == "directory"
      || lib.hasInfix "/.github/" path && (lib.hasSuffix ".yml" path || lib.hasSuffix ".yaml" path);
  };
in
runCommand "lint-workflows"
  {
    nativeBuildInputs = [ zizmor ];
  }
  ''
    cd ${files}
    if [ -d .github ]; then
      config=.github/zizmor.yml
      [ -e "$config" ] || config=${./zizmor.yml}
      zizmor --offline --no-progress --config "$config" .github
    fi
    touch $out
  ''
