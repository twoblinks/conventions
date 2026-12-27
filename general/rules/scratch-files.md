# Scratch files

Write working files (pull request bodies, commit messages, generated
output, notes) to `.scratch/` at the root of your workspace, under a
distinctive name such as `pr-<topic>.md`. Not to `/tmp`, `$TMPDIR` or an
agent's own scratchpad directory: several sessions share those, so another
session can overwrite a file with a generic name there, and nothing deletes
the files when the workspace goes.

- `.scratch/` is ignored (rule `text-files`; `conventions sync` also adds
  it to the exclude file) and goes with the workspace: with `jjx wr`, or
  days after its last use where `jj tidy --auto` runs. Copy out what
  should stay.
- Pass the file on rather than quoting a long text in a command
  (`gh pr create --body-file .scratch/pr-<topic>.md`, `jj describe
  --stdin < .scratch/msg-<topic>.md`). Read a body file again right
  before passing it.
- An experiment that needs a repository of its own goes in
  `.scratch/<name>/`. Run `git init` (or `jj git init`) there first, so
  that git, jj and Nix do not use the workspace's repository. Only to test
  behaviour outside any repository: `mktemp -d`.
- On a Mac with `darwinModules.claude-sandbox`, a Claude Code hook blocks
  paths in temporary directories and names the workspace's `.scratch/`.
