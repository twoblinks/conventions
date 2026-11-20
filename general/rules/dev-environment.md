# Dev environment

If a project has a Nix dev shell (`nix/flake.nix`, or `flake.nix` with a
`devShells` output), run builds, tests, linters and helper tools inside it:
through direnv, or `direnv exec <project dir> <command>` where its hook
does not reach. Do not bypass the `.envrc` with your own `nix develop`
(in a monorepo it knows how to reach the other directories), nor fall
back to tools on the host. Reason: same versions everywhere.

In Claude Code, the conventions session start hook loads the direnv
environment when the `.envrc` is allowed; it never allows one itself.
In Codex and other agents without that hook, use `direnv exec <project
dir> <command>` unless the tool's shell already loads direnv. If direnv
reports that the `.envrc` is blocked, review it before `direnv allow`.
