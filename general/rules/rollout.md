# Rollout

Before proposing a change, consider how it reaches the running state and
whether anything breaks on the way. Two common traps:

- **The pull request needs itself merged.** Its own checks run against
  what is on `main` (a reusable workflow, a runner label, a variable, a
  deployed service), so they fail until it lands. Prefer an order that
  stays green: add the new thing first, switch users over, remove the old
  thing later.
- **Declared is not applied.** A declarative or sync mechanism does not
  handle every change: some fields are fixed at creation, renames delete
  and recreate, ordering matters. Check what the tool does with this kind
  of change, not only that the config builds.

Avoiding the breakage is sometimes much more work than the breakage costs,
especially early on. Then break it on purpose: say so in the proposal and
the PR description, with what breaks, for how long, and the manual steps
to recover.
