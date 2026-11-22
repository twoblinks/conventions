"""Recording runs and states (`[events]`): what is recorded, that no secret
gets into the queue, that recording never blocks or fails tofu, the queue's
limits, sending and its lock. Against real sops, age and git, a fake `tofu`
(and the real one for `tofu state pull` of an encrypted state), and a local
HTTP server as the endpoint."""

from __future__ import annotations

import fcntl
import http.server
import io
import json
import os
import shutil
import socket
import stat
import subprocess
import sys
import threading
import time
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import pytest
from opentelemetry.proto.collector.logs.v1.logs_service_pb2 import (
    ExportLogsServiceRequest,
)

from tofu_sops import cli, events, queue, worker
from tofu_sops.digests import Digester, Scope
from tofu_sops.events import clean_url, redact_args
from tofu_sops.ids import crockford, new_run_id
from tofu_sops.queue import Queue, Record, Sender
from tofu_sops.staterecords import allowed_value

REAL_TOFU = shutil.which("tofu")

needs_tools = pytest.mark.skipif(
    not all(shutil.which(t) for t in ("sops", "age-keygen", "git")),
    reason="needs sops, age and git",
)

# Records its arguments; `version -json` and `state pull` answer like tofu
# (the latter with pulled.json next to bin/, if it exists: the worker runs
# it without the test's variables). Exits with EXIT.
FAKE_TOFU = """#!/bin/sh
case "$1" in -chdir=*) shift ;; esac
printf '%s\\n' "$*" >> "$RECORD"
if [ "$1" = version ]; then
    printf '{"terraform_version": "1.99.0"}'
    exit 0
fi
if [ "$1 $2" = "state pull" ]; then
    pulled="$(dirname "$0")/../pulled.json"
    if [ -f "$pulled" ]; then cat "$pulled"; fi
    exit 0
fi
if [ -n "$SLEEP" ]; then sleep "$SLEEP"; fi
exit "${EXIT:-0}"
"""

SECRETS = {
    "passphrase": "",  # filled in from sops
    "var": "s3cr3t-var-value-1111",
    "backend": "s3cr3t-backend-value-2222",
    "sensitive": "s3cr3t-sensitive-3333",
    "token": "ghp_s3cr3tTokenValue4444",
    "shared": "s3cr3t-shared-5555",
    "output": "s3cr3t-output-6666",
    "private": "s3cr3t-private-7777",
    "origin": "s3cr3t-origin-8888",
    "import": "s3cr3t-import-id-9999",
}


def git(repo: Path, *args: str) -> None:
    subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True)


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


EVENTS_TOML = """[events]
otlp_logs_url = "{url}"

[events.attributes]
test_server = ["name", "token", "password", "list", "long"]
"""


@pytest.fixture
def repo(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    """A git repository with a passphrase in sops, [events] in tofu/ to an
    endpoint where nothing listens, a fake tofu, and its own queue."""
    key = tmp_path / "age.txt"
    subprocess.run(["age-keygen", "-o", str(key)], check=True, capture_output=True)
    public = subprocess.run(
        ["age-keygen", "-y", str(key)], check=True, capture_output=True, text=True
    ).stdout.strip()
    repo = tmp_path / "repo"
    (repo / "tofu").mkdir(parents=True)
    (repo / ".sops.yaml").write_text(
        f"creation_rules:\n  - path_regex: secrets/admin\\.yaml$\n    age: {public}\n"
    )
    git(repo, "init", "-q", "-b", "main")
    git(repo, "add", ".")
    git(repo, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "init")
    git(
        repo,
        "remote",
        "add",
        "origin",
        f"https://user:{SECRETS['origin']}@example.com/org/repo.git?t=1#x",
    )
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    tofu = bin_dir / "tofu"
    tofu.write_text(FAKE_TOFU)
    tofu.chmod(tofu.stat().st_mode | stat.S_IEXEC)
    monkeypatch.setenv("PATH", f"{bin_dir}{os.pathsep}{os.environ['PATH']}")
    monkeypatch.setenv("SOPS_AGE_KEY_FILE", str(key))
    monkeypatch.setenv("RECORD", str(tmp_path / "record"))
    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.setenv("XDG_STATE_HOME", str(tmp_path / "state"))
    for var in ("EXIT", "SLEEP", "TOFU_SOPS_EVENTS", "TF_WORKSPACE"):
        monkeypatch.delenv(var, raising=False)
    monkeypatch.chdir(repo)
    events.tofu_version.cache_clear()
    (repo / "tofu/tofu-sops.toml").write_text(
        EVENTS_TOML.format(url=f"http://127.0.0.1:{free_port()}/v1/logs")
    )
    assert cli.main(["setup"]) == 0
    return repo


def queue_dir(repo: Path) -> Path:
    return repo.parent / "state/tofu-sops/events"


def queued(repo: Path) -> list[Path]:
    return Queue(queue_dir(repo)).pending()


def decode(data: bytes) -> list[dict[str, Any]]:
    """The records of an OTLP request: their attributes, `event.name` too."""
    request = ExportLogsServiceRequest()
    request.ParseFromString(data)
    out = []
    for rl in request.resource_logs:
        resource = {kv.key: kv.value.string_value for kv in rl.resource.attributes}
        assert resource["service.name"] == "tofu-sops"
        assert resource["host.name"]
        for sl in rl.scope_logs:
            for log in sl.log_records:
                assert not log.HasField("body")
                attrs: dict[str, Any] = {}
                for kv in log.attributes:
                    field = kv.value.WhichOneof("value")
                    assert field is not None
                    attrs[kv.key] = getattr(kv.value, field)
                assert attrs["event.name"] == log.event_name
                out.append(attrs)
    return out


def records(repo: Path, name: str | None = None) -> list[dict[str, Any]]:
    out = [r for f in queued(repo) for r in decode(f.read_bytes())]
    return [r for r in out if name is None or r["event.name"] == name]


def wait_for(predicate: Any, seconds: float = 30) -> None:
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.1)
    raise AssertionError("timed out")


