"""Records of tofu runs and states, queued locally and sent as OTLP logs.

Off unless `<tofu dir>/tofu-sops.toml` has an `[events]` table:

    [events]
    otlp_logs_url = "http://127.0.0.1:4318/v1/logs"
    netrc = "~/.netrc"          # optional: bearer token for the URL's host

    [events.attributes]          # optional: values recorded per type
    hcloud_server = ["name", "server_type"]

`TOFU_SOPS_EVENTS=off` turns it off. Recording never blocks or fails tofu:
before tofu starts, `tofu.run.started` goes to the queue (a local file);
after it exits, `tofu.run.finished`, and a detached worker
(`tofu_sops.worker`) reads the state after a run that can change it and
sends the queue. The worker gets what `tofu state pull` needs on its stdin.
"""

from __future__ import annotations

import contextlib
import functools
import getpass
import json
import os
import re
import socket
import subprocess
import sys
import time
import tomllib
import urllib.parse
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path

from gitjj import Repo

from tofu_sops.backend import S3State, backend_type, workspace
from tofu_sops.credentials import CONFIG_FILE, ConfigError
from tofu_sops.queue import Queue, Record, Value, default_dir, tofu_sops_version
from tofu_sops.staterecords import allowed_value

REDACTED = "<redacted>"
VCS_SECONDS = 2
TOFU_VERSION_SECONDS = 2
# The most the parent writes to the worker's stdin: far below a pipe's
# buffer, so that a non-blocking write takes it at once.
MAX_PAYLOAD = 8 * 1024

# Arguments (section "Secrets" of the README): flags whose values are kept;
# other flags that take a value, whose value is redacted.
KEPT_VALUES = frozenset(
    {"target", "replace", "var-file", "lock-timeout", "parallelism", "out", "state"}
)
REDACTED_VALUES = frozenset(
    {
        "var",
        "backend-config",
        "state-out",
        "backup",
        "plugin-dir",
        "from-module",
        "generate-config-out",
        "chdir",
        "test-directory",
        "filter",
        "config",
        "provider",
    }
)
# Commands whose positional arguments are resource addresses (all, or the
# first: an import's second argument is the provider's ID).
ADDRESS_COMMANDS = {
    "state mv": None,
    "state rm": None,
    "taint": None,
    "untaint": None,
    "import": 1,
}
TWO_WORD_COMMANDS = frozenset({"state", "providers", "workspace"})
STATE_CHANGING = frozenset(
    {
        "apply",
        "destroy",
        "import",
        "refresh",
        "taint",
        "untaint",
        "state mv",
        "state rm",
        "state push",
        "state replace-provider",
    }
)
WORD = re.compile(r"[a-z][a-z0-9-]*")
FLAG = re.compile(r"--?([a-z][a-z0-9-]*)")
LOCALE_VARS = ("LANG", "LANGUAGE", "LC_ALL")


@dataclass(frozen=True)
class EventsConfig:
    """The `[events]` table of tofu-sops.toml."""

    url: str
    netrc: str = ""
    attributes: dict[str, list[str]] = field(default_factory=dict)

    @classmethod
    def load(cls, tofu_dir: Path) -> EventsConfig | None:
        path = tofu_dir / CONFIG_FILE
        if not path.exists():
            return None
        try:
            section = tomllib.loads(path.read_text()).get("events")
        except tomllib.TOMLDecodeError as e:
            raise ConfigError(f"{path}: {e}") from e
        if section is None:
            return None
        if not isinstance(section, dict):
            raise ConfigError(f"{path}: [events] must be a table.")
        unknown = set(section) - {"otlp_logs_url", "netrc", "attributes"}
        if unknown:
            raise ConfigError(
                f"{path}: [events]: unknown {', '.join(sorted(unknown))}."
            )
        url = section.get("otlp_logs_url")
        if not isinstance(url, str) or urllib.parse.urlsplit(url).scheme not in (
            "http",
            "https",
        ):
            raise ConfigError(
                f"{path}: [events] `otlp_logs_url` must be an http(s) URL."
            )
        netrc = section.get("netrc", "")
        if not isinstance(netrc, str):
            raise ConfigError(f"{path}: [events] `netrc` must be a path.")
        attributes = section.get("attributes", {})
        if not isinstance(attributes, dict) or not all(
            isinstance(names, list)
            and all(isinstance(n, str) and n and "*" not in n for n in names)
            for names in attributes.values()
        ):
            raise ConfigError(
                f"{path}: [events.attributes] maps resource types to lists of "
                "attribute names (no wildcards)."
            )
        return cls(
            url=url,
            netrc=os.path.expandvars(os.path.expanduser(netrc)) if netrc else "",
            attributes={str(k): list(v) for k, v in attributes.items()},
        )


