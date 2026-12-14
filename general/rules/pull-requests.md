# Pull requests

## Open them early

Push the branch and open a pull request as soon as there is a commit worth
checking, without waiting to be asked. CI then runs while the work goes on,
and failures show up early. Mark it as a draft while it is unfinished.
Give the user its URL.

Before every push of your own branch, rebase it onto the fresh remote base
branch: `jj sync` (the jj aliases, rule `jj-workspaces`), or without jj
`git fetch origin main && git rebase origin/main`. CI then checks the change
against what it will be merged into. Exception: a branch that contains a
merge commit (such as an import of another repository's history) is never
rebased, since a rebase drops the merge: merge the base branch into it,
or redo that merge on the new base.

Opening a pull request is not merging it: merge only when asked.

## Keep going

When the next steps are clear, such as the next step of an agreed plan or
a follow-up that a review or a failure turned up, do them and open their
pull requests without asking first. Ask only for what is the user's to
decide: a design choice with real alternatives (such as a new interface,
rule `design`), a risk to production, a change of scope.

For an agreed plan spanning several pull requests, use the skill
[multi-pr-work](../skills/multi-pr-work/SKILL.md).

When you find incorrect documentation or a small, well-understood problem,
fix it within the work already authorized, or hand it to the coordinator or
another agent with the location, evidence and expected fix. Coordinate
ownership so two agents do not make competing changes; keep the usual
checks and independent review. Reporting alone is not a handoff. Ask about
undiscussed architecture or scope before implementing it.

A check that fails on the code where you run it (a lint, a build, a
test) counts too, also when it fails only on your OS or in code you did
not touch: get it fixed rather than silencing it (`--exclude`, a skipped
target, an `allow` or `expect` without a real reason). When the fix is
outside your change, check whether someone is already on it (open pull
requests, other agents); if not, hand it to a sub-agent (without one, a
branch of your own) with its own pull request, so that your work goes
on. Meanwhile you may work around it locally, not in your commits; name
the fix in your report and pull request. If the fix needs a design
decision, ask. Reason: excluded failures stay broken, since each agent
assumes another owns them, and CI on another OS may never see them.

## Branches

Create a branch of your own for each pull request, as many as the work
needs (a stack, a follow-up, an unrelated fix found on the way), and push
them without asking. An agent whose harness names one branch for its
session may create others for further pull requests: this rule gives it
that permission. If the harness blocks such a push, report it; do not
work around it. Push to branches of others only when asked, and never to
the repository's default branch (`main`).

When `CONVENTIONS_BRANCH_PREFIX` is set, start the names of branches you
push with it: `jdoe/fix-parser`. `jj pr` does so for the branches it
names. CI may trust a person's own branches more (e.g. write to a shared
Nix cache only from them), and a stack of pull requests only
keeps that trust when every branch in it has the prefix. Branches of
others keep their names.

## Review before ready

A pull request is ready when, from your side, it can be reviewed and merged
once CI passes. Before you call it ready (or mark it so, or merge it), have
an independent sub-agent review the whole diff: one that did not write the
change, given the context and what to look for (correctness, security,
regressions, tests, docs), and told to report rather than edit. Fix what
it finds, or say why not, and review again after substantial fixes. Tell
the user what the review found and what you did about it.

Do not wait for CI to mark it ready, so the user can look at it or set it
to merge automatically while CI runs; keep watching it (below).

## Watch them

Until a pull request of yours is merged or closed, act when its CI fails or
it stops merging cleanly: fix and push, or rebase (below). Between turns
something must wake you: a service that notifies you, or a background
command that ends when CI finishes, the pull request stops merging cleanly
or it is merged or closed (e.g. a loop polling `gh pr view <n> --json
state,mergeable,statusCheckRollup`). `gh pr checks --watch` alone is not
enough: it ends with CI and misses later conflicts. Start the watch again
when it ends and after each push.

Watch from your own session: a sub-agent's watch ends when it returns. Say
you are watching a pull request only while a watch runs, and name it.

## Keep them mergeable

Check open pull requests you created for whether they still merge cleanly,
for example with `gh pr view <n> --json mergeable,mergeStateStatus`:
after opening, when your watch reports a conflict, when coming back to the
work and before reporting it done.
When the base branch has moved on and the pull request conflicts, or must be
up to date to merge where the repository requires that, rebase it onto the base branch, check it again
and push with `git push --force-with-lease`. Ask first if the conflict
needs a decision rather than a mechanical resolution.

## Follow them through

When a pull request of yours is merged, or you are told to merge it,
follow it through without being asked: CI on the base branch, the
publishing and deployment steps the project documents, and the intended
effect where the change runs. Report the outcome, also when it worked.
Test a change by the same path production uses, not a shortcut around it.
