#!/bin/sh
# devcontainer.json's initializeCommand on a host without Nix, with the
# workspace's directory as $1. Written by `devc init` (the conventions'
# flakeModules.devcontainer): do not edit.
#
# Runs `devc build` in a container of Nix's image, with Docker's socket:
# it loads the image and copies its store paths into the volume, as on a
# host with Nix. The builder's store is a volume of its own, which keeps
# what it built and downloaded for the next build. VS Code's "Clone
# Repository in Container Volume" needs this: it runs initializeCommand in
# a container of its own, without Nix, whose volumes hold the workspace.
#
# Shell, not Python or bash, and POSIX sh: such a host or container may
# have neither.
set -eu

workspace=$1

if ! command -v docker >/dev/null 2>&1; then
  echo "initialize.sh: neither Nix nor Docker is on PATH: install either, then rebuild the container" >&2
  exit 1
fi
echo "initialize.sh: no Nix on PATH: building the dev container's image in a container of Nix's image" >&2

# The workspace: from the volumes of the container this runs in (VS Code's),
# else from the host. On a Linux host, the dev container's user gets the
# host user's IDs (the dev container CLI's), which devc gives the volume.
self=$(cat /etc/hostname 2>/dev/null || true)
if [ -f /.dockerenv ] && [ -n "$self" ] && docker container inspect "$self" >/dev/null 2>&1; then
  set -- "--volumes-from=$self"
else
  set -- "--mount=type=bind,source=$workspace,target=$workspace"
  if [ "$(uname -s)" = Linux ]; then
    set -- "$@" --env "DEVC_HOST_UID=$(id -u)" --env "DEVC_HOST_GID=$(id -g)"
  fi
fi

# Git refuses a checkout of another user, as a volume's may be.
exec docker run --rm \
  "$@" \
  --mount type=bind,source=/var/run/docker.sock,target=/var/run/docker.sock \
  --mount type=volume,source=@builderVolume@,target=/nix \
  --env DEVC_RUNTIME=docker \
  --env GIT_CONFIG_COUNT=1 \
  --env GIT_CONFIG_KEY_0=safe.directory \
  --env "GIT_CONFIG_VALUE_0=*" \
  --env "NIX_CONFIG=@builderNixConfig@" \
  --workdir "$workspace" \
  @nixImage@ \
  sh -c 'flake="git+file:$0?dir=$1"
exec nix shell --inputs-from "$flake" nixpkgs#docker-client --command nix run "$flake#devc" -- build' \
  "$workspace" @flakeDir@
