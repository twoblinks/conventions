# devc

Runs a project's [dev container](../../../docs/devcontainer.md) from
the host's dev shell. The `devcontainer` flake module supplies the image
and settings. `devc` loads the image into Docker or Podman and uses the
dev container CLI to start the container.

Run `devc` to enter a login shell or `devc exec <command>` for one command.
`devc config` prints the generated configuration and `devc init` writes
the project's dev container files. Neither needs a running container.
