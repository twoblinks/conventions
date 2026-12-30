---
name: test-strategy
description: Choose tests, audit coverage, or improve test infrastructure; balance likely failures, realistic components, cost and build caching.
---

# Test strategy

- Cover likely dependency-update failures, hard invariants and behavior
  that is cheap to check. Spend expensive tests on consequential failures.
- Before a merge, catch common failures with the smallest set of real
  components that can expose each one. Keep a few fast tests of ordinary
  journeys through the whole system, including the UI where it matters.
  Test tricky interactions where the components meet, and one component's
  edge cases in that component.
- Overlap those tests at the boundaries. For example, have the client read
  a response the real server produces. When moving a case out of a broad
  test, check that some test still exercises each connection it covered.
- Prefer real components: files and databases in temporary directories,
  the actual query engine, local HTTP stand-ins and a real browser where
  relevant. Test intricate application logic without a whole VM; use a VM
  when the operating system's behavior is what the test must exercise.
- Make code easier to test instead of adding elaborate test machinery,
  while preserving production behavior.
- Check rendered infrastructure configuration: ports, network policies,
  images and environment. Evaluation checks catch mistakes before rollout;
  they do not prove a live service works.
- Test important documentation claims, such as parsing a README's config
  example with the real config type.
- Never sleep to guess when work has finished. Observe completion or
  readiness directly. Advance a test clock for retries, expiry and other
  timed behavior. With an external service, bound the wait for the event
  so a failure ends the test. A timeout is a guard, not proof of success.
- Match the build graph to the test's scope. Give narrow tests their own
  checks when grouping them with broader tests would rerun them on
  unrelated changes. Include every input they use, down to fixtures and
  tools (in Nix, use filesets and per-crate derivations).
  Build settings follow the skill [rust-build](../rust-build/SKILL.md).

Use the project's checks. Independent review and PR follow-through follow
the rule [pull-requests](../../rules/pull-requests.md).

## Tests under load

To find tests that fail only when the machine is busy, starve the tests,
not the machine: run them in a group of processes with a CPU limit. Do
not start busy loops or other load beside them: on a shared host, other
sessions' builds, tests and measurements slow down or fail with it.

- Linux with systemd: `systemd-run --user --scope -q -p CPUQuota=200%
  -p AllowedCPUs=0-3 -- <command>`, where the command runs several
  copies of the test binary at once. Everything in the scope shares two
  cores' worth of time on four CPUs. `-p TasksMax=<n>` also limits
  threads and processes, for a test of what happens when none can start.
  Needs cgroup v2 with the `cpu` and `cpuset` controllers delegated to
  the user manager, or the tests run unlimited: check inside the scope
  with `cat /sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)/cpu.max`.
- Elsewhere: a container with a CPU limit.
- Say in the brief of a sub-agent or reviewer that is to run such tests
  how it limits them.
