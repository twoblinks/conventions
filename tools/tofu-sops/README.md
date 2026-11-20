# tofu-sops

Runs [OpenTofu](https://opentofu.org) for a configuration whose state is
encrypted with OpenTofu's
[state encryption](https://opentofu.org/docs/language/state/encryption/),
with the passphrase kept in a [sops](https://github.com/getsops/sops) file.
The state is in a remote backend with a lock (the s3 backend, see
[Remote state](#remote-state)), or committed to git.

```sh
tofu-sops setup                # once: the passphrase in the sops file, the tokens in the keyring
tofu-sops plan                 # runs `tofu init` first when the directory needs it
tofu-sops apply                # any tofu command and its arguments
tofu-sops check                # `tofu plan`: exit 0 when nothing would change, 2 when something would
tofu-sops status               # passphrase, credentials, state, lock or commit
tofu-sops credentials          # provider tokens: environment, keyring or missing
```

It works in the project root: the nearest directory, from the working
directory up to the repository root (git or jj, also a jj workspace
without `.git`), that has a `.sops.yaml`, else the repository root. So in
a monorepo each project with its own `.sops.yaml` has its own `tofu/` and
`secrets/`, and `tofu-sops` works anywhere inside it. There it reads the
passphrase with `sops decrypt` and runs `tofu -chdir=<dir> <args>` with the passphrase in `TF_VAR_state_passphrase`
(never on a command line, never printed). Tofu's own output and prompts
pass through unchanged. With a committed state: when the state file
changed, it asks whether to commit it (only that file, with the message ``OpenTofu state after `tofu
<command>` ``) and whether to push. It pushes to the branch of the same
name, also when the upstream has another name (a branch made from
`origin/main` tracks `main`), and sets an upstream on `origin` only when
there is none. With jj, the commit goes between the working copy and its
parent, and the bookmark on the parent moves to it. Without a terminal it
only says that the state needs a commit. It warns, and never offers a
commit, when the state is not encrypted.

| Option | Default (relative to the project root) |
|---|---|
| `--dir` | `tofu` |
| `--secrets-file` | `secrets/admin.yaml` |
| `--secrets-key` | `tofu_state_passphrase` |

Options go before the tofu command.

Before a command that needs an initialized directory (all but `init`,
`fmt`, `get`, `version`, `help`, `login`, `logout`, `metadata`,
`providers lock` and `providers mirror`), tofu-sops runs `tofu init
-input=false` when `<dir>/.terraform/` lacks what the configuration asks
for, and says why:

- the directory itself (a new clone or worktree), when there is something
  to install: a module, or a provider other than tofu's own;
- the backend: a `backend` block, or a [`[state]` table](#remote-state);
- a provider: one in `required_providers` that `.terraform.lock.hcl` lacks,
  or a version of the lock file not installed for this platform (a lock
  file someone else changed);
- a module, also one called from a module: a new one, or a local source
  that moved.

It reads the `.tf` and `.tofu` files, not `.tf.json`, with patterns rather
than an HCL parser; what they miss (a changed version constraint, for
one), tofu reports itself. When `init` fails, it stops there. A state in
`<dir>/terraform.tfstate` and a backend not initialized yet stop it
before `init`: whether that state moves to the backend is a decision,
made with `tofu-sops init -migrate-state` (or `-reconfigure` to start
afresh there); so is a changed backend configuration, which tofu asks
about. Run `tofu-sops init` yourself for anything else, such as
`-upgrade`.

`check` is the drift check for scripts and `just check`: `tofu plan
-input=false -detailed-exitcode` with any further arguments
(`tofu-sops check -no-color`), tried three times 20 s apart when the plan
fails (a provider API answering 5xx for a moment). Exit 0 when the
configuration matches what exists, 2 when an apply would change something
(tofu prints the plan), otherwise the plan's failure. An automatic
`init` runs within those attempts: it fetches providers and modules, and
may fail for a moment too.

## Provider credentials from the keyring

Provider tokens (`CLOUDFLARE_API_TOKEN`, `HCLOUD_TOKEN`, ...) can live in
the system keyring (macOS Keychain, or Secret Service on Linux) instead of
being exported in each shell. `<dir>/tofu-sops.toml` names a keyring
service and, per variable, how to create the token:

```toml
[credentials]
service = "example-infra"   # one per repository

[credentials.env.HCLOUD_TOKEN]
description = "Hetzner Cloud API token"
url = "https://console.hetzner.cloud/projects"
steps = "Open the project, then Security > API tokens > Generate API token."
scopes = ["Read & Write"]
```

All fields but the table name are optional. The instructions are the one
place for a token's permissions; link to them rather than repeating them.

```sh
tofu-sops credentials                     # where each one comes from
tofu-sops credentials setup               # asks for each one missing from the keyring
tofu-sops credentials set HCLOUD_TOKEN    # replace one
tofu-sops credentials delete HCLOUD_TOKEN
```

`credentials setup` (and `setup`, after the passphrase) shows, for each
token not in the keyring yet, where and how to create it and its exact
scopes, then reads it without echo; an empty answer skips it.

Before running tofu, tofu-sops sets each listed variable that the
environment lacks from the keyring entry with that service and the
variable's name as user name. A variable set in the environment wins. A
variable in neither: in a terminal, tofu-sops shows the instructions and
asks for it (empty skips, tofu runs anyway); without one, it only names
it. Values are never printed or put on a command line.

A second configuration of a provider (an alias, for example a Hetzner
project of its own) cannot read its token from the provider's usual
variable. `tofu_var` also passes the value as a tofu input variable,
unless the environment sets that one already; the keyring entry keeps the
variable's own name, so other scripts find it there:

```toml
[credentials.env.HCLOUD_SECOND_TOKEN]
description = "Hetzner Cloud API token of a second project"
tofu_var = "hcloud_second_token"   # TF_VAR_hcloud_second_token
```

```hcl
variable "hcloud_second_token" {
  type      = string
  sensitive = true
}

provider "hcloud" {
  alias = "second"
  token = var.hcloud_second_token
}
```

With `env = false` too, the value goes only into the tofu variable, not into
the variable of the entry's name. So an entry keeps its name when that
variable must carry something else, such as `AWS_ACCESS_KEY_ID`, which an s3
backend reads (see [Remote state](#remote-state)):

```toml
[credentials.env.AWS_ACCESS_KEY_ID]
description = "Access key of the backup bucket's store"
tofu_var = "backup_s3_access_key"   # provider "aws" { access_key = var.backup_s3_access_key }
env = false
```

## The configuration it expects

```hcl
variable "state_passphrase" {
  type      = string
  sensitive = true
}

terraform {
  encryption {
    key_provider "pbkdf2" "state" {
      passphrase = var.state_passphrase
    }
    method "aes_gcm" "state" {
      keys = key_provider.pbkdf2.state
    }
    state {
      method   = method.aes_gcm.state
      enforced = true
    }
    plan {
      method   = method.aes_gcm.state
      enforced = true
    }
  }
}
```

`setup` needs a `.sops.yaml` creation rule for the secrets file, encrypted
to the admins only; it prints one when there is none. A committed state
has no lock: one admin at a time, and each must have pulled the latest
state. With several admins, agents or worktrees, use a remote state.

## Remote state

In a backend, every working copy sees the same state, and the backend's
lock keeps two commands from changing it at once. With the s3 backend and
`use_lockfile = true` (OpenTofu 1.10 and later), the lock is an object
next to the state, created with a conditional write; the store must
support that (AWS S3, Cloudflare R2, ...). The state stays encrypted:
the store only holds ciphertext.

The `[state]` table of `<dir>/tofu-sops.toml`:

```toml
[state]
# s3 backend: after a command, a copy of a state not copied yet, under this
# prefix of the same bucket: `<prefix><key>.<UTC time>.<ETag prefix>`.
history = "history/"

# Set for tofu from the sops file (--secrets-file): variable = key there.
[state.sops_env]
AWS_ACCESS_KEY_ID = "tofu_state_access_key_id"
AWS_SECRET_ACCESS_KEY = "tofu_state_secret_access_key"
```

- **`sops_env`**: the backend's credentials, shared by the admins like
  the passphrase. They win over the environment, since they belong to the
  configuration; with `AWS_ACCESS_KEY_ID`, an `AWS_SESSION_TOKEN` of other
  credentials is dropped. Not in the backend block: `tofu init` writes
  that, values included, to `.terraform/terraform.tfstate`. A provider
  that reads the same variables (the `aws` provider, for another store)
  gets its own credentials through `tofu_var` with `env = false` instead;
  a variable that both tables would set is an error.
- **`history`**: for stores without versioning. After each command (not
  `check`), tofu-sops compares the state object's ETag with the latest
  copy's (a server-side copy keeps it) and, when they differ, copies the
  state on the server side, only if it is still that version. A lifecycle
  rule on the prefix can expire old copies, a bucket lock keep them from
  being deleted for a while. To go back to one: copy it over the state,
  with nobody working.

Which bucket and key the state is in comes from what `tofu init`
recorded (`<dir>/.terraform/terraform.tfstate`), for the selected
workspace. `status` shows the state, who holds the lock and since when
(`tofu-sops force-unlock <ID>` releases a stale one), and the latest copy
by the time the store wrote it (names can be chosen by anyone with the
keys; check the date). With a `[state]` table or a remote backend,
tofu-sops ignores a `terraform.tfstate` in the directory: after `init
-migrate-state` it is left over (`status` asks to remove it), and before
the first `init` it is not the state.

## Nix

The conventions flake exports it as `packages.<system>.tofu-sops` and
`apps.<system>.tofu-sops`; the flake module `tofu` adds it to a dev shell
together with OpenTofu, sops and age.
