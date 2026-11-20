# The check `completions-hook` (modules/completions.nix): shell.zsh in a
# bare zsh. A completion function in a directory that joins XDG_DATA_DIRS
# after compinit is registered by the hook, and dropped when it leaves.
: "${SHELL_ZSH:?the hook, set by the check}"
mkdir -p xdg/zsh/site-functions other
printf '#compdef zzfoo zzbar\n_arguments "--flag"\n' >xdg/zsh/site-functions/_zzfoo
printf '#compdef zztaken\n' >xdg/zsh/site-functions/_zztaken
printf '#compdef zzgzip zzcat=zzgzip\n' >xdg/zsh/site-functions/_zzgzip
printf '#autoload\necho helper\n' >xdg/zsh/site-functions/_zzhelper
# No #compdef line: not a completion function.
printf 'echo no\n' >xdg/zsh/site-functions/_zznone
zsh -f -c '
  set -e
  autoload -Uz compinit
  compinit -D -u
  # A registration of the startup files, which the hook leaves alone.
  compdef _files zztaken
  . "$1"
  export XDG_DATA_DIRS="$2/xdg:$2/other"
  _conventions_completions_sync
  [[ ${_comps[zzfoo]} == _zzfoo && ${_comps[zzbar]} == _zzfoo ]]
  [[ ${_comps[zztaken]} == _files ]]
  # `cmd=service` keeps its service; a helper is autoloaded.
  [[ ${_comps[zzcat]} == _zzgzip && ${_services[zzcat]} == zzgzip ]]
  [[ ${+functions[_zzhelper]} == 1 ]]
  [[ -z ${_comps[zznone]-} ]]
  [[ ${fpath[1]} == $2/xdg/zsh/site-functions ]]
  # The function loads from the new fpath entry.
  autoload +X _zzfoo
  # Unchanged: nothing to do (the registrations stay).
  _conventions_completions_sync
  [[ ${_comps[zzfoo]} == _zzfoo ]]
  # The directory leaves: its registrations go, the others stay.
  export XDG_DATA_DIRS="$2/other"
  _conventions_completions_sync
  [[ -z ${_comps[zzfoo]-} && -z ${_comps[zzbar]-} && -z ${_comps[zzcat]-} ]]
  [[ ${_comps[zztaken]} == _files ]]
  [[ ${fpath[(I)$2/xdg/zsh/site-functions]} == 0 ]]
' zsh "$SHELL_ZSH" "$PWD"
