# `project-files` (just.nix; the standard recipes' file lists): the
# tracked and untracked files git does not ignore, under the working
# directory, matching the git pathspecs given (`*` also matches `/`),
# NUL-separated. Only files that exist: in a colocated jj workspace the
# index still lists a file deleted in the working copy.
git ls-files -z --cached --others --exclude-standard -- "$@" |
  while IFS= read -r -d "" file; do
    if [ -e "$file" ]; then
      printf '%s\0' "$file"
    fi
  done
