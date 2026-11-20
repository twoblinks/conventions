"""A remote state: its settings in tofu-sops.toml, and for the s3 backend
its object, its lock and snapshots of it.

`<tofu dir>/tofu-sops.toml` may have a `[state]` table:

    [state]
    # Set for tofu from the sops file (--secrets-file): variable = key there.
    sops_env = { AWS_ACCESS_KEY_ID = "tofu_state_access_key_id" }
    # s3 backend: after a command, a copy of a state not copied yet.
    history = "history/"

Which backend a configuration uses, and its bucket and key, come from what
`tofu init` recorded in `<tofu dir>/.terraform/terraform.tfstate`.
"""

from __future__ import annotations

import json
import os
import tomllib
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path
from typing import Any

from tofu_sops.credentials import CONFIG_FILE, ConfigError

# What `tofu init` records about the backend (no state: that is elsewhere).
BACKEND_FILE = Path(".terraform/terraform.tfstate")
LOCK_SUFFIX = ".tflock"


@dataclass(frozen=True)
class StateConfig:
    """The `[state]` table of tofu-sops.toml."""

    sops_env: dict[str, str] = field(default_factory=dict)
    history: str = ""

    @classmethod
    def load(cls, tofu_dir: Path) -> StateConfig:
        path = tofu_dir / CONFIG_FILE
        if not path.exists():
            return cls()
        try:
            section = tomllib.loads(path.read_text()).get("state", {})
        except tomllib.TOMLDecodeError as e:
            raise ConfigError(f"{path}: {e}") from e
        if not isinstance(section, dict):
            raise ConfigError(f"{path}: [state] must be a table.")
        unknown = set(section) - {"sops_env", "history"}
        if unknown:
            raise ConfigError(f"{path}: [state]: unknown {', '.join(sorted(unknown))}.")
        sops_env = section.get("sops_env", {})
        if not isinstance(sops_env, dict) or not all(
            isinstance(k, str) and isinstance(v, str) and v for k, v in sops_env.items()
        ):
            raise ConfigError(
                f"{path}: [state] `sops_env` maps variable names to keys "
                "of the sops file."
            )
        history = section.get("history", "")
        if not isinstance(history, str) or (
            history and (history.startswith("/") or not history.endswith("/"))
        ):
            raise ConfigError(
                f"{path}: [state] `history` must be a key prefix ending in / "
                'such as "history/".'
            )
        return cls(sops_env=dict(sops_env), history=history)

    @property
    def remote(self) -> bool:
        """Whether the table expects a remote backend."""
        return bool(self.sops_env or self.history)


def backend_type(tofu_dir: Path) -> str:
    """The backend `tofu init` set up: 'local' if none (or not initialized)."""
    data = read_backend_file(tofu_dir)
    backend = data.get("backend") if data else None
    if isinstance(backend, dict) and isinstance(backend.get("type"), str):
        return backend["type"]
    return "local"


def read_backend_file(tofu_dir: Path) -> dict[str, Any] | None:
    try:
        data = json.loads((tofu_dir / BACKEND_FILE).read_text())
    except (OSError, ValueError):
        return None
    return data if isinstance(data, dict) else None


def workspace(tofu_dir: Path) -> str:
    """The selected workspace, as tofu chooses it."""
    if os.environ.get("TF_WORKSPACE"):
        return os.environ["TF_WORKSPACE"]
    try:
        return (tofu_dir / ".terraform/environment").read_text().strip() or "default"
    except OSError:
        return "default"


