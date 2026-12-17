# Claude Code sandbox on a Mac

`darwinModules.claude-sandbox` (`nix/claude-sandbox/darwin.nix`, options
`conventions.claudeSandbox`) shapes Claude Code's Bash sandbox for the
conventions' tooling, so that agents need not turn it off for nix, jj, git
or gh. It writes a managed-settings drop-in,
`/Library/Application Support/ClaudeCode/managed-settings.d/50-conventions-sandbox.json`:
it applies to every user and every Claude Code config directory
(`CLAUDE_CONFIG_DIR`), and nothing rewrites it. The sandbox itself stays
switched on or off in the user's settings (`sandbox.enabled`): a managed
Boolean would win over every session's.

| Setting | What it allows |
|---|---|
| `filesystem.allowWrite` | `projectDirs` (all jj workspaces and their `.git` and `.jj`, so agents can make workspaces and commit from any of them) and the build tools' caches (`cacheDirs`) |
| `filesystem.denyWrite` | below `projectDirs` and in cargo deny's advisory database (a git checkout): git and jj config, git hooks, Claude Code settings and hooks. Programs that run later outside the sandbox obey them; Claude Code protects the same files in the session's own project |
| `network.allowUnixSockets` | the Nix daemon. Only safe for users who are not in `nix.settings.trusted-users`: a trusted client may set daemon options that run as root (`post-build-hook`) |
| `network.allowLocalBinding` | tests that listen on a port |
| `network.allowedDomains` | GitHub (with release assets and uploads, and the hosts that send Actions logs and artifacts: `results-receiver.actions.githubusercontent.com` and its storage accounts `productionresultssa<0–19>.blob.core.windows.net`, not all of `*.blob.core.windows.net`), crates.io, PyPI, npm's registry, the NixOS cache (`allowedDomains`) |
| `env.SSL_CERT_FILE` | nix-darwin's CA file (`NIX_SSL_CERT_FILE`), so that Go programs such as `gh` work in the sandbox: on macOS they otherwise ask trustd, which the sandbox blocks (`x509: OSStatus -26276`). Not `enableWeakerNetworkIsolation`, which allows trustd: trustd fetches the URLs in a certificate it is given, past the proxy and its allowlist. The drop-in's `env` applies to every command, also outside the sandbox: for Go programs and Rust ones with rustls-native-certs (`uv --native-tls`), certificates that only the keychain trusts no longer count. OpenSSL-based tools (curl, git, Nix, Python) already read the same file through `NIX_SSL_CERT_FILE` |
| `excludedCommands` | `gh auth`, `gh pr checkout` and `gh repo clone`, which write gh's login, git config and `.git/config`, or clone outside `projectDirs` (`gh` itself runs in the sandbox, with the keyring token), git and jj commands that fetch or push (git over SSH fails in the sandbox), and with the jj module `jjx wt` and `jjx wr`, without it `jj workspace add` (a workspace holds the protected `.claude/settings.json`: making one checks it out, removing one deletes it). With the jj module, the revision checkout/rewrite/recovery commands below too. They match only a Bash call that is that one command and starts with the entry's words: not after `cd … &&`, `;`, in a pipeline or with a `$(...)` argument, nor with an option before the excluded words (`jj -R <repo> git fetch`) |
| `hooks.PreToolUse` | `agent-hook` (`tools/crates/agent-hook`, option `hook`), for Bash, the file tools and `EnterWorktree`: blocks paths in shared temporary directories (`/tmp`, `$TMPDIR`, `/var/folders`, Claude Code's scratchpad) and names the workspace's `.scratch/` (rule `scratch-files`). With the jj module also `jj workspace add` into a `worktrees/` directory, `jj wt`, `jj wr`, `jt`, and workspace/revision checkout commands in forms that do not match their exclusions, with the standalone form that runs outside the sandbox. With the jj module, allows `EnterWorktree` without a prompt when `path` is a colocated jj workspace of the session's repository directly in its `.worktrees/` (where `jjx wt` made them before) or `.claude/worktrees/` whose working copy's recorded parents are ancestors of `trunk()` with a committer date at most 7 days old: the workspace started from recent trunk. Changes in the working copy itself are not checked; the sandbox's `denyWrite` keeps `.claude/settings.json` and the like. It asks jj for that (`jj --ignore-working-copy log`: no snapshot, no import from git; at most 3 seconds; the jj module's `jujutsu`, not jj from PATH, so with `jujutsu = null` there is no such allow), the only program it starts; without an answer the call gets the usual prompt. In `.claude/worktrees/`, where `jjx wt` makes them, Claude Code does not ask anyway, whatever revision the workspace is on; the hook's allow matters only for `.worktrees/`. Entering one there loads that revision's `.claude/settings.json` and hooks without a prompt, whatever revision `jjx wt -r` started it on (a pull request's too): Claude Code's own behaviour for that directory, accepted for `jjx wt`. In Rust: it runs before every call |
| `extraKnownMarketplaces`, `enabledPlugins` | the plugins of option `plugins` (name to folder), turned on for every session and user. They are copied into one directory marketplace in the Nix store, which Claude Code reads in place: not a folder in `projectDirs`, whose code a sandboxed command could change and Claude Code would run outside the sandbox. A plugin runs its programs outside the sandbox too: it should take them from trusted directories, not from the session's `PATH` |

With the jj module (`darwinModules.jj`), jjx is also on `PATH`, for
`jjx wt` and `jjx wr`: they make a workspace only in `.claude/worktrees/<name>`
and delete only what the repository records as a workspace's root, with
no other arguments for jj, where
`jj workspace add` would take any path and option outside the sandbox.
Not the aliases `jj wt` and `jj wr`: their shell function also runs
`direnv allow` on all of the workspace's `.envrc` files. `jjx wt` allows
only those whose content direnv already allows in the default workspace.
Like direnv, it does not check the files an `.envrc` loads.

With the jj module, revision navigation (`jj new`, `jj edit`, `jj next`,
`jj prev`), history rewrites (`jj rebase`, `jj abandon`, `jj absorb`,
`jj parallelize`, `jj simplify-parents`, `jj split`, `jj squash`), restoring
content (`jj restore`, `jj revert`) and recovery (`jj undo`, `jj redo`,
`jj op restore`, `jj operation restore`, `jj workspace update-stale`) also
run outside the sandbox, each as one canonical command. A rewrite can
replace protected tracked files in checked-out descendants, even when the
command does not name those files. Run `jj rebase ... -R <repo>`, not
`jj -R <repo> rebase ...` or `cd <repo> && jj rebase ...`; the hook rejects
common nonmatching forms before jj mutates history and fails its checkout.
Read-only commands, descriptions/bookmarks/config, custom aliases and
commands such as `jj diffedit`, `jj resolve` and `jj fix` are not exempted. Use canonical command names (the hook points `jj e`, `jj n` and `jj nt`
to `jj edit`/`jj new`); other protected writes still need a one-off permission decision.

With the jj module's `conventions.jj.branchPrefix`,
the drop-in also sets `env.CONVENTIONS_BRANCH_PREFIX`, the prefix agents put
in front of the branches they push (rule `pull-requests`), also in sessions
that no shell started. Claude Code itself has no setting for the names of
its branches; its worktrees' local branches stay `worktree-<name>`.

Lists merge with those of the user's, project's and session's settings, so
a project can still add to them.

Excluded commands that check out a revision (`git pull`, `jj sync`,
`jjx wt`, ...) can write the protected files with whatever a commit holds;
`denyWrite` stops direct writes only. They also run with the config of the
repository they are in, so they are a convenience for the sandbox's usual
work, not a boundary against a hostile agent; the permission prompt or
auto mode's classifier still decides each call.

The build tools outside the sandbox trust their caches (`cacheDirs`) too.
A lockfile's hashes (`uv.lock`, npm's `package-lock.json`) check what a
tool takes from its cache; cargo checks a crate's download, not the
sources it extracted (`~/.cargo/registry/src`); a command without a
lockfile, such as `npx <package>` or `uv tool run`, takes what it finds.
gh outside the sandbox (`jj pr`) serves the API responses it cached in
`~/.cache/gh`; a sandboxed command could plant one, but it holds the same
token and reaches the same API anyway.

