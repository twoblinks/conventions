---
name: extend-conventions
description: Record a durable preference or fact you learn, never as an agent memory. Only this project → its `AGENTS.md` (or the doc it governs); beyond it → propose a change to the shared conventions (rules or skills).
---

# Extend the conventions

In a monorepo that holds the conventions in a `conventions/` directory,
edit that directory in your own workspace and open the monorepo's pull
request. Elsewhere the conventions repo is cloned at `.conventions/` in
projects that use it (otherwise clone it); changes go through its PR.

1. Decide where it belongs:
   - Only this project → the project's `AGENTS.md`, or the document the
     guidance is about (how a README is kept goes into that README). Not the
     conventions; through the project's own PR.
   - Useful to anyone → `general/`.
   - Only for twoblinks, and useful without access to its private
     repositories → `twoblinks/`. Internal → the private repository's own
     layer.
   - Always relevant, short → a rule (`<layer>/rules/<topic>.md`). Add
     `paths:` frontmatter if it only matters for certain files.
   - A procedure or longer reference used now and then → a skill
     (`<layer>/skills/<name>/SKILL.md`).
2. Check the content rules in the conventions `README.md` (no secrets, no
   personal data, no unrealized ideas, `general/` must not need access).
3. Prefer editing an existing rule over adding a near-duplicate.
4. In `.conventions/` (outside such a monorepo): create a branch, commit, push, open a PR. Tell the
   user the PR link. Do not push to `main` directly. Check out `main` again
   afterwards: the clone only updates itself while it is on `main` and
   unmodified.
