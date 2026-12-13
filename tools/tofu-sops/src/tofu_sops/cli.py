"""Run OpenTofu with a state encrypted by a passphrase that is in sops.

The state is encrypted with OpenTofu's state encryption (a `pbkdf2` key
provider whose passphrase is the variable `state_passphrase`), in a remote
backend or committed to git. This command reads the passphrase from a sops
file, passes it as `TF_VAR_state_passphrase` and runs `tofu -chdir=<dir> ...`
from the project root: the nearest directory up to the repository root (git
or jj) with a `.sops.yaml`, else the repository root. So a monorepo can hold
several projects, each with its own sops rules, tofu/ and secrets/.

Remote state (the s3 backend): the backend's credentials can come from the
sops file too, and after a command changed the state, a copy of it goes
under a prefix in the bucket ([state] in tofu-sops.toml). Committed state:
when the state file changed, it offers to commit it (only it) and to push;
without a terminal it only says so.

  tofu-sops plan | apply | output ...   any tofu command
  tofu-sops check [plan args]           `tofu plan`, retried on a failure: exit 0
                                        when nothing would change, 2 when it would
  tofu-sops setup                       create the passphrase if missing
  tofu-sops status                      passphrase, credentials, state, lock
  tofu-sops credentials                 where each provider credential comes from
  tofu-sops credentials setup           enter those missing from the keyring
  tofu-sops credentials set|delete VAR  replace or remove one
  tofu-sops events                      recorded runs: the queue, the last results
  tofu-sops events send                 send the queue now

Before a command that needs it, `tofu init` runs first when <dir>/.terraform
lacks the backend, a provider (required, or of the lock file) or a module.

Provider credentials (API tokens) listed in <dir>/tofu-sops.toml come from
the system keyring when the environment lacks them.

With [events] in <dir>/tofu-sops.toml, each tofu run and the state after a
run that can change it are recorded as OTLP logs: queued locally, sent by a
detached worker, never blocking tofu.
"""

from __future__ import annotations

import argparse
import contextlib
import getpass
import json
import os
import re
import secrets
import signal
import subprocess
import sys
import time
from collections.abc import Callable, Generator
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from gitjj import CommandFailed, NotARepository, Repo
from keyring.errors import KeyringError
from rich.console import Console
from rich.markup import escape
from rich.panel import Panel
from rich.prompt import Confirm
from rich.table import Table

from tofu_sops import events
from tofu_sops.backend import S3State, StateConfig, backend_type, describe_lock
from tofu_sops.credentials import CONFIG_FILE, ConfigError, Credentials, Var
from tofu_sops.events import EventsConfig
from tofu_sops.ids import new_run_id
from tofu_sops.initialized import NO_BACKEND, init_reason, needs_init
from tofu_sops.queue import Queue, Sender, default_dir
from tofu_sops.secret import Passphrase

STATE_FILE = "terraform.tfstate"
PASSPHRASE_VAR = "TF_VAR_state_passphrase"  # noqa: S105 (a variable name)
# `check`: a provider API that answers 5xx for a moment fails the plan; try
# again a few times before giving up.
CHECK_ATTEMPTS = 3
CHECK_RETRY_SECONDS = 20

console = Console(stderr=True, highlight=False)


@dataclass(frozen=True)
class Config:
    root: Path
    repo: Repo | None
    tofu_dir: Path
    secrets_file: Path
    secrets_key: str
    credentials: Credentials | None = None
    remote: StateConfig = field(default_factory=StateConfig)
    events: EventsConfig | None = None
    # A malformed [events] table: recording is off, tofu runs anyway.
    events_error: str = ""

    @property
    def state(self) -> Path:
        return self.tofu_dir / STATE_FILE

    def where(self, key: str = "") -> str:
        return f"{self.secrets_file}#{key or self.secrets_key}"


class Failure(Exception):
    """An error with a message for the user and an optional hint."""

    def __init__(self, message: str, hint: str = "") -> None:
        super().__init__(message)
        self.hint = hint


def find_repo() -> Repo | None:
    try:
        return Repo.find()
    except NotARepository:
        return None


def project_root(repo: Repo | None, start: Path) -> Path:
    """The nearest directory from `start` up to the repository root with a
    `.sops.yaml`, else the repository root; without one, `start`."""
    if repo is None:
        return start
    start = start.resolve()
    root = repo.root.resolve()
    for d in (start, *start.parents):
        if (d / ".sops.yaml").is_file():
            return d
        if d == root:
            break
    return repo.root


def read_passphrase(config: Config) -> Passphrase | None:
    """The passphrase, or None if the file or the key does not exist."""
    return read_secret(config, config.secrets_key)


