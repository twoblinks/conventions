# jjx

Implements the [jj aliases](../../../docs/jj.md) that work with
`origin`. `jjx on` starts a change, `jjx sync` rebases a stack and
`jjx pr` pushes a bookmark and opens or finds its pull request.

`jjx wt <name>` finds or creates a workspace and prints its root for
the shell to enter. [`agent-hook`](../agent-hook/README.md) checks
workspace changes in Claude Code. Use `jjx tidy --dry-run` to see which
changes and workspaces are candidates for cleanup.
