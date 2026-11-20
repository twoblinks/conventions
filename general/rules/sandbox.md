# Agent sandboxes

When a sandbox blocks routine work, identify the denied path, socket,
host or service and use the agent's supported permission mechanism.
Prefer a narrow, durable rule for recurring needs; follow the agent's
approval policy for a one-off exception. Do not evade a denial with a
scratch clone, redirected caches, another client or credential access.
Report the blocked action if approval is unavailable or rejected.

Use the settings and tools of the agent you are running. Claude Code's
settings, `excludedCommands` and `claude-ops` apply to Claude Code only
(skill `claude-sandbox`); they do not grant permissions to other agents.
