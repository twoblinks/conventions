# Including conventions in a project

## Default: gitignored clone + stub

From the project root (git or jj):

```sh
nix run 'git+https://github.com/twoblinks/conventions?dir=nix#conventions' \
  -- init general
```

`init` changes two committed files:

- `AGENTS.md`: a marked block with the `sync` command. Agents without
  hooks (Codex, Cursor, Copilot, Gemini CLI, ...) are told to run it and
  follow its output.
- `.claude/settings.json`: a SessionStart hook running the same command
  with `--agent claude`, so Claude Code (local and cloud) needs no action.

`sync` runs every session (about 0.3 s through `nix run` with a warm eval
cache; the tool itself takes a few milliseconds):

1. Clones the conventions to `.conventions/` in the default workspace if
   missing. Other jj workspaces and git worktrees get a `.conventions`
   symlink to that clone.
2. Starts `git pull --ff-only` in the background, at most once per hour,
   only when the clone is on its default branch and unmodified (nobody is
   editing it). Updates take effect in the next session.
3. Adds everything it creates to the shared `.git/info/exclude`, which git
   and jj honor in every workspace. Nothing generated shows up as a change.
   It adds `/.worktrees/`, `/.claude/worktrees/` and `/.scratch/` there
   too, and asks the agent to add them to `.gitignore` when that lacks them
   (rule `text-files`): it does not edit committed files itself.
4. Links directories, without parsing them:
   - `<layer>/rules/` → `.claude/rules/conventions-<layer>`. Claude Code
     loads them natively and applies `paths:` frontmatter itself.
   - `<layer>/skills/<name>/` → `.claude/skills/<name>` and
     `.agents/skills/<name>` (the shared Agent Skills location other agents
     read).
5. Prints the rule and skill files to read. With `--agent claude` it prints
   one line instead, once the links existed at session start.

Re-run `init` to change layers; it replaces the block and the hook in
place.

`init --skip-if-env NAME` (repeatable) starts the hook with `case` tests
that exit before Nix when every named variable is exactly `1`, `true` or
`yes`. It is for a project whose own SessionStart hook runs `conventions
sync` itself in that case, faster than `nix run`. Only the hook changes,
not the AGENTS.md block or `sync`; re-run `init` with the same flags to keep it.

The project can also be a directory below the repository root: the links
go into it, their exclude entries name its path.

### Claude Code: sandbox and dev shell

With `--agent claude` (the hook), `sync` also prepares the session. Hooks
run outside Claude Code's Bash sandbox, so it can write what sandboxed
commands cannot. Problems are reported on stderr and do not fail the hook.

- **jj in the sandbox** (`conventions claude-sandbox`): in a jj repository,
  or a git worktree of a colocated one, it adds absolute paths to
  `sandbox.filesystem` in the workspace's `.claude/settings.local.json`:
  - `allowWrite`: the `.jj` of the default workspace, where jj takes its
    locks. From a secondary workspace or a git worktree it is outside the
    project, so the sandbox denies it otherwise. Relative paths would
    resolve against each workspace's root, hence absolute ones.
  - `denyWrite`: `.jj/repo/config.toml` and the `workspace-config.toml`
    files. jj 0.46 moves such a file into its config directory and applies
    it, and config can name commands that jj runs later outside the
    sandbox; Claude Code protects `.git/config` for the same reason.

  It keeps all other settings and entries, only adds, writes only on a
  change, and adds the file to `.git/info/exclude`. Outside jj it does
  nothing.
- **Dev shell** (direnv): when `direnv status` reports the `.envrc` as
  allowed, it writes `direnv export bash` into a marked block of
  `$CLAUDE_ENV_FILE`, replacing the block from an earlier session start
  (the hook runs again after each compaction). Claude Code sources that
  file before each Bash command, so commands run in the dev shell. It
  never runs `direnv allow`: a `.envrc` the user has not allowed stays
  unloaded. Loading may build the dev shell, which the
  session start waits for.

The `jj` feature of the Nix dev shell runs `conventions claude-sandbox` on
entering the shell too, for workspaces made later and for sessions without
the hook. From a sandboxed command the write is denied; it then prints one
line and leaves it to the hook. Where commands run in a sandbox other than
Claude Code's, they need none of these settings: set
`CONVENTIONS_CLAUDE_SANDBOX=0`. The shell then skips the step, and
`conventions claude-sandbox` (also from `sync`) changes nothing.

Requirements: Nix, and read access to the conventions repository (git
credentials locally; repository access in cloud sessions).

On a Mac, `darwinModules.claude-sandbox` lets sandboxed commands also reach
the Nix daemon, the other workspaces and the build caches
([claude-sandbox.md](claude-sandbox.md)).

## In the monorepo that holds the conventions

In a repository that contains the conventions (a monorepo with them in
`conventions/`),
`--source <dir>` takes them from that directory of the checkout instead of
`--url`. `<dir>` is relative to the repository root. From each project
directory:

```sh
nix run "git+file:$(git rev-parse --show-toplevel)?dir=conventions/nix#conventions" \
  -- init --source conventions general
```

The hook and the AGENTS.md block then run the tool from the checkout:

```sh
nix --extra-experimental-features 'nix-command flakes' \
  run "git+file:$(git rev-parse --show-toplevel)?dir=conventions/nix#conventions" \
  -- sync --agent claude --source conventions general
```

- Layers in more than one directory: repeat `--source`, e.g. `--source
  shared --source own general team`. Each layer comes from the first
  directory that has it, and the first one holds the tool's flake (`init`
  runs it from `<first>/nix`). Links into a directory that is no longer
  a source are removed with the others.
- No clone and no update: the links point into the current workspace's own
  copy, so a branch or jj workspace that edits a rule loads its edit, and
  the conventions change with the checkout.
- No `.conventions` link in other workspaces. The links themselves are
  untracked and listed in `.git/info/exclude`, as above.
- `git+file`, not `path:`: the `conventions` package needs the Rust
  workspace outside `nix/`. Nix reads the repository's tracked files.
- Claude Code reads `.claude/settings.json` only from the directory a
  session starts in, not from its parents: each project has its own hook,
  and the repository root one for sessions started there.

## Optional: Claude Code plugin

This repo is also a plugin marketplace with the plugin `general`. It
contains skills only; rules cannot be shipped in a plugin.

```
/plugin marketplace add twoblinks/conventions
/plugin install general@conventions
```

Useful for projects without the stub, which stays the default: it also
links the rules.
With both, skills appear twice (`name` and `general:name`).

## Optional: Nix dev shell

The `tools` flake module puts `conventions` into a project's dev shell. See
the `nix-devshell` skill.

## Why not a git submodule

A submodule pins a commit. That gives reproducibility, which instructions
do not need, and costs: every update is a commit in every project, clones
need `--recurse-submodules`, and editing happens on a detached HEAD.
Friends without access get a broken submodule instead of a notice. The
clone above is a plain repo on `main` that updates itself and can be
edited and pushed like any repo.

## Other tools

- [rulesync](https://github.com/dyoshikawa/rulesync) and
  [ruler](https://github.com/intellectronica/ruler) generate per-agent rule
  files (`.cursor/rules`, `.github/instructions`, ...) from one source.
  Worth adopting if native scoped rules are needed outside Claude Code.
- [`npx skills add`](https://github.com/vercel-labs/skills) installs Agent
  Skills from a repo into many agents' skill directories.
