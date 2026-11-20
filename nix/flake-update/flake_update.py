"""Update every flake.lock of the repository and evaluate each flake.

Works in git checkouts and colocated jj workspaces. If the working tree
was clean, commit the new locks on a new branch, push it, open a pull
request with auto-merge, wait for its checks and merge it as soon as
GitHub allows (auto-merge is often slow).
"""

import argparse
import datetime
import json
import re
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import quote, urlencode

from gitjj import CommandFailed, NotARepository, Repo
from rich.console import Console, Group
from rich.live import Live
from rich.panel import Panel
from rich.table import Table
from rich.text import Text

console = Console(stderr=True, highlight=False)

POLL_SECONDS = 10
# How long a pull request whose checks passed may take to become mergeable.
MERGE_SECONDS = 300
# mergeStateStatus values in which the pull request can be merged now.
MERGEABLE = ("CLEAN", "HAS_HOOKS")
# Until GitHub reports the first check of a new pull request.
CHECKS_APPEAR_SECONDS = 180
STYLES = {
    "pass": "green",
    "fail": "red",
    "cancel": "red",
    "pending": "yellow",
    "skipping": "dim",
}


class Failure(Exception):
    pass


@dataclass
class PullRequest:
    url: str
    base: str
    head: str
    method: str
    auto_merge: bool


def run(
    *cmd: str, cwd: Path | None = None, check: bool = True, echo: bool = True
) -> subprocess.CompletedProcess[str]:
    """Run `cmd` and capture its output. With `check`, a failure shows the
    output and raises `Failure`."""
    if echo:
        console.print(f"[dim]$ {' '.join(cmd)}[/dim]")
    result = subprocess.run(cmd, cwd=cwd, check=False, capture_output=True, text=True)
    if check and result.returncode != 0:
        show_output(f"{cmd[0]} failed", result.stdout + result.stderr, "red")
        raise Failure(f"{' '.join(cmd[:3])} exited with {result.returncode}")
    return result


def show_output(title: str, output: str, style: str, lines: int = 60) -> None:
    tail = "\n".join(output.rstrip().splitlines()[-lines:])
    console.print(Panel(Text(tail), title=title, border_style=style, title_align="left"))


def gh(root: Path, *args: str, echo: bool = True) -> str:
    return run("gh", *args, cwd=root, echo=echo).stdout


def flake_dirs(repo: Repo) -> list[str]:
    """Directories (relative to the root, "." for the root) with a flake.lock
    and flake.nix that git or jj tracks or does not ignore."""
    locks = [f for f in repo.files() if Path(f).name == "flake.lock"]
    dirs = {str(Path(f).parent) for f in locks}
    return sorted(d for d in dirs if (repo.root / d / "flake.nix").is_file())


def lock(d: str) -> str:
    return str(Path(d) / "flake.lock")


def flake_ref(root: Path, d: str) -> str:
    """The flake at `d` in the whole repository, as CI evaluates it."""
    params = {"shallow": "1"}
    if d != ".":
        params["dir"] = d
    return f"git+file:{quote(str(root))}?{urlencode(params)}"


def update(root: Path, dirs: list[str]) -> list[str]:
    """Update the locks; return a summary of the changed inputs."""
    summary = []
    for d in dirs:
        with console.status(f"Updating [bold]{lock(d)}[/bold]"):
            result = run("nix", "flake", "update", "--flake", flake_ref(root, d))
        # From the first "• Updated input ...", without fetch progress before it.
        lines = result.stderr.splitlines()
        start = next((i for i, line in enumerate(lines) if line.startswith("•")), len(lines))
        changes = [line for line in lines[start:] if line.strip()]
        if changes:
            console.print(f"[green]✓[/green] {lock(d)}: updated")
            console.print(Text("\n".join(changes)), style="dim")
            summary += [f"{lock(d)}:", *changes]
        else:
            console.print(f"[green]✓[/green] {lock(d)}: up to date")
    return summary


# The derivations that `nix flake check` evaluates (of every system), for
# `nix eval --impure --expr`; REF is the flake reference as a Nix string.
DRV_PATHS = """
let
  flake = builtins.getFlake REF;
  drvs = builtins.mapAttrs (_: d: d.drvPath);
  bySystem = output: builtins.mapAttrs (_: drvs) (flake.${output} or { });
in
{
  checks = bySystem "checks";
  packages = bySystem "packages";
  devShells = bySystem "devShells";
  formatter = drvs (flake.formatter or { });
}
"""