def turned_off() -> bool:
    return os.environ.get("TOFU_SOPS_EVENTS", "").strip().lower() == "off"


def warn(e: BaseException) -> None:
    """One dim line about a failure to record; never more."""
    with contextlib.suppress(BaseException):
        text = f"{type(e).__name__}: {e}"[:200]
        print(  # stderr, without rich's markup
            f"\x1b[2mtofu-sops: events not recorded ({text})\x1b[0m"
            if sys.stderr.isatty()
            else f"tofu-sops: events not recorded ({text})",
            file=sys.stderr,
        )


# Arguments.


def command_of(args: list[str]) -> tuple[str, int]:
    """The subcommand (`apply`, `state rm`) and how many arguments it takes
    up. A word that is not a plain command name is redacted."""
    if not args:
        return "", 0
    first = args[0]
    if FLAG.fullmatch(first):
        return first, 1
    if not WORD.fullmatch(first):
        return REDACTED, 1
    if first in TWO_WORD_COMMANDS and len(args) > 1 and WORD.fullmatch(args[1]):
        return f"{first} {args[1]}", 2
    return first, 1


def redact_args(args: list[str]) -> list[str]:
    """The arguments as recorded: the subcommand, flags without a value, the
    values of KEPT_VALUES and the addresses of ADDRESS_COMMANDS; every other
    argument `<redacted>`."""
    command, used = command_of(args)
    out = args[:used] if command != REDACTED else [REDACTED]
    limit = ADDRESS_COMMANDS.get(command)
    positional = 0
    rest = args[used:]
    i = 0
    while i < len(rest):
        arg = rest[i]
        name, eq, _ = arg.partition("=")
        flag = FLAG.fullmatch(name)
        if flag:
            key = flag.group(1)
            if eq:
                out.append(arg if key in KEPT_VALUES else REDACTED)
            elif key in KEPT_VALUES or key in REDACTED_VALUES:
                out.append(arg)
                if i + 1 < len(rest):
                    out.append(rest[i + 1] if key in KEPT_VALUES else REDACTED)
                    i += 1
            else:
                out.append(arg)
        else:
            positional += 1
            keep = command in ADDRESS_COMMANDS and (
                limit is None or positional <= limit
            )
            out.append(arg if keep else REDACTED)
        i += 1
    # A second line: what the rules keep must not look like a secret either.
    return [REDACTED if not allowed_value(a) else a for a in out]


def changes_state(args: list[str]) -> bool:
    command, used = command_of(args)
    if command in STATE_CHANGING:
        return True
    return command == "init" and any(
        a.partition("=")[0].lstrip("-") == "migrate-state" for a in args[used:]
    )


# The checkout.


def clean_url(url: str) -> str:
    """A remote's URL without user info, query and fragment."""
    parts = urllib.parse.urlsplit(url)
    if parts.scheme and parts.netloc:
        host = parts.hostname or ""
        if parts.port:
            host = f"{host}:{parts.port}"
        return urllib.parse.urlunsplit((parts.scheme, host, parts.path, "", ""))
    # scp-like syntax (`user@host:path`) is no URL for urllib: drop the user.
    head, colon, path = url.partition(":")
    if colon and "/" not in head:
        return head.rpartition("@")[2] + ":" + path
    return url


def _out(cmd: list[str], cwd: Path) -> str | None:
    try:
        result = subprocess.run(
            cmd,
            cwd=cwd,
            capture_output=True,
            text=True,
            timeout=VCS_SECONDS,
            check=False,
            stdin=subprocess.DEVNULL,
        )
    except (OSError, subprocess.SubprocessError):
        return None
    return result.stdout.strip() if result.returncode == 0 else None


