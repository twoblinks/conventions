# Secrets

Secrets (tokens, keys, passwords, cookies, connection strings) must never
show up in logs, error messages, debug output, panics, status output or
serialized state that is not meant to carry them. Reason: those end up in
files, terminals, chats and bug reports, and a leaked secret is only
contained by its lifetime.

- Keep a secret in a type whose debug and display forms redact it, so that
  a careless `{:?}`, `repr()` or structured log field cannot print it.
  Rust: `secrecy::SecretString` / `SecretBox` (also wiped on drop), never
  `#[derive(Debug)]` on a struct holding a plain secret.
- Log non-secret identifiers instead (`jti`, key id, `sub`); mark
  headers that carry a secret as sensitive where the library supports it.
- When checking a credential, report only whether it is set. Do not print
  its prefix, suffix, length or hash; partial output still exposes material
  or a fingerprint of the secret.
- Read secrets from files or the environment, never from command-line
  arguments (visible in the process list and the shell history).
- Keep secrets and anything else that may be sensitive (search queries,
  user content) out of URLs: access logs, proxies and histories record
  them. Send them in the body; an API call that takes such input is a
  `POST`, also when it only reads.
- Tests may hold fake secrets in plain values; production code paths must
  not depend on that.
