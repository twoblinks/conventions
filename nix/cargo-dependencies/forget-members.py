"""Leaves in cargo's build directory only what it compiled of packages from a
registry or git: `target/[<target>/]<profile>/build/<package>/`
(./default.nix)."""

import shutil
import sys
import tomllib
from pathlib import Path


def remove(path: Path) -> None:
    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path)
    else:
        path.unlink()


# The lock has the packages of all features and targets. One of ours without a
# source may have the name of a fetched one: neither is kept.
packages = tomllib.loads(Path("Cargo.lock").read_text())["package"]
local = {p["name"] for p in packages if "source" not in p}
fetched = {p["name"] for p in packages} - local

kept = 0
for build in [*Path("target").glob("*/build"), *Path("target").glob("*/*/build")]:
    for other in build.parent.iterdir():
        if other != build:
            remove(other)
    for package in build.iterdir():
        if package.name in fetched:
            kept += 1
        else:
            remove(package)
if kept == 0:
    sys.exit("cargo compiled no dependency below target/*/build: has its layout changed?")
print(f"{kept} packages compiled")
