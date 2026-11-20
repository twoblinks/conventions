---
name: multi-pr-work
description: Carry out an agreed plan spanning several pull requests, using implementer and reviewer sub-agents where available and permitted by the active instructions.
---

# Work across several pull requests

Delegate independent pull requests to implementer sub-agents where the
active instructions permit it and agents are available. Give each a
written brief with the agreed design, scope and verification steps
(rule [scratch-files](../../rules/scratch-files.md)). Concurrent
implementers use separate jj workspaces.

A different agent reviews each whole diff and reports findings instead of
editing. Send fixes back to the implementer and repeat review after
substantial fixes. Follow the rule
[pull-requests](../../rules/pull-requests.md) for readiness, authorization to
merge, watching CI and following the result through on the base branch.
