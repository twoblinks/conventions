"""Git and jj (Jujutsu) behind one interface, for tools that commit and push.

Works in a plain git checkout, a git worktree, a colocated jj repository
(`.jj` next to `.git`) and a colocated jj workspace (`.git` is a file; jj
0.46 and later). A jj workspace without `.git` is refused. Changes go
through jj where git HEAD is detached. With HEAD on a branch, a colocated
repository is used with git: someone works there with git, or jj keeps
HEAD on the branch because it is the working copy's parent, and git
commands are right for both.

Paths are relative to the workspace root. Commands run with the root as the
working directory.
"""

from __future__ import annotations

import json
import subprocess
from collections.abc import Callable, Iterable, Sequence
from dataclasses import dataclass, field
from pathlib import Path
from typing import Literal

__all__ = ["Change", "CommandFailed", "NotARepository", "Repo"]

ChangeKind = Literal["added", "modified", "deleted", "untracked"]


class NotARepository(Exception):
    """Neither `.git` nor `.jj` in the directory or a parent, or a jj
    workspace without `.git`."""


class CommandFailed(Exception):
    """A git or jj command exited with an error."""

    def __init__(self, cmd: Sequence[str], output: str) -> None:
        super().__init__(f"{' '.join(cmd[:3])} failed")
        self.cmd = list(cmd)
        self.output = output.strip()


@dataclass(frozen=True)
class Change:
    path: str
    kind: ChangeKind


