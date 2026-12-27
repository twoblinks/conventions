# jj aliases

Aliases for the daily round trip with a GitHub remote `origin`, from
`nix/jj/`. The simple ones are plain jj aliases; the others run `jjx`
(`tools/crates/jjx`).

| Alias | Does |
|---|---|
| `jj on [bookmark]` | Fetch, then a new change on `bookmark@origin` (default `trunk()`). |
| `jj nt` | A new change on `trunk()`, without fetching. |
| `jj tug` | Move the closest bookmarks not on trunk to the nearest pushable change. |
| `jj push [-b name]` | Move the closest bookmark not on trunk (or `name`) to the nearest pushable change and push it. |
| `jj pr [-b name] [gh args]` | Push like `jj push` and open a pull request, or print the open one. With a new `name` on top of an open pull request: one stacked on it. |
| `jj sync [base]` | Fetch and rebase the stack onto the latest `base@origin`. |
| `jj pull [bookmark \| number]` | Fetch a branch or pull request, track it, and put local changes on top. |
| `jj tidy [-n] [--offline]` | Fetch, abandon local changes that are already on trunk, offer to remove workspaces with nothing else; `-n` only lists them, `--offline` does not fetch. |
| `jj tidy --auto [--idle-days n]` | The same without asking, for a timer: only what is unused for 7 (`n`) days and safe to drop, see [Automatic cleanup](#automatic-cleanup). |
| `jj wt [name] [-r rev]`, `jt` | Change to workspace `name`, made in `.claude/worktrees/name` on the latest trunk (or `rev`) when there is none; without a name to the default workspace. |
| `jj wr [name] [--keep-external-cargo-cache]` | Remove workspace `name`, by default the current one, and change to the default workspace. |

The nearest pushable change is the closest ancestor of `@` that has a
description and changes, so the empty working copy after `jj commit` or
`jj new` is skipped. `trunk()` is `main` or `master` on origin; `jj git
clone` sets it per repository.

With `jj -R path`, the `jjx` ones act on the workspace that `-R` names
(jj passes it as `JJ_WORKSPACE_ROOT`), not on the one of the current
directory, and run there: relative paths in `jj pr`'s gh arguments are
relative to that workspace. `jj -R path wt` and `wr` print the directory
without changing to it. jj passes no other global option (`--config`,
`--at-op`) on to them.

## Workflow

In a colocated workspace use jj for commits, rebases and pushes. Mixing
git history changes with jj's working-copy snapshots can create conflicts.
Inspect the diff for conflict markers before committing.

Directly on trunk: `jj on`, change and describe, `jj push` moves `main`
and pushes it.

With a pull request: `jj on`, change and describe, `jj pr`. Without a
bookmark of its own the change gets `push-<change id>`, after
`$CONVENTIONS_BRANCH_PREFIX` (the jj module's `branchPrefix`) if set, as
jj's own `jj git push -c` does then; `-b name` picks one. The base of the
pull request is the closest bookmark below the change that has an open
pull request (a stack, next paragraph), else the branch the stack forked
from, else trunk. Title and body come from the descriptions; further
arguments go to `gh pr create` (`jj pr --draft`). With `--base` or `-B`
among them, that is the base. `-b name` is the bookmark also after those;
after `--` everything goes to gh, whose own `-b` is the body (`jj pr -- -b
text`). `jj pr` reads every argument that starts with `-b` as its bookmark
and, also after `--`, every one that starts with `-B` as the base: give gh
a value that starts so in one argument with its option (`jj pr
--title="-bump x"`). More changes on top: `jj push`, or `jj pr` again. Both move the
bookmark up, so the changes go into the open pull request; `jj pr` says so
before it pushes and prints the pull request.

A second pull request on top of an open one (a stack): `jj new`, change
and describe, then `jj pr -b name` with a new name, starting with
`$CONVENTIONS_BRANCH_PREFIX` if set (`jj pr -b jdoe/name`): `-b` takes the
name as it is. That creates the bookmark on the new change and opens a
pull request whose base is the branch below it, so it shows only the new
changes; the bookmark and the pull request below stay as they are.
Without `-b`, the change would go into the pull request below. The lower
bookmark must be pushed as it is locally: otherwise `jj pr` stops before
it pushes and names the push. From then on `jj pr` and `jj push` without
`-b` move the topmost bookmark. To change the lower pull request, rewrite
its changes (`jj edit`, `jj squash --into`) and push the stack's
bookmarks, since the changes above were rebased: `jj git push -b first -b
second`. When the lower pull request is merged and its branch deleted,
GitHub points the upper one at the lower one's base. After a merge commit
nothing else is needed. After a squash or rebase merge the upper branch
still holds the lower changes as they were: `jj sync` drops them from the
stack, then `jj push`. Check the upper one's base then (`gh pr edit
--base`).

Keeping up: `jj sync` rebases the stack below `@` onto the branch it forked
from, by default trunk. The base is found before the fetch: an untracked
branch of someone else at the fork point, else trunk. Your own pushed
branches are tracked, so after `jj pr` the stack follows trunk. Changes
that landed upstream (a squash merge) become empty and are dropped.

Someone else's branch or pull request: `jj pull feat` or `jj pull 123`
fetches it, tracks it and starts a change on top. Later, `jj pull` without
arguments brings in new commits on the closest branch and rebases local
changes onto them, also after a force push. If the bookmark moved both
locally and on origin, it stops and says so. On trunk it does `jj sync`.
Pull requests from forks are not supported.

Cleaning up: `jj tidy` abandons the local changes whose content is already
on trunk, such as squash-merged pull requests, in all stacks, not only below
`@`. It finds them by rebasing every stack onto trunk in an operation that
is never integrated; the changes that become empty there are merged. So
are divergent copies of a trunk commit, which jj can leave when it
reconciles concurrent operations, if they make the same changes
(`jj interdiff`; descriptions do not count): the trial rebase misses those
whose lines trunk changed since. Tidy keeps and names a copy with other
changes. Other changes stay where they are. The merged changes' bookmarks
are deleted locally (on origin GitHub usually deletes merged branches). To delete a remaining remote
branch, name it: `jj bookmark delete <name>`, then `jj git push -b <name>`.
Check that "Changes to push" lists only the intended bookmarks. In a shared
repository, `jj git push --deleted` or `--all` can publish deletions that
belong to another workspace; never use them for cleanup there.
`jj tidy --offline` does not fetch and uses trunk as fetched last; it then
misses what was merged since. When the fetch cannot reach origin or the
proxy to it (host not found, no route, connection refused or timed out), it
goes on the same way and says so. Other fetch errors, such as refused
credentials or a proxy's refusal, stop it.

Then it offers to remove each other workspace (not the default or the
current one) that has nothing but empty and merged changes over trunk, or
whose directory is gone: `jj workspace forget` and deleting the directory.
It snapshots them first, so files not yet committed count; ignored files,
such as build output, do not and go with the directory. It keeps a workspace
that a process uses: as its working directory (a shell, an agent started
there, a language server) or as an open file. On Linux it sees all open
files (`/proc`); on macOS only the workspace's directory itself (`lsof`),
which IDEs such as Zed hold open to watch it. Watchers with inotify or
FSEvents hold nothing open and go unnoticed, and so does an idle Claude Code
session that switched into the workspace: its process stays in the
directory it started in. It asks for each one, and only on a terminal.

Conflicted bookmarks get origin's version, in `jj tidy` and `jj tidy
--auto`, also when only concurrent local commands made the conflict and
origin did not move. The local versions stay in the repository without the
bookmark; tidy prints their commits. A conflicted bookmark that origin no
longer has is forgotten when all its commits are merged, and else kept and
named.

### Automatic cleanup

`jj tidy --auto` asks nothing, so it takes less than `jj tidy`:

- **Workspaces**: only those in `.claude/worktrees/` and `.worktrees/`
  without use for `--idle-days` (7): no operation that jj recorded from
  them, no rewrite of their working-copy commit, no file written in or
  moved into them, no `jj wt` to them, and no process in them (as `jj tidy`
  sees it). `jj sync` or `jj tidy` in another workspace is no use. It
  checks this again right before it deletes one.
- It keeps an idle workspace that has unmerged changes, another workspace
  or git worktree in it, a `git worktree lock`, a sparse working copy, or
  files that jj does not track (such as `.env`, a `terraform.tfstate`, or
  one over jj's size limit for new files). Links, caches (`.direnv`,
  `node_modules`, any directory with a `CACHEDIR.TAG` such as cargo's
  `target`), `.claude/settings.local.json` and `.scratch/` may go, but not a
  `.scratch/` with a repository in it. A stale workspace it only updates.
- **Changes**: merged ones, and empty ones without description and
  bookmark, when last rewritten before that time and nothing that stays
  builds on them: no other change, no workspace, no branch on a remote.
  So it moves no change. The rest is for `jj tidy`.

Limit: a session that works in a workspace unused for that long, but
started elsewhere, did not use `jj wt` and has written nothing yet, goes
unnoticed.

It does not touch workspaces in use, not even to snapshot them, except the
one it runs in, as every jj command does. When that one is stale, it stops
and says so: updating it could replace files someone is editing. It prints what it did and which
idle workspaces it kept, and why; `-n` only prints, and may name a workspace that
the real run keeps for edits jj has not seen. `jj op restore` brings
back changes and bookmarks, not deleted files.

Other workspaces: `jj sync`, `jj pull` and `jj tidy` may rewrite the
changes that other workspaces are on (`jj tidy --auto` does not), which leaves them stale (jj only
updates the current one). So they first snapshot the other workspaces, so
that edits go along, and afterwards run `jj workspace update-stale` in each.
A workspace that is stale already is updated first; jj then keeps its edits
since the last snapshot in a divergent commit.

Workspaces: `jj wt feat` changes to the workspace `feat`, wherever it is,
e.g. in `.worktrees/`, where `jj wt` made them before. When there is none
it fetches and makes it on `trunk()`, or on `-r rev` without fetching, in
the default workspace's `.claude/worktrees/feat`, where Claude Code enters
it without asking (`EnterWorktree`, [claude-sandbox](claude-sandbox.md)).
`.claude/worktrees/` is shared with Claude Code's own worktrees, so
`jj wt` refuses names that start with `agent-`, Claude Code's. Changing to
an existing workspace does not fetch. `.claude/worktrees/` ignores itself
with a `.gitignore` of `*`, so repositories need no entry. `jj wt` alone
goes back to the default workspace. `jt` is short for `jj wt`. From a
subdirectory, it changes to the same one in the other workspace, or the
closest one above it that exists there; `jj wr` too. With direnv, it allows
every `.envrc` that the workspace tracks, so subdirectories load theirs.

`jj wr` removes the current workspace and changes to the default one; `jj
wr feat` removes `feat`. It snapshots the workspace first, so files not yet
committed stay in the repository; ignored files go with the directory. It
then fetches (when that fails, it goes on with the trunk it has) and rebases the changes that only this workspace led to (no
other workspace or bookmark on them) that start on `trunk()` onto it, dropping
those that became empty, such as squash- or rebase-merged ones (after a merge
commit they are on trunk already). Work on top of a bookmark
or another workspace's change stays on it, and so do all changes when the
rebase would create conflicts (a squash merge of several changes): it reverts
its own operation. A branch whose remote bookmark is still there stays too. It prints what is
left, so that it can be found. The default workspace stays.

`jj wr` keeps the workspace when it cannot delete all of the directory,
and names what is in the way: a file system mounted in it (unmount it
before deleting what holds it, since deleting goes into the mount), a
directory of another user (such as root's files in a chroot), or one of
your own without write permission (`chmod -R u+rwX`). On Linux 5.8 and
later that includes bind mounts of the same file system. `jj tidy` keeps
such a workspace too. The check misses sticky and append-only
directories and immutable files (`chflags uchg`, `chattr +i`): should
deleting fail on those, the workspace is forgotten anyway; `jj wr` and
`jj tidy` still delete its external build directories (unless `jj wr
--keep-external-cargo-cache`) and say to delete the rest by hand. In
such a leftover directory in `.claude/worktrees/` (or `.worktrees/`,
where `jj wt` made them before), `jj wr` says that it is no workspace any
more and lists what it cannot delete there.

`jj wr` and `jj tidy` also delete cargo's build directories of the
workspace that lie outside of it, e.g. with `build.build-dir =
"~/.cache/cargo/build/{workspace-path-hash}"`: for each directory with a
`Cargo.lock`, the one `cargo metadata` reports there. They keep one that
the same directory of another workspace uses too, such as a fixed
`build-dir` that all workspaces share, and one of a Cargo workspace that no
other workspace has, or when cargo fails in one, since they cannot tell
whether it is shared.

Use `jj wr --keep-external-cargo-cache feat` to leave all external Cargo
build caches untouched and skip their discovery. The workspace is still
snapshotted, forgotten and deleted normally, including caches inside its
directory. Without this flag, the existing cache cleanup above is unchanged.

Tab completes the workspace names after `jj wt`, `jt` and `jj wr`, and the
revision after `-r`.

A workspace per tmux window: `asession feat` (from the jj modules, see
"Use it") selects the window `feat` of the tmux session, or opens it in
the current directory and types `jt feat && claude` into its shell, so the
agent starts in the workspace and the shell stays when it exits.
`asession feat claude-kpj` starts another agent, e.g. another account's or
`codex`. It needs the `jt` shell function in that shell (below); in zsh,
direnv's `chpwd` hook loads the workspace's `.envrc` before the agent
starts, in bash only at the next prompt, after the agent. A window counts
only with a name it got from `asession`, `-n` or a rename, not one that
automatic-rename gave it (`zsh`). Names are like workspace names: letters,
digits and `_.+@/:-`, not starting with `-`. zsh completes the workspace
and window names and the commands named `claude`, `codex`, `claude-*` or
`codex-*`. When the current directory is gone, such as a workspace that
`jj wr` removed in another shell, a new window starts from the root of the
jj workspace that contains the closest existing directory above it (for a
workspace in `.claude/worktrees` or `.worktrees`, the repository's) and
says so; outside a jj workspace it refuses.

Outside tmux in iTerm2, `asession` does the same with the tabs of the
current iTerm2 window, through iTerm2's Python API (Settings > General >
Magic > Enable Python API; the `iterm2` package comes with it where nixpkgs
has it, on Apple silicon). A
tab counts only if `asession` opened it, which marks its session with the
variable `user.asession` and gives it the title NAME, as Edit Tab Title
does: titles that the shell or the agent set do not replace it. The new
tab's shell starts where its profile says, so `asession` types
`cd DIR && jt feat && claude`. zsh completes only workspace names there.
In tmux, tmux wins, also inside iTerm2.

`jj push` without `-b` moves one bookmark: on a stack of branches the
topmost; with several on that change it stops and asks for `-b`. A
bookmark on a commit of trunk (`::trunk()`) is not the change's own: a
merged branch, someone else's left over locally, or one just made on
trunk. Without a bookmark of its own below the change:

- `jj push` moves trunk's bookmark when it is the closest and alone on
  its commit. With another bookmark there it stops and names it: `jj pr`
  starts a new branch; `jj push -b <name>` pushes to it, for a branch just
  made on trunk (not a merged one).
- `jj pr` makes a new bookmark: `push-<change id>`, after
  `$CONVENTIONS_BRANCH_PREFIX` if set.
- `jj pull` syncs with trunk.
- `jj tug` moves none: it never moves a bookmark on a commit of trunk.
  Trunk's bookmark once ahead of trunk is not on one, and moves.

The prompt shows the bookmarks `jj push` picks from, see
[prompt.md](prompt.md).

## Use it

nix-darwin or NixOS, from the conventions flake (fetched with git, e.g.
`git+ssh://...?dir=nix`: jjx is built from the Rust workspace):

```nix
imports = [ conventions.darwinModules.jj ];   # or nixosModules.jj
```

This writes `/etc/jj/conf.d/conventions.toml`, which jj loads for every
user; the user's own config overrides it. Home Manager:
`conventions.homeModules.jj` writes `~/.config/jj/conf.d/conventions.toml`
next to the user's `config.toml`, and overrides it: jj loads `conf.d`
later. That matters for `branchPrefix`'s `templates.git_push_bookmark`;
a file in `conf.d` that sorts after `conventions.toml` wins over it.
Neither touches `config.toml`.
`conventions.jj.enable = false` turns the aliases off.

The modules also install jj itself: the latest release, pinned by hand
in `nix/jujutsu/` (`nix run path:./nix#jujutsu-update`), as in the dev
shells. Do not
add nixpkgs' `jujutsu` as well; `conventions.jj.jujutsu = null` leaves jj to
the rest of the configuration. The aliases need colocated workspaces, which
jj makes since 0.46.

`jj wt` and `jj wr` need the `jj` shell function (`nix/jj/shell.sh`): an
alias runs in a child process and cannot change the shell's directory. It
also defines `jt`. The modules source it in interactive bash and zsh
(`environment.interactiveShellInit`; Home Manager: `programs.bash.initExtra`,
`programs.zsh.initContent`); `conventions.jj.shellIntegration = false` leaves
it out. Without it, `jj wt` makes the workspace and prints the directory.

With the shell functions, the modules also install `asession` (above) and
its zsh and bash completion; `conventions.jj.asession.enable = false` leaves it out.
It is in the system or user profile, not in the dev shells: a shell keeps
the store paths of the dev shell it last entered on `PATH`, and once that
workspace is removed, a garbage collection deletes them.

Completion of `jj` and `jt` goes through jj's own: a workspace name after
`jt`, `jj wt` and `jj wr`, a revision after `-r`. In zsh,
`nix/jj/shell.zsh` (sourced by the modules) wraps jj's completion, whether
from the jj package or `source <(COMPLETE=zsh jj)`, once compinit has run.
In bash, `nix/jj/shell.bash` (sourced by the modules) registers its own,
which asks `jj` from `PATH` (`COMPLETE=bash jj -- ...`); it needs no setup
and replaces the jj package's script. Drop a `source <(COMPLETE=bash jj)`
from `~/.bashrc`: it registers jj's own again, which does not complete
the names after `jj wt` and `jj wr`.

jj cannot override built-in commands with aliases: should jj add one of
these names, that alias stops working.

`jjx` calls `jj` and, for `pr` and `pull <number>`, `gh` from `PATH`. gh
gets `--repo` from origin's URL, so it also works in jj workspaces without
`.git`; `GH_REPO` overrides it.
