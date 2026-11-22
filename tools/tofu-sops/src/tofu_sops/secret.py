"""A secret value whose repr and str never show it."""

from __future__ import annotations


class Passphrase:
    """The state passphrase, or another secret; its repr and str never show
    the value."""

    def __init__(self, value: str) -> None:
        self._value = value

    def reveal(self) -> str:
        return self._value

    def __repr__(self) -> str:
        return "Passphrase(<redacted>)"

    __str__ = __repr__
