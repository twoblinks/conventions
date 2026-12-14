# bash completion for asession NAME [AGENT] (asession.py), like _asession:
# NAME is a jj workspace or a named window of this tmux session (not one
# that automatic-rename names), AGENT a command such as claude,
# claude-<account> or codex. bash-completion loads it from
# share/bash-completion/completions.
#
# Only names that asession takes (NAME in asession.py): a program in a
# window chooses its name, and readline puts a match on the line unquoted.
# Matched by prefix, not with `compgen -W`, which expands `$(...)`.
_asession() {
  local cur=${COMP_WORDS[COMP_CWORD]} line
  local name='^[A-Za-z0-9_][A-Za-z0-9_.+@/:-]*$'
  COMPREPLY=()
  if ((COMP_CWORD == 1)); then
    while IFS= read -r line; do
      if [[ $line =~ $name && $line == "$cur"* ]]; then
        COMPREPLY+=("$line")
      fi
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
