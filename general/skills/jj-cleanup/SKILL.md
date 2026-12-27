---
name: jj-cleanup
description: Clean up a jj repository that several people or agents work in - merged changes, conflicted or stale bookmarks, divergent copies of trunk commits, unused workspaces. Use when asked to tidy `jj log`, resolve conflicted bookmarks or remove workspaces.
---

# Cleaning up a shared jj repository

Other sessions work in the same repository at the same time: change only
what is provably merged or unused, and report the rest.

## Order

1. `jj tidy -n` ([docs/jj.md](../../../docs/jj.md)) lists the merged changes
   and the workspaces it would remove. Treat its list as candidates, not as
   the answer (see "What `jj tidy` misses"). `jj tidy --auto` (a timer may
   run it) asks nothing and takes only what is unused for days; `-n` with it
   says why it keeps a workspace.
2. Find out which workspaces are in use (next section).
3. Look at the state:
   - `jj bookmark list --conflicted`
   - `jj log -r 'divergent() & mutable()'`
   - `jj log -r 'heads(mutable() & mine()) ~ working_copies()'`: changes
     no workspace is on.
   - `jj workspace list`, `ls .claude/worktrees/ .worktrees/` (where
     `jjx wt` made them before), `git worktree list`.
4. Remove workspaces, then fix bookmarks, then abandon commits: a git
   branch that a worktree has checked out cannot be deleted.
5. Report what you left and why, with the command that would finish it.

## Which workspaces are in use

- The last operation per workspace:

  ```sh
  jj op log --no-graph -n 5000 \
    -T 'self.workspace_name() ++ " " ++ self.time().end().format("%m-%d %H:%M") ++ "\n"' \
    | awk '!seen[$1]++'
  ```

  Leave anything used in the last hours alone, even when it looks merged:
  a session may have just created it.
- The machine's list of agent sessions, if there is one. A session's
  recorded directory is where it started; it may work in another
  workspace, and one that started in a removed workspace still runs.
- `jj tidy` sees processes with the workspace as working directory, not an
  idle agent that changed into it.

## Deciding what is merged

- A change is merged when trunk has the same change: `jj interdiff --from
  <trunk commit> --to <change> --stat` prints `0 files changed`. Find the
  candidate on trunk by description
  (`::trunk() & description(substring:"...")`); a matching first line
  alone proves nothing.
- A bookmark is merged when its pull request is merged and the bookmark
  points at the pull request's head (`gh pr list --state all --json
  headRefName,state,headRefOid`). A local bookmark ahead of that head holds
  unpushed work. A closed pull request's work was given up, but check the
  same way.
- A working copy with changes but no description, and no twin on trunk, is
  unknown work: keep it.

## What `jj tidy` misses

- **Ignored files.** Removing a workspace deletes them. Before removing,
  look at `git -C <dir> status --porcelain --ignored` past build output
  (`target/`, `result*`, `.direnv/`, `node_modules/`): an OpenTofu
  `terraform.tfstate`, `.env` files or notes are not in jj.
- **Divergent copies of trunk.** When jj reconciles concurrent operations
  it can leave mutable copies of commits that are already on trunk, as
  `<change>/0` next to the immutable `<change>/1`, often a whole chain, with
  different trees. The local trunk bookmark can end up on such a copy
  (`main*`). Find them: a mutable divergent commit whose change id also has
  an immutable commit (`change_id(<id>) & immutable()`). `jj tidy`
  abandons the copies that make the same changes as their twin on trunk
  and names the others ("keeping ...: a copy of a trunk commit with other
  changes").
  - Fix the local trunk bookmark: `jj bookmark set main -r main@origin
    --allow-backwards`.
  - Work on top of a copy goes back onto the real commit: `jj rebase -r
    <work> -d <real commit>`. For a pushed branch, use the parent of the
    pushed version (`<bookmark>@origin-`) and check `jj interdiff --from
    <bookmark>@origin --to <bookmark>` stays empty. Do this only in a
    workspace no one uses; otherwise tell its session.
  - Then abandon the copies and whatever is only their conflict resolution.
- **Conflicted bookmarks** that origin no longer has, with unmerged
  changes: `jj tidy` names them. The others get origin's version, or go
  when merged.

## Commands

- Bookmarks: `jj bookmark forget <names>` changes nothing on the remote.
  `jj bookmark delete` marks a tracked one for deletion, and the next
  `jj git push -b <name>` deletes that named bookmark there. Never use
  `--deleted` or `--all` in a shared repository: they can publish other
  workspaces' pending deletions too. Check "Changes to push" before confirming.
- `jj abandon` refuses when a commit is immutable; a commit an untracked
  remote bookmark points at is immutable. Leave it out.
- Do not pipe a jj command that writes into `head`: when `head` exits, jj
  dies before it commits the operation, after printing what it did. Write
  the output to a file instead. Check that an operation landed with `jj op
  log`.
- Remove a workspace with `jjx wr <name>`, one Bash call each in Claude
  Code (skill `claude-sandbox`). A directory in `.claude/worktrees/` or
  `.worktrees/` that is not a workspace (only `.claude/settings.json`
  files left from a failed `jjx wt`) needs `rm -r` outside the sandbox:
  leave that to the user.
- Rewriting another workspace's working-copy commit leaves it stale; its
  next jj command updates it, or `jj workspace update-stale` there.
- Everything abandoned stays in the operation log: `jj op restore` or `jj
  evolog` gets it back.
