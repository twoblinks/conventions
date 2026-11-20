"""gitjj against real git and jj, in each kind of workspace."""

from __future__ import annotations

import shutil
import subprocess
from pathlib import Path

import pytest

from gitjj import Change, NotARepository, Repo

pytestmark = pytest.mark.skipif(
    not (shutil.which("git") and shutil.which("jj")), reason="needs git and jj"
)

KINDS = ["git", "colocated", "workspace"]


def run(cwd: Path, *cmd: str) -> str:
    return subprocess.run(
        cmd, cwd=cwd, check=True, capture_output=True, text=True
    ).stdout


@pytest.fixture(autouse=True)
def identity(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setenv("HOME", str(tmp_path))
    config = tmp_path / "jj.toml"
    config.write_text('[user]\nname = "t"\nemail = "t@t"\n')
    monkeypatch.setenv("JJ_CONFIG", str(config))
    for var in ("GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"):
        monkeypatch.setenv(var, "t")
    for var in ("GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"):
        monkeypatch.setenv(var, "t@t")


def make(tmp_path: Path, kind: str) -> tuple[Repo, Path]:
    """A workspace of `kind` on branch `main`, pushed to a bare remote
    `origin`, with a.txt committed. Returns it and the remote."""
    remote = tmp_path / "remote.git"
    run(tmp_path, "git", "init", "-q", "--bare", "-b", "main", str(remote))
    main = tmp_path / "main"
    main.mkdir()
    run(main, "git", "init", "-q", "-b", "main")
    (main / "a.txt").write_text("a\n")
    run(main, "git", "add", ".")
    run(main, "git", "commit", "-qm", "init")
    run(main, "git", "remote", "add", "origin", str(remote))
    run(main, "git", "push", "-q", "-u", "origin", "main")
    if kind == "git":
        return Repo.find(main), remote
    run(main, "jj", "git", "init", "--colocate", ".")
    run(main, "jj", "bookmark", "track", "main@origin")
    if kind == "colocated":
        # HEAD detached at main, as jj leaves it once the working copy's
        # parent has been something else.
        run(main, "git", "checkout", "-q", "--detach")
        run(main, "jj", "new", "main")
        return Repo.find(main), remote
    ws = tmp_path / "ws"
    run(main, "jj", "workspace", "add", str(ws), "-r", "main")
    if not (ws / ".git").exists():
        pytest.skip("jj makes colocated workspaces since 0.46")
    return Repo.find(ws), remote


def remote_log(remote: Path, branch: str) -> list[str]:
    return run(remote, "git", "log", "--format=%s", branch).splitlines()


@pytest.mark.parametrize("kind", KINDS)
def test_find(tmp_path: Path, kind: str) -> None:
    repo, _ = make(tmp_path, kind)
    assert repo.jj == (kind != "git")
    (repo.root / "sub").mkdir()
    assert Repo.find(repo.root / "sub").root == repo.root


def test_refuses_a_workspace_without_git(tmp_path: Path) -> None:
    run(tmp_path, "jj", "git", "init", "--no-colocate", "main")
    with pytest.raises(NotARepository, match=r"without \.git"):
        Repo.find(tmp_path / "main")


def test_colocated_on_a_branch_is_git(tmp_path: Path) -> None:
    repo, _ = make(tmp_path, "git")
    run(repo.root, "jj", "git", "init", "--colocate", ".")
    run(repo.root, "git", "switch", "-q", "main")
    assert not Repo.find(repo.root).jj


def test_not_a_repository(tmp_path: Path) -> None:
    with pytest.raises(NotARepository):
        Repo.find(tmp_path)


@pytest.mark.parametrize("kind", KINDS)
def test_files_and_changes(tmp_path: Path, kind: str) -> None:
    repo, _ = make(tmp_path, kind)
    assert repo.changes() == []
    (repo.root / "a.txt").write_text("changed\n")
    (repo.root / "dir with space").mkdir()
    (repo.root / "dir with space" / "b.txt").write_text("b\n")
    assert repo.files() == ["a.txt", "dir with space/b.txt"]
    new = "untracked" if kind == "git" else "added"
    assert sorted(repo.changes(), key=lambda c: c.path) == [
        Change("a.txt", "modified"),
        Change("dir with space/b.txt", new),
    ]
    assert repo.changes(["dir with space/b.txt"]) == [
        Change("dir with space/b.txt", new)
    ]


@pytest.mark.parametrize("kind", KINDS)
def test_branch_and_upstream(tmp_path: Path, kind: str) -> None:
    repo, _ = make(tmp_path, kind)
    assert repo.branch() == "main"
    assert repo.upstream("main") == "origin/main"
    assert repo.remote_exists("origin")
    assert not repo.remote_exists("other")
    assert repo.remote_has_branch("origin", "main")
    assert not repo.remote_has_branch("origin", "feature")


@pytest.mark.parametrize("kind", KINDS)
def test_commit_only_the_paths_and_push(tmp_path: Path, kind: str) -> None:
    repo, remote = make(tmp_path, kind)
    if repo.jj:
        run(repo.root, "jj", "describe", "-m", "wip")
    (repo.root / "state").write_text("s\n")
    (repo.root / "a.txt").write_text("other\n")
    commit = repo.commit("state", ["state"])
    assert commit
    assert repo.changes() == [Change("a.txt", "modified")]
    assert repo.branch() == "main"
    if repo.jj:
        # The working copy keeps its description.
        assert (
            run(repo.root, "jj", "log", "--no-graph", "-r", "@", "-T", "description")
            == "wip\n"
        )
    repo.push("origin", "main")
    assert remote_log(remote, "main") == ["state", "init"]


@pytest.mark.parametrize("kind", KINDS)
def test_push_a_new_branch(tmp_path: Path, kind: str) -> None:
    repo, remote = make(tmp_path, kind)
    if repo.jj:
        run(repo.root, "jj", "bookmark", "create", "feature/x", "-r", "@-")
    else:
        run(repo.root, "git", "switch", "-q", "-c", "feature/x")
    (repo.root / "f").write_text("f\n")
    repo.commit("feature", ["f"])
    repo.push("origin", "feature/x", set_upstream=True)
    assert remote_log(remote, "feature/x") == ["feature", "init"]
    assert repo.upstream("feature/x") == "origin/feature/x"


@pytest.mark.parametrize("kind", KINDS)
def test_branch_off_and_pull(tmp_path: Path, kind: str) -> None:
    repo, remote = make(tmp_path, kind)
    (repo.root / "a.txt").write_text("update\n")
    head = repo.branch_off("update", "update", ["a.txt"])
    # Back on main, without the change.
    assert repo.branch() == "main"
    assert repo.changes() == []
    assert (repo.root / "a.txt").read_text() == "a\n"
    repo.push("origin", "update", set_upstream=True)
    assert remote_log(remote, "update") == ["update", "init"]
    assert run(remote, "git", "rev-parse", "update").strip() == head

    # The pull request merges: main moves to the update, which is deleted.
    run(remote, "git", "update-ref", "refs/heads/main", "refs/heads/update")
    run(remote, "git", "update-ref", "-d", "refs/heads/update")
    assert repo.pull("main")
    assert (repo.root / "a.txt").read_text() == "update\n"
    assert repo.branch() == "main"
    assert not repo.pull("main")