@dataclass(frozen=True)
class S3State:
    """The state object of an s3 backend."""

    bucket: str
    key: str
    region: str
    endpoint: str | None
    path_style: bool

    @property
    def url(self) -> str:
        where = f" at {self.endpoint}" if self.endpoint else ""
        return f"s3://{self.bucket}/{self.key}{where}"

    @classmethod
    def load(cls, tofu_dir: Path) -> S3State | None:
        """The state object, if the backend is s3; None otherwise."""
        data = read_backend_file(tofu_dir)
        backend = data.get("backend") if data else None
        if not isinstance(backend, dict) or backend.get("type") != "s3":
            return None
        conf = backend.get("config") or {}
        key = conf.get("key") or ""
        ws = workspace(tofu_dir)
        if ws != "default":
            prefix = conf.get("workspace_key_prefix") or "env:"
            key = f"{prefix}/{ws}/{key}"
        endpoints = conf.get("endpoints") or {}
        endpoint = (
            endpoints.get("s3") if isinstance(endpoints, dict) else None
        ) or conf.get("endpoint")
        return cls(
            bucket=conf.get("bucket") or "",
            key=key,
            region=conf.get("region") or "us-east-1",
            endpoint=endpoint or None,
            path_style=bool(conf.get("use_path_style") or conf.get("force_path_style")),
        )

    def client(self, env: dict[str, str]) -> Any:
        """An S3 client with the credentials in `env` (the ones tofu gets)."""
        # Imported here: only the s3 backend needs it.
        import boto3  # noqa: PLC0415
        from botocore.config import Config  # noqa: PLC0415

        return boto3.client(
            "s3",
            region_name=self.region,
            endpoint_url=self.endpoint,
            aws_access_key_id=env.get("AWS_ACCESS_KEY_ID") or None,
            aws_secret_access_key=env.get("AWS_SECRET_ACCESS_KEY") or None,
            aws_session_token=env.get("AWS_SESSION_TOKEN") or None,
            config=Config(
                s3={"addressing_style": "path" if self.path_style else "auto"},
                # S3-compatible stores do not all take the newer checksums.
                request_checksum_calculation="when_required",
                response_checksum_validation="when_required",
            ),
        )

    def etag(self, client: Any) -> str | None:
        """The state object's ETag, None if there is no state yet."""
        from botocore.exceptions import ClientError  # noqa: PLC0415

        try:
            return client.head_object(Bucket=self.bucket, Key=self.key)["ETag"]
        except ClientError as e:
            if e.response.get("Error", {}).get("Code") in ("404", "NoSuchKey"):
                return None
            raise

    def lock(self, client: Any) -> dict[str, Any] | None:
        """The lock tofu holds (its lock info), None if there is none."""
        from botocore.exceptions import ClientError  # noqa: PLC0415

        try:
            body = client.get_object(Bucket=self.bucket, Key=self.key + LOCK_SUFFIX)[
                "Body"
            ].read()
        except ClientError as e:
            if e.response.get("Error", {}).get("Code") in ("404", "NoSuchKey"):
                return None
            raise
        try:
            info = json.loads(body)
        except ValueError:
            return {}
        return info if isinstance(info, dict) else {}

    def snapshot(self, client: Any, prefix: str, etag: str) -> str | None:
        """Copies the state, if it is still `etag`, to
        `<prefix><key>.<time>.<etag prefix>` in the same bucket (server side:
        it stays encrypted). Returns the new key, or None if the state changed
        again meanwhile."""
        from botocore.exceptions import ClientError  # noqa: PLC0415

        stamp = datetime.now(UTC).strftime("%Y%m%dT%H%M%SZ")
        target = f"{prefix}{self.key}.{stamp}.{etag.strip('"')[:8]}"
        try:
            client.copy_object(
                Bucket=self.bucket,
                Key=target,
                CopySource={"Bucket": self.bucket, "Key": self.key},
                CopySourceIfMatch=etag,
            )
        except ClientError as e:
            if e.response.get("Error", {}).get("Code") in (
                "PreconditionFailed",
                "412",
            ):
                return None
            raise
        return target

    def snapshots(self, client: Any, prefix: str) -> list[dict[str, Any]]:
        """The snapshots (Key, ETag, LastModified), oldest first by the time
        the store wrote them, not by their names."""
        objects: list[dict[str, Any]] = []
        paginator = client.get_paginator("list_objects_v2")
        for page in paginator.paginate(
            Bucket=self.bucket, Prefix=f"{prefix}{self.key}."
        ):
            objects.extend(page.get("Contents", []))
        return sorted(objects, key=lambda o: o["LastModified"])


def describe_lock(info: dict[str, Any]) -> str:
    """Who holds a lock, for what, since when."""
    who = info.get("Who") or "someone"
    operation = info.get("Operation") or "an operation"
    created = info.get("Created") or "an unknown time"
    lock_id = info.get("ID") or "?"
    return f"held by {who} ({operation}) since {created}, ID {lock_id}"
