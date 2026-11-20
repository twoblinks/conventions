---
name: test-strategy
description: Choose tests, audit coverage, or improve test infrastructure; balance likely failures, realistic components, cost and build caching.
---

# Test strategy

- Cover likely dependency-update failures, hard invariants and behavior
  that is cheap to check. Spend expensive tests on consequential failures.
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
- Keep expensive Nix checks dependent only on their inputs (filesets,
  per-crate derivations), so unrelated edits keep their cache entries.
  Build settings follow the skill [rust-build](../rust-build/SKILL.md).

Use the project's checks. Independent review and PR follow-through follow
the rule [pull-requests](../../rules/pull-requests.md).
