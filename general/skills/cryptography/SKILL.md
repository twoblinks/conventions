---
name: cryptography
description: Choose a public-key algorithm or add a key (TLS, SSH, age and sops, JWT and JOSE, certificates, WireGuard) - post-quantum hybrids, fallbacks where a peer cannot verify ML-DSA, tool versions and settings.
---

# Cryptography

Rule `cryptography` sets the algorithms. This skill says how to get them
in each tool. Hashes and identifiers: skill `identifiers`.

## Algorithms

| Use | Choose | Fallback | Not for new keys |
|---|---|---|---|
| Key exchange, encryption to a public key | ML-KEM-768 hybrid (`X25519MLKEM768`, `mlkem768x25519-sha256`, age `age1pq1…`) | – | X25519, P-256 or finite-field Diffie-Hellman alone |
| Signatures | ML-DSA, alone or hybrid (`ssh-mldsa44-ed25519`) | P-384, RSA ≥ 3072 | Ed25519, P-256 alone |
| Hashes | BLAKE3 (skill `identifiers`); SHA-256 or larger where prescribed | | |
| Symmetric | AES-256-GCM, ChaCha20-Poly1305 | | |

Where a tool offers only a classical algorithm (Nix binary cache
signatures, NATS nkeys, WireGuard, Web Push), use it and record the key
in the project's inventory with how it is rotated.

## Order of work

1. **Confidentiality first**: anything recorded now can be decrypted
   later. Encrypted files kept anywhere (secrets in git, backups) and key
   exchange in TLS, SSH and VPNs.
2. **Long-lived signing keys next**: certificate authorities, token
   signing keys, SSH host and login keys. A signature only needs to hold
   while the key is trusted, so short-lived keys can wait.
3. Verifiers take an explicit list of algorithms and pick keys by ID, so
   a key can be replaced without a code change.

## age and sops

- age 1.3 or later: hybrid recipients `age1pq1…`, identities
  `AGE-SECRET-KEY-PQ-1…`; `age-keygen -pq` (the default from age 1.4).
- age will not mix post-quantum and X25519 recipients in one encryption.
  sops would, but any X25519 recipient left in a file exposes its data
  key: move all recipients of a file together.
- sops 3.12 or later reads hybrid identities. Check every reader too
  (sops-nix, Flux, libraries such as the Rust `age` crate).
- `sops updatekeys` only re-encrypts the file's data key to the new
  recipients; whoever holds an old copy and breaks X25519 gets the data
  key, which also decrypts later versions. After it, run `sops rotate -i`
  (a new data key), then replace the secret values that are still worth
  stealing.
- Keys derived from SSH Ed25519 keys (`ssh-to-age`, sops' SSH key paths)
  are X25519: give each machine an age identity file instead.

## TLS

- Key exchange `X25519MLKEM768`, preferred.
- rustls: use the **aws-lc-rs** provider; the ring provider has no ML-KEM.
  With aws-lc-rs, rustls 0.23 prefers `X25519MLKEM768` by default. Switch
  every crate that selects a provider (`rustls`, `tokio-rustls`, `rcgen`,
  `reqwest`, `kube`, `async-nats`, `tokio-postgres-rustls`, ...) and check
  the negotiated group in a test (`negotiated_key_exchange_group()`).
- Go 1.24 or later and OpenSSL 3.5 or later offer `X25519MLKEM768` by
  default.
- Certificates from a public CA: leaf keys P-384 or RSA 3072 (NixOS
  `security.acme.defaults.keyType = "ec384"`, cert-manager
  `privateKey: { algorithm: ECDSA, size: 384 }`): their defaults are
  P-256 (NixOS) and RSA 2048 (cert-manager).
- Private PKI: ML-DSA where every client verifies it (rustls 0.23.44 or
  later with aws-lc-rs), else P-384.

## SSH

- OpenSSH 10.0 or later uses `mlkem768x25519-sha256` by default; keep it
  first in `KexAlgorithms`.
- Keys: `ssh-keygen -t mldsa44-ed25519` (OpenSSH 10.6 or later, name
  `ssh-mldsa44-ed25519`).
- Servers: add the host key to `HostKey`. NixOS generates only what
  `services.openssh.hostKeys` lists, so add it there (and to initrd SSH).
- Clients choose: put `ssh-mldsa44-ed25519` first in `HostKeyAlgorithms`
  and `PubkeyAcceptedAlgorithms` in `ssh_config` (NixOS `programs.ssh`),
  and list the ML-DSA `IdentityFile` first.
- Keep a classical key while a client, server or service is older than
  10.6 or does not accept ML-DSA keys (GitHub does not yet): RSA 3072 or
  more, not a new Ed25519 key.

## JWT and JOSE

- ML-DSA in JOSE: RFC 9964 (`ML-DSA-44`, `ML-DSA-65`, `ML-DSA-87`, key
  type `AKP`). Use it only where every verifier accepts it.
- Otherwise ES384, or RS256/RS384 with an RSA key of at least 3072 bits.
- Kubernetes: OIDC tokens may be RS256/384/512, ES256/384/512 or
  PS256/384/512; service account key files allow RS256 for RSA keys and
  ES256/384/512 for EC keys. Neither accepts EdDSA.
- Rust `jsonwebtoken` has ES384 and RS*/PS*, no ML-DSA.
- Publish a new key in the JWKS before signing with it.

## WireGuard and Tailscale

- WireGuard itself is X25519 only. Add a 256-bit preshared key per peer
  pair (`PresharedKey`), distributed out of band, for post-quantum
  confidentiality.
- Tailscale 1.106 or later adds ML-KEM-768 to the peer-to-peer handshake
  when both peers have it. A self-hosted control server must pass each
  peer's capability version on; check its release notes. Still classical:
  the control connection, the signatures of Tailscale's lock feature (node
  key signing) and `tailscale cert`.