def vcs_attributes(repo: Repo | None) -> dict[str, Value]:
    """The checkout's commit, whether tracked files differ, the branch and
    the origin; each left out when it cannot be read in VCS_SECONDS. jj with
    `--ignore-working-copy`: no snapshot, no operation, no lock."""
    if repo is None:
        return {}
    attrs: dict[str, Value] = {}
    root = repo.root
    if repo.jj:
        jj = ["jj", "--ignore-working-copy", "--no-pager", "--color=never"]
        jj += ["-R", str(root), "log", "--no-graph"]
        commit = _out([*jj, "-r", "@-", "-T", "commit_id"], root)
        empty = _out([*jj, "-r", "@", "-T", 'if(empty, "1", "0")'], root)
        branch = _out(
            [*jj, "-r", "@-", "-T", 'local_bookmarks.map(|b| b.name()).join(",")'],
            root,
        )
        dirty = None if empty is None else empty == "0"
    else:
        commit = _out(["git", "rev-parse", "HEAD"], root)
        status = _out(["git", "status", "--porcelain", "--untracked-files=no"], root)
        branch = _out(["git", "branch", "--show-current"], root)
        dirty = None if status is None else bool(status)
    origin = _out(["git", "remote", "get-url", "origin"], root)
    if commit:
        attrs["vcs.commit"] = commit
    if dirty is not None:
        attrs["vcs.dirty"] = dirty
    if branch:
        attrs["vcs.branch"] = branch
    if origin:
        attrs["vcs.origin"] = clean_url(origin)
    return attrs


@functools.cache
def tofu_version() -> str:
    env = {**os.environ, "CHECKPOINT_DISABLE": "1"}
    try:
        out = subprocess.run(
            ["tofu", "version", "-json"],
            capture_output=True,
            text=True,
            timeout=TOFU_VERSION_SECONDS,
            check=False,
            env=env,
            stdin=subprocess.DEVNULL,
        ).stdout
        value = json.loads(out).get("terraform_version")
    except (OSError, subprocess.SubprocessError, ValueError, AttributeError):
        return ""
    return value if isinstance(value, str) else ""


def configuration(checkout: Checkout) -> dict[str, Value]:
    """The attributes that name a configuration: project, directory,
    workspace and backend (with s3 its bucket and key, not its endpoint)."""
    root, repo, tofu_dir = checkout.root, checkout.repo, checkout.tofu_dir
    attrs: dict[str, Value] = {}
    if repo is not None:
        with contextlib.suppress(ValueError):
            attrs["tofu.project"] = (
                root.resolve().relative_to(repo.root.resolve()).as_posix()
            )
    attrs["tofu.dir"] = tofu_dir.as_posix()
    attrs["tofu.workspace"] = workspace(tofu_dir)
    attrs["tofu.backend"] = backend_type(tofu_dir)
    s3 = S3State.load(tofu_dir)
    if s3 is not None:
        attrs["tofu.backend.bucket"] = s3.bucket
        attrs["tofu.backend.key"] = s3.key
    return attrs


def scope_of(attrs: dict[str, Value]) -> list[str]:
    """The configuration's fields that digests are scoped to: the backend's
    bucket and key, or the project and the directory; and the workspace."""
    if "tofu.backend.bucket" in attrs:
        keys = ("tofu.backend", "tofu.backend.bucket", "tofu.backend.key")
    else:
        keys = ("tofu.backend", "tofu.project", "tofu.dir")
    return [str(attrs.get(k, "")) for k in (*keys, "tofu.workspace")]


def timestamp() -> str:
    return datetime.now(UTC).isoformat(timespec="milliseconds")


# The worker.


def worker_command() -> list[str]:
    """The worker: this Python with this process's module path (as site
    directories: a Nix wrapper adds them so), isolated (no PYTHON*
    variables, not the working directory's modules)."""
    code = (
        "import site, sys; [site.addsitedir(p) for p in sys.argv[1:]]; "
        "from tofu_sops.worker import main; sys.exit(main())"
    )
    return [sys.executable, "-I", "-c", code, *(p for p in sys.path if p)]


def base_env(env: dict[str, str]) -> dict[str, str]:
    """PATH, HOME and the locale of `env`."""
    return {
        k: v
        for k, v in env.items()
        if k in ("PATH", "HOME", *LOCALE_VARS) or k.startswith("LC_")
    }


