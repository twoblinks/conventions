"""The detached worker of a recorded run (`tofu_sops.events.spawn_worker`).

Reads its payload (JSON) from stdin. After a run that can change the state,
runs `tofu state pull` with the environment the payload gives (the only
place the passphrase is), queues the state's records, then sends the queue.
Its own environment is PATH, HOME and the locale; its output is closed.
"""

from __future__ import annotations

import json
import subprocess
import sys
from pathlib import Path
from typing import Any

from tofu_sops.digests import Digester, Scope
from tofu_sops.events import MAX_PAYLOAD
from tofu_sops.queue import Queue, Sender
from tofu_sops.secret import Passphrase
from tofu_sops.staterecords import state_records

PULL_SECONDS = 60


def read_payload() -> dict[str, Any] | None:
    data = sys.stdin.buffer.read(MAX_PAYLOAD + 1)
    if len(data) > MAX_PAYLOAD:
        return None
    try:
        payload = json.loads(data)
    except ValueError:
        return None
    return payload if isinstance(payload, dict) else None


def pull_state(tofu_dir: str, env: dict[str, Passphrase]) -> dict[str, Any] | None:
    """The state, decrypted by tofu; None if there is none."""
    result = subprocess.run(
        ["tofu", f"-chdir={tofu_dir}", "state", "pull"],
        env={k: v.reveal() for k, v in env.items()},
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=PULL_SECONDS,
        check=False,
    )
    if result.returncode != 0:
        # tofu's errors may quote the configuration: only the exit code.
        raise RuntimeError(f"tofu state pull exited with {result.returncode}")
    if not result.stdout.strip():
        return None
    state = json.loads(result.stdout)
    return state if isinstance(state, dict) else None


def record_state(queue: Queue, host: str, spec: dict[str, Any]) -> None:
    env = {str(k): Passphrase(str(v)) for k, v in dict(spec["env"]).items()}
    passphrase = env.get(str(spec["passphrase_var"]))
    if passphrase is None:
        return
    state = pull_state(str(spec["tofu_dir"]), env)
    if state is None:
        return
    digester = Digester(passphrase.reveal(), Scope(tuple(map(str, spec["scope"]))))
    allowlist = {
        str(k): [str(n) for n in v] for k, v in dict(spec["allowlist"]).items()
    }
    queue.put(state_records(state, digester, allowlist, spec["attributes"]), host)


def main() -> int:
    payload = read_payload()
    if payload is None:
        return 1
    queue = Queue(Path(payload["queue"]))
    if payload.get("state"):
        try:
            record_state(queue, str(payload["host"]), payload["state"])
        except Exception as e:  # recorded as the last error
            queue.note_error(f"state not recorded: {type(e).__name__}: {e}")
    queue.send(Sender(str(payload["url"]), str(payload.get("netrc") or "")))
    return 0