cargo deny's advisory database is a git checkout whose config and hooks
stay read-only, so cloning it (a new machine, other `db-urls`) fails in
the sandbox: the first `cargo deny fetch` runs outside it.

`claude-ops` starts a session that also runs `ssh`, `scp`, `rsync` and
`kubectl` outside the sandbox (`ops.excludedCommands`): for work on remote
hosts, chosen when the session starts. A SessionStart hook tells the
agent that it is in such a session (at the start, and after `/clear`, a
resume or a compaction), and `CONVENTIONS_CLAUDE_OPS=1` is set for its
commands (a subagent, which does not get the note, checks that). In a
normal session, skill `claude-sandbox` has the agent ask for one.
`ops.claude` is the command it runs, e.g. a wrapper that picks the account.

Still blocked:

- the SSH agent and `~/.ssh` outside `claude-ops`
- the keychain
- System V shared memory, which no setting allows (PostgreSQL's `initdb`)
- registering a Mach service, which no setting allows either (Chromium's
  processes: run it with `--single-process`, skill `claude-sandbox`)
- writes elsewhere in the home directory

PostgreSQL started in the sandbox still makes its System V segment (56
bytes, at `shmget`) before the sandbox refuses what follows, and leaves it
behind. macOS has 32 for the whole machine (`kern.sysv.shmmni`), so a few
test runs in the sandbox fill them, and every PostgreSQL then fails with
`could not create shared memory segment: No space left on device`, outside
the sandbox too. `sysv-shm-gc` (`tools/crates/sysv-shm-gc`, on `PATH`)
removes the segments that no process is attached to and whose creator and
last user are gone. The module runs it as root every minute (launchd
daemon `org.nixos.sysv-shm-gc`, log `/var/log/sysv-shm-gc.log`, rotated
by newsyslog), for all users' segments, the Nix build users' included;
run by a user, it removes only that user's. The trade-off: a segment that
a program makes to outlive it with nothing attached, for another to attach
to later, goes too; no common macOS software does that.

Agents: skill `claude-sandbox` (general layer) says to extend these rules
rather than work around the sandbox, and what never to open.
