---
name: git-tools
description: Write or change a tool, script or hook that runs git or looks for `.git`.
---

# Tools that use git

Everything that uses git (tools, scripts, hooks, checks, agent commands)
must also work in colocated jj repositories and workspaces. Supported:

| Kind | `.git` | `.jj` | Plain `git` |
|---|---|---|---|
| git checkout | directory | no | works |
| git worktree | file (`gitdir: ...`) | no | works |
| colocated jj repository | directory | yes | works, HEAD often detached |
| colocated jj workspace | file (`gitdir: ...`) | yes | works, HEAD detached |

`jj workspace add` in a colocated repository makes a colocated workspace (a
git worktree) since jj 0.46. jj without git colocation (`.jj` and no
`.git`) is not supported: refuse it with a clear error.

- Accept `.git` as a file or a directory.
- With `.jj` and a detached HEAD, make changes with jj (`jj commit`,
  `jj bookmark`, `jj git push`), so they stay in jj's history.
- Python tools: use `gitjj` from the conventions flake (`nix/gitjj`).
- Test a git checkout, a colocated repository and a colocated workspace.
