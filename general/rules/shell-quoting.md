# Shell quoting

Quote every non-fixed argument when building a shell command string (hooks,
generated scripts, `sh -c`, printed instructions), even when the value
looks safe today. Use the language's quoting function (Rust `shlex`,
Python `shlex.quote`, Nix `lib.escapeShellArg`) instead of hand-written
quotes. Prefer passing an argument vector (no shell) where possible.
