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
When the state after a state-changing run is not read, `tofu.state.skipped`
says why.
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
from concurrent.futures import ThreadPoolExecutor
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
# The most the parent writes to the worker's stdin: a pipe's buffer takes
# it at once on Linux (64 KiB) and macOS (16 KiB at first).
MAX_PAYLOAD = 16 * 1024
# How long the parent tries to write the payload, in all, when the pipe
# takes only part of it.
HANDOFF_SECONDS = 0.1

# Why the state after a state-changing run was not read
# (`tofu.state.skipped`, `tofu.state.skip_reason`).
SKIP_TOO_LARGE = "hand-off too large"
SKIP_HANDOFF = "hand-off incomplete"
SKIP_NO_WORKER = "worker not started"
SKIP_NO_PASSPHRASE = "no passphrase"  # noqa: S105 (a reason, no secret)
SKIP_NO_STATE = "no state"
SKIP_FAILED = "state not read"

# Arguments (section "Secrets" of the README): flags whose values are kept;
# other flags that take a value, whose value is redacted. Both take it as
# `-flag=value` or as the next argument.
KEPT_VALUES = frozenset(
    {
        "target",
        "exclude",
        "replace",
        "var-file",
        "lock-timeout",
        "parallelism",
        "out",
        "state",
    }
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
# Flags that are true or false: `-flag=true` and `-flag=false` are kept.
BOOLEAN_FLAGS = frozenset(
    {
        "input",
        "lock",
        "refresh",
        "upgrade",
        "reconfigure",
        "migrate-state",
        "auto-approve",
        "destroy",
        "refresh-only",
        "detailed-exitcode",
        "no-color",
        "json",
        "compact-warnings",
        "dry-run",
        "allow-missing",
        "ignore-remote-version",
    }
)
# Options before the subcommand (`tofu -chdir=dir plan`).
GLOBAL_FLAGS = frozenset({"chdir", "help", "version"})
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


def _flag(arg: str) -> tuple[str | None, str | None]:
    """A flag's name (None for no flag) and its `=value` (None without)."""
    name, eq, value = arg.partition("=")
    flag = FLAG.fullmatch(name)
    if flag is None:
        return None, None
    return flag.group(1), value if eq else None


def _globals(args: list[str]) -> int:
    """How many of the leading arguments are global options."""
    n = 0
    for arg in args:
        if _flag(arg)[0] not in GLOBAL_FLAGS:
            break
        n += 1
    return n


def command_of(args: list[str]) -> tuple[str, int]:
    """The subcommand (`apply`, `state rm`) and how many arguments it and
    the global options before it take up. A word that is not a plain
    command name is redacted; without a subcommand, the first global
    option's flag (`-version`)."""
    skip = _globals(args)
    if skip == len(args):
        if not args:
            return "", 0
        return args[0].partition("=")[0], skip
    first = args[skip]
    if FLAG.fullmatch(first):
        return first, skip + 1
    if not WORD.fullmatch(first):
        return REDACTED, skip + 1
    second = args[skip + 1] if skip + 1 < len(args) else ""
    if first in TWO_WORD_COMMANDS and WORD.fullmatch(second):
        return f"{first} {second}", skip + 2
    return first, skip + 1


def _redact_flag(arg: str) -> str:
    """`-key=value` as recorded."""
    name, _, value = arg.partition("=")
    key = _flag(arg)[0]
    if key in KEPT_VALUES and allowed_value(value):
        return arg
    if key in BOOLEAN_FLAGS and value in ("true", "false"):
        return arg
    if key in KEPT_VALUES | REDACTED_VALUES | BOOLEAN_FLAGS | GLOBAL_FLAGS:
        return f"{name}={REDACTED}"
    return REDACTED  # an unknown flag: its name may be a mistyped secret


def redact_args(args: list[str]) -> list[str]:
    """The arguments as recorded: global options (the `-chdir` value
    redacted), the subcommand, flags without a value, `-flag=true|false` of
    BOOLEAN_FLAGS, the values of KEPT_VALUES and the addresses of
    ADDRESS_COMMANDS; every other argument or value `<redacted>`."""
    command, used = command_of(args)
    skip = _globals(args)
    out: list[str] = []
    for arg in args[:skip]:
        out.append(arg if _flag(arg)[1] is None else _redact_flag(arg))
    if command == REDACTED:
        out.append(REDACTED)
    else:
        out += [a if allowed_value(a) else REDACTED for a in args[skip:used]]
    limit = ADDRESS_COMMANDS.get(command)
    positional = 0
    rest = args[used:]
    i = 0
    unknown = False
    while i < len(rest):
        arg = rest[i]
        key, value = _flag(arg)
        if unknown:
            # After an unknown flag of an address command: it may take the
            # next argument as its value, which is no address.
            out.append(REDACTED)
        elif key is not None:
            if value is not None:
                out.append(_redact_flag(arg))
            elif key in KEPT_VALUES or key in REDACTED_VALUES:
                out.append(arg)
                if i + 1 < len(rest):
                    nxt = rest[i + 1]
                    keep = key in KEPT_VALUES and allowed_value(nxt)
                    out.append(nxt if keep else REDACTED)
                    i += 1
            else:
                out.append(arg if allowed_value(arg) else REDACTED)
                known = key in BOOLEAN_FLAGS or key in GLOBAL_FLAGS
                unknown = command in ADDRESS_COMMANDS and not known
        else:
            positional += 1
            keep = command in ADDRESS_COMMANDS and (
                limit is None or positional <= limit
            )
            out.append(arg if keep and allowed_value(arg) else REDACTED)
        i += 1
    return out


def changes_state(args: list[str]) -> bool:
    command, used = command_of(args)
    if command in STATE_CHANGING:
        return True
    return command == "init" and any(
        a.partition("=")[0].lstrip("-") == "migrate-state" for a in args[used:]
    )


# The checkout.


def clean_url(url: str) -> str:
    """A remote's URL without user info, query and fragment. Raises
    ValueError for a URL urllib cannot take apart (a bad port)."""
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


def vcs_commands(repo: Repo) -> dict[str, list[str]]:
    """The commands that read the checkout's commit, whether tracked files
    differ (`dirty`), the branch and the origin. Neither takes a lock: jj
    with `--ignore-working-copy` (no snapshot, no operation), git status
    with `--no-optional-locks` (no index refresh)."""
    root = str(repo.root)
    if repo.jj:
        jj = ["jj", "--ignore-working-copy", "--no-pager", "--color=never"]
        jj += ["-R", root, "log", "--no-graph"]
        bookmarks = 'local_bookmarks.map(|b| b.name()).join(",")'
        commands = {
            "commit": [*jj, "-r", "@-", "-T", "commit_id"],
            "dirty": [*jj, "-r", "@", "-T", 'if(empty, "", "1")'],
            "branch": [*jj, "-r", "@-", "-T", bookmarks],
        }
    else:
        git = ["git", "--no-optional-locks", "-C", root]
        commands = {
            "commit": [*git, "rev-parse", "HEAD"],
            "dirty": [*git, "status", "--porcelain", "--untracked-files=no"],
            "branch": [*git, "branch", "--show-current"],
        }
    commands["origin"] = ["git", "-C", root, "remote", "get-url", "origin"]
    return commands


def vcs_attributes(outputs: dict[str, str | None]) -> dict[str, Value]:
    """The `vcs.*` attributes of the outputs of `vcs_commands`; each left
    out when its command failed or timed out."""
    attrs: dict[str, Value] = {}
    if outputs.get("commit"):
        attrs["vcs.commit"] = str(outputs["commit"])
    if outputs.get("dirty") is not None:
        attrs["vcs.dirty"] = bool(outputs["dirty"])
    if outputs.get("branch"):
        attrs["vcs.branch"] = str(outputs["branch"])
    if outputs.get("origin"):
        with contextlib.suppress(ValueError):
            attrs["vcs.origin"] = clean_url(str(outputs["origin"]))
    return attrs


def read_checkout(repo: Repo | None) -> tuple[dict[str, Value], str]:
    """The `vcs.*` attributes and tofu's version, read in parallel: about
    VCS_SECONDS (= TOFU_VERSION_SECONDS) at most in all."""
    commands = vcs_commands(repo) if repo is not None else {}
    cwd = repo.root if repo is not None else Path()
    with ThreadPoolExecutor(max_workers=len(commands) + 1) as pool:
        version = pool.submit(tofu_version)
        futures = {k: pool.submit(_out, cmd, cwd) for k, cmd in commands.items()}
        outputs = {k: f.result() for k, f in futures.items()}
        return vcs_attributes(outputs), version.result()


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


def hand_off(fd: int, data: bytes) -> bool:
    """Writes `data` to the pipe `fd` without blocking: what the pipe does
    not take at once is tried again for HANDOFF_SECONDS in all. Whether all
    of it went."""
    os.set_blocking(fd, False)
    deadline = time.monotonic() + HANDOFF_SECONDS
    view = memoryview(data)
    while view:
        try:
            view = view[os.write(fd, view) :]
        except BlockingIOError:
            pass
        except OSError:  # the worker is gone
            return False
        if view:
            if time.monotonic() >= deadline:
                return False
            time.sleep(0.005)
    return True


def spawn_worker(payload: dict[str, object], cwd: Path) -> str | None:
    """Starts the worker detached (its own session, output closed) and
    hands it `payload` on its stdin without waiting for it. Returns why the
    state in the payload does not reach it (one of SKIP_*), if it does not."""
    has_state = bool(payload.get("state"))
    data = json.dumps(payload).encode()
    skipped = None
    if len(data) > MAX_PAYLOAD:
        skipped = SKIP_TOO_LARGE if has_state else None
        has_state = False
        data = json.dumps({**payload, "state": None}).encode()
    try:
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
    except OSError:
        if has_state or skipped:
            return skipped or SKIP_NO_WORKER
        raise
    stdin = proc.stdin
    assert stdin is not None  # noqa: S101 (stdin=PIPE)
    try:
        if not hand_off(stdin.fileno(), data) and has_state:
            skipped = SKIP_HANDOFF
    finally:
        with contextlib.suppress(OSError):
            stdin.close()
    # Never waited for: it outlives this process. Python's own bookkeeping
    # would otherwise warn that it is still running.
    proc.returncode = 0
    return skipped


def skipped_record(attributes: dict[str, Value], reason: str) -> Record:
    """`tofu.state.skipped`: the state after a state-changing run was not
    read, and why (one of SKIP_*). `attributes`: the run's id and the
    configuration."""
    return Record(
        "tofu.state.skipped", {**attributes, "tofu.state.skip_reason": reason}
    )


def note_skipped(
    queue: Queue,
    host: str,
    attributes: dict[str, Value],
    reason: str,
    detail: str = "",
) -> None:
    """Records that the state was not read: in the queue (sent), and as
    the last error with `detail` (local only)."""
    suffix = f" ({detail})" if detail else ""
    queue.note_error(f"state not recorded: {reason}{suffix}")
    queue.put([skipped_record(attributes, reason)], host)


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


def start(  # noqa: PLR0913 (keyword-only option)
    config: EventsConfig,
    checkout: Checkout,
    args: list[str],
    run_id: str,
    parent_id: str | None,
    *,
    late: tuple[str, float] | None = None,
) -> Run:
    """Writes `tofu.run.started` to the queue. `late`: when and at which
    `time.monotonic()` the run started, for a record written afterwards."""
    command, _ = command_of(args)
    attrs: dict[str, Value] = {"tofu.run.id": run_id}
    if parent_id:
        attrs["tofu.run.parent_id"] = parent_id
    attrs |= {
        "tofu.command": command,
        "tofu.args": json.dumps(redact_args(args)),
        "tofu.started_at": late[0] if late else timestamp(),
    }
    attrs |= configuration(checkout)
    vcs, version = read_checkout(checkout.repo)
    attrs |= vcs
    with contextlib.suppress(Exception):
        attrs["user.name"] = getpass.getuser()
    attrs["tofu.version"] = version
    attrs["tofu_sops.version"] = tofu_sops_version()
    run = Run(
        config=config,
        queue=Queue(default_dir()),
        checkout=checkout,
        args=args,
        run_id=run_id,
        attributes=attrs,
    )
    if late:
        run.started = late[1]
    run.queue.put([Record("tofu.run.started", attrs)], run.host)
    return run


def finish(  # noqa: PLR0913 (keyword-only option)
    run: Run,
    code: int,
    env: dict[str, str],
    passphrase_var: str,
    sops_env: list[str],
    *,
    ran: bool = True,
) -> None:
    """Writes `tofu.run.finished` and starts the worker. `ran`: whether
    tofu ran (not when the automatic `init` before it failed); if not, no
    state is read."""
    duration = int((time.monotonic() - run.started) * 1000)
    attrs = {
        **run.attributes,
        "tofu.exit_code": code,
        "tofu.duration_ms": duration,
    }
    run.queue.put([Record("tofu.run.finished", attrs)], run.host)
    state = None
    state_attrs: dict[str, Value] = {}
    if ran and changes_state(run.args):
        # After the run: an `init` may have set up the backend meanwhile.
        conf = configuration(run.checkout)
        state_attrs = {"tofu.run.id": run.run_id, **conf}
        # What `tofu state pull` needs, and the records' attributes. The
        # worker reads the allowlist from tofu-sops.toml itself.
        state = {
            "tofu_dir": run.checkout.tofu_dir.as_posix(),
            "attributes": state_attrs,
            "scope": scope_of(conf),
            "env": state_env(env, passphrase_var, sops_env),
            "passphrase_var": passphrase_var,
        }
    skipped = spawn_worker(
        {
            "queue": str(run.queue.path),
            "url": run.config.url,
            "netrc": run.config.netrc,
            "host": run.host,
            "state": state,
        },
        run.checkout.root,
    )
    if skipped:
        note_skipped(run.queue, run.host, state_attrs, skipped)
