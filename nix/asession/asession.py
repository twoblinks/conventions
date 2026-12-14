"""`asession`: a tmux window or iTerm2 tab per jj workspace, with an agent in it.

    asession NAME [AGENT]

Selects the window NAME of the current tmux session, one that has this name
by `-n` or a rename (not by automatic-rename, which names shell windows
`zsh`). Without one, opens it in the current directory and types
`jt NAME && AGENT` (default `claude`) into its shell: there the jj shell
function `jt` and functions such as `claude` exist, and the shell stays when
the agent exits. Startup files that read from the terminal would take those
keys. tmux comes from PATH: a client of another version than the server's
may fail to talk to it.

Outside tmux in iTerm2, the same with tabs of the current iTerm2 window,
through iTerm2's Python API (the `iterm2` package): a tab counts if
`asession` opened it (the session variable `user.asession`), it gets the
title NAME as by Edit Tab Title, and `asession` types
`cd DIR && jt NAME && AGENT` into its shell, since its profile picks its
directory.

When the current directory is gone, such as a workspace that `jj wr`
removed, a new window or tab starts from the root of the jj workspace that
contains the closest existing directory above it: for one in
`.claude/worktrees` or `.worktrees` (where `jj wt` made them before),
the repository's.
"""

import asyncio
import os
import re
import shlex
import subprocess
import sys
from pathlib import PurePath

USAGE = "usage (in tmux or iTerm2): asession NAME [AGENT]"
# Workspace-like names: tmux expands `#` in a window name, takes a trailing
# `;` for a command separator, and jj would read `-x` as an option.
NAME = re.compile(r"[A-Za-z0-9_][A-Za-z0-9_.+@/:-]*")
API = "iTerm2's Python API"
API_HINT = "Settings > General > Magic > Enable Python API"


class Failure(Exception):
    """What asession reports in one line."""


def tmux(*args: str) -> str:
    return subprocess.run(["tmux", *args], check=True, capture_output=True, text=True).stdout


def start_dir() -> str:
    """The current directory, or if it is gone the root of the jj workspace
    above it. jj's errors come as Failure: the iTerm2 path reports other
    exceptions as the API's."""
    try:
        return os.getcwd()
    except FileNotFoundError:
        pass
    # The shell's: where the directory was. Resolved, so that a symlink to
    # a workspace that is gone leads into its repository.
    gone = os.environ.get("PWD", "")
    if not os.path.isabs(gone):
        raise Failure("the current directory does not exist")
    resolved = PurePath(os.path.realpath(gone))
    above = next(str(d) for d in resolved.parents if os.path.isdir(d))
    try:
        jj = subprocess.run(
            ["jj", "--ignore-working-copy", "workspace", "root"],
            check=False,
            cwd=above,
            capture_output=True,
            text=True,
        )
    except OSError as e:
        raise Failure(f"{gone} is gone, and jj does not run: {e}") from e
    if jj.returncode != 0:
        error = (jj.stderr.strip().splitlines() or ["no output"])[0]
        raise Failure(f"{gone} is gone, and jj in {above}: {error}")
    root = jj.stdout.strip()
    print(f"asession: {gone} is gone: starting from {root}", file=sys.stderr)
    return root


def in_tmux(name: str, agent: str) -> None:
    # By ID, not by name in a target, which tmux would parse (`:`, `.`).
    windows = tmux("list-windows", "-F", "#{window_id} #{automatic-rename} #{window_name}")
    for line in windows.splitlines():
        window, auto, window_name = line.split(" ", 2)
        if auto == "0" and window_name == name:
            tmux("select-window", "-t", window)
            return

    # `-n` also turns off the window's automatic-rename.
    window = tmux("new-window", "-P", "-F", "#{window_id}", "-n", name, "-c", start_dir()).strip()
    command = f"jt {shlex.quote(name)} && {shlex.quote(agent)}"
    tmux("send-keys", "-t", window, command, "Enter")


def in_iterm(session: str, name: str, agent: str) -> None:
    # Not the standard library alone (rule `python`): iTerm2 has no other
    # way to set a tab's title. Nix adds the package where nixpkgs has it;
    # the tmux path runs without it.
    try:
        import iterm2
    except ImportError as e:
        raise Failure(f"{API} needs the Python package iterm2: {e}") from e

    # ITERM_SESSION_ID is `w0t1p0:<id>`, the position and the API's id.
    here = session.rpartition(":")[2]

    # Not Connection.run_until_complete: it prints a traceback for any
    # exception of the coroutine. The connection stays open: asyncio.run
    # cancels its reader, which the library takes quietly, but a reader of
    # a closed connection prints the error.
    async def run() -> None:
        connection = await iterm2.Connection.async_create()
        app = await iterm2.async_get_app(connection)
        current = app.get_session_by_id(here)
        window, _ = app.get_window_and_tab_for_session(current) if current else (None, None)
        if window is None:
            raise Failure(f"no iTerm2 window has the session {here!r}")
        for tab in window.tabs:
            for pane in tab.sessions:
                if await pane.async_get_variable("user.asession") == name:
                    await tab.async_select()
                    await pane.async_activate()
                    return
        directory = shlex.quote(start_dir())
        command = f"cd -- {directory} && jt {shlex.quote(name)} && {shlex.quote(agent)}"
        tab = await window.async_create_tab()
        if tab is None:
            raise Failure("the new iTerm2 tab closed right away")
        # What Edit Tab Title sets: titles that programs set do not replace it.
        await tab.async_set_title(name)
        pane = tab.current_session
        await pane.async_set_variable("user.asession", name)
        await pane.async_send_text(command + "\n")

    try:
        asyncio.run(run())
    except Failure:
        raise
    # The library's: refused connections, authentication (websockets),
    # failed requests, its own bugs.
    except Exception as e:
        raise Failure(f"{API}: {e!r} ({API_HINT})") from e


def main(argv: list[str]) -> int:
    if argv[:1] in (["-h"], ["--help"]):
        print(USAGE)
        return 0
    if not 1 <= len(argv) <= 2:
        print(USAGE, file=sys.stderr)
        return 2
    iterm = (
        os.environ.get("ITERM_SESSION_ID")
        if os.environ.get("TERM_PROGRAM") == "iTerm.app"
        else None
    )
    if not os.environ.get("TMUX") and not iterm:
        print(f"asession: not in tmux or iTerm2\n{USAGE}", file=sys.stderr)
        return 2
    name = argv[0]
    agent = argv[1] if len(argv) == 2 else "claude"
    if not NAME.fullmatch(name):
        print(f"asession: {name!r} is not a workspace name ({NAME.pattern})", file=sys.stderr)
        return 2

    if os.environ.get("TMUX"):
        in_tmux(name, agent)
    else:
        in_iterm(iterm, name, agent)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv[1:]))
    except subprocess.CalledProcessError as e:
        print(f"asession: {shlex.join(e.cmd)}: {e.stderr.strip()}", file=sys.stderr)
        sys.exit(1)
    except (OSError, Failure) as e:
        print(f"asession: {e}", file=sys.stderr)
        sys.exit(1)
