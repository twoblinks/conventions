---
name: claude-sandbox
description: In Claude Code, a command fails in the Bash sandbox ("Operation not permitted", a sandbox_violations block, a refused socket or host, headless Chromium or Playwright exiting at launch), or you consider dangerouslyDisableSandbox or a workaround such as a scratch clone, redirected caches or curl instead of a CLI. Fix the sandbox rules instead; claude-ops for remote hosts.
---

# Claude Code's sandbox

For all agents, follow the `sandbox` rule. The settings and commands below
are specific to Claude Code; other agents use their own permission tools.

The sandbox is meant to hold for everyday work. When it blocks something
the work routinely needs, make a narrow, sensible rule for it, rather than
running commands outside the sandbox or working around it. Workarounds
(clones in a scratch directory, caches redirected to `$TMPDIR`, `curl` with
a CLI's token, `GIT_DIR` tricks) cost every later session the same detour,
and running outside the sandbox by habit leaves it protecting nothing.

## When a command is denied

1. Find the cause in the error: a path (write or read), a Unix socket, a
   network host, a macOS service (keychain, trustd, Launch Services).
2. A one-off, such as a host for one download: `allowed_domains` for that
   command, or run that one command outside the sandbox. The permission
   prompt or auto mode's classifier still decides.
3. Something the work needs again and again: propose a rule (below) and
   tell the user. Until it is in place, run the command outside the
   sandbox, not a workaround.

## Where rules go

Lists (`allowWrite`, `allowedDomains`, `allowUnixSockets`,
`excludedCommands`, ...) merge across all settings files, so each place
only adds.

| Scope | Where |
|---|---|
| Every session on a Mac | `darwinModules.claude-sandbox` of the conventions flake (`docs/claude-sandbox.md` in the conventions): defaults for the conventions' tooling in the module, the machine's project directories and extra hosts in its nix-darwin configuration (`conventions.claudeSandbox`). It writes a managed-settings drop-in. |
| One project, for everyone | the project's `.claude/settings.json`, `sandbox` key: relative paths and hosts only, nothing about one machine |
| One checkout | `.claude/settings.local.json` (not committed). `conventions claude-sandbox` writes jj's paths there |

The tooling's defaults already allow the Nix daemon, all jj workspaces of
the project directories (git's `.git/worktrees/<name>` only after
`EnterWorktree`, below), the build caches, GitHub, crates.io, PyPI, npm's
registry, the NixOS cache and Actions logs and artifacts, and run git and
jj fetches and pushes, `jjx wt` and `jjx wr` outside the sandbox (git over
SSH fails inside it on macOS; a workspace holds protected files, which
making one checks out and removing one deletes). `gh` runs in the sandbox,
in any form: `SSL_CERT_FILE` makes Go verify TLS with nix-darwin's CA file
instead of trustd, which the sandbox blocks. Only `gh auth`, `gh pr
checkout` and `gh repo clone` run outside it, as bare calls: they write
gh's login, git config or `.git/config`. Make and remove jj
workspaces with `jjx wt <name> [-r <rev>]` and `jjx wr [<name>]`, not
`jj workspace add`. With the jj module, normal revision checkouts and
history rewrites (`jj new`, `jj edit`, `jj rebase`, `jj squash`, `jj abandon`,
`jj restore`, and recovery such as `jj workspace update-stale`) also run
outside: they may replace protected tracked files, including in checked-out
descendants. Use the canonical command name, one command per call; a hook
blocks common forms that would stay sandboxed, and paths in temporary
directories (rule `scratch-files`). Direct settings/config writes stay
protected; no blanket jj exemption is needed.

An `excludedCommands` entry matches a Bash call only when the call is that
one command and starts with the entry's words. Otherwise the command stays in the sandbox, and the
failure looks like another problem: a new workspace, for example, fails
with `Failed to stat .../.claude/settings.json`. So:

- One command per call: no `cd ... &&`, `;`, pipeline or `$(...)` argument.
- Options go after the excluded words: `jj git fetch -R <repo>`, not
  `jj -R <repo> git fetch` or `git -C <dir> push`.

On a Mac, enter a workspace that `jjx wt` made with the tool `EnterWorktree` (`path`:
the workspace's root, as `jjx wt`'s hint names it), not with `cd`. Claude Code
denies writes to every `.git/worktrees/<name>` except those of the
worktrees the session entered that way, and jj updates git's HEAD and
index there on every snapshot: without it, each jj command after a file
change fails with `Failed to reset Git HEAD state` or `Could not acquire
lock for index file`. Do not work around that with
`dangerouslyDisableSandbox`. The conventions' hook (`agent-hook`) allows
that call without asking for a workspace that `jjx wt` made in
`.worktrees/` before, when its working copy's parent is a trunk revision
at most 7 days old. Claude Code itself does not ask for one in
`.claude/worktrees/`, where `jjx wt` makes them now, on any revision:
entering it loads that revision's `.claude/settings.json` and hooks. Do
not start one there on a revision whose settings you do not trust
(`jjx wt -r`). Leave with `ExitWorktree` (action `keep`) before
`jjx wr`. Inside an entered worktree, Claude Code refuses compound
commands it cannot check stay inside it: run plain commands from its root
(a `cd` within it as a call of its own is fine), and use Edit and Write for
files.

Claude Code also asks the person, in every mode including auto, for a
compound command that changes directory and then writes, redirects output
or runs git (`cd <dir> && git ...`, `cd <dir> && cat > file`). Run `cd` as
a call of its own (the session keeps the directory), or use absolute paths,
`--manifest-path` and the file tools. `git -C` and `jj -R` also work, except
before the excluded commands' words (above).

`jjx wt` runs `direnv allow` on each `.envrc` of the workspace whose
content direnv already allows in the default workspace; it names the
others.
For those, `direnv allow` writes the protected allow list: use the
supported permission mechanism to run it outside the sandbox, after
reviewing the `.envrc`. Auto mode's classifier may refuse it; then ask the
person.
Allow each project's `.envrc` you use, including subprojects, separately;
allow it again after it changes (rule `dev-environment`).

A new default in the module applies once nix-darwin has written it: the
drop-in in `/Library/Application Support/ClaudeCode/managed-settings.d/`
shows what this machine has.

cargo deny's advisory database (`~/.cargo/advisory-dbs`) is a git
checkout whose config and hooks stay read-only, so its fetches work in the
sandbox but a clone (a new machine, other `db-urls`) fails there: run that
first `cargo deny fetch` outside it.

PostgreSQL (`initdb`, `pg_ctl`, tests with a database of their own) needs
System V shared memory, which no setting allows: run it outside the
sandbox. Each start in the sandbox leaves a segment of the 32 that macOS
has; when they run out, PostgreSQL fails everywhere with `could not create
shared memory segment: No space left on device`. A daemon removes them
every minute; `sysv-shm-gc` (outside the sandbox) does it at once.

A Go program that fails with `x509: OSStatus -26276` (`gh auth status`
then calls the keyring token invalid) runs without `SSL_CERT_FILE`: a
machine whose drop-in predates it, or an environment that unset it. Do not
allow trustd (`enableWeakerNetworkIsolation`): it fetches the URLs in a
certificate it is given, past the proxy.

## Headless Chromium

Chromium's processes meet at a Mach service that the browser registers,
and the sandbox refuses that (`bootstrap_check_in
org.chromium.Chromium.MachPortRendezvousServer.<pid>: Permission denied
(1100)`, then the browser exits). No setting allows it: `allowMachLookup`
only adds lookups. In one process it needs no service, so run it with
`--single-process` on a Mac when `SANDBOX_RUNTIME=1` (which the sandbox
sets), and stay in the sandbox:

```python
sandboxed = sys.platform == "darwin" and os.environ.get("SANDBOX_RUNTIME") == "1"
browser = playwright.chromium.launch(args=["--single-process"] if sandboxed else [])
```

That is enough for a project's browser test and for screenshots of a
change (`page.screenshot`, then read the PNG), with workers and
WebAssembly. Give it pages served from the checkout on 127.0.0.1, not
other sites: Playwright already turns off Chromium's own sandbox
(`--no-sandbox`), and in one process a page also runs in the browser's
process.

The browsers come from `playwright install chromium`, which writes outside
the sandbox and downloads from hosts not on the list: the user runs it once.

## Never open

- `~/.ssh`, the SSH agent socket, the keychain, credential files and
  tokens: they reach other machines and accounts.
- Sockets that control the machine (Docker's, launchd's).
- Write access to files that a program obeys later outside the sandbox:
  git config and hooks, jj's repository and workspace config, Claude Code
  settings and hooks, shell startup files, direnv's allow list. The
  module keeps these read-only below the project directories.
- Network access to everything (`*`): the allowlist is what stops a
  prompt injection from sending data out.

## Remote hosts: claude-ops

`ssh`, `scp`, `rsync` and `kubectl` stay outside normal sessions.
`claude-ops` starts a session in which they run outside the sandbox
(`--settings` with `excludedCommands`), so access to remote hosts is a
choice made when the session starts. A `claude-ops` session says so in
its context from the start, and sets `CONVENTIONS_CLAUDE_OPS=1` for Bash:
there, run these commands directly. When unsure, such as in a subagent,
which does not get that note, check `echo $CONVENTIONS_CLAUDE_OPS`
(`1` in a `claude-ops` session). In a normal session that needs a
remote host, ask the user to continue in a `claude-ops` session instead of
running ssh outside the sandbox.
