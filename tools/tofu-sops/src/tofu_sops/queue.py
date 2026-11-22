"""The local queue of OTLP log requests, and sending it.

`$XDG_STATE_HOME/tofu-sops/events/` (mode 0700): one file per OTLP/HTTP
request (protobuf), written to a temporary name and renamed. Names start
with the time in nanoseconds, so sorting them is oldest first. Requests the
endpoint refused as malformed go to `rejected/`. `status.json` counts what
was dropped and keeps the last success and error.

One sender at a time: `flock` on `.lock`. `status.json` is changed under
`flock` on `.status.lock`, never waited for: a change that does not get the
lock within STATUS_LOCK_SECONDS is skipped.
"""

from __future__ import annotations

import contextlib
import fcntl
import ipaddress
import json
import netrc
import os
import secrets
import time
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Generator, Iterator
from dataclasses import dataclass, field
from datetime import UTC, datetime
from importlib.metadata import PackageNotFoundError, version
from pathlib import Path

MAX_FILE_BYTES = 1024 * 1024
MAX_FILE_RECORDS = 500
MAX_FILES = 10_000
MAX_BYTES = 100 * 1024 * 1024
MAX_AGE_SECONDS = 30 * 24 * 3600
REQUEST_SECONDS = 10
ROUND_SECONDS = 120
STATUS_LOCK_SECONDS = 0.05
SUFFIX = ".otlp"
# What ends a round and keeps the file; other 4xx too, see `send_file`.
REJECTED = (400, 413, 415)

Value = str | int | bool


def tofu_sops_version() -> str:
    try:
        return version("tofu-sops")
    except PackageNotFoundError:
        return "unknown"


@dataclass(frozen=True)
class Record:
    """One OTLP log record: no body, everything in attributes."""

    name: str
    attributes: dict[str, Value]
    time_ns: int = field(default_factory=time.time_ns)


def encode(records: list[Record], host: str) -> bytes:
    """An OTLP ExportLogsServiceRequest with `records`."""
    # Imported here: only recording needs protobuf.
    from opentelemetry.proto.collector.logs.v1.logs_service_pb2 import (  # noqa: PLC0415
        ExportLogsServiceRequest,
    )
    from opentelemetry.proto.common.v1.common_pb2 import (  # noqa: PLC0415
        AnyValue,
        KeyValue,
    )

    def kv(key: str, value: Value) -> KeyValue:
        if isinstance(value, bool):
            return KeyValue(key=key, value=AnyValue(bool_value=value))
        if isinstance(value, int):
            return KeyValue(key=key, value=AnyValue(int_value=value))
        return KeyValue(key=key, value=AnyValue(string_value=value))

    request = ExportLogsServiceRequest()
    resource_logs = request.resource_logs.add()
    resource_logs.resource.attributes.extend(
        [
            kv("service.name", "tofu-sops"),
            kv("service.version", tofu_sops_version()),
            kv("host.name", host),
        ]
    )
    scope_logs = resource_logs.scope_logs.add()
    scope_logs.scope.name = "tofu-sops"
    for r in records:
        log = scope_logs.log_records.add()
        log.time_unix_nano = r.time_ns
        log.observed_time_unix_nano = r.time_ns
        log.event_name = r.name
        log.attributes.extend(
            [kv("event.name", r.name), *(kv(k, v) for k, v in r.attributes.items())]
        )
    return request.SerializeToString()


def default_dir() -> Path:
    base = os.environ.get("XDG_STATE_HOME") or str(Path.home() / ".local/state")
    return Path(base) / "tofu-sops" / "events"


@dataclass
class Status:
    """What `tofu-sops events` shows."""

    queued: int = 0
    queued_bytes: int = 0
    rejected: int = 0
    dropped: int = 0
    last_success: str = ""
    last_error: str = ""
    last_error_at: str = ""


def now() -> str:
    return datetime.now(UTC).isoformat(timespec="milliseconds")


