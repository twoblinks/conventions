# bash completion for asession NAME [AGENT] (asession.py), like _asession:
# NAME is a jj workspace or a named window of this tmux session (not one
# that automatic-rename names), AGENT a command such as claude,
# claude-<account> or codex. bash-completion loads it from
# share/bash-completion/completions.
#
# Names are matched by prefix here, not with `compgen -W`, which would
# expand `$(...)` in a window name that a program in the window chose.
_asession() {
  local cur=${COMP_WORDS[COMP_CWORD]} line
  COMPREPLY=()
  if ((COMP_CWORD == 1)); then
    while IFS= read -r line; do
      [[ -n $line && $line == "$cur"* ]] && COMPREPLY+=("$line")
    done < <(
      {
        command jj workspace list -T 'name ++ "\n"' 2>/dev/null
        if [[ -n ${TMUX-} ]]; then
          tmux list-windows -F '#{automatic-rename} #{window_name}' 2>/dev/null | sed -n 's/^0 //p'
        fi
      } | sort -u
    )
  elif ((COMP_CWORD == 2)); then
    while IFS= read -r line; do
      [[ $line == claude-account || $line == claude-default ]] || COMPREPLY+=("$line")
    done < <(compgen -c -- "$cur" | grep -E '^(claude|codex)(-.*)?$' | sort -u)
  fi
}
complete -F _asession asession
