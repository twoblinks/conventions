---
name: cryptography
description: Choose a public-key algorithm or add a key (TLS, SSH, age and sops, JWT and JOSE, certificates, WireGuard) - post-quantum hybrids, fallbacks where a peer cannot verify ML-DSA, tool versions and settings.
---

# Cryptography

Rule `cryptography` sets the algorithms. This skill says how to get them
in each tool. Hashes and identifiers: skill `identifiers`.

## Order of work

1. **Confidentiality first**: anything recorded now can be decrypted
   later. Encrypted files kept anywhere (secrets in git, backups) and
   key exchange in TLS, SSH and VPNs.
2. **Long-lived signing keys next**: certificate authorities, token
   signing keys, SSH host and login keys. A signature only needs to hold
   while the key is trusted, so short-lived keys can wait.
3. Every key you touch: write down where it is used and how it is
   rotated.

## age and sops

- age 1.3 or later: hybrid recipients `age1pq1…`, identities
  `AGE-SECRET-KEY-PQ-1…`; `age-keygen -pq` (from age 1.4 the default).
- A file cannot have post-quantum and X25519 recipients at once: move all
  recipients of a file together, then re-encrypt (`sops updatekeys`).
- sops 3.12 or later reads hybrid identities. Re-encrypting does not
  protect copies of the old file: rotate the secrets that are still worth
  stealing.
- Keys derived from SSH Ed25519 keys (`ssh-to-age`, sops' SSH key paths)
  are X25519: give each machine a separate age identity file instead.

## TLS

- Key exchange `X25519MLKEM768`, preferred.
- rustls: use the **aws-lc-rs** provider; the ring provider has no ML-KEM.
  With aws-lc-rs, rustls 0.23 prefers `X25519MLKEM768` by default. Check
  the negotiated group in a test (`negotiated_key_exchange_group()`).
- Go: on by default since Go 1.24 (`X25519MLKEM768` in
  `tls.Config.CurvePreferences`).
- OpenSSL 3.5 or later: `X25519MLKEM768` in the groups list.
- Certificates from a public CA: leaf keys P-384 or RSA 3072
  (NixOS `security.acme.defaults.keyType = "ec384"`, cert-manager
  `privateKey.algorithm: ECDSA`, `size: 384`). Browsers are dropping
  P-256 CA keys.
- Private PKI: ML-DSA where every client supports it (rustls with
  aws-lc-rs verifies it), else P-384.

## SSH

- OpenSSH 10.0 or later uses `mlkem768x25519-sha256` by default; keep it
  first in `KexAlgorithms`.
- Keys: `ssh-keygen -t mldsa44-ed25519` (OpenSSH 10.6 or later, name
  `ssh-mldsa44-ed25519`). Host keys need generating by hand or by
  configuration: list them in `HostKey` (NixOS
  `services.openssh.hostKeys`). Put them first with
  `HostKeyAlgorithms ^ssh-mldsa44-ed25519` and
  `PubkeyAcceptedAlgorithms ^ssh-mldsa44-ed25519`.
- Keep a classical key as fallback while a client, server or service is
  older than 10.6 or does not accept ML-DSA keys (GitHub does not yet):
  RSA 3072 or more, not a new Ed25519 key.
- SSHFP records cannot carry ML-DSA host keys yet.

## JWT and JOSE

- ML-DSA in JOSE: RFC 9964 (`ML-DSA-44`, `ML-DSA-65`, `ML-DSA-87`, key
  type `AKP`). Use it only where every verifier accepts it.
- Otherwise ES384 (P-384) or RS256 with an RSA key of at least 3072 bits.
  Not EdDSA or ES256 for new keys.
- Kubernetes service account and OIDC validation accepts ES256/384/512,
  RS256 and PS*, not EdDSA; ML-DSA only behind a feature gate in newer
  releases.
- Rust `jsonwebtoken` has ES384 and RS*, no ML-DSA.
- Verifiers take an explicit list of algorithms and pick the key by
  `kid`; publish the new key before signing with it.

## WireGuard and Tailscale

- WireGuard itself is X25519 only. Add a 256-bit preshared key per peer
  pair (`PresharedKey`), distributed out of band, for post-quantum
  confidentiality.
- Tailscale 1.106 or later adds ML-KEM-768 to the handshake when both
  peers have it (`tailscale status` shows `hybrid-pq`). A self-hosted
  control server must pass each peer's capability version on; check its
  release notes for post-quantum support.
