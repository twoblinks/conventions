# jj workspaces

Make changes in a jj workspace of your own, not in the repository's default
working copy or a git worktree: the user and other agents work there, and
jj keeps concurrent workspaces apart.

In a colocated jj workspace, commit, rebase and push with jj; git is fine
for inspection. For pushes and bookmark deletion in a shared repository,
read [the workflow](../../docs/jj.md#workflow).

- Create it under `.claude/worktrees/` (ignored, rule `text-files`):
  `jjx wt <topic> -r <base>`, as a Bash call of its own (Claude Code's
  sandbox runs only that form outside it, skill `claude-sandbox`). It
  prints the directory and runs `direnv allow` on each `.envrc` whose
  content direnv already allows in the default workspace. Without jjx:
  `jj workspace add --name <topic> -r <base> .claude/worktrees/<topic>`. jj
  0.46 or later (the dev shell's) makes it colocated, with a `.git` file;
  tools need that. Then run every command there, including `direnv allow`
  for the other `.envrc` files. Claude Code on a Mac enters it with
  the tool `EnterWorktree` (`path`: the workspace's root, as `jjx wt`'s
  hint names it), not `cd`, and leaves it with `ExitWorktree` (`keep`)
  before `jjx wr`: otherwise jj fails in its sandbox (skill
  `claude-sandbox`). Workspaces in `.worktrees/`, where `jjx wt` made
  them before, keep working.
- A git repository without `.jj`, or a jj workspace without `.git`: enter
  its dev shell once (it colocates, see the `jj` flake module) or run
  `jj git init --colocate` / `jj git colocation enable`.
- When the work is merged: `jjx wr <topic>` (forgets it and deletes the
  directory; without jjx, `jj workspace forget <topic>` and delete it).
  Where `jj tidy --auto` runs, it removes merged ones unused for days;
  enter an old one with `jjx wt <topic>`, which counts as use.
- Cleaning up the repository (merged changes, conflicted bookmarks, other
  workspaces): skill `jj-cleanup`.
