---
paths:
  - "**/*.py"
  - "**/pyproject.toml"
---
# Python

Python is for occasional helpers and one-off scripts, not for tools that run
regularly (hooks, every session, every build): startup time adds up. Use
Rust for those.

- Manage projects with uv; commit `uv.lock`. Lint and format with ruff,
  type-check with ty, test with pytest.
- Layout: `pyproject.toml`, `src/<package>/`, `tests/`. Several projects in
  one repo: a uv workspace with a virtual root `pyproject.toml`, so a single
  `.venv` at the repo root serves IDEs.
- Type-annotate public functions.
- Output for people (colours, `NO_COLOR`, tables, progress): skill
  `cli-output`.
- Scripts and CLIs are executable files (executable bit set) starting with
  `#!/usr/bin/env -S uv run --quiet`. They run in the repository's uv
  project, which uv finds from the script's directory, so they work from
  any working directory. A repository with Python scripts has a
  `pyproject.toml`, even for one script; no inline script metadata
  (PEP 723). Reason: one environment serves IDEs and type checkers, and
  scripts share code through the project's package instead of copying it.
- Exceptions: scripts that Nix packages or a GitHub action runs without uv
  start with `#!/usr/bin/env python3` and use the standard library only. A
  tool with heavy, isolated dependencies that the project should not carry
  (such as browser tests) may use PEP 723 with `uv run --script`.
- With a Nix dev shell, uv uses the Nix Python and never downloads one (see
  the `python` flake module).

- A program in a container logs through `logging`, as JSON lines on stderr
  when stderr is not a terminal (`timestamp`, `level`, `message`,
  `logger`, `extra` fields, `exception` with the traceback) and uncaught
  exceptions through `sys.excepthook` as one record; text on a terminal.
  Reason: a log collector reads one line as one record, so a traceback or
  a multi-line message would split. A small formatter of the standard
  library suffices.

## Python in Nix

Python that Nix runs (NixOS test scripts, Nix writers) lives in its own
`.py` file, read with `builtins.readFile`, so IDEs, ruff and ty see it.

- Pass Nix values as data: prepend `params = json.loads(<JSON>)`, typed
  with a `TypedDict`.
- Declare a test driver's globals under `if TYPE_CHECKING:` by
  assignment (`import nixos_test_prepend as driver`,
  `machine = driver.create_fake_qemu_machine()`); ruff and ty treat a bare
  annotation as undefined. The dev shell links nixpkgs'
  `nixos/lib/test-driver/src/test_driver` and
  `nixos/lib/test-script-prepend.py` for `[tool.ty.environment] extra-paths`.
- Such tests set `skipTypeCheck` (nixpkgs' type check does not see those
  paths); a flake check runs ruff and ty on the scripts. They keep
  nixpkgs' lint (`ruff --select F`): it is cheap, and `skipLint` prints an
  evaluation warning for every test.
