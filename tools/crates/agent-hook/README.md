# agent-hook

The [Claude Code sandbox](../../../docs/claude-sandbox.md) runs this
`PreToolUse` hook before shell commands, file edits and `EnterWorktree`.
It checks scratch paths and, with `--jj-workspaces`, how commands change
jj workspaces. With `--jj <path>` it can approve entering a workspace
that [`jjx wt`](../jjx/README.md) created on recent trunk.

The hook reads JSON on stdin. Exit status 2 blocks the call and explains
why on stderr. On success it either prints an `allow` decision as JSON or
leaves the usual permission checks in place.