@dataclass(frozen=True)
class Repo:
    """A workspace. `jj` says whether changes go through jj."""

    root: Path
    jj: bool
    # Called with each command before it runs, e.g. to show it.
    echo: Callable[[list[str]], None] | None = field(
        default=None, repr=False, compare=False
    )

    @staticmethod
    def find(
        start: Path | None = None, echo: Callable[[list[str]], None] | None = None
    ) -> Repo:
        """The workspace containing `start` (default: the working directory):
        the nearest directory with `.jj` or `.git`."""
        start = (start or Path.cwd()).resolve()
        for d in (start, *start.parents):
            if (d / ".jj").is_dir():
                if not (d / ".git").exists():
                    raise NotARepository(
                        f"{d} is a jj workspace without .git; only colocated ones"
                        " are supported (jj 0.46 and later make colocated workspaces)"
                    )
                return Repo(d, jj=not _on_branch(d), echo=echo)
            if (d / ".git").exists():
                return Repo(d, jj=False, echo=echo)
        raise NotARepository(f"{start} is not in a git or jj repository")

    # Running commands.

    def run_git(
        self, *args: str, check: bool = True
    ) -> subprocess.CompletedProcess[str]:
        """git in this workspace."""
        return self._run(["git", *args], check=check)

    def run_jj(
        self, *args: str, check: bool = True
    ) -> subprocess.CompletedProcess[str]:
        return self._run(
            ["jj", "--no-pager", "--color=never", "-R", str(self.root), *args],
            check=check,
        )

    def _run(self, cmd: list[str], check: bool) -> subprocess.CompletedProcess[str]:
        if self.echo:
            self.echo(cmd)
        result = subprocess.run(
            cmd,
            cwd=self.root,
            capture_output=True,
            text=True,
            check=False,
        )
        if check and result.returncode != 0:
            raise CommandFailed(cmd, result.stderr or result.stdout)
        return result

    def _jj_value(self, revset: str, template: str) -> str:
        return self.run_jj("log", "--no-graph", "-r", revset, "-T", template).stdout

    # Reading.

    def files(self) -> list[str]:
        """Tracked files, plus (git) untracked files that are not ignored."""
        if self.jj:
            out = self.run_jj("file", "list", "-T", 'path ++ "\\0"').stdout
        else:
            out = self.run_git(
                "ls-files", "-z", "--cached", "--others", "--exclude-standard"
            ).stdout
        return sorted({f for f in out.split("\0") if f})

    def changes(self, paths: Iterable[str | Path] = ()) -> list[Change]:
        """Uncommitted changes, optionally only in `paths`. jj: the changes of
        the working-copy commit."""
        paths = [str(p) for p in paths]
        if self.jj:
            out = self.run_jj(
                "diff", "--summary", "-r", "@", "--", *_filesets(paths)
            ).stdout
            kinds: dict[str, ChangeKind] = {"A": "added", "D": "deleted"}
            return [
                Change(line[2:], kinds.get(line[0], "modified"))
                for line in out.splitlines()
                if line
            ]
        out = self.run_git(
            "status", "--porcelain=v1", "-z", "--untracked-files=all", "--", *paths
        ).stdout
        changes = []
        entries = iter(out.split("\0"))
        for entry in entries:
            if not entry:
                continue
            xy, path = entry[:2], entry[3:]
            if "R" in xy or "C" in xy:
                next(entries, None)  # the source of a rename or copy
            if xy == "??":
                kind: ChangeKind = "untracked"
            elif "D" in xy:
                kind = "deleted"
            elif "A" in xy:
                kind = "added"
            else:
                kind = "modified"
            changes.append(Change(path, kind))
        return changes

    def branch(self) -> str | None:
        """The current branch. jj: the bookmark on the parent of the working
        copy, the commit a git checkout would have as HEAD. Of several, the
        only one not already pushed (`main` next to a new `feature`)."""
        if not self.jj:
            return self.run_git("branch", "--show-current").stdout.strip() or None
        out = self.run_jj(
            "bookmark",
            "list",
            "--all-remotes",
            "-r",
            "@-",
            "-T",
            'name ++ "\\t" ++ remote ++ "\\t" ++ tracked ++ "\\t" ++ synced ++ "\\n"',
        ).stdout
        rows = [line.split("\t") for line in out.splitlines() if line]
        local = [name for name, remote, _, _ in rows if not remote]
        pushed = {
            name
            for name, remote, tracked, synced in rows
            if remote not in ("", "git") and tracked == synced == "true"
        }
        for names in (local, [n for n in local if n not in pushed]):
            if len(names) == 1:
                return names[0]
        return None

    def upstream(self, branch: str) -> str | None:
        """`remote/name` that `branch` tracks. jj tracks the same name only."""
        if not self.jj:
            out = self.run_git(
                "for-each-ref", "--format=%(upstream:short)", f"refs/heads/{branch}"
            ).stdout
            return out.strip() or None
        remotes = [r for r in self._jj_remotes(branch, tracked=True) if r != "git"]
        if not remotes:
            return None
        remote = "origin" if "origin" in remotes else remotes[0]
        return f"{remote}/{branch}"

    def _jj_remotes(self, branch: str, tracked: bool) -> list[str]:
        out = self.run_jj(
            "bookmark",
            "list",
            "--all-remotes",
            "-T",
            'if(remote, remote ++ " " ++ tracked ++ "\\n")',
            f"exact:{_quote(branch)}",
        ).stdout
        rows = [line.split(" ") for line in out.splitlines() if line]
        return [r for r, t in rows if not tracked or t == "true"]

    def remote_exists(self, remote: str) -> bool:
        return self.run_git("remote", "get-url", remote, check=False).returncode == 0

    def remote_has_branch(self, remote: str, branch: str) -> bool:
        result = self.run_git(
            "ls-remote", "--exit-code", "--heads", remote, branch, check=False
        )
        return result.returncode == 0

    # Changing.

    def commit(self, message: str, paths: Sequence[str | Path]) -> str:
        """Commit the changes in `paths`, only those; return the commit
        id. The current branch moves to the commit. jj: the commit goes
        between the working copy and its parent; the working copy keeps the
        rest and its description."""
        paths = [str(p) for p in paths]
        if not self.jj:
            self.run_git("add", "--", *paths)
            self.run_git("commit", "--quiet", "-m", message, "--", *paths)
            return self.run_git("rev-parse", "HEAD").stdout.strip()
        branch = self.branch()
        self._jj_split(message, paths)
        if branch:
            self.run_jj("bookmark", "set", branch, "-r", "@-")
        return self._jj_value("@-", "commit_id").strip()

    def _jj_split(self, message: str, paths: list[str]) -> None:
        filesets = _filesets(paths)
        self.run_jj("file", "track", "--", *filesets)
        self.run_jj("split", "-m", message, "--", *filesets)

    def branch_off(self, name: str, message: str, paths: Sequence[str | Path]) -> str:
        """Commit the changes in `paths` on a new branch `name` from the
        current commit; return its commit id. The current branch and the
        working copy stay as they were, without these changes."""
        paths = [str(p) for p in paths]
        if not self.jj:
            base = self.branch()
            if not base:
                raise CommandFailed(
                    ["git", "branch", "--show-current"], "detached HEAD"
                )
            self.run_git("switch", "--quiet", "-c", name)
            try:
                return self.commit(message, paths)
            finally:
                self.run_git("switch", "--quiet", base)
        base = self._jj_value("@-", "commit_id").strip()
        self._jj_split(message, paths)
        self.run_jj("bookmark", "create", name, "-r", "@-")
        commit = self._jj_value("@-", "commit_id").strip()
        self.run_jj("rebase", "-s", "@", "--onto", base)
        return commit

    def push(self, remote: str, branch: str, set_upstream: bool = False) -> None:
        """Push the local `branch` to the branch of the same name on `remote`.
        jj always tracks it."""
        if not self.jj:
            self.run_git(
                "push",
                "--quiet",
                *(("-u",) if set_upstream else ()),
                remote,
                f"refs/heads/{branch}:refs/heads/{branch}",
            )
            return
        if remote in self._jj_remotes(branch, tracked=False) and remote not in (
            self._jj_remotes(branch, tracked=True)
        ):
            self.run_jj("bookmark", "track", f"{_quote(branch)}@{remote}")
        self.run_jj(
            "git", "push", "--remote", remote, "--bookmark", f"exact:{_quote(branch)}"
        )

    def pull(self, branch: str, remote: str = "origin") -> bool:
        """Fetch and bring the working copy up to `branch` if it is on it and
        that is a fast-forward. Return whether it moved."""
        if not self.jj:
            if self.branch() != branch:
                return False
            before = self.run_git("rev-parse", "HEAD").stdout
            self.run_git("pull", "--quiet", "--ff-only")
            return self.run_git("rev-parse", "HEAD").stdout != before
        rev = f"exact:{_quote(branch)}"
        before = self._jj_value(f"bookmarks({rev})", "commit_id").strip()
        self.run_jj("git", "fetch", "--remote", remote)
        after = self._jj_value(f"bookmarks({rev})", "commit_id").strip()
        parent = self._jj_value("@-", "commit_id").strip()
        if after == before or parent != before:
            return False
        self.run_jj("rebase", "-s", "@", "--onto", after)
        return True


def _on_branch(root: Path) -> bool:
    result = subprocess.run(
        ["git", "-C", str(root), "symbolic-ref", "--quiet", "HEAD"],
        capture_output=True,
        check=False,
    )
    return result.returncode == 0


def _quote(s: str) -> str:
    """A jj string literal."""
    return json.dumps(s, ensure_ascii=False)


def _filesets(paths: Iterable[str]) -> list[str]:
    return [f"root-file:{_quote(p)}" for p in paths]
