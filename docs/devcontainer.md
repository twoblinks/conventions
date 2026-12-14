# Dev containers

`flakeModules.devcontainer` gives a repository with the standard dev shell
(skill `nix-devshell`) a dev container:

- **An image** (`packages.<linux>.devcontainer`), built with Nix: a Linux
  userland with Nix, git, ssh, direnv (with nix-direnv), the
  [prompt](prompt.md) and the general CLIs
  ([nix/general-clis.nix](../nix/general-clis.nix): jj, jjui, yazi, htop,
  btop, fd, ripgrep, strace, ...; also `lib.generalClis` of the flake). Not
  the dev shells: direnv loads them. Also the coding agents Claude Code
  and Codex, logged in as on the host ([below](#coding-agents)).
- **A volume for `/nix`**, `<name>-nix`, which keeps the Nix store when the
  container is recreated.
- **`.devcontainer/devcontainer.json`**, generated from the module's
  options, and `.devcontainer/initialize.sh`, its `initializeCommand` on a
  host without Nix ([below](#without-nix-on-the-host)). The check
  `devcontainer-json` keeps the committed files equal to the generated
  ones; `devc init` writes them.
- **`devc`** (`tools/crates/devc`, built on first use) in the host's dev
  shell: builds the image, loads it into Docker or Podman and starts or
  enters the container, with the dev container CLI (the one VS Code uses).

In the container, a repository's tools and commands appear when its dev
shell is entered, as on the host: direnv loads `.envrc` on `cd`, without
`direnv allow` below `/workspaces`, or run `direnv exec . <command>`. The
first time, Nix downloads the shell into the volume; after that, also in a
recreated container, it is there. Outside a repository, only the base tools
are on PATH.

## Add to a repository

`nix/modules/devcontainer.nix`:

```nix
{ inputs, ... }:
{
  imports = [ inputs.conventions.flakeModules.devcontainer ];
  perSystem.conventions.devcontainer.name = "myrepo";
}
```

Then, in the dev shell: `devc init` and commit
`.devcontainer/devcontainer.json`.

The workspace is the whole repository, whose root holds
`.devcontainer/`. A flake elsewhere than `nix/`, such as one project's of a
monorepo: `flakeDir = "app/nix"`. `devc` and the `initializeCommand` take
the flake with `git+file` (tracked files only), so that its relative inputs
elsewhere in the repository are there.

## Use

From the host's dev shell, anywhere in the checkout:

| Command | |
|---|---|
| `devc` | start the container if needed, then a shell in it |
| `devc exec CMD...` | run a command in it |
| `devc up` | build and load the image, create or start the container |
| `devc build` | build the image, load it as `<name>:latest`, copy its store paths and the host's agent logins into the volume |
| `devc stop`, `devc rm` | stop, remove the container |

The container is the main checkout's, also from a git worktree or jj
workspace in it (such as `.claude/worktrees/<name>`): their links to the
repository are relative, and resolve in the container only when it mounts
the main checkout. All of them share the container, whose image and
devcontainer.json are the main checkout's. `devc` and `devc exec` start in
the current directory's place in it. A worktree outside the main checkout
needs `mountParent`.

`devc up` recreates the container when the image changed. It forwards the
host's SSH agent (on a Mac the one Docker Desktop and OrbStack provide) and
copies git's `user.name` and `user.email`. `DEVC_RUNTIME=podman` picks
Podman when both are installed.

VS Code: "Reopen in Container". devcontainer.json's `initializeCommand`
runs `devc build` on the host first; after an image change, "Rebuild
Container".

The image is Linux for the host's CPU (`uname -m`). On a Mac, Nix needs a
Linux builder for it, such as nix-darwin's `nix.linux-builder`, or a remote
builder. There `devc build` evaluates the image's reference and, when the
runtime lacks it, builds the package's `tarball`: the image compressed,
built by the Linux builder, which the Mac downloads alone, without the
image's store paths.

### Without Nix on the host

Where the host has no Nix but Docker, `initializeCommand` runs
`.devcontainer/initialize.sh`: `devc build` in a container of Nix's image
(`nixos/nix`), with Docker's socket, so that the image and the volume end
up as on a host with Nix. The builder's store is a volume of its own,
`<name>-devc-builder-<Nix's version>`, which keeps what it built for the
next build; the first build downloads and builds the whole image.

This is how VS Code's "Clone Repository in Container Volume" works, which
runs `initializeCommand` in a container of its own, without Nix: the
builder takes the workspace from that container's volumes. On a Mac,
Docker's Linux VM builds the image, without a Linux builder for Nix. On a
Linux host, the builder gives the volume's files the host user's IDs, as
`devc` does. The host's logins of the agents stay on the host: log in once in
the container.

The builder keeps every image it built: remove its volume (`docker volume
rm <name>-devc-builder-<version>`) to free the space; the next build
starts again from the downloads. It needs Docker with its socket at
`/var/run/docker.sock` on the daemon's host: not Podman, rootless or remote
Docker. Not a git worktree or jj workspace either, whose repository is
outside the workspace; nor native Windows, where `initializeCommand` is not
a POSIX shell (WSL is).

## Coding agents

`claude` (Claude Code) and `codex` are on PATH (`agents`, from
[llm-agents.nix](https://github.com/numtide/llm-agents.nix), which follows
their releases daily, built against the conventions' nixpkgs, so the first
build compiles them; `[ ]`: none). Their state is in the /nix volume, which keeps it when the
container is recreated: `CLAUDE_CONFIG_DIR` and `CODEX_HOME` are
`/nix/var/devcontainer/agents/{claude,codex}`, the user's alone. The host's
settings, hooks and history stay on the host.

`devc build`, which `devc up`, `devc` and VS Code's `initializeCommand`
run, copies the host's logins there, so that neither needs a login in the
container. Only into an image with the agents (label `devc.agent-logins`):
the image is the main checkout's, also for `devc` of a worktree, which may
be newer or older.

- Claude Code: its credentials from the keychain item `Claude
  Code-credentials` on a Mac, else `~/.claude/.credentials.json`; with
  `$CLAUDE_CONFIG_DIR` only that directory's `.credentials.json`. The
  account of those (`oauthAccount` of `~/.claude.json`) when they are
  copied or the volume has none, without the onboarding.
- Codex: `~/.codex/auth.json` (`$CODEX_HOME`), a ChatGPT login or an API
  key. Not a login in the system keyring (`cli_auth_credentials_store`).

They reach `devcontainer-agent-logins` in a container of the image on
stdin, never as arguments or files on the host. A login replaces the
volume's only if it is newer (Claude Code's `expiresAt`, Codex's
`last_refresh`; without them, if it differs): one refreshed in the
container stays. Host and container then refresh the same login apart:
where a refresh retires the old refresh token, the side that refreshes
later needs a login again. The same happens when the container refreshes
while `devc build` copies an older login it read before the refresh.

## Several repositories

`mountParent = true` mounts the directory that holds the checkout as
`/workspaces`, so that the checkouts next to it are in the container too;
direnv loads their shells as this one's.

## The /nix volume

The volume hides the image's own `/nix`, so `devc build`, also the
`initializeCommand` of VS Code, copies the image's store paths into it
before the container starts: `devcontainer-sync-store` in a container of
the image as root, with the volume at `/mnt/nix`. Its paths are GC roots
for this image and the one before, and belong to the container's user.

Garbage:

- Nix collects it when a build or download leaves less than 3 GiB free,
  until there are 10 GiB (`min-free`, `max-free`).
- `devcontainer-gc`, weekly when the container starts (log:
  `/nix/var/devcontainer/gc.log`; `devcontainer-gc --now` at once): drops
  direnv's shells of checkouts that are gone or were not entered for 30
  days, then `nix-collect-garbage --delete-older-than 30d`. direnv's caches,
  with the roots of the shells, are in `/nix/var/devcontainer/direnv`, in
  the volume.

`docker volume rm <name>-nix` starts over, with the container removed.
`nixVolume = null`: no volume, the image's store, which loses what was
added when the container is recreated.

## The image

- User `dev` (UID 1000), home `/home/dev`. The dev container CLI gives it
  the host user's UID on Linux. No sudo: root is `docker exec -u 0`.
- Single-user Nix: the store and `/nix/var` belong to the user, and are
  writable by any user, since the UID may change; the sandbox is off.
- direnv trusts `.envrc` files below `/workspaces` (`trustedDirs`): the
  workspace is the host's own checkout. Its caches are in the volume, not
  in the checkout's `.direnv`, which belongs to the host.
- nix-ld runs binaries built for other distributions, such as the VS Code
  server; `NIX_LD_LIBRARY_PATH` has the default libraries of NixOS's
  `programs.nix-ld` (libstdc++, zlib, OpenSSL, curl, libsystemd, ...)
  and ICU.
- `packages`: more tools on PATH everywhere, in the image. `storePaths`:
  more store paths, not on PATH. `nixConf`: lines for `/etc/nix/nix.conf`.
  `vscodeExtensions`, `settings`: devcontainer.json.

The dev shell's `shellHook`s run in the container too, on the shared
checkout, as they do on the host.
