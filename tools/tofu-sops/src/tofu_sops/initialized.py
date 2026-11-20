"""Whether a configuration needs `tofu init` before another command.

What `tofu init` leaves in `<tofu dir>/.terraform/` (the backend, the
providers of the lock file, the modules) is compared with what the
configuration asks for; the first thing missing is the reason to run it.
A changed backend is not one of them: that takes a decision (migrate the
state or not), and tofu asks for it.

The configuration is read from its `.tf` and `.tofu` files (not `.tf.json`)
with patterns, not an HCL parser: enough for blocks as `tofu fmt` writes
them. What they miss, tofu reports itself ("run tofu init").
"""

from __future__ import annotations

import json
import platform
import posixpath
import re
from dataclasses import dataclass, field
from pathlib import Path

from tofu_sops.backend import BACKEND_FILE

DATA_DIR = Path(".terraform")
LOCK_FILE = ".terraform.lock.hcl"
MODULES_FILE = DATA_DIR / "modules/modules.json"
DEFAULT_REGISTRY = "registry.opentofu.org"
NO_BACKEND = "no backend initialized"

# tofu commands that do not need an initialized directory (`init` itself).
WITHOUT_INIT = frozenset(
    {
        "init",
        "fmt",
        "get",
        "version",
        "help",
        "login",
        "logout",
        "metadata",
        "-help",
        "-h",
        "--help",
        "-version",
        "-v",
        "--version",
    }
)
# `providers` subcommands that read the configuration only.
PROVIDERS_WITHOUT_INIT = frozenset({"lock", "mirror"})

COMMENT = re.compile(r"(?s:/\*.*?\*/)|(?m:^\s*(?:#|//).*$)")
BLOCK = re.compile(
    r'^(module|terraform)\b\s*(?:"([^"]+)"|([\w-]+))?\s*\{', re.MULTILINE
)
BACKEND_BLOCK = re.compile(r'\bbackend\s+"[^"]+"\s*\{')
REQUIRED_PROVIDERS = re.compile(r"\brequired_providers\s*\{")
# A block that uses a provider: other than tofu's own (`terraform_data`).
PROVIDER_USE = re.compile(
    r'^(?:resource|data|ephemeral|provider)\s+(?!"?terraform[_"\s])', re.MULTILINE
)
SOURCE = re.compile(r'\bsource\s*=\s*"([^"]+)"')
LOCKED_PROVIDER = re.compile(
    r'^provider\s+"([^"]+)"\s*\{[^}]*?^\s*version\s*=\s*"([^"]+)"',
    re.MULTILINE | re.DOTALL,
)
# tofu's names of the operating systems and architectures.
GOARCH = {"x86_64": "amd64", "amd64": "amd64", "aarch64": "arm64", "arm64": "arm64"}


def needs_init(args: list[str]) -> bool:
    """Whether the tofu command `args` works only in an initialized directory."""
    if not args or args[0] in WITHOUT_INIT or "-help" in args:
        return False
    return not (
        args[0] == "providers" and len(args) > 1 and args[1] in PROVIDERS_WITHOUT_INIT
    )


@dataclass
class Configuration:
    """What one module's files ask `init` for."""

    modules: dict[str, str | None] = field(default_factory=dict)
    providers: set[str] = field(default_factory=set)
    backend: bool = False
    # Whether a block uses a provider (perhaps not in `required_providers`).
    uses_providers: bool = False

    @classmethod
    def read(cls, directory: Path) -> Configuration:
        config = cls()
        for path in config_files(directory):
            text = COMMENT.sub("", path.read_text(errors="replace"))
            config.uses_providers |= bool(PROVIDER_USE.search(text))
            for match in BLOCK.finditer(text):
                body = text[match.end() : block_end(text, match.end())]
                if match.group(1) == "terraform":
                    config.backend |= bool(BACKEND_BLOCK.search(body))
                    for required in REQUIRED_PROVIDERS.finditer(body):
                        inner = body[required.end() : block_end(body, required.end())]
                        config.providers.update(
                            provider_address(s)
                            for s in SOURCE.findall(inner)
                            # tofu's own: not installed, not locked.
                            if not s.lower().startswith("terraform.io/builtin/")
                        )
                else:
                    source = SOURCE.search(body)
                    # Files are read in tofu's order: an override wins.
                    config.modules[match.group(2) or match.group(3)] = (
                        source.group(1) if source else None
                    )
        return config