def no_worker_left(repo: Path) -> bool:
    """Whether no worker holds the sender's lock any more."""
    lock = queue_dir(repo) / ".lock"
    if not lock.exists():
        return True
    with lock.open("a") as f:
        try:
            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return False
        fcntl.flock(f, fcntl.LOCK_UN)
        return True


# Identifiers.


def test_crockford_base32() -> None:
    assert crockford(bytes([0, 0])) == "0000"
    assert crockford(bytes([0xFF, 0xFF])) == "zzzg"
    run_id = new_run_id()
    assert run_id.startswith("tbtf1-")
    assert len(run_id) == len("tbtf1-") + 26
    assert set(run_id[6:]) <= set("0123456789abcdefghjkmnpqrstvwxyz")


# Arguments.


@pytest.mark.parametrize(
    ("args", "expected"),
    [
        (
            ["apply", "-auto-approve", "-var=a=b", "-var", "a=b", "-target=x.y"],
            [
                "apply",
                "-auto-approve",
                "-var=<redacted>",
                "-var",
                "<redacted>",
                "-target=x.y",
            ],
        ),
        (
            ["plan", "-target", 'module.m.t.n["k"]', "-out", "plan.bin"],
            ["plan", "-target", 'module.m.t.n["k"]', "-out", "plan.bin"],
        ),
        (
            ["plan", "-replace=a.b", "-var-file=x.tfvars", "-lock-timeout=5s"],
            ["plan", "-replace=a.b", "-var-file=x.tfvars", "-lock-timeout=5s"],
        ),
        (
            ["apply", "-parallelism=3", "-state=s", "-refresh-only", "-destroy"],
            ["apply", "-parallelism=3", "-state=s", "-refresh-only", "-destroy"],
        ),
        (
            [
                "init",
                "-upgrade",
                "-backend-config=password=x",
                "-backend-config",
                "k=v",
            ],
            [
                "init",
                "-upgrade",
                "-backend-config=<redacted>",
                "-backend-config",
                "<redacted>",
            ],
        ),
        (["init", "-lock=false"], ["init", "-lock=false"]),
        (
            ["plan", "-input=true", "-refresh=false", "-no-color=false"],
            ["plan", "-input=true", "-refresh=false", "-no-color=false"],
        ),
        # Only true and false, and only for boolean flags.
        (
            ["plan", "-input=yes", "-var-file=true"],
            ["plan", "-input=<redacted>", "-var-file=true"],
        ),
        (["plan", "-unknown=false"], ["plan", "<redacted>"]),
        # Global options before the subcommand; -chdir's value redacted.
        (
            ["-chdir=secret-dir", "apply", "-target", "a.b"],
            ["-chdir=<redacted>", "apply", "-target", "a.b"],
        ),
        (["-help", "plan"], ["-help", "plan"]),
        (["-version"], ["-version"]),
        # Flags with their value in the next argument.
        (
            ["plan", "-exclude", "a.b", "-replace", "c.d", "-var", "k=v"],
            ["plan", "-exclude", "a.b", "-replace", "c.d", "-var", "<redacted>"],
        ),
        (
            ["plan", "-var-file", "x.tfvars", "-lock-timeout", "5s"],
            ["plan", "-var-file", "x.tfvars", "-lock-timeout", "5s"],
        ),
        (
            ["apply", "-parallelism", "3", "-state", "s", "-state-out", "o"],
            ["apply", "-parallelism", "3", "-state", "s", "-state-out", "<redacted>"],
        ),
        (
            ["apply", "-backup", "b", "-out", "p"],
            ["apply", "-backup", "<redacted>", "-out", "p"],
        ),
        (
            ["plan", "-generate-config-out", "g.tf", "-exclude=a.b"],
            ["plan", "-generate-config-out", "<redacted>", "-exclude=a.b"],
        ),
        # A kept value that looks like a secret.
        (["plan", "-target", "ghp_abc"], ["plan", "-target", "<redacted>"]),
        (
            ["import", "-var", "a=b", "a.b", "the-id"],
            ["import", "-var", "<redacted>", "a.b", "<redacted>"],
        ),
        (["state", "mv", "a.b", "a.c"], ["state", "mv", "a.b", "a.c"]),
        (["state", "rm", "a.b", 'c.d["x"]'], ["state", "rm", "a.b", 'c.d["x"]']),
        # After an unknown flag of an address command, nothing is kept: the
        # flag may take a value.
        (
            ["state", "rm", "-newflag", "s3cret", "a.b"],
            ["state", "rm", "-newflag", "<redacted>", "<redacted>"],
        ),
        (
            ["import", "-newflag", "s3cret", "addr", "id"],
            ["import", "-newflag", "<redacted>", "<redacted>", "<redacted>"],
        ),
        (
            ["state", "mv", "-dry-run", "-lock=false", "a.b", "a.c"],
            ["state", "mv", "-dry-run", "-lock=false", "a.b", "a.c"],
        ),
        (["taint", "-allow-missing", "a.b"], ["taint", "-allow-missing", "a.b"]),
        (["taint", "a.b"], ["taint", "a.b"]),
        (["untaint", "a.b"], ["untaint", "a.b"]),
        (["output", "name"], ["output", "<redacted>"]),
        (["state", "show", "a.b"], ["state", "show", "<redacted>"]),
        (["Secret!"], ["<redacted>"]),
        (["apply", "-sk-abcdef"], ["apply", "<redacted>"]),
        (["apply", "-target=ghp_abc"], ["apply", "-target=<redacted>"]),
    ],
)
def test_argument_allowlist(args: list[str], expected: list[str]) -> None:
    assert redact_args(args) == expected


