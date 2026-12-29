# conventions

Links shared rules and skills into a Git checkout or jj workspace.
[`conventions init`](../../../docs/including.md) adds instructions to
`AGENTS.md`, installs a Claude Code session hook and runs `sync`.

Run `conventions sync` to refresh the links and print what to read.
Use `--url` for a repository or `--source` for a directory in the checkout.
`conventions claude-sandbox` adds jj repository paths to local settings.
The separate [`agent-hook`](../agent-hook/README.md) checks tool calls.
