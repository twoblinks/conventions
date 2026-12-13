"""tofu-sops against real sops, age and git, with a fake `tofu` that records
its arguments, its working directory option and whether it got the
passphrase, and can write a state file or run a hook. The s3 backend
against a local S3 server (moto), whose state the hook changes."""

from __future__ import annotations

import json
import os
import shutil
import socket
import stat
import subprocess
import sys
import urllib.request
from collections.abc import Iterator
from pathlib import Path
from typing import Any

import boto3
import keyring
import keyring.backend
import keyring.errors
import pytest
from botocore.stub import ANY, Stubber
from gitjj import Repo
from moto.server import ThreadedMotoServer

from tofu_sops import cli
from tofu_sops.backend import S3State, StateConfig
from tofu_sops.initialized import init_reason, platform_dir

# The real one, for a test of what it records; the fixture `repo` puts a
# fake one first on PATH.
REAL_TOFU = shutil.which("tofu")

pytestmark = pytest.mark.skipif(
    not all(shutil.which(t) for t in ("sops", "age-keygen", "git")),
    reason="needs sops, age and git",
)

FAKE_TOFU = """#!/bin/sh
# Records the call, appends it to the list of calls and counts them; with
# INIT_EXIT, `init` exits with it, else creates .terraform/ as tofu does.
# With STATE=<content>, writes it as the state file; with HOOK=<shell code>,
# runs it. Exits with EXIT, or with the n-th code of EXIT_SEQ on the n-th
# call (the last one from then on).
dir="${1#-chdir=}"
shift
printf '%s\\n' "$*" > "$RECORD"
printf '%s\\n' "$*" >> "$RECORD.all"
if [ "$1" = init ]; then
    if [ -n "$INIT_EXIT" ]; then exit "$INIT_EXIT"; fi
    mkdir -p "$dir/.terraform"
fi
printf '%s' "$TF_VAR_state_passphrase" > "$RECORD.passphrase"
n=0
if [ -f "$RECORD.count" ]; then n=$(cat "$RECORD.count"); fi
n=$((n + 1))
printf '%s' "$n" > "$RECORD.count"
if [ -n "$STATE" ]; then printf '%s' "$STATE" > "$dir/terraform.tfstate"; fi
if [ -n "$HOOK" ]; then eval "$HOOK"; fi
if [ -n "$EXIT_SEQ" ]; then
    # shellcheck disable=SC2086
    set -- $EXIT_SEQ
    if [ "$n" -le "$#" ]; then eval "exit \\${$n}"; fi
    eval "exit \\${$#}"
fi
exit "${EXIT:-0}"
"""

ENCRYPTED_STATE = json.dumps(
    {"meta": {}, "encrypted_data": "x", "encryption_version": "v0"}
)


def git(repo: Path, *args: str) -> None:
    subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True)