def state_env(
    env: dict[str, str], passphrase_var: str, sops_env: list[str]
) -> dict[str, str]:
    """What `tofu state pull` needs of the environment tofu ran with: the
    passphrase, the backend's variables, PATH, HOME and the locale. No
    provider tokens (other `TF_VAR_*`), registry tokens or CLI arguments."""
    out = base_env(env)
    for k, v in env.items():
        if k == passphrase_var or k in sops_env or k.startswith("AWS_"):
            out[k] = v
        elif k.startswith("TF_") and not k.startswith(
            ("TF_VAR_", "TF_TOKEN_", "TF_CLI_ARGS")
        ):
            out[k] = v
    return out


def spawn_worker(payload: dict[str, object], cwd: Path) -> None:
    """Starts the worker detached (its own session, output closed) and
    hands it `payload` on its stdin without waiting: if the pipe does not
    take it at once, the worker gets less and records no state."""
    data = json.dumps(payload).encode()
    if len(data) > MAX_PAYLOAD:
        payload = {**payload, "state": None}
        data = json.dumps(payload).encode()
    proc = subprocess.Popen(
        worker_command(),
        stdin=subprocess.PIPE,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        env=base_env(dict(os.environ)),
        cwd=cwd,
        start_new_session=True,
        close_fds=True,
    )
    stdin = proc.stdin
    assert stdin is not None  # noqa: S101 (stdin=PIPE)
    try:
        os.set_blocking(stdin.fileno(), False)
        with contextlib.suppress(BlockingIOError, BrokenPipeError):
            os.write(stdin.fileno(), data)
    finally:
        with contextlib.suppress(OSError):
            stdin.close()
    # Never waited for: it outlives this process. Python's own bookkeeping
    # would otherwise warn that it is still running.
    proc.returncode = 0


# One run.


@dataclass(frozen=True)
class Checkout:
    """Where tofu runs: the project root (the working directory), the
    repository and the tofu directory, relative to the root."""

    root: Path
    repo: Repo | None
    tofu_dir: Path


@dataclass
class Run:
    """A tofu run being recorded."""

    config: EventsConfig
    queue: Queue
    checkout: Checkout
    args: list[str]
    run_id: str
    attributes: dict[str, Value]
    started: float = field(default_factory=time.monotonic)

    @property
    def host(self) -> str:
        return socket.gethostname()


def start(
    config: EventsConfig,
    checkout: Checkout,
    args: list[str],
    run_id: str,
    parent_id: str | None,
) -> Run:
    """Writes `tofu.run.started` to the queue."""
    command, _ = command_of(args)
    attrs: dict[str, Value] = {"tofu.run.id": run_id}
    if parent_id:
        attrs["tofu.run.parent_id"] = parent_id
    attrs |= {
        "tofu.command": command,
        "tofu.args": json.dumps(redact_args(args)),
        "tofu.started_at": timestamp(),
    }
    attrs |= configuration(checkout)
    attrs |= vcs_attributes(checkout.repo)
    with contextlib.suppress(Exception):
        attrs["user.name"] = getpass.getuser()
    attrs["tofu.version"] = tofu_version()
    attrs["tofu_sops.version"] = tofu_sops_version()
    run = Run(
        config=config,
        queue=Queue(default_dir()),
        checkout=checkout,
        args=args,
        run_id=run_id,
        attributes=attrs,
    )
    run.queue.put([Record("tofu.run.started", attrs)], run.host)
    return run


def finish(
    run: Run,
    code: int,
    env: dict[str, str],
    passphrase_var: str,
    sops_env: list[str],
) -> None:
    """Writes `tofu.run.finished` and starts the worker."""
    duration = int((time.monotonic() - run.started) * 1000)
    attrs = {
        **run.attributes,
        "tofu.exit_code": code,
        "tofu.duration_ms": duration,
    }
    run.queue.put([Record("tofu.run.finished", attrs)], run.host)
    state = None
    if changes_state(run.args):
        # After the run: an `init` may have set up the backend meanwhile.
        conf = configuration(run.checkout)
        state = {
            "tofu_dir": run.checkout.tofu_dir.as_posix(),
            "attributes": {"tofu.run.id": run.run_id, **conf},
            "scope": scope_of(conf),
            "allowlist": run.config.attributes,
            "env": state_env(env, passphrase_var, sops_env),
            "passphrase_var": passphrase_var,
        }
    spawn_worker(
        {
            "queue": str(run.queue.path),
            "url": run.config.url,
            "netrc": run.config.netrc,
            "host": run.host,
            "state": state,
        },
        run.checkout.root,
    )