def test_command_and_state_changing_runs() -> None:
    assert events.command_of(["state", "rm", "x"]) == ("state rm", 2)
    assert events.command_of(["apply"]) == ("apply", 1)
    assert events.command_of(["-chdir=x", "state", "rm", "a"]) == ("state rm", 3)
    assert events.changes_state(["-chdir=x", "apply"])
    assert events.changes_state(["-chdir=x", "init", "-migrate-state=true"])
    for args in (
        ["apply"],
        ["destroy"],
        ["import", "a", "b"],
        ["refresh"],
        ["taint", "a"],
        ["untaint", "a"],
        ["state", "mv", "a", "b"],
        ["state", "rm", "a"],
        ["state", "push", "f"],
        ["state", "replace-provider", "a", "b"],
        ["init", "-migrate-state"],
    ):
        assert events.changes_state(args), args
    for args in (["plan"], ["init"], ["output"], ["state", "list"], ["check"]):
        assert not events.changes_state(args), args


def test_urls_lose_user_info_query_and_fragment() -> None:
    assert (
        clean_url("https://u:tok@example.com:8443/o/r.git?x=1#f")
        == "https://example.com:8443/o/r.git"
    )
    assert clean_url("git@example.com:o/r.git") == "example.com:o/r.git"
    assert clean_url("/local/path") == "/local/path"


def test_a_bad_origin_drops_only_the_origin() -> None:
    attrs = events.vcs_attributes(
        {
            "commit": "abc",
            "dirty": "",
            "branch": "main",
            "origin": "https://example.com:notaport/x",
        }
    )
    assert attrs == {"vcs.commit": "abc", "vcs.dirty": False, "vcs.branch": "main"}


# Digests and values.


def test_digests_are_keyed_and_scoped() -> None:
    a = Digester("pass-a", Scope(("s3", "bucket", "key", "default")))
    b = Digester("pass-b", Scope(("s3", "bucket", "key", "default")))
    other = Digester("pass-a", Scope(("s3", "bucket", "other", "default")))
    value = "same"
    d = a.attribute("t.x", "name", value)
    assert d.startswith("tbtd1-")
    assert len(d) == len("tbtd1-") + 52
    assert d == a.attribute("t.x", "name", value)
    assert d != a.attribute("t.y", "name", value)
    assert d != a.attribute("t.x", "other", value)
    assert d != b.attribute("t.x", "name", value)
    assert d != other.attribute("t.x", "name", value)
    # Field boundaries matter: no two splits of the same bytes collide.
    assert a.attribute("t.xn", "ame", value) != d
    # Canonical JSON: key order does not matter.
    assert a.resource("t.x", {"a": 1, "b": 2}) == a.resource("t.x", {"b": 2, "a": 1})
    assert repr(a) == "Digester(<redacted>)"
    assert a.attribute("t.x", "n", 2**60).startswith("tbtd1-")


def test_allowed_values() -> None:
    assert allowed_value("cx22")
    assert allowed_value(3)
    assert allowed_value(True)
    for bad in (
        None,
        [1],
        {"a": 1},
        "x" * 1025,
        "-----BEGIN OPENSSH PRIVATE KEY-----",
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.c2ln",
        "ghp_abc",
        "github_pat_abc",
        "glpat-abc",
        "xoxb-1",
        "sk-abc",
        "AKIAABCDEFGH",
        "AGE-SECRET-KEY-1ABC",
        "https://user:pw@example.com/",
    ):
        assert not allowed_value(bad), bad


# The queue.


def record_list(n: int, size: int = 10) -> list[Record]:
    return [Record("tofu.test", {"i": i, "pad": "x" * size}) for i in range(n)]


def test_files_hold_at_most_500_records(tmp_path: Path) -> None:
    q = Queue(tmp_path / "q")
    q.put(record_list(1201), "host")
    files = q.pending()
    assert [len(decode(f.read_bytes())) for f in files] == [500, 500, 201]
    assert stat.S_IMODE(q.path.stat().st_mode) == 0o700


