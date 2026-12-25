"""Stub sources for the crates below a directory that has only their manifests:
an empty library and programs that do nothing, for every target that cargo
would look for (./default.nix)."""

import sys
import tomllib
from pathlib import Path

PROGRAM = "fn main() {}\n"


def stub(path: Path, text: str) -> None:
    if not path.exists():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)


def stubs(manifest: Path) -> None:
    crate = manifest.parent
    parsed = tomllib.loads(manifest.read_text())
    if "package" not in parsed:
        return
    stub(crate / parsed.get("lib", {}).get("path", "src/lib.rs"), "")
    stub(crate / "src/main.rs", PROGRAM)
    build = parsed["package"].get("build")
    if isinstance(build, str):
        stub(crate / build, PROGRAM)
    for kind, directory in [
        ("bin", "src/bin"),
        ("test", "tests"),
        ("example", "examples"),
        ("bench", "benches"),
    ]:
        for target in parsed.get(kind, []):
            stub(crate / target.get("path", f"{directory}/{target['name']}.rs"), PROGRAM)


for manifest in sorted(Path(sys.argv[1]).rglob("Cargo.toml")):
    stubs(manifest)
