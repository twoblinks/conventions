# Design

## Interfaces first

Module interfaces, and especially APIs, matter more than implementation
details. Discuss them before implementing: propose the interface, wait for
feedback, iterate. Implementation details need less discussion.

Exception: proofs of concept and throwaway spikes. Say that it is one.

## Data storage matters most

How data is stored (schemas, file formats, keys, identifiers) is often
impossible to change later without breaking compatibility or migrating.
Give it more care than interfaces: propose it explicitly, name the
migration story, prefer formats that can be extended.

## Compatibility depends on release state

- **Released** (others depend on it): keep compatibility. Breaking changes
  need a reason, a migration path and a clear note.
- **Unreleased**: optimize for fast iteration. Rename, restructure, delete
  freely. No shims, deprecation paths or compat layers.

If release state is unclear, ask.
