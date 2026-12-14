# Text files

Checked-in text files use Unix line endings (LF) and end with a newline.
Repositories set `* text=auto eol=lf` in `.gitattributes`.

Repositories also list `.worktrees/`, `.claude/worktrees/` and `.scratch/`
in `.gitignore`: agents' workspaces and git worktrees go in
`.claude/worktrees/` (rule `jj-workspaces`; `.worktrees/` is where
`jjx wt` made them before), a workspace's working files in `.scratch/`
(rule `scratch-files`). Without the entries, `git add -A` stages workspaces as
embedded repositories and working files as changes.
