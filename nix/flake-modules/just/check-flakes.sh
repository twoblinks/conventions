# `check-flakes` (just.nix; `just check`): the checks of the flakes of the
# project in the working directory, nix/ (the dev shell) and, where there
# is one, its own, built with nix-fast-build; checks whose outputs a cache
# has are neither built nor downloaded. As CI fetches them, with git:
# tracked files only (stage new ones). For this system: a flake's `checks`,
# or, where it has `ciChecks` (in a monorepo whose root flake collects
# them for CI), its `ciChecks` or else its `localChecks` (for
# systems CI does not build, so that CI does not evaluate them). A flake
# with neither for this system gets CI's, for x86_64-linux, built by remote
# builders. `--ci` first: what CI builds, for x86_64-linux. Other arguments
# go to nix-fast-build.
root=$(git rev-parse --show-toplevel)
prefix=$(git rev-parse --show-prefix)
system=$(nix config show system)
if [ "${1-}" = --ci ]; then
  system=x86_64-linux
  shift
fi
# At the start and, also after a failure, at the end.
if [ "$system" != x86_64-linux ]; then
  notice="check-flakes: only the checks for $system; CI builds those for x86_64-linux: check-flakes --ci"
  echo "$notice" >&2
  trap 'echo "$notice" >&2' EXIT
fi
flakes=(nix)
if [ -f flake.nix ]; then
  flakes=(. nix)
fi
for flake in "${flakes[@]}"; do
  dir=$prefix$flake
  dir=${dir%.}
  dir=${dir%/}
  url="git+file:$root${dir:+?dir=$dir}"
  # Empty: ciChecks, but none for this system.
  attr=$(nix eval --raw --impure --expr "
    let
      f = builtins.getFlake \"$url\";
      has = name: f ? \${name} && builtins.hasAttr \"$system\" f.\${name};
    in
    if !(f ? ciChecks) then \"checks\"
    else if has \"ciChecks\" then \"ciChecks\"
    else if has \"localChecks\" then \"localChecks\"
    else \"\"")
  systems=$system
  if [ -z "$attr" ]; then
    echo "check-flakes: $url has no checks for $system, CI's x86_64-linux instead" >&2
    attr=ciChecks
    systems=x86_64-linux
  fi
  echo "check-flakes: $url#$attr ($systems)" >&2
  nix-fast-build --no-nom --skip-cached --systems "$systems" --flake "$url#$attr" "$@"
done
