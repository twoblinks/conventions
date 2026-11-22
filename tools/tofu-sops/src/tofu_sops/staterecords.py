"""The records of a state as `tofu state pull` gives it: `tofu.state` and
one `tofu.resource` per resource instance.

No attribute values leave but those an allowlist names per resource type,
and each of them only if it passes `allowed_value`. Everything else is a
keyed digest (`tofu_sops.digests`). Outputs, instances' `private` data and
check results are not read.
"""

from __future__ import annotations

import json
import re
import urllib.parse
from typing import Any

from tofu_sops.digests import Digester
from tofu_sops.queue import Record, Value, now

MAX_VALUE_CHARS = 1024
SECRET_PATTERNS = re.compile(
    r"-----BEGIN"
    # A JWT: three base64url parts, the first a JSON header ("{" is "ey").
    r"|\beyJ[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]*"
    r"|\b(ghp_|github_pat_|glpat-|xox|sk-|AKIA|AGE-SECRET-KEY-)"
)


def has_user_info(text: str) -> bool:
    """Whether `text` is a URL with user info (`scheme://user:pw@host`)."""
    try:
        parts = urllib.parse.urlsplit(text)
    except ValueError:
        return False
    return bool(parts.scheme and parts.netloc and "@" in parts.netloc)


def allowed_value(value: Any) -> bool:
    """Whether an allowlisted value may be recorded: a scalar, not too long,
    matching no secret pattern."""
    if isinstance(value, bool) or value is None:
        return value is not None
    if isinstance(value, int | float):
        return True
    if not isinstance(value, str):
        return False
    return (
        len(value) <= MAX_VALUE_CHARS
        and not SECRET_PATTERNS.search(value)
        and not has_user_info(value)
    )


def sensitive_names(instance: dict[str, Any]) -> set[str]:
    """Top-level attributes that tofu marks sensitive, wholly or in part."""
    names: set[str] = set()
    for path in instance.get("sensitive_attributes") or []:
        steps = path if isinstance(path, list) else [path]
        first = steps[0] if steps else None
        if isinstance(first, dict) and first.get("type") == "get_attr":
            names.add(str(first.get("value")))
        elif isinstance(first, str):
            names.add(first)
    return names


def address(resource: dict[str, Any], instance: dict[str, Any]) -> str:
    """`module.x.hcloud_server.s["k"]`, `data.x.y[0]`."""
    parts = []
    if resource.get("module"):
        parts.append(str(resource["module"]))
    if resource.get("mode") == "data":
        parts.append("data")
    parts.append(f"{resource.get('type')}.{resource.get('name')}")
    addr = ".".join(parts)
    if "index_key" in instance:
        addr += f"[{json.dumps(instance['index_key'])}]"
    return addr


def state_records(
    state: dict[str, Any],
    digester: Digester,
    allowlist: dict[str, list[str]],
    common: dict[str, Value],
) -> list[Record]:
    """`tofu.state`, then its `tofu.resource` records. `common` holds the
    run's id and the configuration's attributes."""
    state_digest = digester.state(state)
    records = [
        Record(
            "tofu.state",
            {
                **common,
                "tofu.state.lineage": str(state.get("lineage", "")),
                "tofu.state.serial": int(state.get("serial", 0)),
                "tofu.state.digest": state_digest,
                "tofu.state.read_at": now(),
            },
        )
    ]
    for resource in state.get("resources") or []:
        if not isinstance(resource, dict):
            continue
        for instance in resource.get("instances") or []:
            if isinstance(instance, dict):
                records.append(
                    resource_record(
                        resource,
                        instance,
                        digester,
                        allowlist,
                        {**common, "tofu.state.digest": state_digest},
                    )
                )
    return records


def resource_record(
    resource: dict[str, Any],
    instance: dict[str, Any],
    digester: Digester,
    allowlist: dict[str, list[str]],
    common: dict[str, Value],
) -> Record:
    """`common` holds the run's id, the configuration's attributes and the
    state's digest."""
    addr = address(resource, instance)
    attributes = instance.get("attributes")
    if not isinstance(attributes, dict):
        attributes = {}
    sensitive = sensitive_names(instance)
    values: dict[str, Any] = {}
    dropped = 0
    for name in allowlist.get(str(resource.get("type")), []):
        if name not in attributes:
            continue
        value = attributes[name]
        if name in sensitive or not allowed_value(value):
            dropped += 1
        else:
            values[name] = value
    return Record(
        "tofu.resource",
        {
            **common,
            "tofu.resource.address": addr,
            "tofu.resource.mode": str(resource.get("mode", "")),
            "tofu.resource.type": str(resource.get("type", "")),
            "tofu.resource.provider": str(resource.get("provider", "")),
            "tofu.resource.digest": digester.resource(addr, attributes),
            "tofu.resource.attribute_digests": json.dumps(
                {
                    name: digester.attribute(addr, name, value)
                    for name, value in sorted(attributes.items())
                },
                separators=(",", ":"),
            ),
            "tofu.resource.values": json.dumps(values, separators=(",", ":")),
            "tofu.resource.values_dropped": dropped,
        },
    )