def evaluate(root: Path, dirs: list[str]) -> None:
    """Evaluate checks, packages, dev shells etc. of every system."""
    failed = []
    for d in dirs:
        ref = flake_ref(root, d)
        with console.status(f"Evaluating [bold]{d}[/bold]"):
            # `nix flake check --no-build` evaluates read-only: sources it
            # filters (builtins.path) are not added to the store, and reading
            # from them fails ("path ... is not valid") although a build
            # would work. Evaluating the derivations first adds them.
            expr = DRV_PATHS.strip().replace("REF", json.dumps(ref))
            eval_cmd = ("nix", "eval", "--json", "--impure", "--expr", expr)
            result = run(*eval_cmd, check=False, echo=False)
            if result.returncode == 0:
                result = run(
                    "nix", "flake", "check", "--no-build", "--all-systems", ref, check=False
                )
        if result.returncode == 0:
            console.print(f"[green]✓[/green] {d}: evaluates")
        else:
            show_output(f"{d}: evaluation failed", result.stderr, "red")
            failed.append(d)
    if failed:
        raise Failure(f"evaluation failed in: {', '.join(failed)}; the new locks are uncommitted")


def create_pr(repo: Repo, locks: list[str], summary: str) -> PullRequest:
    """Commit `locks` on a new branch and open a pull request with auto-merge."""
    root = repo.root
    base = repo.branch()
    if not base:
        raise Failure("not on a branch (git: detached HEAD, jj: no bookmark on @-)")
    branch = "flake-update/" + datetime.datetime.now().strftime("%Y-%m-%d-%H%M%S")
    title = "Update flake.lock" if len(locks) == 1 else "Update flake.locks"
    body = f"By `flake-update`; every flake evaluates.\n\n```\n{summary}\n```\n"

    # The working copy stays on the base; the new locks arrive with the merge.
    head = repo.branch_off(branch, f"{title}\n\n{summary}", locks)
    repo.push("origin", branch, set_upstream=True)
    url = gh(
        root, "pr", "create", "--base", base, "--head", branch, "--title", title, "--body", body
    )
    url = url.strip().splitlines()[-1]
    console.print(f"[green]✓[/green] pull request: [link={url}]{url}[/link]")

    repo = json.loads(gh(root, "repo", "view", "--json", "viewerDefaultMergeMethod"))
    method = (repo.get("viewerDefaultMergeMethod") or "SQUASH").lower()
    merge = run(
        "gh", "pr", "merge", url, "--auto", f"--{method}", "--delete-branch", cwd=root, check=False
    )
    if merge.returncode != 0:
        show_output("auto-merge not enabled", merge.stderr, "yellow")
    else:
        console.print(f"[green]✓[/green] auto-merge ({method}) enabled")
    return PullRequest(url, base, head, method, auto_merge=merge.returncode == 0)


def checks_table(checks: list[dict]) -> Table:
    table = Table(box=None, show_header=False, pad_edge=False)
    for c in sorted(checks, key=lambda c: (c.get("workflow") or "", c["name"])):
        bucket = c.get("bucket", "pending")
        name = f"{c['workflow']} / {c['name']}" if c.get("workflow") else c["name"]
        table.add_row(Text(bucket, style=STYLES.get(bucket, "")), name)
    return table


def wait_for_checks(root: Path, url: str, timeout: float) -> list[dict]:
    """Poll the checks of `url` until none is pending; return them."""
    start = time.monotonic()
    checks: list[dict] = []
    with Live(console=console, transient=True) as live:
        while True:
            fields = "name,workflow,bucket,link"
            result = run(
                "gh", "pr", "checks", url, "--json", fields, cwd=root, check=False, echo=False
            )
            # Exit codes: 0 all passed, 1 failed, 8 pending; also 1 while
            # none are reported yet.
            if result.stdout.strip():
                checks = json.loads(result.stdout)
            elapsed = time.monotonic() - start
            if checks and all(c["bucket"] != "pending" for c in checks):
                return checks
            if not checks and elapsed > CHECKS_APPEAR_SECONDS:
                return []
            if elapsed > timeout:
                raise Failure(f"checks still pending after {timeout / 60:.0f} min: {url}")
            status = Text(f"Waiting for checks ({elapsed / 60:.0f} min)", style="bold")
            live.update(Group(status, checks_table(checks)))
            time.sleep(POLL_SECONDS)


