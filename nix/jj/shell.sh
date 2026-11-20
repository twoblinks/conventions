# The jj shell function for bash and zsh, sourced by interactive shells.
# zsh also sources shell.zsh, for completion.
#
# `jj wt NAME`, `jj wr`: jjx makes, finds or removes the workspace and
# prints the directory to change to, the one that matches the current one;
# an alias runs in a child process, so only a function can change to it.
# `jt` is `jj wt`. With direnv, the function allows every `.envrc` that the
# workspace tracks, so that its subdirectories load theirs too.
#
# Completion in bash: jj's completion script, if it runs `jj` from PATH
# (`source <(COMPLETE=bash jj)`), calls this function with COMPLETE set.
# The name after `wt` and `wr` completes like `jj workspace forget`, that
# is with the workspace names.
jj() {
  if [ -n "${COMPLETE-}" ] && [ "${1-}" = -- ] &&
    { [ "${3-}" = wt ] || [ "${3-}" = wr ]; } &&
    [ "${_CLAP_COMPLETE_INDEX-}" = 2 ]; then
    shift 3
    _CLAP_COMPLETE_INDEX=3 command jj -- jj workspace forget "$@"
  elif [ "${1-}" = wt ] || [ "${1-}" = wr ]; then
    local dir
    dir=$(command jj "$@") || return
    # Help and the like: not a directory.
    if [ -d "$dir" ]; then
      cd -- "$dir" || return
      if command -v direnv >/dev/null; then
        local root envrc
        root=$(command jj --ignore-working-copy workspace root) || return
        command jj --ignore-working-copy file list -T 'path ++ "\n"' 'root-glob:"**/.envrc"' |
          while IFS= read -r envrc; do
            direnv allow "$root/$envrc"
          done
      fi
    else
      printf '%s\n' "$dir"
    fi
  else
    command jj "$@"
  fi
}

jt() {
  jj wt "$@"
}