class Queue:
    def __init__(self, path: Path) -> None:
        self.path = path

    @property
    def rejected_dir(self) -> Path:
        return self.path / "rejected"

    def _ensure(self) -> None:
        self.path.mkdir(mode=0o700, parents=True, exist_ok=True)
        self.path.chmod(0o700)

    # Writing.

    def put(self, records: list[Record], host: str) -> int:
        """Queues `records` in as many files as their limits ask for;
        returns the number of records dropped because one alone is too
        large."""
        self._ensure()
        dropped = 0
        for chunk in _chunks(records, MAX_FILE_RECORDS):
            dropped += self._put_sized(chunk, host)
        self.prune()
        if dropped:
            self.count_dropped(dropped)
        return dropped

    def _put_sized(self, records: list[Record], host: str) -> int:
        data = encode(records, host)
        if len(data) <= MAX_FILE_BYTES:
            self._write(data)
            return 0
        if len(records) == 1:
            return 1
        half = len(records) // 2
        return self._put_sized(records[:half], host) + self._put_sized(
            records[half:], host
        )

    def _write(self, data: bytes) -> None:
        name = f"{time.time_ns():020d}-{secrets.token_hex(4)}{SUFFIX}"
        tmp = self.path / f".tmp-{name}"
        fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        try:
            with os.fdopen(fd, "wb") as f:
                f.write(data)
            tmp.rename(self.path / name)
        except BaseException:
            tmp.unlink(missing_ok=True)
            raise

    # Reading.

    def pending(self) -> list[Path]:
        return _files(self.path)

    def prune(self) -> None:
        """Keeps the queue and rejected/ within their limits: the oldest go
        first, counted as dropped."""
        dropped = _prune(self.pending()) + _prune(_files(self.rejected_dir))
        if dropped:
            self.count_dropped(dropped)

    # Status.

    @contextlib.contextmanager
    def _status_lock(self) -> Generator[bool]:
        """Whether this process got the status lock: a few tries without
        blocking, STATUS_LOCK_SECONDS in all."""
        self._ensure()
        with (self.path / ".status.lock").open("a") as f:
            deadline = time.monotonic() + STATUS_LOCK_SECONDS
            while True:
                try:
                    fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    break
                except BlockingIOError:
                    if time.monotonic() >= deadline:
                        yield False
                        return
                    time.sleep(0.01)
            try:
                yield True
            finally:
                fcntl.flock(f, fcntl.LOCK_UN)

    def _read_status(self) -> dict[str, object]:
        try:
            data = json.loads((self.path / "status.json").read_text())
        except (OSError, ValueError):
            return {}
        return data if isinstance(data, dict) else {}

    def _update_status(self, **changes: object) -> None:
        with self._status_lock() as locked:
            if not locked:
                return  # another process changes it; never wait
            data = self._read_status()
            for key, value in changes.items():
                if key == "dropped":
                    old = data.get("dropped")
                    data["dropped"] = (old if isinstance(old, int) else 0) + int(
                        str(value)
                    )
                else:
                    data[key] = value
            tmp = self.path / f".tmp-status-{secrets.token_hex(4)}"
            tmp.write_text(json.dumps(data))
            tmp.rename(self.path / "status.json")

    def note_error(self, text: str) -> None:
        """Keeps `text` as the last error (local only: never sent)."""
        self._update_status(last_error=text[:300], last_error_at=now())

    def count_dropped(self, n: int) -> None:
        self._update_status(dropped=n)

    def status(self) -> Status:
        files = self.pending()
        data = self._read_status()
        sizes = 0
        for f in files:
            with contextlib.suppress(OSError):
                sizes += f.stat().st_size
        dropped = data.get("dropped")
        return Status(
            queued=len(files),
            queued_bytes=sizes,
            rejected=len(_files(self.rejected_dir)),
            dropped=dropped if isinstance(dropped, int) else 0,
            last_success=str(data.get("last_success") or ""),
            last_error=str(data.get("last_error") or ""),
            last_error_at=str(data.get("last_error_at") or ""),
        )

    # Sending.

    @contextlib.contextmanager
    def _send_lock(self) -> Generator[bool]:
        """Whether this process got the sender's lock (not waiting for it)."""
        self._ensure()
        with (self.path / ".lock").open("a") as f:
            try:
                fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                yield False
                return
            try:
                yield True
            finally:
                fcntl.flock(f, fcntl.LOCK_UN)

    def send(self, sender: Sender) -> str:
        """Sends the queue, oldest first, if no other process does.

        Returns 'busy' (another sender holds the lock; it takes these files
        too), 'sent' (the queue was empty when this one let go) or 'stopped'
        (an error ended the round; the files wait for the next one)."""
        deadline = time.monotonic() + ROUND_SECONDS
        for attempt in range(2):
            with self._send_lock() as locked:
                if not locked:
                    return "busy"
                # Files may come while sending: look again until none is left.
                while files := self.pending():
                    if not self._round(files, sender, deadline):
                        return "stopped"
            # A worker may have queued, failed to get the lock and left
            # between the last look and the unlock: try once more.
            if attempt == 0 and not self.pending():
                break
        return "sent"

    def _round(self, files: list[Path], sender: Sender, deadline: float) -> bool:
        """Sends `files`; False when the round ended early."""
        for f in files:
            left = deadline - time.monotonic()
            if left <= 0:
                self._update_status(last_error="time limit", last_error_at=now())
                return False
            try:
                data = f.read_bytes()
            except FileNotFoundError:
                continue  # sent by another sender meanwhile, or pruned
            code, error = sender.post(data, min(REQUEST_SECONDS, left))
            if code is not None and 200 <= code < 300:
                f.unlink(missing_ok=True)
                self._update_status(last_success=now())
                continue
            if code in REJECTED:
                self.rejected_dir.mkdir(mode=0o700, exist_ok=True)
                with contextlib.suppress(FileNotFoundError):
                    f.rename(self.rejected_dir / f.name)
                self._update_status(last_error=error, last_error_at=now())
                continue
            # 3xx (not followed), 401, 403, 404, 429, 5xx, a connection
            # error: the next run tries again.
            self._update_status(last_error=error, last_error_at=now())
            return False
        return True


