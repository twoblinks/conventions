# Cryptography

Where we choose the public-key algorithms, use post-quantum ones, as
hybrids with a classical algorithm where the protocol defines one. Before
choosing an algorithm or adding a key, read the skill `cryptography`.

- **Key exchange and encryption to a public key**: ML-KEM, as a hybrid
  (`X25519MLKEM768` in TLS, `mlkem768x25519-sha256` in SSH, age's hybrid
  recipients). Nothing new that uses only X25519, P-256 or finite-field
  Diffie-Hellman.
- **Signatures**: ML-DSA, alone or as a hybrid (`ssh-mldsa44-ed25519`).
  Where the other side cannot verify ML-DSA: P-384 or RSA with at least
  3072 bits. No new Ed25519 or P-256 keys, above all long-lived ones
  (certificate authorities, token signing keys, host and login keys).
- **Hashes and symmetric ciphers** stay: BLAKE3 (rule
  `identifiers-and-hashes`), SHA-256 or larger where a standard prescribes
  it, AES-256-GCM, ChaCha20-Poly1305.
- **Be ready to change algorithms**: verifiers accept an explicit list of
  algorithms, keys have IDs, and every key has a documented way to rotate.

Reason: data recorded today can be decrypted once the classical algorithm
falls, and 256-bit elliptic curves may already be weaker than assumed
(NSA advisory of December 2026).