def show_failed_logs(root: Path, failed: list[dict]) -> None:
    for c in failed:
        match = re.search(r"/actions/runs/\d+/job/(\d+)", c.get("link") or "")
        if not match:
            continue
        log = run(
            "gh", "run", "view", "--job", match.group(1), "--log-failed", cwd=root, check=False
        )
        if log.stdout.strip():
            # Lines are "<job>\t<step>\t<timestamp> <text>".
            lines = [line.split("\t", 2)[-1] for line in log.stdout.splitlines()]
            show_output(f"{c['name']}: failed log", "\n".join(lines), "red", lines=40)


def merge(root: Path, pr: PullRequest) -> bool:
    """Wait until `pr` is merged. Auto-merge is often slow or never fires, so
    merge it ourselves as soon as GitHub says it can be merged."""
    start = time.monotonic()
    tried = False
    with console.status("Waiting until the pull request can be merged"):
        while time.monotonic() - start < MERGE_SECONDS:
            view = gh(root, "pr", "view", pr.url, "--json", "state,mergeStateStatus", echo=False)
            info = json.loads(view)
            if info["state"] == "MERGED":
                return True
            if info["state"] == "CLOSED":
                raise Failure(f"pull request closed without merge: {pr.url}")
            if info["mergeStateStatus"] in MERGEABLE:
                # --match-head-commit: only what we pushed and checked.
                result = run(
                    "gh", "pr", "merge", pr.url, f"--{pr.method}", "--delete-branch",
                    "--match-head-commit", pr.head, cwd=root, check=False,
                )  # fmt: skip
                # Auto-merge may have won the race; the next poll tells.
                if result.returncode != 0 and not tried:
                    show_output("merge failed, retrying", result.stderr, "yellow")
                tried = True
            time.sleep(POLL_SECONDS)
    return False


def follow_pr(repo: Repo, pr: PullRequest, timeout: float) -> None:
    root = repo.root
    url, base = pr.url, pr.base
    checks = wait_for_checks(root, url, timeout)
    if checks:
        console.print(checks_table(checks))
    failed = [c for c in checks if c["bucket"] in ("fail", "cancel")]
    if failed:
        show_failed_logs(root, failed)
        raise Failure(f"{len(failed)} check(s) failed: {url}")
    if not checks:
        console.print("[yellow]No checks reported.[/yellow]")
    if not merge(root, pr):
        pending = "auto-merge stays on" if pr.auto_merge else "merge it yourself"
        console.print(f"[yellow]Not mergeable yet (reviews?), {pending}:[/yellow] {url}")
        return
    console.print("[green]✓[/green] merged")
    try:
        if repo.pull(base):
            console.print(f"[green]✓[/green] {base} pulled")
    except CommandFailed as e:
        show_output(f"pulling {base} failed", e.output, "yellow")


def main() -> None:
    parser = argparse.ArgumentParser(prog="flake-update", description=__doc__)
    parser.add_argument(
        "--no-pr",
        action="store_true",
        help="only update and evaluate, do not commit or open a pull request",
    )
    parser.add_argument(
        "--no-wait",
        action="store_true",
        help="do not wait for the checks and the merge of the pull request",
    )
    parser.add_argument(
        "--timeout",
        type=float,
        default=60,
        metavar="MINUTES",
        help="how long to wait for the checks (default: %(default)s)",
    )
    args = parser.parse_args()

    try:
        repo = Repo.find(echo=lambda cmd: console.print(f"[dim]$ {' '.join(cmd)}[/dim]"))
        dirs = flake_dirs(repo)
        if not dirs:
            raise Failure(f"no flake.lock in {repo.root}")
        # Committing is only safe if the locks are the only changes.
        was_clean = not repo.changes()

        locks = [lock(d) for d in dirs]
        summary = update(repo.root, dirs)
        evaluate(repo.root, dirs)

        changed = [c.path for c in repo.changes(locks)]
        if not changed:
            console.print("[green]All flake.locks are up to date.[/green]")
        elif args.no_pr:
            console.print("[green]Updated, not committed (--no-pr).[/green]")
        elif not was_clean:
            console.print("[yellow]There were other local changes: not committing.[/yellow]")
        else:
            pr = create_pr(repo, changed, "\n".join(summary))
            if not args.no_wait:
                follow_pr(repo, pr, args.timeout * 60)
    except CommandFailed as e:
        show_output(str(e), e.output, "red")
        console.print(f"[bold red]flake-update: {e}[/bold red]")
        sys.exit(1)
    except (Failure, NotARepository) as e:
        console.print(f"[bold red]flake-update: {e}[/bold red]")
        sys.exit(1)
    except KeyboardInterrupt:
        sys.exit(130)


if __name__ == "__main__":
    main()
