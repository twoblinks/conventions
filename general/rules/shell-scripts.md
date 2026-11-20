---
paths:
  - "**/*.sh"
  - "**/*.bash"
  - "**/.envrc"
---
# Shell scripts

Keep shell scripts trivial: a few commands, wrappers, `exec` into a real
program. Move logic to Python (or Rust) as soon as you need any of:

- loops or conditionals beyond a simple guard
- parsing text, JSON, YAML or command output
- functions, or more than ~20 lines
- error handling beyond `set -eu`

Scripts that stay are bash, start with `#!/usr/bin/env bash` and pass
`shellcheck` and `shfmt -d`.
