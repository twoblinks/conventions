# bash completion for asession NAME [AGENT] (asession.py), like _asession:
# NAME is a jj workspace or a named window of this tmux session (not one
# that automatic-rename names), AGENT a command such as claude,
# claude-<account> or codex. bash-completion loads it from
# share/bash-completion/completions.
_asession() {
  local cur=${COMP_WORDS[COMP_CWORD]} line names=() agents=()
  if ((COMP_CWORD == 1)); then
    while IFS= read -r line; do
      names+=("$line")
    done < <(
      command jj workspace list -T 'name ++ "\n"' 2>/dev/null
      if [[ -n ${TMUX-} ]]; then
        tmux list-windows -F '#{automatic-rename} #{window_name}' 2>/dev/null | sed -n 's/^0 //p'
      fi
    )
    mapfile -t COMPREPLY < <(compgen -W "${names[*]}" -- "$cur" | sort -u)
  elif ((COMP_CWORD == 2)); then
    while IFS= read -r line; do
      [[ $line == claude-account || $line == claude-default ]] || agents+=("$line")
    done < <(compgen -c -- "$cur" | grep -E '^(claude|codex)(-.*)?$' | sort -u)
    COMPREPLY=("${agents[@]}")
  fi
}
complete -F _asession asession