@pytest.fixture
def repo(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    """A git repository with a .sops.yaml rule for secrets/admin.yaml and tofu/."""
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
    git(repo, "init", "-q")
    git(repo, "add", ".")
    git(repo, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "init")

    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    tofu = bin_dir / "tofu"
    tofu.write_text(FAKE_TOFU)
    tofu.chmod(tofu.stat().st_mode | stat.S_IEXEC)

    monkeypatch.setenv("PATH", f"{bin_dir}{os.pathsep}{os.environ['PATH']}")
    monkeypatch.setenv("SOPS_AGE_KEY_FILE", str(key))
    monkeypatch.setenv("RECORD", str(tmp_path / "record"))
    monkeypatch.setenv("HOME", str(tmp_path))
    monkeypatch.delenv("STATE", raising=False)
    monkeypatch.delenv("EXIT", raising=False)
    monkeypatch.delenv("EXIT_SEQ", raising=False)
    monkeypatch.delenv("HOOK", raising=False)
    monkeypatch.delenv("INIT_EXIT", raising=False)
    monkeypatch.chdir(repo)
    return repo


def record(repo: Path) -> tuple[str, str]:
    base = repo.parent / "record"
    return base.read_text().strip(), (repo.parent / "record.passphrase").read_text()


def calls(repo: Path) -> int:
    return int((repo.parent / "record.count").read_text())


def tofu_calls(repo: Path) -> list[str]:
    """Each call's arguments, in order."""
    return (repo.parent / "record.all").read_text().splitlines()


def sops_value(repo: Path) -> str:
    return subprocess.run(
        [
            "sops",
            "decrypt",
            "--extract",
            '["tofu_state_passphrase"]',
            "secrets/admin.yaml",
        ],
        cwd=repo,
        check=True,
        capture_output=True,
        text=True,
    ).stdout


def test_setup_creates_the_passphrase_once(
    repo: Path, capfd: pytest.CaptureFixture
) -> None:
    assert cli.main(["setup"]) == 0
    first = sops_value(repo)
    assert len(first) == 64
    assert "Created" in capfd.readouterr().err
    assert cli.main(["setup"]) == 0
    assert sops_value(repo) == first
    assert "is set" in capfd.readouterr().err


def test_setup_adds_the_key_to_an_existing_file(repo: Path) -> None:
    (repo / "secrets").mkdir()
    subprocess.run(
        [
            "sops",
            "encrypt",
            "--filename-override",
            "secrets/admin.yaml",
            "--input-type",
            "json",
            "--output-type",
            "yaml",
            "/dev/stdin",
        ],
        input='{"other": "x"}',
        stdout=(repo / "secrets/admin.yaml").open("w"),
        check=True,
        text=True,
    )
    assert cli.main(["setup"]) == 0
    assert len(sops_value(repo)) == 64


def test_setup_without_a_creation_rule_says_what_to_add(
    repo: Path, capfd: pytest.CaptureFixture
) -> None:
    assert cli.main(["--secrets-file", "secrets/other.yaml", "setup"]) == 1
    err = capfd.readouterr().err
    assert "creation rule" in err
    assert "secrets/other\\.yaml$" in err


def test_runs_tofu_with_the_passphrase(
    repo: Path, capfd: pytest.CaptureFixture
) -> None:
    cli.main(["setup"])
    assert cli.main(["plan", "-out", "x", "-var=a=b"]) == 0
    args, passphrase = record(repo)
    assert args == "plan -out x -var=a=b"
    assert passphrase == sops_value(repo)
    err = capfd.readouterr().err
    # Never printed, only passed.
    assert passphrase not in err
    assert "tofu plan -out x -var=a=b" in err


def test_from_a_subdirectory_runs_at_the_repository_root(repo: Path) -> None:
    cli.main(["setup"])
    os.chdir(repo / "tofu")
    assert cli.main(["validate"]) == 0
    assert record(repo)[0] == "validate"


def test_a_project_in_a_monorepo(
    repo: Path, monkeypatch: pytest.MonkeyPatch, answers: list[bool]
) -> None:
    """The nearest .sops.yaml marks the project: its tofu/ and secrets/."""
    project = repo / "project"
    project.mkdir()
    (repo / ".sops.yaml").rename(project / ".sops.yaml")
    (repo / "tofu").rename(project / "tofu")
    git(repo, "add", "-A")
    git(repo, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "move")
    monkeypatch.chdir(project / "tofu")
    assert cli.main(["setup"]) == 0
    assert (project / "secrets/admin.yaml").is_file()
    assert not (repo / "secrets").exists()
    for var in ("GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"):
        monkeypatch.setenv(var, "t")
    for var in ("GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"):
        monkeypatch.setenv(var, "t@t")
    monkeypatch.setenv("STATE", ENCRYPTED_STATE)
    answers.extend([True, False])
    assert cli.main(["apply"]) == 0
    assert record(repo)[1] == sops_value(project)
    shown = subprocess.run(
        ["git", "-C", str(repo), "show", "--name-only", "--format=", "HEAD"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.split()
    assert shown == ["project/tofu/terraform.tfstate"]


def test_passes_tofus_exit_code(repo: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    cli.main(["setup"])
    monkeypatch.setenv("EXIT", "3")
    assert cli.main(["apply"]) == 3


def test_check_is_a_plan_with_a_detailed_exit_code(
    repo: Path, capfd: pytest.CaptureFixture
) -> None:
    cli.main(["setup"])
    assert cli.main(["check", "-var=a=b"]) == 0
    assert record(repo)[0] == "plan -input=false -detailed-exitcode -var=a=b"
    assert calls(repo) == 1
    assert "nothing would change" in capfd.readouterr().err


def test_check_does_not_offer_to_commit_the_state(
    repo: Path, monkeypatch: pytest.MonkeyPatch, answers: list[bool]
) -> None:
    """A plan writes no state; a state left uncommitted by an earlier apply is
    not `check`'s business."""
    cli.main(["setup"])
    (repo / "tofu/terraform.tfstate").write_text(ENCRYPTED_STATE)
    # `confirm` would fail on the empty answers; no commit is made.
    assert cli.main(["check"]) == 0
    assert log(repo) == ["init"]


def test_check_reports_a_plan_with_changes(
    repo: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture
) -> None:
    cli.main(["setup"])
    monkeypatch.setenv("EXIT", "2")
    assert cli.main(["check"]) == 2
    # Changes are an answer, not a failure: no retry, no "tofu exited" line.
    assert calls(repo) == 1
    err = capfd.readouterr().err
    assert "wants changes" in err
    assert "tofu exited" not in err


def test_check_retries_a_failed_plan(
    repo: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture
) -> None:
    cli.main(["setup"])
    monkeypatch.setattr(cli, "CHECK_RETRY_SECONDS", 0)
    monkeypatch.setenv("EXIT_SEQ", "1 0")
    assert cli.main(["check"]) == 0
    assert calls(repo) == 2
    assert "trying again" in capfd.readouterr().err


def test_check_gives_up_after_the_attempts(
    repo: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture
) -> None:
    cli.main(["setup"])
    monkeypatch.setattr(cli, "CHECK_RETRY_SECONDS", 0)
    monkeypatch.setenv("EXIT", "1")
    assert cli.main(["check"]) == 1
    assert calls(repo) == cli.CHECK_ATTEMPTS
    assert "plan failed (1)" in capfd.readouterr().err


def test_without_passphrase_tofu_does_not_run(
    repo: Path, capfd: pytest.CaptureFixture
) -> None:
    assert cli.main(["plan"]) == 1
    assert not (repo.parent / "record").exists()
    assert "tofu-sops setup" in capfd.readouterr().err


def test_reminds_to_commit_a_changed_state(
    repo: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture
) -> None:
    cli.main(["setup"])
    capfd.readouterr()
    monkeypatch.setenv("STATE", ENCRYPTED_STATE)
    assert cli.main(["apply"]) == 0
    err = capfd.readouterr().err
    assert "state changed" in err
    assert "plaintext" not in err

    git(repo, "add", ".")
    git(repo, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "state")
    assert cli.main(["apply"]) == 0
    assert "state changed" not in capfd.readouterr().err


def test_warns_about_a_plaintext_state(
    repo: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture
) -> None:
    cli.main(["setup"])
    monkeypatch.setenv("STATE", json.dumps({"version": 4, "resources": []}))
    cli.main(["apply"])
    assert "not encrypted" in capfd.readouterr().err


def test_status(
    repo: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture
) -> None:
    assert cli.main(["status"]) == 1
    assert "missing" in capfd.readouterr().err
    cli.main(["setup"])
    capfd.readouterr()
    assert cli.main(["status"]) == 0
    monkeypatch.setenv("STATE", ENCRYPTED_STATE)
    cli.main(["apply"])
    capfd.readouterr()
    assert cli.main(["status"]) == 1
    assert "not committed" in capfd.readouterr().err


def test_passphrase_repr_is_redacted() -> None:
    p = cli.Passphrase("hunter2")
    assert "hunter2" not in repr(p)
    assert "hunter2" not in str(p)
    assert p.reveal() == "hunter2"


def test_no_command_is_an_error(capfd: pytest.CaptureFixture) -> None:
    with pytest.raises(SystemExit):
        cli.main([])


@pytest.fixture
def answers(monkeypatch: pytest.MonkeyPatch) -> list[bool]:
    """Answers to the confirmations, in order; makes the session interactive."""
    queue: list[bool] = []
    monkeypatch.setattr(cli, "interactive", lambda: True)
    monkeypatch.setattr(cli, "confirm", lambda _question: queue.pop(0))
    return queue


def log(repo: Path, ref: str = "HEAD") -> list[str]:
    out = subprocess.run(
        ["git", "-C", str(repo), "log", "--format=%s", ref],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return out.splitlines()


def with_remote(repo: Path) -> Path:
    remote = repo.parent / "remote.git"
    subprocess.run(["git", "init", "-q", "--bare", str(remote)], check=True)
    git(repo, "remote", "add", "origin", str(remote))
    return remote


def test_commits_only_the_state_and_pushes(
    repo: Path, monkeypatch: pytest.MonkeyPatch, answers: list[bool]
) -> None:
    remote = with_remote(repo)
    cli.main(["setup"])
    # Staged but unrelated: must stay out of the commit.
    (repo / "other.txt").write_text("x")
    git(repo, "add", "other.txt")
    monkeypatch.setenv("GIT_AUTHOR_NAME", "t")
    monkeypatch.setenv("GIT_AUTHOR_EMAIL", "t@t")
    monkeypatch.setenv("GIT_COMMITTER_NAME", "t")
    monkeypatch.setenv("GIT_COMMITTER_EMAIL", "t@t")
    monkeypatch.setenv("STATE", ENCRYPTED_STATE)
    answers.extend([True, True])
    assert cli.main(["apply", "-var=secret=x"]) == 0
    assert answers == []
    assert log(repo)[0] == "OpenTofu state after `tofu apply`"
    shown = subprocess.run(
        ["git", "-C", str(repo), "show", "--name-only", "--format=", "HEAD"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.split()
    assert shown == ["tofu/terraform.tfstate"]
    branch = subprocess.run(
        ["git", "-C", str(repo), "branch", "--show-current"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()
    assert log(remote, branch)[0] == "OpenTofu state after `tofu apply`"


def test_commit_without_push(
    repo: Path, monkeypatch: pytest.MonkeyPatch, answers: list[bool]
) -> None:
    remote = with_remote(repo)
    cli.main(["setup"])
    for var in ("GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"):
        monkeypatch.setenv(var, "t")
    for var in ("GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"):
        monkeypatch.setenv(var, "t@t")
    monkeypatch.setenv("STATE", ENCRYPTED_STATE)
    answers.extend([True, False])
    assert cli.main(["apply"]) == 0
    assert log(repo)[0] == "OpenTofu state after `tofu apply`"
    refs = subprocess.run(
        ["git", "-C", str(remote), "for-each-ref"],
        capture_output=True,
        text=True,
        check=True,
    ).stdout
    assert refs == ""


def test_declined_commit_leaves_the_state(
    repo: Path, monkeypatch: pytest.MonkeyPatch, answers: list[bool]
) -> None:
    cli.main(["setup"])
    monkeypatch.setenv("STATE", ENCRYPTED_STATE)
    answers.append(False)
    assert cli.main(["apply"]) == 0
    assert log(repo) == ["init"]
    state = repo / "tofu/terraform.tfstate"
    assert cli.git_state(Repo.find(repo), state) == "untracked"


def test_no_offer_for_a_plaintext_state(
    repo: Path, monkeypatch: pytest.MonkeyPatch, answers: list[bool]
) -> None:
    cli.main(["setup"])
    monkeypatch.setenv("STATE", json.dumps({"version": 4}))
    assert cli.main(["apply"]) == 0
    assert log(repo) == ["init"]


def committer(monkeypatch: pytest.MonkeyPatch) -> None:
    for var in ("GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"):
        monkeypatch.setenv(var, "t")
    for var in ("GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"):
        monkeypatch.setenv(var, "t@t")


def test_upstream_with_another_name_pushes_to_the_same_name(
    repo: Path,
    monkeypatch: pytest.MonkeyPatch,
    answers: list[bool],
    capfd: pytest.CaptureFixture,
) -> None:
    """A branch made from origin/main tracks main; the state must not go there."""
    remote = with_remote(repo)
    git(repo, "push", "-q", "origin", "HEAD:refs/heads/main")
    git(repo, "fetch", "-q", "origin")
    git(repo, "checkout", "-q", "-b", "feature", "--track", "origin/main")
    cli.main(["setup"])
    committer(monkeypatch)
    monkeypatch.setenv("STATE", ENCRYPTED_STATE)
    capfd.readouterr()
    answers.extend([True, True])
    assert cli.main(["apply"]) == 0
    err = capfd.readouterr().err
    assert "not feature" in err
    assert log(remote, "main") == ["init"]
    assert log(remote, "feature")[0] == "OpenTofu state after `tofu apply`"


def test_existing_remote_branch_is_not_called_new(
    repo: Path,
    monkeypatch: pytest.MonkeyPatch,
    answers: list[bool],
    capfd: pytest.CaptureFixture,
) -> None:
    with_remote(repo)
    branch = subprocess.run(
        ["git", "-C", str(repo), "branch", "--show-current"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()
    # On the remote, but no upstream configured.
    git(repo, "push", "-q", "origin", "HEAD")
    cli.main(["setup"])
    committer(monkeypatch)
    monkeypatch.setenv("STATE", ENCRYPTED_STATE)
    questions: list[str] = []
    monkeypatch.setattr(cli, "confirm", lambda q: questions.append(q) or True)
    assert cli.main(["apply"]) == 0
    assert questions[-1] == f"Push to origin/{branch}?"


def test_new_remote_branch_is_called_new(
    repo: Path, monkeypatch: pytest.MonkeyPatch, answers: list[bool]
) -> None:
    with_remote(repo)
    cli.main(["setup"])
    committer(monkeypatch)
    monkeypatch.setenv("STATE", ENCRYPTED_STATE)
    questions: list[str] = []
    monkeypatch.setattr(cli, "confirm", lambda q: questions.append(q) or True)
    assert cli.main(["apply"]) == 0
    assert questions[-1].endswith("(new branch)?")


@pytest.mark.skipif(not shutil.which("jj"), reason="needs jj")
def test_commits_and_pushes_in_a_jj_workspace(
    repo: Path, monkeypatch: pytest.MonkeyPatch, answers: list[bool]
) -> None:
    """A colocated jj workspace: the commit goes through jj, onto main."""
    remote = with_remote(repo)
    git(repo, "branch", "-M", "main")
    git(repo, "push", "-q", "-u", "origin", "main")
    config = repo.parent / "jj.toml"
    config.write_text('[user]\nname = "t"\nemail = "t@t"\n')
    monkeypatch.setenv("JJ_CONFIG", str(config))
    ws = repo.parent / "ws"
    for cmd in (
        ["git", "init", "--colocate", "."],
        ["bookmark", "track", "main@origin"],
        ["workspace", "add", str(ws), "-r", "main"],
    ):
        subprocess.run(["jj", *cmd], cwd=repo, check=True, capture_output=True)
    (ws / "tofu").mkdir()  # empty, so not in git
    monkeypatch.chdir(ws)
    cli.main(["setup"])
    monkeypatch.setenv("STATE", ENCRYPTED_STATE)
    answers.extend([True, True])
    assert cli.main(["apply"]) == 0
    assert answers == []
    assert log(remote, "main")[0] == "OpenTofu state after `tofu apply`"
    shown = subprocess.run(
        ["git", "-C", str(remote), "show", "--name-only", "--format=", "main"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.split()
    assert shown == ["tofu/terraform.tfstate"]


class MemoryKeyring(keyring.backend.KeyringBackend):
    """A keyring in a dict, for the tests."""

    priority = 1

    def __init__(self) -> None:
        super().__init__()
        self.entries: dict[tuple[str, str], str] = {}

    def get_password(self, service: str, username: str) -> str | None:
        return self.entries.get((service, username))

    def set_password(self, service: str, username: str, password: str) -> None:
        self.entries[(service, username)] = password

    def delete_password(self, service: str, username: str) -> None:
        if self.entries.pop((service, username), None) is None:
            raise keyring.errors.PasswordDeleteError(username)


CREDENTIALS_TOML = """
[credentials]
service = "test-repo"

[credentials.env.HCLOUD_TOKEN]
description = "Hetzner Cloud API token"
url = "https://console.hetzner.cloud/projects"
steps = "Security > API tokens > Generate API token."
scopes = ["Read & Write"]
"""

FAKE_TOFU_ENV = """#!/bin/sh
dir="${1#-chdir=}"
printf '%s' "${HCLOUD_TOKEN-unset}" > "$RECORD.hcloud"
printf '%s' "${TF_VAR_hcloud_token-unset}" > "$RECORD.tfvar"
"""


@pytest.fixture
def keys(repo: Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[MemoryKeyring]:
    """A memory keyring, a credentials config and the passphrase."""
    ring = MemoryKeyring()
    previous = keyring.get_keyring()
    keyring.set_keyring(ring)
    (repo / "tofu" / "tofu-sops.toml").write_text(CREDENTIALS_TOML)
    tofu = Path(shutil.which("tofu") or "")
    tofu.write_text(FAKE_TOFU_ENV)
    monkeypatch.delenv("HCLOUD_TOKEN", raising=False)
    assert cli.main(["setup"]) == 0
    yield ring
    keyring.set_keyring(previous)


def hcloud_seen(repo: Path) -> str:
    return (repo.parent / "record.hcloud").read_text()


def test_credentials_come_from_the_keyring(
    repo: Path, keys: MemoryKeyring, capfd: pytest.CaptureFixture
) -> None:
    keys.set_password("test-repo", "HCLOUD_TOKEN", "from-keyring")
    capfd.readouterr()
    assert cli.main(["plan"]) == 0
    assert hcloud_seen(repo) == "from-keyring"
    err = capfd.readouterr().err
    assert "from the keyring: HCLOUD_TOKEN" in err
    assert "from-keyring" not in err


def test_tofu_var_gets_the_value_too(
    repo: Path, keys: MemoryKeyring, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.delenv("TF_VAR_hcloud_token", raising=False)
    config = repo / "tofu" / "tofu-sops.toml"
    config.write_text(
        CREDENTIALS_TOML.replace(
            'scopes = ["Read & Write"]',
            'scopes = ["Read & Write"]\ntofu_var = "hcloud_token"',
        )
    )
    keys.set_password("test-repo", "HCLOUD_TOKEN", "from-keyring")
    assert cli.main(["plan"]) == 0
    assert hcloud_seen(repo) == "from-keyring"
    assert (repo.parent / "record.tfvar").read_text() == "from-keyring"
    monkeypatch.setenv("TF_VAR_hcloud_token", "own")
    assert cli.main(["plan"]) == 0
    assert (repo.parent / "record.tfvar").read_text() == "own"


def test_env_false_passes_only_the_tofu_var(
    repo: Path, keys: MemoryKeyring, monkeypatch: pytest.MonkeyPatch
) -> None:
    """The entry keeps its name; the variable of that name is left alone,
    also when the environment has one (it is not this credential)."""
    monkeypatch.delenv("TF_VAR_hcloud_token", raising=False)
    monkeypatch.setenv("HCLOUD_TOKEN", "something-else")
    config = repo / "tofu" / "tofu-sops.toml"
    config.write_text(
        CREDENTIALS_TOML.replace(
            'scopes = ["Read & Write"]',
            'scopes = ["Read & Write"]\ntofu_var = "hcloud_token"\nenv = false',
        )
    )
    keys.set_password("test-repo", "HCLOUD_TOKEN", "from-keyring")
    assert cli.main(["plan"]) == 0
    assert hcloud_seen(repo) == "something-else"
    assert (repo.parent / "record.tfvar").read_text() == "from-keyring"


def test_env_false_needs_a_tofu_var(repo: Path, capfd: pytest.CaptureFixture) -> None:
    (repo / "tofu" / "tofu-sops.toml").write_text(
        CREDENTIALS_TOML.replace(
            'scopes = ["Read & Write"]', 'scopes = ["Read & Write"]\nenv = false'
        )
    )
    assert cli.main(["credentials"]) == 1
    assert "needs a" in capfd.readouterr().err


def test_without_tofu_var_nothing_more_is_set(
    repo: Path, keys: MemoryKeyring, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.delenv("TF_VAR_hcloud_token", raising=False)
    keys.set_password("test-repo", "HCLOUD_TOKEN", "from-keyring")
    assert cli.main(["plan"]) == 0
    assert (repo.parent / "record.tfvar").read_text() == "unset"


def test_the_environment_wins(
    repo: Path, keys: MemoryKeyring, monkeypatch: pytest.MonkeyPatch
) -> None:
    keys.set_password("test-repo", "HCLOUD_TOKEN", "from-keyring")
    monkeypatch.setenv("HCLOUD_TOKEN", "from-env")
    assert cli.main(["plan"]) == 0
    assert hcloud_seen(repo) == "from-env"


def test_a_missing_credential_is_named_and_tofu_still_runs(
    repo: Path, keys: MemoryKeyring, capfd: pytest.CaptureFixture
) -> None:
    capfd.readouterr()
    assert cli.main(["plan"]) == 0
    assert hcloud_seen(repo) == "unset"
    err = capfd.readouterr().err
    assert "HCLOUD_TOKEN" in err
    assert "credentials setup" in err


def test_set_list_and_delete(
    repo: Path,
    keys: MemoryKeyring,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture,
) -> None:
    monkeypatch.setattr(cli.getpass, "getpass", lambda *_a, **_k: " secret\n")
    assert cli.main(["credentials", "set", "HCLOUD_TOKEN"]) == 0
    assert keys.entries == {("test-repo", "HCLOUD_TOKEN"): "secret"}
    capfd.readouterr()
    assert cli.main(["credentials"]) == 0
    out = capfd.readouterr().err
    assert "keyring" in out
    assert "secret" not in out
    assert cli.main(["credentials", "delete", "HCLOUD_TOKEN"]) == 0
    assert keys.entries == {}


def test_only_listed_variables_can_be_set(
    repo: Path, keys: MemoryKeyring, capfd: pytest.CaptureFixture
) -> None:
    assert cli.main(["credentials", "set", "OTHER"]) == 1
    assert "not listed" in capfd.readouterr().err


def test_credentials_without_config(repo: Path, capfd: pytest.CaptureFixture) -> None:
    assert cli.main(["credentials"]) == 1
    assert "No [credentials]" in capfd.readouterr().err


def test_malformed_config(repo: Path, capfd: pytest.CaptureFixture) -> None:
    (repo / "tofu" / "tofu-sops.toml").write_text("[credentials]\nenv = 1\n")
    assert cli.main(["status"]) == 1
    assert "service" in capfd.readouterr().err
    (repo / "tofu" / "tofu-sops.toml").write_text(
        '[credentials]\nservice = "s"\n[credentials.env.X]\nscope = "typo"\n'
    )
    assert cli.main(["status"]) == 1
    assert "unknown scope" in capfd.readouterr().err


def typed(monkeypatch: pytest.MonkeyPatch, *values: str) -> list[str]:
    """Interactive, with getpass returning `values` in turn; records prompts."""
    queue, prompts = list(values), []

    def getpass(prompt: str, stream: object = None) -> str:
        prompts.append(prompt)
        return queue.pop(0)

    monkeypatch.setattr(cli, "interactive", lambda: True)
    monkeypatch.setattr(cli.getpass, "getpass", getpass)
    return prompts


def test_setup_shows_how_to_create_and_stores(
    repo: Path,
    keys: MemoryKeyring,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture,
) -> None:
    prompts = typed(monkeypatch, "tok\n")
    capfd.readouterr()
    assert cli.main(["credentials", "setup"]) == 0
    assert keys.entries == {("test-repo", "HCLOUD_TOKEN"): "tok"}
    err = capfd.readouterr().err
    assert "console.hetzner.cloud" in err
    assert "Generate API token" in err
    assert "Read & Write" in err
    assert "input hidden" in prompts[0]
    # Stored ones are not asked again.
    assert cli.main(["credentials", "setup"]) == 0
    assert len(prompts) == 1


def test_setup_skips_an_empty_answer(
    repo: Path, keys: MemoryKeyring, monkeypatch: pytest.MonkeyPatch
) -> None:
    typed(monkeypatch, "")
    assert cli.main(["credentials", "setup"]) == 0
    assert keys.entries == {}


def test_setup_needs_a_terminal(
    repo: Path, keys: MemoryKeyring, capfd: pytest.CaptureFixture
) -> None:
    assert cli.main(["credentials", "setup"]) == 1
    assert "terminal" in capfd.readouterr().err


def test_plain_setup_also_asks_for_credentials(
    repo: Path, keys: MemoryKeyring, monkeypatch: pytest.MonkeyPatch
) -> None:
    typed(monkeypatch, "tok")
    assert cli.main(["setup"]) == 0
    assert keys.entries == {("test-repo", "HCLOUD_TOKEN"): "tok"}


def test_a_run_in_a_terminal_asks_for_a_missing_credential(
    repo: Path, keys: MemoryKeyring, monkeypatch: pytest.MonkeyPatch
) -> None:
    typed(monkeypatch, "entered")
    assert cli.main(["plan"]) == 0
    assert hcloud_seen(repo) == "entered"
    assert keys.entries == {("test-repo", "HCLOUD_TOKEN"): "entered"}


def test_set_rejects_an_empty_value(
    repo: Path, keys: MemoryKeyring, monkeypatch: pytest.MonkeyPatch
) -> None:
    typed(monkeypatch, " ")
    assert cli.main(["credentials", "set", "HCLOUD_TOKEN"]) == 1
    assert keys.entries == {}


# The s3 backend.

BUCKET = "state"
KEY = "terraform.tfstate"

STATE_TOML = """
[state]
history = "history/"

[state.sops_env]
AWS_ACCESS_KEY_ID = "state_key_id"
AWS_SECRET_ACCESS_KEY = "state_secret"
"""

# Writes BODY as the remote state, with the credentials tofu got.
PUT_STATE = (
    f'"{sys.executable}" -c \'import boto3, os; boto3.client("s3", '
    'endpoint_url=os.environ["S3_URL"], region_name="us-east-1").put_object('
    f'Bucket="{BUCKET}", Key="{KEY}", Body=os.environ["BODY"].encode())\''
)


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


@pytest.fixture
def s3_url(monkeypatch: pytest.MonkeyPatch) -> Iterator[str]:
    port = free_port()
    server = ThreadedMotoServer(ip_address="127.0.0.1", port=port, verbose=False)
    server.start()
    url = f"http://127.0.0.1:{port}"
    # moto keeps its buckets per process, not per server.
    # Our own server: S310 (URL schemes) does not apply.
    reset = urllib.request.Request(f"{url}/moto-api/reset", method="POST")  # noqa: S310
    urllib.request.urlopen(reset).close()  # noqa: S310
    monkeypatch.setenv("S3_URL", url)
    # The credentials of the hook and of the checks below; moto takes any.
    monkeypatch.setenv("AWS_ACCESS_KEY_ID", "from-the-environment")
    monkeypatch.setenv("AWS_SECRET_ACCESS_KEY", "from-the-environment")
    client(url).create_bucket(Bucket=BUCKET)
    yield url
    server.stop()


def client(url: str) -> Any:
    return boto3.client(
        "s3",
        endpoint_url=url,
        region_name="us-east-1",
        aws_access_key_id="x",
        aws_secret_access_key="x",
    )


def sops_set(repo: Path, key: str, value: str) -> None:
    subprocess.run(
        ["sops", "set", "--value-stdin", "secrets/admin.yaml", json.dumps([key])],
        input=json.dumps(value),
        cwd=repo,
        check=True,
        capture_output=True,
        text=True,
    )


def init_backend(repo: Path, url: str, **extra: str) -> None:
    """What `tofu init` records for an s3 backend."""
    data = repo / "tofu/.terraform"
    data.mkdir(exist_ok=True)
    (data / "terraform.tfstate").write_text(backend_json(url, **extra))


def backend_json(url: str, **extra: str) -> str:
    config = {
        "bucket": BUCKET,
        "key": KEY,
        "region": "us-east-1",
        "endpoints": {"s3": url, "dynamodb": None},
        "use_path_style": True,
        "use_lockfile": True,
        **extra,
    }
    return json.dumps({"version": 3, "backend": {"type": "s3", "config": config}})


@pytest.fixture
def remote(repo: Path, s3_url: str) -> str:
    """A repo whose tofu/ uses the s3 backend, credentials in sops."""
    (repo / "tofu/tofu-sops.toml").write_text(STATE_TOML)
    assert cli.main(["setup"]) == 0
    sops_set(repo, "state_key_id", "key-from-sops")
    sops_set(repo, "state_secret", "secret-from-sops")
    init_backend(repo, s3_url)
    return s3_url


def history(url: str) -> list[str]:
    listed = client(url).list_objects_v2(Bucket=BUCKET, Prefix="history/")
    return sorted(o["Key"] for o in listed.get("Contents", []))


def body(url: str, key: str) -> bytes:
    return client(url).get_object(Bucket=BUCKET, Key=key)["Body"].read()


def test_backend_credentials_come_from_sops(
    repo: Path,
    remote: str,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture,
) -> None:
    """They win over the environment, and are never printed."""
    monkeypatch.setenv("HOOK", 'printf "%s" "$AWS_ACCESS_KEY_ID" > "$RECORD.aws"')
    assert cli.main(["plan"]) == 0
    assert (repo.parent / "record.aws").read_text() == "key-from-sops"
    assert "key-from-sops" not in capfd.readouterr().err


def test_a_missing_sops_value_stops_before_tofu(
    repo: Path, s3_url: str, capfd: pytest.CaptureFixture
) -> None:
    (repo / "tofu/tofu-sops.toml").write_text(STATE_TOML)
    assert cli.main(["setup"]) == 0
    assert cli.main(["plan"]) == 1
    assert not (repo.parent / "record").exists()
    assert "secrets/admin.yaml#state_key_id" in capfd.readouterr().err


def test_a_changed_state_gets_a_snapshot(
    repo: Path,
    remote: str,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture,
) -> None:
    monkeypatch.setenv("HOOK", PUT_STATE)
    monkeypatch.setenv("BODY", "first")
    assert cli.main(["apply"]) == 0
    [first] = history(remote)
    assert first.startswith(f"history/{KEY}.")
    assert body(remote, first) == b"first"
    assert "snapshot" in capfd.readouterr().err

    # Unchanged: no new snapshot.
    monkeypatch.delenv("HOOK")
    assert cli.main(["apply"]) == 0
    assert history(remote) == [first]


def test_the_first_state_of_a_migration_gets_a_snapshot(
    repo: Path, remote: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    """`init -migrate-state`: before it, the backend was local."""
    (repo / "tofu/.terraform/terraform.tfstate").unlink()
    monkeypatch.setenv(
        "HOOK",
        f"{PUT_STATE}; mkdir -p tofu/.terraform; "
        'printf "%s" "$BACKEND" > tofu/.terraform/terraform.tfstate',
    )
    monkeypatch.setenv("BACKEND", backend_json(remote))
    monkeypatch.setenv("BODY", "migrated")
    assert cli.main(["init", "-migrate-state"]) == 0
    assert [body(remote, k) for k in history(remote)] == [b"migrated"]


def test_check_takes_no_snapshot(
    repo: Path, remote: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("HOOK", PUT_STATE)
    monkeypatch.setenv("BODY", "x")
    assert cli.main(["check"]) == 0
    assert history(remote) == []


def test_without_history_no_snapshot(
    repo: Path, remote: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    (repo / "tofu/tofu-sops.toml").write_text(
        STATE_TOML.replace('history = "history/"\n', "")
    )
    monkeypatch.setenv("HOOK", PUT_STATE)
    monkeypatch.setenv("BODY", "x")
    assert cli.main(["apply"]) == 0
    assert history(remote) == []


def test_a_left_over_local_state_is_not_offered_for_a_commit(
    repo: Path,
    remote: str,
    monkeypatch: pytest.MonkeyPatch,
    answers: list[bool],
    capfd: pytest.CaptureFixture,
) -> None:
    """After a migration, the old file is not the state: no commit, and
    `status` says to remove it."""
    (repo / "tofu/terraform.tfstate").write_text("")
    # `confirm` would fail on the empty answers.
    assert cli.main(["apply"]) == 0
    assert "not encrypted" not in capfd.readouterr().err
    assert cli.main(["status"]) == 1
    assert "remove it" in capfd.readouterr().err


def test_status_shows_the_state_the_lock_and_the_history(
    repo: Path,
    remote: str,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture,
) -> None:
    assert cli.main(["status"]) == 0
    err = capfd.readouterr().err
    assert "no state yet" in err
    assert "free" in err

    monkeypatch.setenv("HOOK", PUT_STATE)
    monkeypatch.setenv("BODY", "x")
    cli.main(["apply"])
    client(remote).put_object(
        Bucket=BUCKET,
        Key=KEY + ".tflock",
        Body=json.dumps(
            {
                "ID": "abc",
                "Operation": "OperationTypeApply",
                "Who": "admin@laptop",
                "Created": "2026-10-22T10:00:00Z",
            }
        ).encode(),
    )
    capfd.readouterr()
    assert cli.main(["status"]) == 0
    err = capfd.readouterr().err
    assert "held by admin@laptop" in err
    assert "copies: 1" in err


def test_the_same_variable_from_keyring_and_sops_is_an_error(
    repo: Path, capfd: pytest.CaptureFixture
) -> None:
    (repo / "tofu/tofu-sops.toml").write_text(
        STATE_TOML
        + '\n[credentials]\nservice = "x"\n[credentials.env.AWS_ACCESS_KEY_ID]\n'
    )
    assert cli.main(["status"]) == 1
    assert "in both [credentials] and [state]" in capfd.readouterr().err


def test_malformed_state_config(repo: Path, capfd: pytest.CaptureFixture) -> None:
    (repo / "tofu/tofu-sops.toml").write_text('[state]\nhistory = "history"\n')
    assert cli.main(["status"]) == 1
    assert "key prefix" in capfd.readouterr().err


def test_a_workspace_has_its_own_key(repo: Path, s3_url: str) -> None:
    init_backend(repo, s3_url, workspace_key_prefix="ws")
    (repo / "tofu/.terraform/environment").write_text("staging")
    s3 = S3State.load(repo / "tofu")
    assert s3 is not None
    assert s3.key == f"ws/staging/{KEY}"
    assert s3.endpoint == s3_url
    assert s3.path_style


def test_no_state_table_is_the_default(repo: Path) -> None:
    assert StateConfig.load(repo / "tofu") == StateConfig()


def test_an_unchanged_state_seen_for_the_first_time_gets_no_new_snapshot(
    repo: Path, remote: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    """A fresh worktree's `init`: the state is the latest copy already."""
    monkeypatch.setenv("HOOK", PUT_STATE)
    monkeypatch.setenv("BODY", "x")
    assert cli.main(["apply"]) == 0
    monkeypatch.delenv("HOOK")
    shutil.rmtree(repo / "tofu/.terraform")
    monkeypatch.setenv(
        "HOOK",
        "mkdir -p tofu/.terraform; "
        'printf "%s" "$BACKEND" > tofu/.terraform/terraform.tfstate',
    )
    monkeypatch.setenv("BACKEND", backend_json(remote))
    assert cli.main(["init"]) == 0
    assert len(history(remote)) == 1


def test_a_state_changed_again_meanwhile_is_not_copied(repo: Path) -> None:
    """The copy is conditional on the ETag; the store answers 412 if the state
    changed. moto ignores the condition, so a stubbed client."""
    init_backend(repo, "http://127.0.0.1:1")
    s3 = S3State.load(repo / "tofu")
    assert s3 is not None
    c = client("http://127.0.0.1:1")
    with Stubber(c) as stub:
        stub.add_client_error(
            "copy_object",
            service_error_code="PreconditionFailed",
            http_status_code=412,
            expected_params={
                "Bucket": BUCKET,
                "Key": ANY,
                "CopySource": {"Bucket": BUCKET, "Key": KEY},
                "CopySourceIfMatch": '"old"',
            },
        )
        assert s3.snapshot(c, "history/", '"old"') is None
        stub.assert_no_pending_responses()


def test_a_session_token_does_not_go_along(
    repo: Path, remote: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    monkeypatch.setenv("AWS_SESSION_TOKEN", "of-other-credentials")
    monkeypatch.setenv(
        "HOOK", 'printf "%s" "${AWS_SESSION_TOKEN-unset}" > "$RECORD.token"'
    )
    assert cli.main(["plan"]) == 0
    assert (repo.parent / "record.token").read_text() == "unset"


def test_not_initialized_yet(
    repo: Path,
    s3_url: str,
    monkeypatch: pytest.MonkeyPatch,
    capfd: pytest.CaptureFixture,
) -> None:
    """[state] expects a remote backend: the committed file is not the state,
    neither before the first `init`."""
    (repo / "tofu/tofu-sops.toml").write_text(STATE_TOML)
    assert cli.main(["setup"]) == 0
    sops_set(repo, "state_key_id", "k")
    sops_set(repo, "state_secret", "s")
    (repo / "tofu/terraform.tfstate").write_text("")
    capfd.readouterr()
    assert cli.main(["plan"]) == 0
    assert "not encrypted" not in capfd.readouterr().err
    # The next command initializes it: a note, not a problem.
    assert cli.main(["status"]) == 0
    assert "not initialized" in capfd.readouterr().err


def test_a_keyring_entry_with_env_false_may_share_a_name_with_sops_env(
    repo: Path, remote: str, monkeypatch: pytest.MonkeyPatch
) -> None:
    """A provider's AWS_ACCESS_KEY_ID entry goes to its variable; the
    backend gets AWS_ACCESS_KEY_ID from sops."""
    ring = MemoryKeyring()
    previous = keyring.get_keyring()
    keyring.set_keyring(ring)
    try:
        ring.set_password("test-repo", "AWS_ACCESS_KEY_ID", "provider-key")
        (repo / "tofu/tofu-sops.toml").write_text(
            STATE_TOML
            + '[credentials]\nservice = "test-repo"\n'
            + "[credentials.env.AWS_ACCESS_KEY_ID]\n"
            + 'tofu_var = "backup_key"\nenv = false\n'
        )
        monkeypatch.delenv("TF_VAR_backup_key", raising=False)
        monkeypatch.setenv(
            "HOOK",
            'printf "%s %s" "$AWS_ACCESS_KEY_ID" "$TF_VAR_backup_key" > "$RECORD.aws"',
        )
        assert cli.main(["plan"]) == 0
        seen = (repo.parent / "record.aws").read_text()
        assert seen == "key-from-sops provider-key"
    finally:
        keyring.set_keyring(previous)


# Automatic `tofu init`.

MAIN_TF = """
module "dns" {
  source = "./dns"
}
"""

LOCK_HCL = """
provider "registry.opentofu.org/hashicorp/random" {
  version     = "3.6.0"
  constraints = "~> 3.6"
  hashes = [
    "h1:abc=",
  ]
}
"""


def initialized(repo: Path) -> Path:
    """tofu/ with a module and a locked provider, as `init` leaves it."""
    tofu = repo / "tofu"
    (tofu / "main.tf").write_text(MAIN_TF)
    (tofu / "dns").mkdir()
    (tofu / "dns/main.tf").write_text("locals {}\n")
    (tofu / ".terraform.lock.hcl").write_text(LOCK_HCL)
    data = tofu / ".terraform"
    provider = data / "providers/registry.opentofu.org/hashicorp/random/3.6.0"
    (provider / str(platform_dir())).mkdir(parents=True)
    write_modules(tofu, {"dns": ("./dns", "dns")})
    return tofu


def write_modules(tofu: Path, modules: dict[str, tuple[str, str]]) -> None:
    """modules.json: key -> (source, dir)."""
    (tofu / ".terraform/modules").mkdir(exist_ok=True)
    (tofu / ".terraform/modules/modules.json").write_text(
        json.dumps(
            {
                "Modules": [
                    {"Key": "", "Source": "", "Dir": "."},
                    *(
                        {"Key": k, "Source": source, "Dir": d}
                        for k, (source, d) in modules.items()
                    ),
                ]
            }
        )
    )


def test_a_fresh_directory_is_initialized_first(
    repo: Path, capfd: pytest.CaptureFixture
) -> None:
    cli.main(["setup"])
    (repo / "tofu/main.tf").write_text(MAIN_TF)
    capfd.readouterr()
    assert cli.main(["plan", "-out", "x"]) == 0
    assert tofu_calls(repo) == ["init -input=false", "plan -out x"]
    assert "tofu/.terraform/ does not exist: running tofu init first" in (
        capfd.readouterr().err
    )


def test_the_init_before_a_command_keeps_off_its_stdout(
    repo: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture
) -> None:
    # `tofu-sops output -raw <name>` in a fresh checkout: only the value on
    # stdout, which scripts read.
    cli.main(["setup"])
    (repo / "tofu/main.tf").write_text(MAIN_TF)
    monkeypatch.setenv(
        "HOOK", 'if [ "$1" = init ]; then echo initialized; else echo value; fi'
    )
    capfd.readouterr()
    assert cli.main(["output", "-raw", "x"]) == 0
    assert tofu_calls(repo) == ["init -input=false", "output -raw x"]
    out, err = capfd.readouterr()
    assert out == "value\n"
    assert "initialized" in err


def test_an_initialized_directory_is_not_initialized_again(repo: Path) -> None:
    cli.main(["setup"])
    initialized(repo)
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["plan"]


def test_without_a_configuration_there_is_nothing_to_initialize(
    repo: Path,
) -> None:
    cli.main(["setup"])
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["plan"]


def test_nothing_to_install_needs_no_init(repo: Path) -> None:
    """tofu's own resources only: its init creates no .terraform/."""
    cli.main(["setup"])
    (repo / "tofu/main.tf").write_text(
        "terraform {\n  required_providers {\n    terraform = {\n"
        '      source = "terraform.io/builtin/terraform"\n    }\n  }\n}\n'
        'resource "terraform_data" "x" {}\nlocals {}\n'
    )
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["plan"]


def test_a_provider_without_required_providers(repo: Path) -> None:
    cli.main(["setup"])
    (repo / "tofu/main.tf").write_text('resource "random_id" "x" {}\n')
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["init -input=false", "plan"]


@pytest.mark.parametrize(
    "command",
    ["init -upgrade", "fmt", "get", "version", "providers lock", "plan -help"],
)
def test_commands_without_init(repo: Path, command: str) -> None:
    cli.main(["setup"])
    (repo / "tofu/main.tf").write_text(MAIN_TF)
    assert cli.main(command.split()) == 0
    assert tofu_calls(repo) == [command]


def test_a_tofu_file_replaces_the_tf_file(repo: Path) -> None:
    """tofu reads main.tofu, not main.tf: the module there does not count."""
    cli.main(["setup"])
    tofu = initialized(repo)
    (tofu / "main.tofu").write_text(MAIN_TF)
    (tofu / "main.tf").write_text('module "gone" {\n  source = "./gone"\n}\n')
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["plan"]


def test_commented_out_blocks_do_not_count(repo: Path) -> None:
    cli.main(["setup"])
    tofu = initialized(repo)
    (tofu / "old.tf").write_text(
        '/*\nmodule "old" {\n  source = "./old"\n}\n*/\n'
        '# module "older" {\n'
        'terraform {\n  # backend "s3" {}\n}\n'
    )
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["plan"]


def test_a_provider_of_the_lock_file_not_installed(
    repo: Path, capfd: pytest.CaptureFixture
) -> None:
    """Another version in the lock file (committed by someone else)."""
    cli.main(["setup"])
    tofu = initialized(repo)
    (tofu / ".terraform.lock.hcl").write_text(LOCK_HCL.replace("3.6.0", "3.7.0"))
    assert cli.main(["apply"]) == 0
    assert tofu_calls(repo) == ["init -input=false", "apply"]
    assert "provider registry.opentofu.org/hashicorp/random 3.7.0 not installed" in (
        capfd.readouterr().err
    )


def test_a_provider_installed_for_another_platform_only(
    repo: Path, capfd: pytest.CaptureFixture
) -> None:
    """A .terraform/ shared with a container of another system."""
    cli.main(["setup"])
    tofu = initialized(repo)
    version = tofu / ".terraform/providers/registry.opentofu.org/hashicorp/random/3.6.0"
    (version / str(platform_dir())).rename(version / "plan9_386")
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["init -input=false", "plan"]
    assert "3.6.0 not installed" in capfd.readouterr().err


def test_a_required_provider_not_in_the_lock_file(
    repo: Path, capfd: pytest.CaptureFixture
) -> None:
    cli.main(["setup"])
    tofu = initialized(repo)
    (tofu / "versions.tf").write_text(
        "terraform {\n  required_providers {\n"
        '    random = { source = "hashicorp/random", version = "~> 3.6" }\n'
        '    hcloud = {\n      source = "hetznercloud/hcloud"\n    }\n'
        "  }\n}\n"
    )
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["init -input=false", "plan"]
    assert (
        "provider registry.opentofu.org/hetznercloud/hcloud not in .terraform.lock.hcl"
    ) in capfd.readouterr().err


def test_a_new_module(repo: Path, capfd: pytest.CaptureFixture) -> None:
    cli.main(["setup"])
    tofu = initialized(repo)
    (tofu / "more.tf").write_text('module "mail" { source = "./mail" }\n')
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["init -input=false", "plan"]
    assert "module mail not installed" in capfd.readouterr().err


def test_a_new_module_in_a_module(repo: Path, capfd: pytest.CaptureFixture) -> None:
    cli.main(["setup"])
    tofu = initialized(repo)
    (tofu / "dns/main.tf").write_text('module "inner" {\n  source = "../inner"\n}\n')
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["init -input=false", "plan"]
    assert "module dns.inner not installed" in capfd.readouterr().err


def test_a_changed_module_source(repo: Path, capfd: pytest.CaptureFixture) -> None:
    cli.main(["setup"])
    tofu = initialized(repo)
    (tofu / "main.tf").write_text(MAIN_TF.replace("./dns", "../dns"))
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["init -input=false", "plan"]
    assert "module dns: source changed to ../dns" in capfd.readouterr().err


def test_a_registry_module_is_compared_by_name(repo: Path) -> None:
    """modules.json records the source with the registry's host."""
    cli.main(["setup"])
    tofu = initialized(repo)
    (tofu / "main.tf").write_text(
        'module "dns" {\n  source  = "acme/dns/cloudflare"\n  version = "1.0"\n}\n'
    )
    write_modules(
        tofu,
        {
            "dns": (
                "registry.opentofu.org/acme/dns/cloudflare",
                ".terraform/modules/dns",
            )
        },
    )
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["plan"]


def test_a_backend_block_not_initialized(
    repo: Path, capfd: pytest.CaptureFixture
) -> None:
    cli.main(["setup"])
    tofu = initialized(repo)
    (tofu / "backend.tf").write_text(
        'terraform {\n  backend "s3" {\n    bucket = "b"\n  }\n}\n'
    )
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["init -input=false", "plan"]
    assert "no backend initialized" in capfd.readouterr().err


def test_a_remote_state_table_expects_a_backend(repo: Path, remote: str) -> None:
    tofu = initialized(repo)
    (tofu / ".terraform/terraform.tfstate").unlink()
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo) == ["init -input=false", "plan"]
    init_backend(repo, remote)
    assert cli.main(["plan"]) == 0
    assert tofu_calls(repo)[2:] == ["plan"]


def test_a_local_state_is_not_migrated_without_asking(
    repo: Path, s3_url: str, capfd: pytest.CaptureFixture
) -> None:
    """The first remote backend: moving the state there is a decision."""
    (repo / "tofu/tofu-sops.toml").write_text(STATE_TOML)
    assert cli.main(["setup"]) == 0
    sops_set(repo, "state_key_id", "k")
    sops_set(repo, "state_secret", "s")
    tofu = initialized(repo)
    (tofu / "terraform.tfstate").write_text(ENCRYPTED_STATE)
    capfd.readouterr()
    assert cli.main(["plan"]) == 1
    assert not (repo.parent / "record.all").exists()
    assert "tofu-sops init -migrate-state" in capfd.readouterr().err
    assert cli.main(["status"]) == 1
    assert "-migrate-state" in capfd.readouterr().err
    # Also in a new worktree, without .terraform/.
    shutil.rmtree(tofu / ".terraform")
    assert cli.main(["plan"]) == 1
    assert not (repo.parent / "record.all").exists()
    assert "tofu-sops init -migrate-state" in capfd.readouterr().err


def test_a_failed_init_stops_before_the_command(
    repo: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    cli.main(["setup"])
    (repo / "tofu/main.tf").write_text(MAIN_TF)
    monkeypatch.setenv("INIT_EXIT", "1")
    assert cli.main(["apply"]) == 1
    assert tofu_calls(repo) == ["init -input=false"]


def test_check_initializes_once(repo: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    cli.main(["setup"])
    (repo / "tofu/main.tf").write_text('resource "random_id" "x" {}\n')
    monkeypatch.setattr(cli, "CHECK_RETRY_SECONDS", 0)
    monkeypatch.setenv("EXIT_SEQ", "0 1 0")
    assert cli.main(["check"]) == 0
    plan = "plan -input=false -detailed-exitcode"
    assert tofu_calls(repo) == ["init -input=false", plan, plan]


def test_check_retries_a_failed_init(
    repo: Path, monkeypatch: pytest.MonkeyPatch, capfd: pytest.CaptureFixture
) -> None:
    """The registry may fail for a moment too."""
    cli.main(["setup"])
    (repo / "tofu/main.tf").write_text(MAIN_TF)
    monkeypatch.setattr(cli, "CHECK_RETRY_SECONDS", 0)
    monkeypatch.setenv("INIT_EXIT", "1")
    assert cli.main(["check"]) == 1
    assert tofu_calls(repo) == ["init -input=false"] * cli.CHECK_ATTEMPTS
    err = capfd.readouterr().err
    assert "tofu init failed; trying again" in err
    assert "tofu init failed (1)" in err


@pytest.mark.skipif(REAL_TOFU is None, reason="needs tofu")
def test_what_tofu_init_records(tmp_path: Path) -> None:
    """Against real tofu (local modules: no network): after its init there
    is nothing to do, also for sources it records cleaned, a block on one
    line and modules in modules; a new module in a module needs it again."""
    tofu = REAL_TOFU
    assert tofu is not None
    root = tmp_path / "tofu"
    for d in ("a", "b", "c"):
        (root / d).mkdir(parents=True)
        (root / d / "main.tf").write_text("locals {}\n")
    (root / "main.tf").write_text(
        'module "a" { source = "./a/" }\n\nmodule "b" {\n  source = "./x/../b"\n}\n'
    )
    (root / "a/main.tf").write_text('module "inner" {\n  source = "../c"\n}\n')

    def init() -> None:
        subprocess.run(
            [tofu, f"-chdir={root}", "init", "-input=false", "-no-color"],
            check=True,
            capture_output=True,
        )

    # tofu's own resources only: its init creates no .terraform/.
    plain = tmp_path / "plain"
    plain.mkdir()
    (plain / "main.tf").write_text('resource "terraform_data" "x" {}\n')
    subprocess.run(
        [tofu, f"-chdir={plain}", "init", "-input=false"],
        check=True,
        capture_output=True,
    )
    assert not (plain / ".terraform").exists()
    assert init_reason(plain) is None

    assert init_reason(root) == f"{root}/.terraform/ does not exist"
    init()
    assert init_reason(root) is None
    (root / "b/main.tf").write_text('module "inner" {\n  source = "../c"\n}\n')
    assert init_reason(root) == "module b.inner not installed"
    init()
    assert init_reason(root) is None
