"""Provider credentials from the system keyring.

`<tofu dir>/tofu-sops.toml` names the keyring service and, per environment
variable tofu needs, how to create the credential:

    [credentials]
    service = "example-infra"

    [credentials.env.HCLOUD_TOKEN]
    description = "Hetzner Cloud API token"
    url = "https://console.hetzner.cloud/projects"
    steps = "Project, then Security > API tokens > Generate API token."
    scopes = ["Read & Write"]

Each variable is one keyring entry: that service, the variable's name as
the user name. A variable already set in the environment wins.

A provider that tofu configures twice (an alias with a token of its own)
cannot read that token from its usual variable. `tofu_var = "name"` also
passes the value as the input variable `name` (`TF_VAR_name`); the keyring
entry keeps the variable's own name, which other scripts read too. With
`env = false` as well, the value goes only into `TF_VAR_name`, not into the
variable of the entry's name: an entry named like a variable that something
else must get (`AWS_ACCESS_KEY_ID` of an s3 backend) keeps its name.
"""

from __future__ import annotations

import os
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

import keyring
from keyring.errors import KeyringError, PasswordDeleteError

CONFIG_FILE = "tofu-sops.toml"
FIELDS = ("description", "url", "steps", "scopes", "tofu_var", "env")


class ConfigError(Exception):
    """tofu-sops.toml is malformed."""


@dataclass(frozen=True)
class Var:
    """One credential and how to create it."""

    name: str
    description: str = ""
    url: str = ""
    steps: str = ""
    scopes: tuple[str, ...] = field(default=())
    tofu_var: str = ""
    env: bool = True

    @property
    def tofu_env(self) -> str:
        """The environment variable of `tofu_var`, or ""."""
        return f"TF_VAR_{self.tofu_var}" if self.tofu_var else ""

    @property
    def target(self) -> str:
        """The environment variable tofu gets the value in first."""
        return self.name if self.env else self.tofu_env


@dataclass(frozen=True)
class Credentials:
    service: str
    vars: tuple[Var, ...]

    @property
    def env(self) -> tuple[str, ...]:
        return tuple(v.name for v in self.vars)

    @property
    def env_targets(self) -> tuple[str, ...]:
        """The variables of the entries' own names that tofu gets."""
        return tuple(v.name for v in self.vars if v.env)

    def var(self, name: str) -> Var | None:
        return next((v for v in self.vars if v.name == name), None)

    @classmethod
    def load(cls, tofu_dir: Path) -> Credentials | None:
        """The credentials section, or None if there is none."""
        path = tofu_dir / CONFIG_FILE
        if not path.exists():
            return None
        try:
            section = tomllib.loads(path.read_text()).get("credentials")
        except tomllib.TOMLDecodeError as e:
            raise ConfigError(f"{path}: {e}") from e
        if section is None:
            return None
        service = section.get("service")
        if not isinstance(service, str) or not service:
            raise ConfigError(f"{path}: [credentials] needs a `service` string.")
        env = section.get("env", {})
        if not isinstance(env, dict):
            raise ConfigError(
                f"{path}: [credentials.env.<VAR>] tables expected, one per variable."
            )
        return cls(
            service=service,
            vars=tuple(parse_var(path, name, spec) for name, spec in env.items()),
        )

    def get(self, name: str) -> str | None:
        """The stored value; raises KeyringError if there is no usable keyring."""
        return keyring.get_password(self.service, name)

    def set(self, name: str, value: str) -> None:
        keyring.set_password(self.service, name, value)

    def delete(self, name: str) -> bool:
        """Whether there was an entry to delete."""
        try:
            keyring.delete_password(self.service, name)
        except PasswordDeleteError:
            return False
        return True

    def sources(self) -> dict[str, str]:
        """Per variable: 'environment', 'keyring', 'missing' or 'no keyring'."""
        result = {}
        for var in self.vars:
            name = var.name
            if os.environ.get(var.target):
                result[name] = "environment"
                continue
            try:
                result[name] = "keyring" if self.get(name) else "missing"
            except KeyringError:
                result[name] = "no keyring"
        return result

    def fill(self, env: dict[str, str]) -> tuple[list[str], list[str], str]:
        """Sets the variables `env` lacks from the keyring.

        Returns (filled, missing, keyring error or "").
        """
        filled: list[str] = []
        missing: list[str] = []
        for var in self.vars:
            name = var.name
            if env.get(var.target):
                continue
            try:
                value = self.get(name)
            except KeyringError as e:
                return (
                    filled,
                    [v.name for v in self.vars if not env.get(v.target)],
                    str(e),
                )
            if value:
                env[var.target] = value
                filled.append(name)
            else:
                missing.append(name)
        return filled, missing, ""

    def export_tofu_vars(self, env: dict[str, str]) -> None:
        """Copies each value into its `tofu_var`, unless that is set already."""
        for var in self.vars:
            if not var.env:
                continue
            if var.tofu_env and env.get(var.name) and not env.get(var.tofu_env):
                env[var.tofu_env] = env[var.name]


def parse_var(path: Path, name: str, spec: object) -> Var:
    where = f"{path}: [credentials.env.{name}]"
    if not isinstance(spec, dict):
        raise ConfigError(f"{where} must be a table.")
    unknown = set(spec) - set(FIELDS)
    if unknown:
        raise ConfigError(f"{where}: unknown {', '.join(sorted(unknown))}.")
    for key in ("description", "url", "steps", "tofu_var"):
        if not isinstance(spec.get(key, ""), str):
            raise ConfigError(f"{where}: `{key}` must be a string.")
    scopes = spec.get("scopes", [])
    if not isinstance(scopes, list) or not all(isinstance(x, str) for x in scopes):
        raise ConfigError(f"{where}: `scopes` must be a list of strings.")
    tofu_var = spec.get("tofu_var", "")
    if tofu_var and not tofu_var.replace("_", "a").isalnum():
        raise ConfigError(f"{where}: `tofu_var` must be a tofu variable name.")
    env = spec.get("env", True)
    if not isinstance(env, bool):
        raise ConfigError(f"{where}: `env` must be true or false.")
    if not env and not tofu_var:
        raise ConfigError(f"{where}: `env = false` needs a `tofu_var`.")
    return Var(
        name=name,
        tofu_var=tofu_var,
        env=env,
        description=spec.get("description", ""),
        url=spec.get("url", ""),
        steps=spec.get("steps", "").strip(),
        scopes=tuple(scopes),
    )
