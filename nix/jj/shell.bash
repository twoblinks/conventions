# bash completion for `jj`, `jj wt`, `jj wr` and `jt`, sourced after
# shell.sh. The counterpart of shell.zsh.
#
# jj completes itself: `COMPLETE=bash jj -- WORDS...` prints the candidates
# (clap's protocol, as in the jj package's jj.bash). This function rewrites
# the words and runs `jj` from PATH: a workspace name after `wt` and `wr`
# completes like `jj workspace forget NAME`, the revision after `-r` like
# `jj new REV`. Everything else goes to jj unchanged. Registered here, at
# startup, so bash-completion does not load the jj package's own script,
# which completes neither `jt` nor the names.
_jj_conventions_bash() {
  local IFS=$'\013'
  local words=("${COMP_WORDS[@]}") cword=$COMP_CWORD
  if [[ ${BASH_VERSINFO[0]} -ge 4 ]]; then
    words[cword]=$2
  fi
  if [[ ${words[0]} == jt ]]; then
    words=(jj wt "${words[@]:1}")
    ((cword++))
  fi
  if [[ ${words[1]-} == wt || ${words[1]-} == wr ]]; then
    if [[ ${words[1]} == wt && (${words[cword - 1]} == -r || ${words[cword - 1]} == --revision) ]]; then
      words=(jj new "${words[cword]}")
      cword=2
    elif ((cword == 2)); then
      words=(jj workspace forget "${words[2]}")
      cword=3
    else
      return 1
    fi
  fi
  local space=true
  if compopt +o nospace 2>/dev/null; then
    space=false
  fi
  # shellcheck disable=SC2207 # split on IFS, the protocol's separator
  COMPREPLY=($(
    _CLAP_IFS="$IFS" \
      _CLAP_COMPLETE_INDEX="$cword" \
      _CLAP_COMPLETE_COMP_TYPE="$COMP_TYPE" \
      _CLAP_COMPLETE_SPACE="$space" \
      COMPLETE=bash \
      command jj -- "${words[@]}"
  ))
  # shellcheck disable=SC2181 # the status of the substitution
  if [[ $? != 0 ]]; then
    unset COMPREPLY
  elif [[ $space == false && ${COMPREPLY-} =~ [=/:]$ ]]; then
    compopt -o nospace
  fi
}
if [[ ${BASH_VERSINFO[0]} -eq 4 && ${BASH_VERSINFO[1]} -ge 4 || ${BASH_VERSINFO[0]} -gt 4 ]]; then
  complete -o nospace -o bashdefault -o nosort -F _jj_conventions_bash jj jt
else
  complete -o nospace -o bashdefault -F _jj_conventions_bash jj jt
fi
