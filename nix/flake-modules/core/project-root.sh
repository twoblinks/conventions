# `conventions-project-root` (core.nix): the project's directory in the
# checkout. With a project path (the flake fetched with
# `?dir=<project>/nix`), the repository's root plus it; else the nearest
# directory, from the working directory up, with a `nix/flake.nix` or an
# `.envrc` (under direnv the `.envrc`'s own); else the working directory.
#
# `conventions-project-root --name`: the project's name for the greeting,
# its path in the repository ("app"); "<repository>-root" for the root
# ("myrepo-root", also in a worktree); its directory's name outside git.
project_root() {
  local project_path='@projectPath@' top dir
  if [ -n "$project_path" ] && top=$(@git@ rev-parse --show-toplevel 2>/dev/null); then
    echo "$top/$project_path"
    return
  fi
  dir=$PWD
  while [ "$dir" != / ] && [ ! -e "$dir/nix/flake.nix" ] && [ ! -e "$dir/.envrc" ]; do
    dir=${dir%/*}
    [ -n "$dir" ] || dir=/
  done
  if [ "$dir" = / ]; then
    dir=$PWD
  fi
  echo "$dir"
}

# The project's directory is CONVENTIONS_PROJECT_ROOT when set (the dev
# shell has it already). A directory that is missing, or git failing, gives
# its directory's name.
project_name() {
  local root dir top common
  root=${CONVENTIONS_PROJECT_ROOT:-$(project_root)}
  dir=$(cd "$root" 2>/dev/null && pwd -P) || dir=${root%/}
  if ! {
    {
      read -r top
      read -r common
    } < <(@git@ -C "$dir" rev-parse --show-toplevel --path-format=absolute --git-common-dir 2>/dev/null)
  }; then
    echo "${dir##*/}"
  elif [ "$dir" = "$top" ]; then
    # The main checkout's name: a worktree's own directory names the
    # branch, not the repository.
    common=${common%/.git}
    echo "${common##*/}-root"
  else
    echo "${dir#"$top"/}"
  fi
}

case ${1-} in
--name) project_name ;;
"") project_root ;;
*)
  echo "usage: conventions-project-root [--name]" >&2
  exit 2
  ;;
esac