def test_files_hold_at_most_the_byte_limit(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setattr(queue, "MAX_FILE_BYTES", 4000)
    q = Queue(tmp_path / "q")
    q.put([*record_list(20, 500), Record("big", {"pad": "x" * 5000})], "host")
    files = q.pending()
    assert len(files) > 1
    assert all(f.stat().st_size <= 4000 for f in files)
    assert sum(len(decode(f.read_bytes())) for f in files) == 20
    assert q.status().dropped == 1  # alone above the limit


def test_the_oldest_files_go_beyond_the_limits(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    q = Queue(tmp_path / "q")
    monkeypatch.setattr(queue, "MAX_FILES", 3)
    for i in range(5):
        q.put([Record("r", {"i": i})], "host")
    kept = [decode(f.read_bytes())[0]["i"] for f in q.pending()]
    assert kept == [2, 3, 4]
    assert q.status().dropped == 2

    monkeypatch.setattr(queue, "MAX_FILES", 100)
    monkeypatch.setattr(queue, "MAX_BYTES", 2 * q.pending()[0].stat().st_size)
    q.put([Record("r", {"i": 5})], "host")
    assert [decode(f.read_bytes())[0]["i"] for f in q.pending()] == [4, 5]

    # Older than 30 days, by the time in its name.
    monkeypatch.setattr(queue, "MAX_BYTES", 10**9)
    old = q.pending()[0]
    born = int(old.name.split("-")[0]) - 31 * 24 * 3600 * 10**9
    old.rename(old.with_name(f"{born:020d}-{old.name.split('-', 1)[1]}"))
    q.prune()
    assert [decode(f.read_bytes())[0]["i"] for f in q.pending()] == [5]
    assert q.status().dropped == 5


class Endpoint:
    """A local OTLP endpoint answering with the next of `codes` (the last one
    from then on)."""

    def __init__(self, codes: list[int]) -> None:
        self.codes = codes
        self.location = ""
        self.bodies: list[bytes] = []
        self.headers: list[dict[str, str]] = []
        endpoint = self

        class Handler(http.server.BaseHTTPRequestHandler):
            def do_POST(self) -> None:
                body = self.rfile.read(int(self.headers["Content-Length"]))
                endpoint.bodies.append(body)
                endpoint.headers.append(dict(self.headers))
                code = (
                    endpoint.codes.pop(0)
                    if len(endpoint.codes) > 1
                    else endpoint.codes[0]
                )
                self.send_response(code)
                if endpoint.location:
                    self.send_header("Location", endpoint.location)
                self.send_header("Content-Length", "0")
                self.end_headers()

            def log_message(self, format: str, *args: Any) -> None:
                pass

        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.url = f"http://127.0.0.1:{self.server.server_address[1]}/v1/logs"
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def close(self) -> None:
        self.server.shutdown()
        self.server.server_close()


@pytest.fixture
def endpoint() -> Iterator[Endpoint]:
    e = Endpoint([200])
    yield e
    e.close()


def filled(tmp_path: Path, n: int) -> Queue:
    q = Queue(tmp_path / "q")
    for i in range(n):
        q.put([Record("r", {"i": i})], "host")
    return q


def test_2xx_deletes_with_the_token_of_the_netrc(
    tmp_path: Path, endpoint: Endpoint
) -> None:
    q = filled(tmp_path, 3)
    netrc = tmp_path / "netrc"
    netrc.write_text("machine 127.0.0.1 login x password the-token\n")
    netrc.chmod(0o600)
    sent = [f.read_bytes() for f in q.pending()]
    assert q.send(Sender(endpoint.url, str(netrc))) == "sent"
    assert q.pending() == []
    assert endpoint.bodies == sent  # oldest first, the same bytes
    assert endpoint.headers[0]["Authorization"] == "Bearer the-token"
    assert endpoint.headers[0]["Content-Type"] == "application/x-protobuf"
    assert q.status().last_success


@pytest.mark.parametrize("code", [301, 302, 303, 307, 308])
def test_redirects_are_not_followed(
    tmp_path: Path, endpoint: Endpoint, code: int
) -> None:
    q = filled(tmp_path, 2)
    netrc = tmp_path / "netrc"
    netrc.write_text("machine 127.0.0.1 login x password the-token\n")
    netrc.chmod(0o600)
    elsewhere = Endpoint([200])
    try:
        endpoint.codes = [code]
        endpoint.location = elsewhere.url
        assert q.send(Sender(endpoint.url, str(netrc))) == "stopped"
        assert elsewhere.bodies == []
    finally:
        elsewhere.close()
    assert len(q.pending()) == 2
    assert len(endpoint.bodies) == 1
    assert str(code) in q.status().last_error


def test_no_token_over_plain_http_beyond_loopback(tmp_path: Path) -> None:
    netrc = tmp_path / "netrc"
    netrc.write_text(
        "machine example.com login x password the-token\n"
        "machine localhost login x password the-token\n"
        "machine ::1 login x password the-token\n"
    )
    netrc.chmod(0o600)
    assert Sender("http://example.com/v1/logs", str(netrc)).token() is None
    assert Sender("http://example.com/v1/logs", str(netrc)).token_withheld
    assert Sender("https://example.com/v1/logs", str(netrc)).token() == "the-token"
    assert Sender("http://localhost:4318/v1/logs", str(netrc)).token() == "the-token"
    assert Sender("http://[::1]:4318/v1/logs", str(netrc)).token() == "the-token"


def test_a_held_status_lock_is_not_waited_for(tmp_path: Path) -> None:
    q = filled(tmp_path, 1)
    with (q.path / ".status.lock").open("a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        start = time.monotonic()
        q.note_error("skipped")
        assert time.monotonic() - start < 1
    assert q.status().last_error == ""
    q.note_error("kept")
    assert q.status().last_error == "kept"


@pytest.mark.parametrize("code", [400, 413, 415])
def test_malformed_requests_are_kept_apart(
    tmp_path: Path, endpoint: Endpoint, code: int
) -> None:
    q = filled(tmp_path, 2)
    endpoint.codes = [code, 200]
    assert q.send(Sender(endpoint.url)) == "sent"
    assert q.pending() == []
    assert len(endpoint.bodies) == 2
    status = q.status()
    assert status.rejected == 1
    assert str(code) in status.last_error


@pytest.mark.parametrize("code", [401, 403, 404, 429, 500, 503])
def test_other_errors_end_the_round(
    tmp_path: Path, endpoint: Endpoint, code: int
) -> None:
    q = filled(tmp_path, 3)
    endpoint.codes = [200, code]
    assert q.send(Sender(endpoint.url)) == "stopped"
    assert len(q.pending()) == 2
    assert len(endpoint.bodies) == 2
    assert str(code) in q.status().last_error


def test_a_connection_error_ends_the_round(tmp_path: Path) -> None:
    q = filled(tmp_path, 2)
    assert q.send(Sender(f"http://127.0.0.1:{free_port()}/v1/logs")) == "stopped"
    assert len(q.pending()) == 2
    assert "connection" in q.status().last_error


def test_a_held_lock_leaves_the_files_to_its_holder(
    tmp_path: Path, endpoint: Endpoint
) -> None:
    q = filled(tmp_path, 1)
    with (q.path / ".lock").open("a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        assert q.send(Sender(endpoint.url)) == "busy"
        assert len(q.pending()) == 1
    assert q.send(Sender(endpoint.url)) == "sent"
    assert q.pending() == []


def test_files_queued_while_sending_go_too(tmp_path: Path, endpoint: Endpoint) -> None:
    q = filled(tmp_path, 2)

    class Adding(Sender):
        added = 0

        def post(self, data: bytes, timeout: float) -> tuple[int | None, str]:
            # A worker that queues meanwhile and finds the lock taken.
            if Adding.added < 2:
                Adding.added += 1
                q.put([Record("late", {})], "host")
            return super().post(data, timeout)

    assert q.send(Adding(endpoint.url)) == "sent"
    assert q.pending() == []
    assert len(endpoint.bodies) == 4


def test_a_file_queued_after_the_last_look_goes_too(
    tmp_path: Path, endpoint: Endpoint, monkeypatch: pytest.MonkeyPatch
) -> None:
    q = filled(tmp_path, 1)
    original = q._send_lock
    calls = []

    def lock() -> Any:
        calls.append(1)
        return original()

    real_pending = q.pending
    looks = []

    def pending() -> list[Path]:
        looks.append(1)
        # The first holder's last look inside the lock (the second look)
        # sees nothing; a file arrives right after.
        if len(looks) == 2:
            result = real_pending()
            q.put([Record("late", {})], "host")
            return result
        return real_pending()

    monkeypatch.setattr(q, "_send_lock", lock)
    monkeypatch.setattr(q, "pending", pending)
    assert q.send(Sender(endpoint.url)) == "sent"
    assert len(calls) == 2
    assert real_pending() == []
    assert len(endpoint.bodies) == 2


# Runs.


@needs_tools
def test_off_without_the_table(repo: Path) -> None:
    (repo / "tofu/tofu-sops.toml").unlink()
    assert cli.main(["plan"]) == 0
    assert not queue_dir(repo).exists()


@needs_tools
def test_off_with_the_variable(repo: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("TOFU_SOPS_EVENTS", "off")
    assert cli.main(["plan"]) == 0
    assert not queue_dir(repo).exists()


@needs_tools
def test_a_malformed_table_does_not_stop_tofu(
    repo: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture
) -> None:
    (repo / "tofu/tofu-sops.toml").write_text('[events]\notlp_logs_url = "x"\n')
    monkeypatch.setenv("EXIT", "3")
    assert cli.main(["plan"]) == 3
    assert "[events] ignored" in capfd.readouterr().err
    assert not queue_dir(repo).exists()
    assert cli.main(["events"]) == 1


@needs_tools
def test_a_run_is_recorded(repo: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("EXIT", "2")
    assert cli.main(["plan", "-var=x=y", "-out", "p"]) == 2
    wait_for(lambda: no_worker_left(repo))
    started = records(repo, "tofu.run.started")
    finished = records(repo, "tofu.run.finished")
    assert len(started) == len(finished) == 1
    s, f = started[0], finished[0]
    assert s["tofu.run.id"] == f["tofu.run.id"]
    assert s["tofu.run.id"].startswith("tbtf1-")
    assert s["tofu.command"] == "plan"
    assert json.loads(s["tofu.args"]) == ["plan", "-var=<redacted>", "-out", "p"]
    assert s["tofu.project"] == "."
    assert s["tofu.dir"] == "tofu"
    assert s["tofu.workspace"] == "default"
    assert s["tofu.backend"] == "local"
    head = subprocess.run(
        ["git", "rev-parse", "HEAD"], capture_output=True, text=True, check=True
    ).stdout.strip()
    assert s["vcs.commit"] == head
    assert s["vcs.dirty"] is False
    assert s["vcs.branch"] == "main"
    assert s["vcs.origin"] == "https://example.com/org/repo.git"
    assert s["user.name"]
    assert s["tofu.version"] == "1.99.0"
    assert s["tofu_sops.version"]
    assert f["tofu.exit_code"] == 2
    assert f["tofu.duration_ms"] >= 0
    assert "tofu.exit_code" not in s
    # A plan changes no state: no state was read.
    assert records(repo, "tofu.state") == []


@needs_tools
def test_check_attempts_and_init_belong_to_their_command(
    repo: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (repo / "tofu/main.tf").write_text('module "m" {\n  source = "./m"\n}\n')
    (repo / "tofu/m").mkdir()
    monkeypatch.setenv("EXIT", "0")
    assert cli.main(["check", "-no-color"]) == 0
    started = records(repo, "tofu.run.started")
    commands = [r["tofu.command"] for r in started]
    assert commands == ["check", "init", "plan"]
    check = started[0]
    assert "tofu.run.parent_id" not in check
    assert json.loads(check["tofu.args"]) == ["check", "-no-color"]
    parents = {r["tofu.run.parent_id"] for r in started[1:]}
    assert parents == {check["tofu.run.id"]}
    finished = records(repo, "tofu.run.finished")
    assert {r["tofu.run.id"] for r in finished} == {r["tofu.run.id"] for r in started}
    assert [r["tofu.exit_code"] for r in finished if r["tofu.command"] == "check"] == [
        0
    ]


@needs_tools
def test_the_parent_of_a_failed_init_is_recorded(
    repo: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (repo / "tofu/main.tf").write_text('module "m" {\n  source = "./m"\n}\n')
    (repo / "tofu/m").mkdir()
    monkeypatch.setenv("EXIT", "7")
    assert cli.main(["apply"]) == 7
    wait_for(lambda: no_worker_left(repo))
    started = {r["tofu.command"]: r for r in records(repo, "tofu.run.started")}
    assert set(started) == {"init", "apply"}
    assert started["init"]["tofu.run.parent_id"] == started["apply"]["tofu.run.id"]
    finished = {r["tofu.command"]: r for r in records(repo, "tofu.run.finished")}
    assert finished["init"]["tofu.exit_code"] == 7
    assert finished["apply"]["tofu.exit_code"] == cli.NOT_RUN
    # tofu did not run the apply: no state read, no gap either.
    assert records(repo, "tofu.state") == []
    assert records(repo, "tofu.state.skipped") == []


STATE = {
    "version": 4,
    "terraform_version": "1.99.0",
    "serial": 7,
    "lineage": "lineage-1",
    "outputs": {"o": {"value": SECRETS["output"], "type": "string"}},
    "check_results": None,
    "resources": [
        {
            "mode": "managed",
            "type": "test_server",
            "name": "a",
            "provider": 'provider["registry.example/x/test"]',
            "instances": [
                {
                    "schema_version": 0,
                    "attributes": {
                        "name": "web-1",
                        "password": SECRETS["sensitive"],
                        "token": SECRETS["token"],
                        "secret": SECRETS["shared"],
                        "list": ["a"],
                        "long": "y" * 2000,
                    },
                    "sensitive_attributes": [
                        [{"type": "get_attr", "value": "password"}]
                    ],
                    "private": SECRETS["private"],
                }
            ],
        },
        {
            "module": "module.m",
            "mode": "managed",
            "type": "test_server",
            "name": "b",
            "provider": 'provider["registry.example/x/test"]',
            "instances": [
                {
                    "index_key": "k",
                    "schema_version": 0,
                    "attributes": {"name": "web-2", "secret": SECRETS["shared"]},
                    "sensitive_attributes": [],
                }
            ],
        },
    ],
}


@needs_tools
def test_no_secret_reaches_the_queue(
    repo: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    passphrase = subprocess.run(
        [
            "sops",
            "decrypt",
            "--extract",
            '["tofu_state_passphrase"]',
            "secrets/admin.yaml",
        ],
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    secrets = {**SECRETS, "passphrase": passphrase}
    (repo.parent / "pulled.json").write_text(json.dumps(STATE))
    # A provider token in the environment: not for the worker.
    monkeypatch.setenv("TF_VAR_provider_token", "s3cr3t-provider-token-0000")
    secrets["provider"] = "s3cr3t-provider-token-0000"
    assert (
        cli.main(
            [
                "apply",
                f"-var=token={secrets['var']}",
                "-var",
                f"t={secrets['var']}",
                f"-backend-config=password={secrets['backend']}",
            ]
        )
        == 0
    )
    assert cli.main(["import", "test_server.a", secrets["import"]]) == 0
    wait_for(lambda: len(records(repo, "tofu.state")) == 2 and no_worker_left(repo))

    for f in [*queued(repo), *(queue_dir(repo)).rglob("*")]:
        if f.is_file():
            data = f.read_bytes()
            for name, secret in secrets.items():
                assert secret.encode() not in data, (name, f.name)

    state = records(repo, "tofu.state")[0]
    assert state["tofu.state.lineage"] == "lineage-1"
    assert state["tofu.state.serial"] == 7
    assert state["tofu.state.digest"].startswith("tbtd1-")
    assert state["tofu.dir"] == "tofu"
    run_ids = {r["tofu.run.id"] for r in records(repo, "tofu.run.finished")}
    assert state["tofu.run.id"] in run_ids
    resources = {
        r["tofu.resource.address"]: r
        for r in records(repo, "tofu.resource")
        if r["tofu.run.id"] == state["tofu.run.id"]
    }
    assert set(resources) == {"test_server.a", 'module.m.test_server.b["k"]'}
    a, b = resources["test_server.a"], resources['module.m.test_server.b["k"]']
    assert json.loads(a["tofu.resource.values"]) == {"name": "web-1"}
    # password (sensitive), token (a token), list, long.
    assert a["tofu.resource.values_dropped"] == 4
    assert a["tofu.resource.mode"] == "managed"
    assert a["tofu.resource.type"] == "test_server"
    assert a["tofu.state.digest"] == state["tofu.state.digest"]
    da = json.loads(a["tofu.resource.attribute_digests"])
    db = json.loads(b["tofu.resource.attribute_digests"])
    assert set(da) == {"name", "password", "token", "secret", "list", "long"}
    # The same secret in two resources: different digests.
    assert da["secret"] != db["secret"]
    # The worker got no provider token.
    assert "TF_VAR_provider_token" not in json.dumps(records(repo))


# Never blocking, never failing.


@needs_tools
def test_an_oversize_hand_off_records_the_gap(
    repo: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (repo.parent / "pulled.json").write_text(json.dumps(STATE))
    monkeypatch.setenv("AWS_HUGE", "x" * (events.MAX_PAYLOAD + 1))
    start = time.monotonic()
    assert cli.main(["apply"]) == 0
    assert time.monotonic() - start < 10
    wait_for(lambda: no_worker_left(repo))
    assert records(repo, "tofu.state") == []
    (gap,) = records(repo, "tofu.state.skipped")
    run_id = records(repo, "tofu.run.finished")[0]["tofu.run.id"]
    assert gap["tofu.run.id"] == run_id
    assert gap["tofu.state.skip_reason"] == events.SKIP_TOO_LARGE
    assert gap["tofu.dir"] == "tofu"
    status = Queue(queue_dir(repo)).status()
    assert events.SKIP_TOO_LARGE in status.last_error


def test_a_partial_hand_off_gives_up_quickly() -> None:
    read, write = os.pipe()
    try:
        # More than any pipe buffer takes, and nobody reads.
        start = time.monotonic()
        assert not events.hand_off(write, b"x" * (4 * 1024 * 1024))
        assert time.monotonic() - start < 1
    finally:
        os.close(read)
        os.close(write)
    read, write = os.pipe()
    try:
        assert events.hand_off(write, b"x" * events.MAX_PAYLOAD)
    finally:
        os.close(read)
        os.close(write)


@needs_tools
def test_a_failed_state_pull_records_the_gap(
    repo: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    # No pulled.json, and `state pull` that fails: the fake tofu with a
    # state pull that exits 1.
    tofu = repo.parent / "bin/tofu"
    tofu.write_text(
        FAKE_TOFU.replace(
            'if [ -f "$pulled" ]; then cat "$pulled"; fi\n    exit 0',
            "echo s3cr3t-in-the-error >&2\n    exit 1",
        )
    )
    assert cli.main(["apply"]) == 0
    wait_for(lambda: records(repo, "tofu.state.skipped") and no_worker_left(repo))
    (gap,) = records(repo, "tofu.state.skipped")
    assert gap["tofu.state.skip_reason"] == events.SKIP_FAILED
    for f in queue_dir(repo).rglob("*"):
        if f.is_file():
            assert b"s3cr3t" not in f.read_bytes()


def test_the_worker_keeps_only_an_errors_type(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def fail(*_args: object) -> None:
        raise RuntimeError("s3cr3t-in-the-message")

    monkeypatch.setattr(worker, "record_state", fail)
    monkeypatch.setattr(Queue, "send", lambda *_args: "sent")
    payload = {
        "queue": str(tmp_path / "q"),
        "url": "http://127.0.0.1:1/v1/logs",
        "host": "h",
        "state": {"attributes": {"tofu.run.id": "tbtf1-x"}},
    }
    stdin = io.TextIOWrapper(io.BytesIO(json.dumps(payload).encode()))
    monkeypatch.setattr(sys, "stdin", stdin)
    assert worker.main() == 0
    q = Queue(tmp_path / "q")
    assert q.status().last_error == "state not recorded: state not read (RuntimeError)"
    (gap,) = [r for f in q.pending() for r in decode(f.read_bytes())]
    assert gap["tofu.state.skip_reason"] == events.SKIP_FAILED
    assert gap["tofu.run.id"] == "tbtf1-x"


@needs_tools
@pytest.mark.parametrize(
    "command",
    [["/nonexistent/worker"], ["sh", "-c", "exit 1"], ["sh", "-c", "sleep 30"]],
)
def test_a_missing_or_broken_worker_changes_nothing(
    repo: Path, monkeypatch: pytest.MonkeyPatch, command: list[str]
) -> None:
    monkeypatch.setattr(events, "worker_command", lambda: command)
    monkeypatch.setenv("EXIT", "3")
    start = time.monotonic()
    assert cli.main(["apply"]) == 3
    assert time.monotonic() - start < 10


@needs_tools
def test_an_endpoint_that_does_not_answer_changes_nothing(
    repo: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    with socket.socket() as silent:
        silent.bind(("127.0.0.1", 0))
        silent.listen()
        port = silent.getsockname()[1]
        (repo / "tofu/tofu-sops.toml").write_text(
            EVENTS_TOML.format(url=f"http://127.0.0.1:{port}/v1/logs")
        )
        monkeypatch.setenv("EXIT", "4")
        start = time.monotonic()
        assert cli.main(["apply"]) == 4
        assert time.monotonic() - start < 10
        # The worker waits for the endpoint; the run's records stay queued.
        assert len(records(repo, "tofu.run.finished")) == 1


def failing_first_start(monkeypatch: pytest.MonkeyPatch, command: str) -> None:
    """events.start fails the first time for `command`."""
    real = events.start
    calls: list[str] = []

    def start(*args: Any, **kwargs: Any) -> events.Run:
        calls.append(args[2][0])
        if args[2][0] == command and calls.count(command) == 1:
            raise OSError("queue full")
        return real(*args, **kwargs)

    monkeypatch.setattr(events, "start", start)


@needs_tools
def test_a_failed_start_record_still_records_the_state(
    repo: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (repo.parent / "pulled.json").write_text(json.dumps(STATE))
    failing_first_start(monkeypatch, "apply")
    monkeypatch.setenv("EXIT", "3")
    assert cli.main(["apply"]) == 3
    wait_for(lambda: records(repo, "tofu.state") and no_worker_left(repo))
    (started,) = records(repo, "tofu.run.started")
    (finished,) = records(repo, "tofu.run.finished")
    assert started["tofu.run.id"] == finished["tofu.run.id"]
    assert finished["tofu.exit_code"] == 3
    assert records(repo, "tofu.state")[0]["tofu.run.id"] == started["tofu.run.id"]


@needs_tools
def test_a_command_stopped_before_tofu_is_recorded_as_not_run(
    repo: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    (repo / "tofu/main.tf").write_text('module "m" {\n  source = "./m"\n}\n')
    (repo / "tofu/m").mkdir()
    real = cli.fill_credentials
    calls = []

    def fill(config: Any, env: dict[str, str]) -> None:
        calls.append(1)
        if len(calls) == 2:  # the apply's, after the init's
            raise cli.Failure("no credentials")
        real(config, env)

    monkeypatch.setattr(cli, "fill_credentials", fill)
    assert cli.main(["apply"]) == 1
    wait_for(lambda: no_worker_left(repo))
    started = {r["tofu.command"]: r for r in records(repo, "tofu.run.started")}
    assert started["init"]["tofu.run.parent_id"] == started["apply"]["tofu.run.id"]
    finished = {r["tofu.command"]: r for r in records(repo, "tofu.run.finished")}
    assert finished["init"]["tofu.exit_code"] == 0
    assert finished["apply"]["tofu.exit_code"] == cli.NOT_RUN
    assert records(repo, "tofu.state") == []
    assert records(repo, "tofu.state.skipped") == []


@needs_tools
def test_a_check_whose_start_record_failed_is_recorded_after(
    repo: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    failing_first_start(monkeypatch, "check")
    assert cli.main(["check"]) == 0
    started = {r["tofu.command"]: r for r in records(repo, "tofu.run.started")}
    assert {"check", "plan"} <= set(started)
    check = started["check"]["tofu.run.id"]
    assert started["plan"]["tofu.run.parent_id"] == check
    finished = {r["tofu.command"]: r for r in records(repo, "tofu.run.finished")}
    assert finished["check"]["tofu.exit_code"] == 0


@needs_tools
def test_an_unwritable_queue_changes_nothing(
    repo: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture
) -> None:
    # A file where the directory would be: unwritable, also for root.
    (repo.parent / "state").write_text("")
    monkeypatch.setenv("EXIT", "5")
    capfd.readouterr()
    assert cli.main(["apply"]) == 5
    err = capfd.readouterr().err
    assert err.count("events not recorded") == 1


@needs_tools
def test_events_commands(
    repo: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture
) -> None:
    monkeypatch.setattr(events, "worker_command", lambda: ["true"])
    assert cli.main(["plan"]) == 0
    capfd.readouterr()
    assert cli.main(["status"]) in (0, 1)
    assert "2 queued" in capfd.readouterr().err
    assert cli.main(["events"]) == 0
    assert "2 files" in capfd.readouterr().err
    assert cli.main(["events", "send"]) == 1  # nothing listens
    assert "connection" in capfd.readouterr().err
    e = Endpoint([200])
    try:
        (repo / "tofu/tofu-sops.toml").write_text(EVENTS_TOML.format(url=e.url))
        assert cli.main(["events", "send"]) == 0
        assert len(e.bodies) == 2
    finally:
        e.close()
    assert cli.main(["events"]) == 0
    out = capfd.readouterr().err
    assert "0 files" in out
    (repo / "tofu/tofu-sops.toml").write_text(
        '[events]\notlp_logs_url = "http://example.com/v1/logs"\nnetrc = "~/.netrc"\n'
    )
    assert cli.main(["events"]) == 0
    assert "not sent" in capfd.readouterr().err


@needs_tools
def test_a_pipe_reader_gets_eof_while_the_worker_runs(repo: Path) -> None:
    # An endpoint that accepts and never answers keeps the worker sending.
    with socket.socket() as silent:
        silent.bind(("127.0.0.1", 0))
        silent.listen()
        port = silent.getsockname()[1]
        (repo / "tofu/tofu-sops.toml").write_text(
            EVENTS_TOML.format(url=f"http://127.0.0.1:{port}/v1/logs")
        )
        proc = subprocess.Popen(
            [sys.executable, "-m", "tofu_sops", "apply"],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            stdin=subprocess.DEVNULL,
        )
        start = time.monotonic()
        # Returns at EOF on both pipes: no worker holds them.
        proc.communicate(timeout=queue.REQUEST_SECONDS)
        assert proc.returncode == 0
        assert time.monotonic() - start < queue.REQUEST_SECONDS
        # The worker still runs: it waits for the endpoint, holding the lock.
        wait_for(lambda: not no_worker_left(repo), seconds=5)
        wait_for(lambda: no_worker_left(repo))


# Real tofu: `tofu state pull` of an encrypted local state.

MAIN_TF = """
variable "state_passphrase" {
  type      = string
  sensitive = true
}

terraform {
  encryption {
    key_provider "pbkdf2" "state" {
      passphrase = var.state_passphrase
    }
    method "aes_gcm" "state" {
      keys = key_provider.pbkdf2.state
    }
    state {
      method   = method.aes_gcm.state
      enforced = true
    }
  }
}

resource "terraform_data" "x" {
  input = "visible"
}

resource "terraform_data" "y" {
  input = sensitive("s3cr3t-hidden-value")
}
"""


@needs_tools
@pytest.mark.skipif(REAL_TOFU is None, reason="needs tofu")
def test_with_real_tofu(repo: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    assert REAL_TOFU is not None
    # Real tofu first on PATH, for the run and the worker.
    monkeypatch.setenv(
        "PATH", f"{Path(REAL_TOFU).parent}{os.pathsep}{os.environ['PATH']}"
    )
    monkeypatch.setenv("CHECKPOINT_DISABLE", "1")
    events.tofu_version.cache_clear()
    (repo / "tofu/main.tf").write_text(MAIN_TF)
    (repo / "tofu/tofu-sops.toml").write_text(
        f'[events]\notlp_logs_url = "http://127.0.0.1:{free_port()}/v1/logs"\n\n'
        '[events.attributes]\nterraform_data = ["input", "id"]\n'
    )
    assert cli.main(["apply", "-auto-approve", "-input=false"]) == 0
    assert "encrypted_data" in (repo / "tofu/terraform.tfstate").read_text()
    wait_for(lambda: records(repo, "tofu.state") and no_worker_left(repo))
    state = records(repo, "tofu.state")[0]
    assert state["tofu.state.serial"] >= 1
    started = records(repo, "tofu.run.started")
    assert started[0]["tofu.version"]
    resources = {r["tofu.resource.address"]: r for r in records(repo, "tofu.resource")}
    assert set(resources) == {"terraform_data.x", "terraform_data.y"}
    # `input` is an object ({"value": ..., "type": ...}): no scalar, dropped.
    x = resources["terraform_data.x"]
    assert list(json.loads(x["tofu.resource.values"])) == ["id"]
    assert x["tofu.resource.values_dropped"] == 1
    y = resources["terraform_data.y"]
    assert list(json.loads(y["tofu.resource.values"])) == ["id"]
    assert y["tofu.resource.values_dropped"] == 1
    assert set(json.loads(y["tofu.resource.attribute_digests"])) == {
        "id",
        "input",
        "output",
        "triggers_replace",
    }
    for f in queue_dir(repo).rglob("*"):
        if f.is_file():
            assert b"s3cr3t-hidden-value" not in f.read_bytes()
