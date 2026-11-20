"""Pin the latest jj release in release.json.

Reads the release from the GitHub API, which lists each asset's SHA-256, so
nothing is downloaded. Prints the change; leaves the file as it is when the
pinned release is the latest. Uses GITHUB_TOKEN if set (rate limit).
"""

import argparse
import base64
import json
import os
import sys
import urllib.request
from pathlib import Path

REPO = "jj-vcs/jj"
# Nix system → the target triple in the asset names.
TARGETS = {
    "x86_64-linux": "x86_64-unknown-linux-musl",
    "aarch64-linux": "aarch64-unknown-linux-musl",
    "aarch64-darwin": "aarch64-apple-darwin",
}


def latest_release() -> dict:
    request = urllib.request.Request(
        f"https://api.github.com/repos/{REPO}/releases/latest",
        headers={"Accept": "application/vnd.github+json"},
    )
    token = os.environ.get("GITHUB_TOKEN")
    if token:
        request.add_header("Authorization", f"Bearer {token}")
    with urllib.request.urlopen(request, timeout=30) as response:
        return json.load(response)


def pin(release: dict) -> dict:
    """release.json's content for a release of the GitHub API."""
    tag = release["tag_name"]
    assets = {a["name"]: a for a in release["assets"]}
    pinned = {}
    for system, target in TARGETS.items():
        asset = assets[f"jj-{tag}-{target}.tar.gz"]
        algorithm, digest = asset["digest"].split(":", 1)
        if algorithm != "sha256":
            raise ValueError(f"{asset['name']}: unexpected digest {asset['digest']}")
        sri = "sha256-" + base64.b64encode(bytes.fromhex(digest)).decode()
        pinned[system] = {"url": asset["browser_download_url"], "hash": sri}
    return {"version": tag.removeprefix("v"), "assets": pinned}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("file", type=Path, help="release.json to update")
    args = parser.parse_args()
    old = json.loads(args.file.read_text())
    new = pin(latest_release())
    if new == old:
        print(f"jj {old['version']} is the latest release", file=sys.stderr)
        return 0
    args.file.write_text(json.dumps(new, indent=2) + "\n")
    print(f"jj {old['version']} -> {new['version']}", file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
