"""Digests of a state, its resource instances and their attributes.

A digest is `tbtd1-` and the 32-byte BLAKE3 hash keyed with
`blake3.derive_key(CONTEXT, passphrase)`. The hashed input is a sequence of
fields, each an 8-byte big-endian length and its bytes: a domain (`state`,
`resource` or `attribute`), the configuration (`Scope`), the address, the
attribute name, then the value as RFC 8785 JSON. So equal values of
different resources or attributes give different digests, and without the
passphrase a digest says nothing about the value.
"""

from __future__ import annotations

import json
from dataclasses import dataclass
from typing import Any

import blake3
import rfc8785

from tofu_sops.ids import digest_id

CONTEXT = "tofu-sops 2026-11 state digest v1"


@dataclass(frozen=True)
class Scope:
    """What a state belongs to: the backend's bucket and key, or the project
    and the tofu directory; and the workspace."""

    fields: tuple[str, ...]


def canonical(value: Any) -> bytes:
    """RFC 8785 JSON of `value`."""
    try:
        return rfc8785.dumps(value)
    except rfc8785.CanonicalizationError:
        # An integer beyond what RFC 8785 allows (2^53): sorted, compact
        # JSON, which is as deterministic for the values a state holds.
        return json.dumps(
            value, sort_keys=True, separators=(",", ":"), ensure_ascii=False
        ).encode()


class Digester:
    """Digests under one key and scope. Holds the derived key, not the
    passphrase; its repr shows neither."""

    def __init__(self, passphrase: str, scope: Scope) -> None:
        self._key = blake3.blake3(
            passphrase.encode(), derive_key_context=CONTEXT
        ).digest()
        self._scope = scope

    def __repr__(self) -> str:
        return "Digester(<redacted>)"

    def _digest(self, *fields: bytes) -> str:
        h = blake3.blake3(key=self._key)
        for f in fields:
            h.update(len(f).to_bytes(8, "big"))
            h.update(f)
        return digest_id(h.digest())

    def _scoped(self, domain: str, *rest: bytes) -> str:
        scope = (s.encode() for s in self._scope.fields)
        return self._digest(domain.encode(), *scope, *rest)

    def state(self, state: Any) -> str:
        return self._scoped("state", canonical(state))

    def resource(self, address: str, attributes: Any) -> str:
        return self._scoped("resource", address.encode(), canonical(attributes))

    def attribute(self, address: str, name: str, value: Any) -> str:
        return self._scoped(
            "attribute", address.encode(), name.encode(), canonical(value)
        )
