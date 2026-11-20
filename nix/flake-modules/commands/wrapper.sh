# A command of the dev shell (commands.nix): runs the project's script, or
# `nix run` of its flake output, from the project's directory in the
# checkout: CONVENTIONS_PROJECT_ROOT (set on entering the shell), else the
# repository's root plus the project's path.
# shellcheck disable=SC2034 # used by @command@
root=${CONVENTIONS_PROJECT_ROOT:-$(@git@ rev-parse --show-toplevel)@projectSuffix@}
exec @command@ @args@ "$@"