def _chunks(records: list[Record], size: int) -> Iterator[list[Record]]:
    for i in range(0, len(records), size):
        yield records[i : i + size]


def _files(path: Path) -> list[Path]:
    try:
        return sorted(
            p
            for p in path.iterdir()
            if p.name.endswith(SUFFIX) and not p.name.startswith(".")
        )
    except OSError:
        return []


def _file_age(path: Path, now_ns: int) -> float:
    try:
        born = int(path.name.split("-", 1)[0])
    except ValueError:
        return 0
    return (now_ns - born) / 1e9


def _prune(files: list[Path]) -> int:
    """Removes the oldest of `files` (oldest first) beyond the limits."""
    now_ns = time.time_ns()
    sizes = []
    for f in files:
        try:
            sizes.append(f.stat().st_size)
        except OSError:
            sizes.append(0)
    total, count, dropped = sum(sizes), len(files), 0
    for f, size in zip(files, sizes, strict=True):
        if (
            count <= MAX_FILES
            and total <= MAX_BYTES
            and _file_age(f, now_ns) <= MAX_AGE_SECONDS
        ):
            break
        with contextlib.suppress(FileNotFoundError):
            f.unlink()
            dropped += 1
        total -= size
        count -= 1
    return dropped


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    """A 3xx stays an error: following it would send the request, and its
    token, elsewhere, and its answer would count for the file."""

    def redirect_request(self, *_args: object, **_kwargs: object) -> None:
        return None


def loopback(host: str) -> bool:
    if host.lower() == "localhost":
        return True
    try:
        return ipaddress.ip_address(host).is_loopback
    except ValueError:
        return False


@dataclass(frozen=True)
class Sender:
    """POSTs OTLP requests to the endpoint, with a bearer token from a
    netrc file's entry for its host, if any. Never with a token over plain
    http to a host other than loopback."""

    url: str
    netrc_file: str = ""

    @property
    def token_withheld(self) -> bool:
        """Whether a token would go unencrypted over the network: then
        requests go without one."""
        parts = urllib.parse.urlsplit(self.url)
        return parts.scheme != "https" and not loopback(parts.hostname or "")

    def token(self) -> str | None:
        if not self.netrc_file or self.token_withheld:
            return None
        host = urllib.parse.urlsplit(self.url).hostname or ""
        try:
            entry = netrc.netrc(self.netrc_file).authenticators(host)
        except (OSError, netrc.NetrcParseError):
            return None
        return entry[2] if entry and entry[2] else None

    def post(self, data: bytes, timeout: float) -> tuple[int | None, str]:
        """(status code or None, a description of the error)."""
        headers = {"Content-Type": "application/x-protobuf"}
        token = self.token()
        if token:
            headers["Authorization"] = f"Bearer {token}"
        request = urllib.request.Request(  # noqa: S310 (the configured endpoint)
            self.url, data=data, headers=headers, method="POST"
        )
        # The endpoint, not a proxy of the environment: it is typically local.
        opener = urllib.request.build_opener(
            urllib.request.ProxyHandler({}), _NoRedirect()
        )
        try:
            with opener.open(request, timeout=timeout) as response:
                return response.status, ""
        except urllib.error.HTTPError as e:
            return e.code, f"HTTP {e.code} {e.reason}"
        except OSError as e:  # URLError and TimeoutError too
            reason = getattr(e, "reason", e)
            return None, f"connection: {reason}"
