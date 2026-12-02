# /// script
# requires-python = ">=3.12"
# ///
"""Checks the licenses of every package in package-lock.json, dev
dependencies too: permissive and weak copyleft only (the rule
`dependencies`). Prints the counts; fails on any other license. Not
local directory packages (`file:` dependencies on a directory, and
npm's links to them), which it takes as the repository's own code; the
packages they depend on are checked like any other.

    python3 licenses.py [--exceptions exceptions.json] package-lock.json

exceptions.json: `{"<name>@<version>": "<SPDX expression>"}` for packages
whose package.json names no license, as their LICENSE files say. By
version, so that an update is looked at again (buildWebUi's
`licenseExceptions`).
"""

import argparse
import json
import re
import sys
from collections import Counter
from pathlib import Path

ALLOWED = {
    "0BSD",
    "Apache-2.0",
    "BlueOak-1.0.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "CC0-1.0",
    "ISC",
    "LGPL-2.1",
    "LGPL-2.1-only",
    "LGPL-2.1-or-later",
    "LGPL-3.0",
    "LGPL-3.0-only",
    "LGPL-3.0-or-later",
    "MIT",
    "MPL-2.0",
    # Fonts: may be bundled with any software; only the font stays OFL.
    "OFL-1.1",
    "Unlicense",
    "Zlib",
}


def allowed(expression: str) -> bool:
    """A small SPDX expression: `OR` needs one allowed side, `AND` both."""
    expression = expression.strip()
    while enclosed(expression):
        expression = expression[1:-1].strip()
    for op, combine in ((" OR ", any), (" AND ", all)):
        parts = split_top(expression, op)
        if len(parts) > 1:
            return combine(allowed(p) for p in parts)
    return expression in ALLOWED


def enclosed(expression: str) -> bool:
    """`(…)` as a whole, not `(a) AND (b)`."""
    if not expression.startswith("("):
        return False
    depth = 0
    for i, c in enumerate(expression):
        depth += {"(": 1, ")": -1}.get(c, 0)
        if depth == 0:
            return i == len(expression) - 1
    return False


def split_top(expression: str, op: str) -> list[str]:
    """Splits at `op` outside parentheses."""
    parts, depth, start = [], 0, 0
    for m in re.finditer(r"\(|\)|" + re.escape(op), expression):
        if m.group() == "(":
            depth += 1
        elif m.group() == ")":
            depth -= 1
        elif depth == 0:
            parts.append(expression[start : m.start()])
            start = m.end()
    return [*parts, expression[start:]]


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Checks the licenses of every package in package-lock.json."
    )
    parser.add_argument("lock", type=Path, help="package-lock.json")
    parser.add_argument(
        "--exceptions",
        type=Path,
        help="JSON: the license of packages that name none, by <name>@<version>",
    )
    args = parser.parse_args()
    lock = json.loads(args.lock.read_text())
    exceptions = json.loads(args.exceptions.read_text()) if args.exceptions else {}
    counts: Counter[str] = Counter()
    bad = []
    for path, package in lock["packages"].items():
        if not path:
            continue  # the project itself
        if package.get("link") or "node_modules/" not in path:
            continue  # a local directory package (`file:`) or a link to one
        name = path.rsplit("node_modules/", 1)[-1]
        key = f"{name}@{package.get('version')}"
        license = package.get("license") or exceptions.get(key)
        if not isinstance(license, str):
            bad.append(f"{key}: no license in package-lock.json ({license!r})")
        elif not allowed(license):
            bad.append(f"{key}: {license}")
        else:
            counts[license] += 1
    for license, n in counts.most_common():
        print(f"{n:5} {license}")
    for line in bad:
        print(f"not allowed: {line}", file=sys.stderr)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
