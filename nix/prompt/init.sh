# shellcheck shell=bash
# The prompt (nix/prompt): starship with the config for this kind of machine.
# Sourced by interactive bash and zsh. package.nix fills in the values
# between @ signs.
#
# MACHINE_LOCATION overrides the location (local, dedicated, cloud). In a
# Kubernetes pod (KUBERNETES_SERVICE_HOST is set) the platform is pod, and
# K8S_CLUSTER_NAME, K8S_NAMESPACE_NAME and K8S_POD_NAME are shown.

__prompt_location=${MACHINE_LOCATION:-@location@}
__prompt_platform=@platform@
if [ -n "${KUBERNETES_SERVICE_HOST-}" ]; then
  __prompt_platform=pod
  if [ -z "${K8S_NAMESPACE_NAME-}" ] && [ -r /var/run/secrets/kubernetes.io/serviceaccount/namespace ]; then
    read -r K8S_NAMESPACE_NAME </var/run/secrets/kubernetes.io/serviceaccount/namespace
    export K8S_NAMESPACE_NAME
  fi
  # The pod's host name is its name unless the spec sets one.
  export K8S_POD_NAME="${K8S_POD_NAME:-${HOSTNAME:-${HOST-}}}"
fi
# The config without .toml; __prompt_repo adds -jj in a jj workspace.
__prompt_config=@configs@/$__prompt_location-$__prompt_platform
if [ "${EUID-}" = 0 ]; then
  __prompt_config=$__prompt_config-root
fi
if [ ! -r "$__prompt_config.toml" ]; then
  __prompt_config=@configs@/@location@-@platform@
fi
export STARSHIP_CONFIG="$__prompt_config.toml"
unset __prompt_location __prompt_platform

# Before each prompt, from the directory up to the repository root:
#
# - Is a dev shell available but not loaded? A .envrc, flake.nix or
#   shell.nix.
# - In a jj workspace (.jj, also colocated with .git): the jj config, and
#   the change in CONVENTIONS_JJ. That is the working copy, or its nearest
#   ancestor with changes if it is empty, as change ID prefix and the start
#   of its description. In CONVENTIONS_JJ_BOOKMARK the bookmarks jj push
#   picks from (push in tools/crates/jjx/src/flow.rs), with * when they
#   differ from the remote: the closest ones at or below @ that are not on
#   trunk, else those on trunk's commit. With several, jj push asks which.
#   Without snapshotting the working copy, as jj advises for prompts: until
#   the next jj command, new edits do not count.
#
# A shell function rather than a program, because it runs on every prompt
# and starting a process each time is what the prompt avoids. Only jj
# repositories cost one jj process.
__prompt_repo() {
  unset CONVENTIONS_DEV_SHELL_OFF CONVENTIONS_JJ CONVENTIONS_JJ_BOOKMARK
  STARSHIP_CONFIG=$__prompt_config.toml
  local dir=$PWD
  while :; do
    if [ -z "${IN_NIX_SHELL-}" ] && [ -z "${CONVENTIONS_DEV_SHELL_OFF-}" ] &&
      { [ -e "$dir/.envrc" ] || [ -e "$dir/flake.nix" ] || [ -e "$dir/shell.nix" ]; }; then
      export CONVENTIONS_DEV_SHELL_OFF=1
    fi
    if [ -d "$dir/.jj" ]; then
      command -v jj >/dev/null || return 0
      STARSHIP_CONFIG=$__prompt_config-jj.toml
      # One jj process for both: the change and the bookmarked commit, each
      # line tagged.
      local change='heads(::@ ~ empty())' out line
      local bookmarked='coalesce(heads(::@ & bookmarks() ~ ::trunk()), heads(::@ & bookmarks() ~ ::trunk()-))'
      out=$(jj log -R "${dir:-/}" --ignore-working-copy --no-pager \
        --color never --no-graph \
        -r "$change | $bookmarked" -T '
					if(self.contained_in("'"$change"'"), "c " ++
						change_id.shortest(4) ++ " " ++ if(description,
							truncate_end(30, description.first_line(), "…"),
							"(no description)") ++ "\n") ++
					if(self.contained_in("'"$bookmarked"'"), "b " ++ local_bookmarks.map(|b|
						b.name() ++ if(!b.synced(), "*")).join(",") ++ "\n")' \
        2>/dev/null) || return 0
      while IFS= read -r line; do
        case $line in
        "c "*) [ -n "${CONVENTIONS_JJ-}" ] || export CONVENTIONS_JJ="${line#c }" ;;
        "b "*) export CONVENTIONS_JJ_BOOKMARK="${CONVENTIONS_JJ_BOOKMARK:+$CONVENTIONS_JJ_BOOKMARK,}${line#b }" ;;
        esac
      done <<EOF
$out
EOF
      return 0
    fi
    if [ -e "$dir/.git" ] || [ -z "$dir" ]; then
      return 0
    fi
    dir=${dir%/*}
  done
}

if [ -n "${ZSH_VERSION-}" ]; then
  # shellcheck disable=SC2034 # zsh's hook array
  precmd_functions+=(__prompt_repo)
  eval "$(@starship@ init zsh)"
else
  # shellcheck disable=SC2034 # read by starship's bash hook
  starship_precmd_user_func=__prompt_repo
  eval "$(@starship@ init bash)"
fi