def read_secret(config: Config, key: str) -> Passphrase | None:
    """A value of the sops file, or None if the file or the key does not exist."""
    if not config.secrets_file.exists():
        return None
    result = subprocess.run(
        ["sops", "decrypt", "--extract", json.dumps([key]), str(config.secrets_file)],
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode == 0 and result.stdout:
        return Passphrase(result.stdout)
    if "not found" in result.stderr or "component" in result.stderr:
        return None
    raise Failure(
        f"sops cannot decrypt {config.secrets_file}.",
        "Is your age key available (SOPS_AGE_KEY_FILE, or the default key file)?\n"
        + result.stderr.strip(),
    )


def in_repo(repo: Repo, path: Path) -> Path:
    """`path` relative to the repository root, as git and jj take it there."""
    return path.resolve().relative_to(repo.root.resolve())


def git_state(repo: Repo | None, path: Path) -> str:
    """'committed', 'changed', 'untracked', 'absent' or 'no git'."""
    if not path.exists():
        return "absent"
    if repo is None:
        return "no git"
    try:
        changes = repo.changes([in_repo(repo, path)])
    except CommandFailed:
        return "no git"
    if not changes:
        return "committed"
    return "untracked" if changes[0].kind in ("untracked", "added") else "changed"


def local_state(config: Config) -> bool:
    """Whether the state file holds a state (not empty, as a migration
    leaves it, or missing)."""
    try:
        return config.state.stat().st_size > 0
    except OSError:
        return False


def state_encrypted(path: Path) -> bool | None:
    """Whether the state file is encrypted; None if it does not exist."""
    if not path.exists():
        return None
    try:
        data = json.loads(path.read_text())
    except (OSError, ValueError):
        return False
    return isinstance(data, dict) and "encrypted_data" in data


def run_tofu(  # noqa: PLR0913 (keyword-only options)
    config: Config,
    args: list[str],
    *,
    expected: tuple[int, ...] = (0,),
    offer: bool = True,
    run_id: str | None = None,
    parent_id: str | None = None,
    stdout_to_stderr: bool = False,
) -> int:
    """Runs tofu with the passphrase and the credentials; returns its exit code.

    An exit code outside `expected` is reported. With `offer`, a changed
    state is followed up afterwards: a remote one gets a snapshot (with
    `history`), a committed one is offered for a commit. With
    `stdout_to_stderr`, tofu's output goes to stderr.
    """
    passphrase = read_passphrase(config)
    if passphrase is None:
        raise Failure(
            f"No state passphrase at {config.where()}.",
            "Create it with `tofu-sops setup`.",
        )
    console.print(
        f"[dim]tofu-sops:[/] [bold]tofu {escape(' '.join(args))}[/] in "
        f"[cyan]{config.tofu_dir}/[/], passphrase from [cyan]{config.where()}[/]"
    )
    env = dict(os.environ)
    fill_credentials(config, env)
    fill_sops_env(config, env)
    env[PASSPHRASE_VAR] = passphrase.reveal()
    # Ctrl-C reaches tofu too (same process group); wait for it to stop
    # cleanly instead of leaving it behind, e.g. during an apply.
    # Recording runs with Ctrl-C ignored too, and never stops tofu.
    run_id = run_id or new_run_id()
    with ignored_sigint():
        late = (events.timestamp(), time.monotonic())
        run = record_start(config, args, run_id, parent_id)
        if stdout_to_stderr:
            # tofu writes to file descriptor 2 directly: what was printed
            # before comes first.
            sys.stderr.flush()
        code = subprocess.run(
            ["tofu", f"-chdir={config.tofu_dir}", *args],
            env=env,
            check=False,
            stdout=2 if stdout_to_stderr else None,
        ).returncode
        RAN[run_id] = code
        if run is None:
            # The start record failed: once more, so that the run and the
            # state after it are recorded all the same.
            run = record_start(config, args, run_id, parent_id, late=late)
        record_finish(config, run, code, env)
    if backend_type(config.tofu_dir) != "local" or config.remote.remote:
        # The state is not in the file (an old one may still be there,
        # emptied by a migration), or will not be once `init` ran: nothing
        # to check or commit here.
        if offer:
            take_snapshot(config, env)
    elif state_encrypted(config.state) is False:
        console.print(
            Panel(
                f"{config.state} is [bold]not encrypted[/]. Do not commit it; check "
                "the `encryption` block (method enforced for state and plan).",
                title="plaintext state",
                border_style="red",
                expand=False,
            )
        )
    elif offer and git_state(config.repo, config.state) in ("changed", "untracked"):
        if interactive():
            offer_commit(config, args[0])
        else:
            console.print(
                Panel(
                    f"[bold]{config.state}[/] changed. Commit it: the state lives "
                    "in git.",
                    title="state changed",
                    border_style="yellow",
                    expand=False,
                )
            )
    if code not in expected:
        console.print(f"[red]tofu exited with {code}[/]")
    return code


# The runs of this process whose `tofu.run.started` was written, the
# parents named in them (a parent is recorded too: `record_parent`), and
# the runs in which tofu ran, with its exit code.
STARTED: set[str] = set()
PARENTS: set[str] = set()
RAN: dict[str, int] = {}
# `tofu.exit_code` of a run in which tofu did not run: its automatic `init`
# failed, or tofu-sops stopped before starting it.
NOT_RUN = -1


def record_start(
    config: Config,
    args: list[str],
    run_id: str,
    parent_id: str | None,
    late: tuple[str, float] | None = None,
) -> events.Run | None:
    """`tofu.run.started`, if [events] is on; never raises. `late`: the
    record is written after the run started (`events.start`); a failure is
    then not reported again."""
    try:
        if config.events_error and not events.turned_off() and not late:
            console.print(
                f"[dim]tofu-sops: \\[events] ignored: {escape(config.events_error)}[/]"
            )
        if config.events is None or events.turned_off():
            return None
        checkout = events.Checkout(config.root, config.repo, config.tofu_dir)
        run = events.start(config.events, checkout, args, run_id, parent_id, late=late)
        STARTED.add(run_id)
        if parent_id:
            PARENTS.add(parent_id)
        return run
    except BaseException as e:  # never fails tofu
        if not late:
            events.warn(e)
        return None


def record_finish(
    config: Config,
    run: events.Run | None,
    code: int,
    env: dict[str, str],
    *,
    ran: bool = True,
) -> None:
    """`tofu.run.finished` and the worker; never raises."""
    if run is None:
        return
    try:
        events.finish(
            run, code, env, PASSPHRASE_VAR, list(config.remote.sops_env), ran=ran
        )
    except BaseException as e:  # never fails tofu
        events.warn(e)


def record_parent(
    config: Config,
    args: list[str],
    run_id: str,
    code: int,
    late: tuple[str, float],
) -> None:
    """Records `run_id` with exit code `code`, if a recorded run names it as
    its parent and its own start record was not written; never raises.
    `late`: when it started (`events.start`)."""
    if run_id not in PARENTS or run_id in STARTED:
        return
    with ignored_sigint():
        run = record_start(config, args, run_id, None, late=late)
        # The state is read only if tofu ran; without its environment the
        # worker records `tofu.state.skipped` (no passphrase).
        record_finish(config, run, code, {}, ran=run_id in RAN)


@contextlib.contextmanager
def ignored_sigint() -> Generator[None]:
    """Ctrl-C ignored: recording is never stopped halfway."""
    previous = signal.signal(signal.SIGINT, signal.SIG_IGN)
    try:
        yield
    finally:
        signal.signal(signal.SIGINT, previous)


def fill_sops_env(config: Config, env: dict[str, str]) -> None:
    """Sets the [state] `sops_env` variables from the sops file. They win
    over the environment: they belong to the configuration, not the admin."""
    for name, key in config.remote.sops_env.items():
        value = read_secret(config, key)
        if value is None:
            raise Failure(
                f"No {name} at {config.where(key)}.",
                f"[state] sops_env in {config.tofu_dir / CONFIG_FILE} reads it "
                "from there.",
            )
        env[name] = value.reveal()
    if "AWS_ACCESS_KEY_ID" in config.remote.sops_env:
        # A session token of other credentials would go along with these.
        env.pop("AWS_SESSION_TOKEN", None)


def take_snapshot(config: Config, env: dict[str, str]) -> None:
    """With `history`: a copy of the remote state, unless the latest copy is
    this state already (same ETag: a server-side copy keeps it). So a
    command that did not change the state adds none, also when tofu-sops
    did not see the state before (a first `init`)."""
    if not config.remote.history:
        return
    kind = backend_type(config.tofu_dir)
    s3 = S3State.load(config.tofu_dir)
    if s3 is None:
        if kind != "local":
            console.print(
                f"[yellow]●[/] [state] history needs the s3 backend, not "
                f"{escape(kind)}: no snapshot."
            )
        return
    try:
        client = s3.client(env)
        etag = s3.etag(client)
        if etag is None:
            return
        copies = s3.snapshots(client, config.remote.history)
        if copies and copies[-1]["ETag"] == etag:
            return
        target = s3.snapshot(client, config.remote.history, etag)
    except Exception as e:
        console.print(
            Panel(
                f"No snapshot of the state: {escape(str(e))}",
                title="no snapshot",
                border_style="yellow",
                expand=False,
            )
        )
        return
    if target is None:
        console.print("[dim]The state changed again meanwhile; no snapshot.[/]")
    else:
        console.print(f"[green]✓[/] New state; snapshot {escape(target)}")


def auto_init(config: Config, parent_id: str | None = None) -> int:
    """Runs `tofu init` when the directory needs it; returns its exit code,
    0 if it did not need it."""
    reason = init_reason(config.tofu_dir, remote=config.remote.remote)
    if reason is None:
        return 0
    if reason == NO_BACKEND and local_state(config):
        # The first remote backend: whether this state goes there is not
        # for tofu-sops to decide (and init without input cannot ask).
        raise Failure(
            f"{config.state} has a state, and the configuration expects a "
            "remote backend.",
            "To move it there: tofu-sops init -migrate-state. To start "
            "afresh there instead: tofu-sops init -reconfigure.",
        )
    console.print(f"[yellow]●[/] {escape(reason)}: running tofu init first")
    # No snapshot or commit: init changes no state, the command after it may.
    # Its output goes to stderr: stdout is the command's (`output -raw`).
    return run_tofu(
        config,
        ["init", "-input=false"],
        offer=False,
        parent_id=parent_id,
        stdout_to_stderr=True,
    )


def check(config: Config, args: list[str]) -> int:
    """`tofu plan -detailed-exitcode`, with `args` added: 0 when nothing would
    change, 2 when something would (tofu shows the plan), else the exit code
    of the last of CHECK_ATTEMPTS attempts."""
    # A run of its own, in which tofu does not run; each attempt's runs
    # belong to it.
    check_id = new_run_id()
    code, step = 1, "plan"
    with ignored_sigint():
        late = (events.timestamp(), time.monotonic())
        run = record_start(config, ["check", *args], check_id, None)
    try:
        code, step = check_attempts(config, args, check_id)
    finally:
        with ignored_sigint():
            record_finish(config, run, code, {}, ran=False)
        # Its start record failed, an attempt's did not.
        record_parent(config, ["check", *args], check_id, code, late)
    if code == 0:
        console.print("[green]✓[/] tofu plan: nothing would change.")
    elif code == 2:
        console.print(
            "[red]✗[/] tofu plan wants changes: apply them or fix the configuration."
        )
    else:
        console.print(f"[red]✗[/] tofu {step} failed ({code}).")
    return code


def check_attempts(config: Config, args: list[str], check_id: str) -> tuple[int, str]:
    """The attempts of `check`: the exit code of the last and its step."""
    code, step = 1, "plan"
    for attempt in range(CHECK_ATTEMPTS):
        if attempt:
            console.print(
                f"[yellow]●[/] tofu {step} failed; trying again in "
                f"{CHECK_RETRY_SECONDS} s ({attempt + 1}/{CHECK_ATTEMPTS})"
            )
            time.sleep(CHECK_RETRY_SECONDS)
        # init downloads providers and modules: it may fail for a moment too.
        step = "init"
        code = auto_init(config, parent_id=check_id)
        if code:
            continue
        step = "plan"
        # A plan writes no state: nothing to offer for a commit.
        code = run_tofu(
            config,
            ["plan", "-input=false", "-detailed-exitcode", *args],
            expected=(0, 2),
            offer=False,
            parent_id=check_id,
        )
        if code in (0, 2):
            break
    return code, step


def load_credentials(tofu_dir: Path) -> Credentials | None:
    try:
        return Credentials.load(tofu_dir)
    except ConfigError as e:
        raise Failure(str(e)) from e


def load_state_config(tofu_dir: Path) -> StateConfig:
    try:
        return StateConfig.load(tofu_dir)
    except ConfigError as e:
        raise Failure(str(e)) from e


def load_events_config(tofu_dir: Path) -> dict[str, Any]:
    """`events` and `events_error` of Config: a malformed [events] table
    turns recording off rather than stopping tofu."""
    try:
        return {"events": EventsConfig.load(tofu_dir)}
    except Exception as e:  # any error turns recording off
        text = str(e) if isinstance(e, ConfigError | OSError) else type(e).__name__
        return {"events_error": text}


def events_command(config: Config, args: list[str]) -> int:
    """`events` (the queue and the last results) and `events send`."""
    if config.events_error:
        raise Failure(config.events_error)
    queue = Queue(default_dir())
    if args == ["send"]:
        if config.events is None:
            raise Failure(
                f"No [events] in {config.tofu_dir / CONFIG_FILE}: no endpoint "
                "to send to."
            )
        outcome = queue.send(Sender(config.events.url, config.events.netrc))
        state = queue.status()
        if outcome == "busy":
            console.print("[yellow]●[/] Another process is sending the queue.")
            return 0
        if outcome == "stopped":
            console.print(
                f"[red]✗[/] Sending stopped: {escape(state.last_error)}; "
                f"{state.queued} queued."
            )
            return 1
        console.print("[green]✓[/] Sent; the queue is empty.")
        return 0
    if args:
        raise Failure("Usage: tofu-sops events [send]")
    state = queue.status()
    table = Table(show_header=False, box=None, padding=(0, 2))
    if config.events is None:
        recording = f"off (no [events] in {config.tofu_dir / CONFIG_FILE})"
    elif events.turned_off():
        recording = "off (TOFU_SOPS_EVENTS=off)"
    else:
        recording = f"on, to {config.events.url}"
    table.add_row("recording", escape(recording))
    if config.events is not None and config.events.netrc:
        sender = Sender(config.events.url, config.events.netrc)
        table.add_row(
            "token",
            "[yellow]not sent[/]: plain http to a host that is not loopback"
            if sender.token_withheld
            else escape(f"from {config.events.netrc}, if it has the host"),
        )
    table.add_row("queue", f"{state.queued} files, {state.queued_bytes} bytes")
    table.add_row("rejected", escape(f"{state.rejected} (in {queue.rejected_dir})"))
    table.add_row("dropped", str(state.dropped))
    table.add_row("last success", escape(state.last_success or "never"))
    table.add_row(
        "last error",
        escape(
            f"{state.last_error} ({state.last_error_at})"
            if state.last_error
            else "none"
        ),
    )
    console.print(f"[dim]{escape(str(queue.path))}[/]")
    console.print(table)
    return 0


def check_names(config: Config) -> None:
    """A variable comes from the keyring or from sops, not both."""
    both = set(config.remote.sops_env) & set(
        config.credentials.env_targets if config.credentials else ()
    )
    if both:
        raise Failure(
            f"{', '.join(sorted(both))}: in both [credentials] and [state] "
            f"sops_env of {config.tofu_dir / CONFIG_FILE}.",
            "Give the provider its credential as a variable only "
            "(`tofu_var` and `env = false`).",
        )


def fill_credentials(config: Config, env: dict[str, str]) -> None:
    """Sets the listed credentials that `env` lacks from the keyring.

    In a terminal, offers to enter each one that is missing.
    """
    creds = config.credentials
    if creds is None:
        return
    ask_for_credentials(creds, env)
    creds.export_tofu_vars(env)


def ask_for_credentials(creds: Credentials, env: dict[str, str]) -> None:
    filled, missing, error = creds.fill(env)
    if filled:
        console.print(f"[dim]tofu-sops: from the keyring: {', '.join(filled)}[/]")
    if error:
        console.print(
            f"[yellow]●[/] No usable keyring ({escape(error)}); "
            f"set {', '.join(missing)} in the environment."
        )
        return
    if missing and interactive():
        for name in missing:
            var = creds.var(name) or Var(name)
            console.print(
                f"[yellow]●[/] {name} is not in the environment or the keyring."
            )
            value = enter(creds, var)
            if value:
                env[var.target] = value
        return
    if missing:
        console.print(
            f"[yellow]●[/] Not in the environment or the keyring: "
            f"{', '.join(missing)}. Store with `tofu-sops credentials setup`."
        )


def show_instructions(var: Var) -> None:
    """How to create the credential, with its scopes."""
    lines = [f"[bold]{escape(var.description or var.name)}[/] ({var.name})"]
    if var.url:
        lines.append(f"Create it at {escape(var.url)}")
    if var.steps:
        lines.append(escape(var.steps))
    if var.scopes:
        lines.append("Scopes, and nothing else:")
        lines.extend(f"  • {escape(scope)}" for scope in var.scopes)
    if len(lines) == 1:
        lines.append("[dim]No instructions in tofu-sops.toml.[/]")
    console.print(Panel("\n".join(lines), title="create", expand=False))


def enter(creds: Credentials, var: Var, *, required: bool = False) -> str | None:
    """Shows the instructions, reads the value without echo, stores it.

    An empty value skips (or fails, if required).
    """
    show_instructions(var)
    hint = "" if required else ", empty to skip"
    value = getpass.getpass(f"{var.name} (input hidden{hint}): ", stream=sys.stderr)
    value = value.strip()
    if not value:
        if required:
            raise Failure("Empty value; nothing stored.")
        console.print(f"[dim]Skipped {var.name}.[/]")
        return None
    try:
        creds.set(var.name, value)
    except KeyringError as e:
        raise Failure("No usable keyring.", str(e)) from e
    console.print(
        f"[green]✓[/] Stored {var.name} in the keyring "
        f"(service {escape(creds.service)})."
    )
    return value


def setup_credentials(creds: Credentials) -> int:
    """Asks for each credential that is not in the keyring yet."""
    if not interactive():
        raise Failure("`credentials setup` needs a terminal.")
    for var in creds.vars:
        try:
            stored = creds.get(var.name)
        except KeyringError as e:
            raise Failure("No usable keyring.", str(e)) from e
        if stored:
            console.print(f"[green]✓[/] {var.name} is in the keyring.")
            continue
        enter(creds, var)
    return 0


def credentials_command(config: Config, args: list[str]) -> int:
    """`credentials`, `credentials setup`, `credentials set|delete VAR`."""
    creds = config.credentials
    if creds is None:
        raise Failure(
            f"No [credentials] in {config.tofu_dir / CONFIG_FILE}.",
            "Name a keyring service and the variables, e.g.:\n\n"
            "  [credentials]\n"
            '  service = "<org>-<repo>"\n\n'
            "  [credentials.env.CLOUDFLARE_API_TOKEN]\n"
            '  description = "Cloudflare API token"\n'
            '  url = "https://dash.cloudflare.com/profile/api-tokens"\n'
            '  steps = "Create Token > Custom token."\n'
            '  scopes = ["Zone / DNS / Edit"]',
        )
    if not args:
        table = Table(show_header=False, box=None, padding=(0, 2))
        for name, source in creds.sources().items():
            ok = source in ("environment", "keyring")
            table.add_row("[green]✓[/]" if ok else "[red]✗[/]", name, source)
        console.print(f"[dim]keyring service {escape(creds.service)}[/]")
        console.print(table)
        return 0
    if args == ["setup"]:
        return setup_credentials(creds)
    if len(args) != 2 or args[0] not in ("set", "delete"):
        raise Failure("Usage: tofu-sops credentials [setup | set VAR | delete VAR]")
    action, name = args
    var = creds.var(name)
    if var is None:
        raise Failure(
            f"{name} is not listed in {config.tofu_dir / CONFIG_FILE}.",
            f"Listed: {', '.join(creds.env) or 'none'}.",
        )
    if action == "set":
        enter(creds, var, required=True)
        return 0
    try:
        deleted = creds.delete(name)
    except KeyringError as e:
        raise Failure("No usable keyring.", str(e)) from e
    if deleted:
        console.print(f"[green]✓[/] Deleted {name} from the keyring.")
    else:
        console.print(f"[dim]{name} was not in the keyring.[/]")
    return 0


def interactive() -> bool:
    return sys.stdin.isatty() and console.is_terminal


def confirm(question: str) -> bool:
    return Confirm.ask(question, console=console, default=True)


def offer_commit(config: Config, command: str) -> None:
    """Commit the changed state file, only it, and push, each if confirmed."""
    repo = config.repo
    if repo is None:
        return
    console.print(f"[yellow]●[/] [bold]{config.state}[/] changed.")
    if not confirm(f"Commit {config.state}?"):
        console.print("[dim]Not committed; the state lives in git, commit it soon.[/]")
        return
    # Only the state file, whatever else is staged or in the working copy.
    # The message names the command only: its arguments could carry values.
    message = f"OpenTofu state after `tofu {command}`"
    try:
        head = repo.commit(message, [in_repo(repo, config.state)])
    except CommandFailed as e:
        raise Failure(f"{e}.", e.output) from e
    console.print(f"[green]✓[/] Committed {head[:12]}: {escape(message)}")

    branch = repo.branch()
    if not branch:
        console.print(
            "[dim]Not on a branch (detached HEAD, or no jj bookmark on @-): "
            "not pushing.[/]"
        )
        return
    target = push_target(repo, branch)
    if target is None:
        console.print("[dim]No remote to push to.[/]")
        return
    remote, set_upstream, new = target
    label = f"{remote}/{branch}" + (" (new branch)" if new else "")
    if not confirm(f"Push to {label}?"):
        console.print("[dim]Not pushed.[/]")
        return
    # Always the branch of the same name, never an upstream with another
    # name (a branch made from origin/main tracks main).
    try:
        repo.push(remote, branch, set_upstream=set_upstream)
    except CommandFailed as e:
        raise Failure("Push failed; the commit is local.", e.output) from e
    console.print(f"[green]✓[/] Pushed to {remote}/{branch}.")


def push_target(repo: Repo, branch: str) -> tuple[str, bool, bool] | None:
    """(remote, whether to set the upstream, whether the branch is new there).

    The upstream's remote if the upstream is the branch of the same name;
    otherwise `origin`, setting the upstream only when there is none.
    """
    upstream = repo.upstream(branch)
    remote, set_upstream = "origin", upstream is None
    if upstream is not None:
        up_remote, _, up_branch = upstream.partition("/")
        if up_branch == branch:
            remote = up_remote
        else:
            console.print(
                f"[yellow]●[/] The upstream is {escape(upstream)}, "
                f"not {escape(branch)}; pushing to the branch of the same name."
            )
    if not repo.remote_exists(remote):
        return None
    return remote, set_upstream, not repo.remote_has_branch(remote, branch)


def setup(config: Config) -> int:
    """The state passphrase, then (in a terminal) the provider credentials."""
    setup_passphrase(config)
    if config.credentials is not None and interactive():
        return setup_credentials(config.credentials)
    return 0


def setup_passphrase(config: Config) -> None:
    if read_passphrase(config) is not None:
        console.print(f"[green]✓[/] The state passphrase is set ({config.where()}).")
        return
    value = json.dumps(secrets.token_hex(32))
    if config.secrets_file.exists():
        result = subprocess.run(
            [
                "sops",
                "set",
                "--value-stdin",
                str(config.secrets_file),
                json.dumps([config.secrets_key]),
            ],
            input=value,
            capture_output=True,
            text=True,
            check=False,
        )
        if result.returncode != 0:
            raise Failure(
                f"sops set failed on {config.secrets_file}.", result.stderr.strip()
            )
    else:
        result = subprocess.run(
            [
                "sops",
                "encrypt",
                "--filename-override",
                str(config.secrets_file),
                "--input-type",
                "json",
                "--output-type",
                "yaml",
                "/dev/stdin",
            ],
            input=json.dumps({config.secrets_key: json.loads(value)}),
            capture_output=True,
            text=True,
            check=False,
        )
        if result.returncode != 0:
            raise Failure(
                f"sops cannot create {config.secrets_file}.",
                "Add a creation rule for it to .sops.yaml, encrypted to the admins "
                "only, e.g.:\n\n"
                f"  - path_regex: {re.escape(config.secrets_file.as_posix())}$\n"
                "    key_groups:\n"
                "      - age:\n"
                "          - *admin_<name>\n\n" + result.stderr.strip(),
            )
        config.secrets_file.parent.mkdir(parents=True, exist_ok=True)
        config.secrets_file.write_text(result.stdout)
    console.print(
        f"[green]✓[/] Created the state passphrase ({config.where()}). "
        f"Commit {config.secrets_file}."
    )


def status(config: Config) -> int:
    table = Table(show_header=False, box=None, padding=(0, 2))
    problems = 0

    def row(name: str, ok: bool | None, text: str) -> None:
        nonlocal problems
        mark = {True: "[green]✓[/]", False: "[red]✗[/]", None: "[yellow]·[/]"}[ok]
        problems += ok is False
        table.add_row(mark, name, text)

    row(
        "directory",
        config.tofu_dir.is_dir(),
        f"{config.tofu_dir}/"
        if config.tofu_dir.is_dir()
        else f"{config.tofu_dir}/ missing",
    )
    try:
        passphrase = read_passphrase(config)
        row(
            "passphrase",
            passphrase is not None,
            config.where()
            if passphrase
            else f"missing at {config.where()} (tofu-sops setup)",
        )
    except Failure as e:
        row("passphrase", False, str(e))
    kind = backend_type(config.tofu_dir)
    if kind == "local" and config.remote.remote:
        row(
            "backend",
            False if local_state(config) else None,
            f"not initialized, [state] in {config.tofu_dir / CONFIG_FILE} "
            "expects a remote one: "
            + (
                f"move {config.state} there with tofu-sops init -migrate-state"
                if local_state(config)
                else "the next command runs tofu init first"
            ),
        )
    elif kind == "local":
        encrypted = state_encrypted(config.state)
        row(
            "state",
            encrypted,
            {
                None: f"{config.state} does not exist yet",
                True: f"{config.state}, encrypted",
                False: f"{config.state} is NOT encrypted",
            }[encrypted],
        )
    else:
        remote_status(config, row)
    events_status(config, row)
    if config.credentials is not None:
        for name, source in config.credentials.sources().items():
            row(
                name,
                True if source in ("environment", "keyring") else None,
                {
                    "environment": "from the environment",
                    "keyring": "from the keyring",
                    "missing": "missing (tofu-sops credentials set)",
                    "no keyring": "not in the environment, no usable keyring",
                }[source],
            )
    if kind != "local" or config.remote.remote:
        console.print(table)
        return 1 if problems else 0
    tracked = git_state(config.repo, config.state)
    row(
        "git",
        {"committed": True, "absent": None}.get(tracked, False),
        {
            "committed": "state committed",
            "changed": "state changed, not committed",
            "untracked": "state not committed yet",
            "absent": "nothing to commit",
            "no git": "not in a git repository",
        }[tracked],
    )
    console.print(table)
    return 1 if problems else 0


def events_status(config: Config, row: Callable[[str, bool | None, str], None]) -> None:
    """Whether runs are recorded, and how many requests wait."""
    if config.events_error:
        row("events", False, escape(config.events_error))
        return
    if config.events is None:
        return
    queued = Queue(default_dir()).status().queued
    off = " (off: TOFU_SOPS_EVENTS=off)" if events.turned_off() else ""
    row(
        "events",
        True if not queued else None,
        f"{queued} queued{off} (tofu-sops events)",
    )


def remote_status(config: Config, row: Callable[[str, bool | None, str], None]) -> None:
    """The remote state, its lock and its snapshots."""
    kind = backend_type(config.tofu_dir)
    if config.state.exists():
        row(
            "local state",
            False,
            f"{config.state} is left from before the {kind} backend: remove it",
        )
    s3 = S3State.load(config.tofu_dir)
    if s3 is None:
        row("state", None, f"in the {kind} backend")
        return
    env = dict(os.environ)
    try:
        fill_sops_env(config, env)
    except Failure as e:
        row("state", False, escape(str(e)))
        return
    try:
        client = s3.client(env)
        etag = s3.etag(client)
        lock = s3.lock(client)
        copies = (
            s3.snapshots(client, config.remote.history) if config.remote.history else []
        )
    except Exception as e:
        row("state", False, escape(f"{s3.url}: {e}"))
        return
    row("state", True, escape(s3.url if etag else f"{s3.url}, no state yet"))
    row(
        "lock",
        True if lock is None else None,
        "free" if lock is None else escape(describe_lock(lock)),
    )
    if config.remote.history:
        latest = copies[-1] if copies else None
        row(
            "history",
            True if latest else None,
            escape(
                f"copies: {len(copies)}; latest {latest['Key']}, written "
                f"{latest['LastModified']:%Y-%m-%d %H:%M:%S %Z}"
                if latest
                else f"no copies under {config.remote.history} yet"
            ),
        )


def parse(argv: list[str]) -> tuple[argparse.Namespace, list[str]]:
    parser = argparse.ArgumentParser(
        prog="tofu-sops",
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        "--dir", default="tofu", help="OpenTofu directory (default: tofu)"
    )
    parser.add_argument(
        "--secrets-file",
        default="secrets/admin.yaml",
        help="sops file with the passphrase (default: secrets/admin.yaml)",
    )
    parser.add_argument(
        "--secrets-key",
        default="tofu_state_passphrase",
        help="key in that file (default: tofu_state_passphrase)",
    )
    parser.add_argument(
        "args", nargs=argparse.REMAINDER, help="tofu command and arguments"
    )
    ns = parser.parse_args(argv)
    if not ns.args:
        parser.error(
            "give a tofu command (plan, apply, ...), check, setup, status "
            "or credentials"
        )
    return ns, ns.args


def dispatch(config: Config, args: list[str]) -> int:
    """tofu-sops's own commands, else tofu's."""
    own = {"credentials": credentials_command, "check": check, "events": events_command}
    if args[0] in own:
        return own[args[0]](config, args[1:])
    if args in (["setup"], ["status"]):
        return setup(config) if args == ["setup"] else status(config)
    run_id = new_run_id()
    late = (events.timestamp(), time.monotonic())
    try:
        if needs_init(args):
            code = auto_init(config, parent_id=run_id)
            if code:
                return code
        return run_tofu(config, args, run_id=run_id)
    finally:
        # The automatic init's parent, when its own start record was not
        # written: tofu did not run for it (NOT_RUN), or its record failed.
        record_parent(config, args, run_id, RAN.get(run_id, NOT_RUN), late)


def main(argv: list[str] | None = None) -> int:
    ns, args = parse(sys.argv[1:] if argv is None else argv)
    repo = find_repo()
    root = project_root(repo, Path.cwd())
    os.chdir(root)
    try:
        config = Config(
            root=root,
            repo=repo,
            tofu_dir=Path(ns.dir),
            secrets_file=Path(ns.secrets_file),
            secrets_key=ns.secrets_key,
            credentials=load_credentials(Path(ns.dir)),
            remote=load_state_config(Path(ns.dir)),
            **load_events_config(Path(ns.dir)),
        )
        check_names(config)
        return dispatch(config, args)
    except Failure as e:
        body = f"[bold]{escape(str(e))}[/]"
        if e.hint:
            body += "\n\n" + escape(e.hint)
        console.print(Panel(body, title="tofu-sops", border_style="red", expand=False))
        return 1
    except FileNotFoundError as e:
        console.print(
            f"[red]tofu-sops: {escape(e.filename or str(e))} not found on PATH[/]"
        )
        return 127


if __name__ == "__main__":
    sys.exit(main())
