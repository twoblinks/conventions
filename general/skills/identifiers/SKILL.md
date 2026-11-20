---
name: identifiers
description: Choose a hash or define a kind of identifier (content address, checksum, cache key, token or key id, any ID with a prefix). BLAKE3, canonical forms, typed prefixes, Crockford Base32.
---

# Identifiers and hashes

## Hashes

Use BLAKE3 wherever we choose the hash: content addresses, checksums,
change detection, cache keys. Use another hash only where a standard or an
existing system prescribes it (JOSE and COSE thumbprints, OCI digests, git,
Nix store paths, TLS), and then the one it prescribes.

- Hash a canonical form of structured data (sorted keys, no insignificant
  whitespace: RFC 8785 for JSON, deterministic encoding for CBOR), so equal
  content gives equal hashes.
- Keep the full 256-bit output. Truncate only with a reason, and say where.
- Not for passwords (use a password hash such as Argon2) and not as a
  replacement for a signature.
- Use the `blake3` library of the language; do not write your own.

## Typed identifiers

Every kind of identifier we define has its own **prefix**:
`<prefix>-<body>`, for example `xyz1-` followed by the body.

- The prefix is short and lowercase: letters for the organisation and the
  kind of thing the identifier refers to, then a **version number**. It is
  cryptic on purpose; the registry says what it means.
- The prefix **pins everything else**: the hash, the canonical form of what
  is hashed, the encoding of the body and its length. None of these is
  written into the identifier. Changing any of them is a new version, so a
  new prefix; a version is never reinterpreted.
- The body is written in **Crockford's Base32**: lowercase, no padding, no
  check symbol; decoders accept either case. A 256-bit hash is 52
  characters, a 128-bit random value 26. Random values come from the
  operating system's random source.
- Readers check the prefix and refuse an unknown one. They do not guess
  the kind from the length.
- Because every identifier starts with a registered prefix, logs can be
  searched for all identifiers of a kind (`grep 'xyz1-'`) or of all kinds
  (one pattern for the organisation's prefix).
- Each organisation keeps a **registry** of its prefixes in one place, and
  no prefix is used for two things. A new kind of identifier is added to the
  registry in the same change that introduces it. A layer of these
  conventions may hold its organisation's registry as a skill.
- Hex or another encoding stays where a standard asks for it (UUIDs,
  existing digests).
