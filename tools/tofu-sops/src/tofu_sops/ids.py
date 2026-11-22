"""Typed identifiers: a registered prefix, then Crockford Base32 (lowercase,
no padding) of the body.

- `tbtf1-`: a run of tofu that tofu-sops started; 128 random bits.
- `tbtd1-`: a digest of a state, a resource instance or one of its
  attributes; the 32-byte keyed BLAKE3 hash of `tofu_sops.digests`.
"""

from __future__ import annotations

import base64
import secrets

RUN_PREFIX = "tbtf1-"
DIGEST_PREFIX = "tbtd1-"

# RFC 4648 Base32 and Crockford's use the same bit order; only the
# alphabet differs.
_RFC4648 = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"
_CROCKFORD = "0123456789abcdefghjkmnpqrstvwxyz"
_TO_CROCKFORD = str.maketrans(_RFC4648, _CROCKFORD)


def crockford(data: bytes) -> str:
    """Crockford Base32 of `data`: lowercase, no padding."""
    return base64.b32encode(data).decode().rstrip("=").translate(_TO_CROCKFORD)


def new_run_id() -> str:
    return RUN_PREFIX + crockford(secrets.token_bytes(16))


def digest_id(digest: bytes) -> str:
    if len(digest) != 32:
        raise ValueError("a tbtd1- digest is 32 bytes")
    return DIGEST_PREFIX + crockford(digest)
