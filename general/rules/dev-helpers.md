# Dev helpers

Write helper scripts and tools in a real programming language once the logic
is more than a few lines of straight commands (limits: rule `shell-scripts`).
Reason: real languages are easier to test, review and change.

- Rust for anything that runs regularly (hooks, every session, every build)
  or where performance matters.
- Python for occasional helpers and one-off scripts.
- Shell only for thin wrappers and simple command sequences.

A helper a person runs is a command of the project's dev shell, listed by
`menu` (skill `nix-devshell`, "Commands"); docs and messages name the
command, not the file. Its subcommands, where it touches live state or
secrets: `status` reports and changes nothing, `check` fails on drift,
`setup` (the default) makes it so and asks only for what no one can
derive, `rotate <what>` replaces a credential on purpose.
