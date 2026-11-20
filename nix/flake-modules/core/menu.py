"""`menu`: the dev shell's commands, then the recipes of a justfile in the
working directory (if `just` is on PATH), in two aligned columns.

    menu.py COMMANDS_JSON

COMMANDS_JSON maps each command to its line of help. On a terminal the
help wraps to its width, indented under its column, and the names are bold
(not with NO_COLOR or TERM=dumb); in a pipe each entry is one line.
"""

import json
import os
import shutil
import subprocess
import sys
import textwrap
from typing import TypedDict

INDENT = "  "
GAP = "  "
# Longer names get their help on the next line, so that one long recipe
# does not push every help to the right.
MAX_NAME = 24

# An expression of just's JSON dump: a string, or a list of its form's
# name and operands (["call", "env", "HOME"]), the operands expressions too.
Expression = str | list["Expression"] | None


class Parameter(TypedDict):
    name: str
    kind: str
    export: bool
    default: Expression


class Recipe(TypedDict):
    doc: str | None
    private: bool
    parameters: list[Parameter]


class Dump(TypedDict):
    recipes: dict[str, Recipe]


def recipes() -> list[tuple[str, str]]:
    """The justfile's public recipes with their parameters, as `just --list`
    shows them; none without just or a justfile."""
    if shutil.which("just") is None:
        return []
    dump = subprocess.run(
        ["just", "--dump", "--dump-format", "json"],
        check=False,
        capture_output=True,
        text=True,
    )
    if dump.returncode != 0:
        return []
    parsed: Dump = json.loads(dump.stdout)
    found = []
    for name, recipe in sorted(parsed["recipes"].items()):
        if recipe["private"]:
            continue
        signature = " ".join([name] + [parameter(p) for p in recipe["parameters"]])
        found.append((signature, recipe["doc"] or ""))
    return found


def parameter(p: Parameter) -> str:
    prefix = {"plus": "+", "star": "*"}.get(p["kind"], "")
    if p["export"]:
        prefix += "$"
    if p["default"] is None:
        return prefix + p["name"]
    default = expression(p["default"])
    if isinstance(p["default"], list) and p["default"][0] not in ("call", "evaluate", "variable"):
        default = f"({default})"
    return f"{prefix}{p['name']}={default}"


def expression(e: Expression) -> str:
    """Just's syntax for an expression of its JSON dump."""
    if e is None:
        return ""
    if isinstance(e, str):
        return json.dumps(e)
    form, *args = e
    if form == "variable" and isinstance(args[0], str):
        return args[0]
    if form == "evaluate" and isinstance(args[0], str):
        return f"`{args[0]}`"
    if form == "call" and isinstance(args[0], str):
        return f"{args[0]}({', '.join(expression(a) for a in args[1:])})"
    if form == "concatenate":
        return f"{expression(args[0])} + {expression(args[1])}"
    if form == "join":
        return f"{expression(args[0])} / {expression(args[1])}".lstrip()
    if form in ("and", "or"):
        return f"{expression(args[0])} {'&&' if form == 'and' else '||'} {expression(args[1])}"
    if form == "if" and isinstance(args[0], list):
        operator, left, right = args[0]
        return (
            f"if {expression(left)} {operator} {expression(right)} "
            f"{{ {expression(args[1])} }} else {{ {expression(args[2])} }}"
        )
    return "…"


def main() -> None:
    with open(sys.argv[1]) as f:
        loaded: dict[str, str] = json.load(f)
    sections = [
        ("Commands", sorted(loaded.items())),
        ("Recipes of the justfile (just <recipe>)", recipes()),
    ]
    sections = [(title, rows) for title, rows in sections if rows]
    terminal = sys.stdout.isatty()
    styled = terminal and not os.environ.get("NO_COLOR") and os.environ.get("TERM") != "dumb"
    # One width for both sections, so that their help lines up.
    width = min(
        max((len(name) for _, rows in sections for name, _ in rows), default=0),
        MAX_NAME,
    )
    help_column = len(INDENT) + width + len(GAP)
    help_width = shutil.get_terminal_size().columns - help_column
    out = []
    for title, rows in sections:
        if out:
            out.append("")
        out.append(title)
        for name, help in rows:
            # Pad the plain name: escape codes would count in the width.
            padded = name.ljust(width)
            if styled:
                padded = f"\033[1m{name}\033[0m" + padded[len(name) :]
            lines = [help]
            if terminal and help_width >= 20:
                lines = textwrap.wrap(
                    help,
                    help_width,
                    break_long_words=False,
                    break_on_hyphens=False,
                ) or [""]
            if len(name) > width and help:
                out.append(f"{INDENT}{padded}")
                out.extend(" " * help_column + line for line in lines)
            else:
                out.append(f"{INDENT}{padded}{GAP}{lines[0]}".rstrip())
                out.extend(" " * help_column + line for line in lines[1:])
    if out:
        print("\n".join(out))


if __name__ == "__main__":
    main()