def config_files(directory: Path) -> list[Path]:
    """The files tofu reads, overrides last; a `.tofu` file replaces the
    `.tf` file of the same name."""
    tofu = {p.stem for p in directory.glob("*.tofu")}
    files = [
        *directory.glob("*.tofu"),
        *(p for p in directory.glob("*.tf") if p.stem not in tofu),
    ]

    def override(p: Path) -> bool:
        return p.stem == "override" or p.stem.endswith("_override")

    return sorted(files, key=lambda p: (override(p), p.name))


def block_end(text: str, start: int) -> int:
    """The index of the `}` that closes the block opened just before
    `start`, skipping strings; the end of the text if it is not closed."""
    depth = 1
    i = start
    while i < len(text):
        c = text[i]
        if c == '"':
            i += 1
            while i < len(text) and text[i] != '"':
                i += 2 if text[i] == "\\" else 1
        elif c == "{":
            depth += 1
        elif c == "}":
            depth -= 1
            if not depth:
                return i
        i += 1
    return len(text)


def provider_address(source: str) -> str:
    """A `required_providers` source as the lock file has it."""
    parts = source.lower().split("/")
    return "/".join([DEFAULT_REGISTRY, *parts] if len(parts) == 2 else parts)


def local_source(source: str) -> str:
    """A local module source as `tofu init` records it: cleaned, with its
    `./` or `../`."""
    clean = posixpath.normpath(source)
    return clean if clean.startswith("..") else f"./{clean}"


def init_reason(tofu_dir: Path, *, remote: bool = False) -> str | None:
    """Why `tofu init` has to run first, None if it does not. `remote`: the
    configuration expects a remote backend even without a backend block."""
    if not config_files(tofu_dir):
        return None
    root = Configuration.read(tofu_dir)
    if (remote or root.backend) and not (tofu_dir / BACKEND_FILE).exists():
        return NO_BACKEND
    data = tofu_dir / DATA_DIR
    if not data.is_dir():
        # init creates it only for something to install or record.
        wants = root.modules or root.providers or root.uses_providers
        return f"{data}/ does not exist" if wants else None
    reason, providers = modules_reason(tofu_dir, root)
    return reason or providers_reason(tofu_dir, providers)


def modules_reason(tofu_dir: Path, root: Configuration) -> tuple[str | None, set[str]]:
    """A module the configuration calls, at any depth, that is not
    installed or whose local source changed since; and the providers the
    modules require. Other sources are recorded normalized (with the
    registry's host), so only the name is compared for them."""
    providers = set(root.providers)
    if not root.modules:
        return None, providers
    try:
        recorded = {
            m["Key"]: m
            for m in json.loads((tofu_dir / MODULES_FILE).read_text())["Modules"]
        }
    except (OSError, ValueError, KeyError, TypeError):
        return "modules not installed", providers
    pending = [("", root)]
    while pending:
        prefix, config = pending.pop()
        for name, source in config.modules.items():
            key = f"{prefix}{name}"
            module = recorded.get(key)
            if module is None:
                return f"module {key} not installed", providers
            if (
                source
                and source.startswith(("./", "../"))
                and module.get("Source") != local_source(source)
            ):
                return f"module {key}: source changed to {source}", providers
            child = Configuration.read(tofu_dir / module.get("Dir", ""))
            providers |= child.providers
            pending.append((f"{key}.", child))
    return None, providers


def providers_reason(tofu_dir: Path, required: set[str]) -> str | None:
    """A provider required but not in the lock file, or locked but not
    installed for this platform."""
    lock = tofu_dir / LOCK_FILE
    locked = dict(LOCKED_PROVIDER.findall(lock.read_text())) if lock.exists() else {}
    missing = sorted(required - set(locked))
    if missing:
        return f"provider {missing[0]} not in {LOCK_FILE}"
    target = platform_dir()
    for address, version in locked.items():
        installed = tofu_dir / DATA_DIR / "providers" / address / version
        found = (installed / target).exists() if target else installed.is_dir()
        if not found:
            return f"provider {address} {version} not installed"
    return None


def platform_dir() -> str | None:
    """The directory of a provider's build for this platform (`linux_amd64`),
    None if tofu's name for it is not known here."""
    arch = GOARCH.get(platform.machine().lower())
    return f"{platform.system().lower()}_{arch}" if arch else None
