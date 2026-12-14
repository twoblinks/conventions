# Shell prompt

A starship prompt that shows what kind of machine a shell runs on, from
`nix/prompt/`. NixOS hosts, Macs (nix-darwin) and container images use the
same configs.

![The prompt on six kinds of machine](prompt.png)

## What it shows

The leading symbols say what the machine is and where it runs; their
colour says where it runs.

| Machine | Symbols | Colour |
|---|---|---|
| Mac at hand | `apple` | blue |
| Linux at hand | `linux` | green |
| VM at hand | `vm` `linux` | green |
| Dedicated (rented hardware) | `network` `linux` | yellow |
| VM on a dedicated server | `network` `vm` `linux` | yellow |
| Cloud VM | `cloud` `linux` | magenta |
| Kubernetes pod | location symbol, then `kubernetes` | colour of the location |

Then the user name and the host name, `user@host` (in a pod: `user@cluster
namespace/pod`), the directory with the repository root in bold, git branch
and status, and on the right the time with its UTC offset. Root gets `#`
instead of `❯` and no user name. The user name is that of the shell's
account; `$USER` counts only for a user ID without a passwd entry, as in some
containers, and without either no name is shown. Failed commands show `✘` and
their exit code in red, commands over a second their duration.

In a jj workspace (`.jj`, also colocated with `.git`), the closest bookmark
and jj's change instead of git's branch and status: `⎇ feat* jj kmqr Fix the
parser…`. The bookmark is the one `jj push` picks (see [jj.md](jj.md)): the
nearest at or below the working copy that is not on a commit of trunk, else
those on trunk's commit, such as `main` for a change directly on trunk.
Several on that change are listed, `feat,other`, and `jj push` then asks
which; `*` marks one that differs from its remote bookmark. A bookmark
never pushed has no `*`. The change is the shortest change ID prefix and
the start of the description's first line: the working copy, or its
nearest ancestor with changes when the working copy is empty (as after
`jj commit` or `jj new`). The prompt does not snapshot the working
copy, as jj advises for prompts: edits since the last jj command do not
count yet.

`❄ dev` in the machine's colour: the shell is in a Nix dev shell (also one
loaded by direnv). `❄ dev off`, dimmed: it is not, but a `.envrc`,
`flake.nix` or `shell.nix` exists in the directory or a parent, up to the
repository root.

The symbols are Nerd Font glyphs from Nerd Fonts 3: the terminal needs such
a font, or the symbols-only Nerd Font as fallback. Older patched fonts, such
as Powerlevel10k's "MesloLGS NF", lack them. The time comes from starship itself;
the prompt starts no process besides starship, and `jj` in jj workspaces.

## Use it

NixOS (bash and zsh) and nix-darwin (zsh), from the conventions flake:

```nix
imports = [ conventions.nixosModules.prompt ];   # or darwinModules.prompt
conventions.prompt.location = "dedicated";       # required: local, dedicated, cloud
conventions.prompt.platform = "vm";              # required: host, vm
```

On nix-darwin the module also installs "MesloLGS Nerd Font Mono"
(`conventions.prompt.font`; select it in the terminal) and loads iTerm2's
shell integration after the prompt (`conventions.prompt.iterm2.enable`).
It is on in tmux too. iTerm2 only sees its marks in tmux integration mode
(`tmux -CC`): in plain tmux the panes are drawn by tmux, which keeps the
marks for itself (tmux 3.4 and later: `next-prompt` and `previous-prompt`
in copy mode). `ITERM_ENABLE_SHELL_INTEGRATION_WITH_TMUX=` (empty) in the
environment turns it off in tmux.

Container images: add `conventions.packages.<system>.prompt` (or `prompt`
from `conventions.overlays.prompt`, built with the image's nixpkgs) and source
`share/prompt/init.sh` from the shell's startup file, e.g. `/etc/bashrc`.
Its location is `local` unless `MACHINE_LOCATION` is set (or the package is
overridden with `.override { location = "cloud"; }`), so pod specs should
set it.

## Environment

Read once when the shell starts:

| Variable | Meaning |
|---|---|
| `MACHINE_LOCATION` | Overrides the location: `local`, `dedicated` or `cloud`. |
| `KUBERNETES_SERVICE_HOST` | Set in every pod by Kubernetes; makes the prompt a pod prompt. |
| `K8S_CLUSTER_NAME` | The cluster's name. A pod cannot find it out; set it in the pod spec. |
| `K8S_NAMESPACE_NAME` | Downward API `metadata.namespace`. Fallback: the service account's namespace file. |
| `K8S_POD_NAME` | Downward API `metadata.name`. Fallback: `$HOSTNAME`. |

The `K8S_*` names are OpenTelemetry's resource attributes `k8s.cluster.name`,
`k8s.namespace.name` and `k8s.pod.name`, so a pod spec can also build
`OTEL_RESOURCE_ATTRIBUTES` from them:

```yaml
env:
  - name: MACHINE_LOCATION
    value: dedicated
  - name: K8S_CLUSTER_NAME
    value: example
  - name: K8S_NAMESPACE_NAME
    valueFrom: { fieldRef: { fieldPath: metadata.namespace } }
  - name: K8S_POD_NAME
    valueFrom: { fieldRef: { fieldPath: metadata.name } }
  - name: OTEL_RESOURCE_ATTRIBUTES
    value: k8s.cluster.name=$(K8S_CLUSTER_NAME),k8s.namespace.name=$(K8S_NAMESPACE_NAME),k8s.pod.name=$(K8S_POD_NAME)
```

Keep cluster names short: they are on every prompt line.
