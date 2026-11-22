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
tofu-sops events               # recorded runs: the queue, the last results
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

## Recording runs

With an `[events]` table in `<dir>/tofu-sops.toml`, tofu-sops records each
tofu process it starts, and the state after a run that can change it, as
OpenTelemetry log records (OTLP/HTTP, protobuf). Without the table nothing
is recorded; `TOFU_SOPS_EVENTS=off` turns it off for one shell.

```toml
[events]
# OTLP/HTTP logs endpoint (protobuf). What cannot be sent waits in the queue.
otlp_logs_url = "http://127.0.0.1:4318/v1/logs"
# Optional: a netrc file whose entry for the URL's host gives a bearer token
# (`password`). `~` and `$VARS` expanded. Sent only over https or to a
# loopback address.
netrc = "~/.netrc"

# Optional: attribute values recorded per resource type. Only names listed
# here; no wildcards.
[events.attributes]
hcloud_server = ["name", "server_type", "location", "ipv4_address", "status"]
```

```sh
tofu-sops events               # recording on or off, token sent or not, queue, rejected, dropped, last success and error
tofu-sops events send          # send the queue now, in the foreground
```

`status` shows how many requests wait.

### What is recorded

Every record has the resource attributes `service.name` = `tofu-sops` and
`host.name`, no body, and its kind in `event.name` (and the record's event
name).

- **`tofu.run.started`**, written before tofu starts, and
  **`tofu.run.finished`**, after it exits (adds `tofu.exit_code` and
  `tofu.duration_ms`). One pair per tofu process: an automatic `init` and
  each attempt of `check` are runs of their own, with the command's id as
  `tofu.run.parent_id`. `check` is a run too (command `check`, its exit
  code), and so is a command for which tofu did not run, because its
  automatic `init` failed or tofu-sops stopped before it: its
  `tofu.exit_code` is `-1`. Every parent is recorded: a start record that
  failed is written again afterwards (with the time the run started),
  and after a state-changing command that ran, its state is still read.
  A started run without a finished one was killed.
  Attributes: `tofu.run.id`, `tofu.command`, `tofu.args` (a JSON list,
  see [Secrets](#secrets)), `tofu.started_at`, `tofu.project` (relative to
  the repository root), `tofu.dir`, `tofu.workspace`, `tofu.backend` (with
  s3 also `tofu.backend.bucket` and `tofu.backend.key`, never the
  endpoint), `vcs.commit`, `vcs.dirty` (tracked files only), `vcs.branch`
  (git's branch, or jj's bookmarks on `@-`), `vcs.origin`, `user.name`,
  `tofu.version`, `tofu_sops.version`. The `vcs.*` values are read with
  `jj --ignore-working-copy` (no snapshot, no lock) or `git
  --no-optional-locks status --untracked-files=no`, each left out when it
  fails. These commands and `tofu version` run in parallel, 2 s each at
  most: recording delays tofu's start by about 2 s at most.
- **`tofu.state`**, after `apply`, `destroy`, `import`, `refresh`,
  `taint`, `untaint`, `state mv|rm|push|replace-provider` and `init
  -migrate-state`, whatever their exit code: the run's id, the
  configuration's attributes, `tofu.state.lineage`, `.serial`, `.digest`
  and `.read_at`.
- **`tofu.state.skipped`** instead, when that state was not read: the
  run's id, the configuration's attributes and `tofu.state.skip_reason`,
  one of `hand-off too large`, `hand-off incomplete`, `worker not
  started`, `no passphrase`, `no state` and `state not read` (`tofu state
  pull` or reading the state failed). `tofu-sops events` shows it as the
  last error.
- **`tofu.resource`**, one per resource instance of that state:
  `tofu.state.digest`, `tofu.resource.address`, `.mode`, `.type`,
  `.provider`, `.digest` (all its attributes), `.attribute_digests` (JSON:
  top-level attribute name to digest), `.values` (JSON: the allowlisted
  values) and `.values_dropped` (allowlisted values left out).

Identifiers: a run is `tbtf1-` and 128 random bits; a digest `tbtd1-` and
a 32-byte keyed BLAKE3 hash, both in Crockford Base32 (lowercase). The key
is `blake3.derive_key("tofu-sops 2026-11 state digest v1", passphrase)`.
The hashed input is length-prefixed fields (8 bytes big-endian, then the
bytes): the domain (`state`, `resource` or `attribute`), the configuration
(backend type with bucket and key, or with project and directory; then the
workspace), the address, the attribute name and the value as RFC 8785
JSON. So equal values of different resources or attributes have different
digests, and without the passphrase a digest says nothing about a value.

### Secrets

Allowlists, not redaction, decide what is recorded:

- **Arguments**: global options before the subcommand (`-help`,
  `-version`, `-chdir` with its value redacted), the subcommand, flags
  without a value, `=true` and `=false` of boolean flags (`-input`,
  `-lock`, `-refresh`, `-upgrade`, `-reconfigure`, `-migrate-state`,
  `-auto-approve`, `-destroy`, `-refresh-only`, `-detailed-exitcode`,
  `-no-color`, `-json`, `-compact-warnings`), the values of `-target`,
  `-exclude`, `-replace`, `-var-file`, `-lock-timeout`, `-parallelism`,
  `-out` and `-state` (as `-flag=value` or the next argument), and the
  addresses of `state mv`, `state rm`, `taint`, `untaint` and `import`
  (its first argument). The values of other known flags (`-var`,
  `-backend-config`, `-state-out`, `-backup`, `-generate-config-out`, ...)
  are `<redacted>`, as are an import's ID, an unknown `-flag=value` as a
  whole and a kept value that looks like a secret (below). After an
  unknown flag of one of these address commands, every argument is
  `<redacted>`: the flag may take the next one as its value.
- **State**: only digests, and the values `[events.attributes]` names.
  Such a value is kept only if it is a string, number or bool, tofu does
  not mark it sensitive, it has at most 1024 characters and it is no
  private key, JWT, token with a known prefix (`ghp_`, `github_pat_`,
  `glpat-`, `xox`, `sk-`, `AKIA`, `AGE-SECRET-KEY-`) or URL with user info.
  The patterns miss tokens without a prefix: the allowlist is what keeps
  them out. Outputs, instances' `private` data and check results are not
  read.
- **URLs** (`vcs.origin`) lose user info, query and fragment.
- Never recorded: the environment, tofu's output, the passphrase,
  credentials, the backend's endpoint, plan files.

### Queue and sending

Recording never blocks or fails tofu: it runs with Ctrl-C ignored, a
failure is one line on stderr, and the exit code is tofu's. Before tofu
starts, the started record goes to the queue (a local file); after tofu
exits, the finished one, and tofu-sops starts a worker in a session of its
own, with its output closed, and does not wait for it.

The worker gets its input on stdin (at most 16 KiB, which a pipe takes at
once; written without blocking, and what the pipe does not take is tried
again for 0.1 s at most): where to send, and after a state-changing run
what `tofu state pull` needs: the passphrase, the `[state] sops_env`
variables, the `AWS_*` and `TF_*` variables tofu ran with (not `TF_VAR_*`
but the passphrase, not `TF_TOKEN_*` or `TF_CLI_ARGS*`), `PATH`, `HOME`
and the locale. Larger input goes without the state part, and the state
is recorded as skipped. Its own environment is `PATH`, `HOME` and the
locale. It reads `[events.attributes]` from tofu-sops.toml, runs `tofu
state pull` (60 s at most), queues the state's records, then sends the
queue. Its errors keep only their type in `status.json`.

- **Queue**: `$XDG_STATE_HOME/tofu-sops/events/` (default
  `~/.local/state/tofu-sops/events/`, mode 0700), one file per OTLP
  request of at most 1 MiB and 500 records. At most 10 000 files, 100 MiB
  and 30 days; beyond, the oldest go, counted as dropped.
- **Sending**: one sender at a time (`flock` on the queue's `.lock`); a
  worker that does not get the lock leaves its files to the holder, which
  looks at the queue again before it lets go, and tries the lock once more
  after, if files came meanwhile. Oldest first, 10 s per request, 120 s in
  all. A 2xx deletes the file; 400, 413 and 415 move it to `rejected/`
  (kept, counted, within the same limits); any other answer (redirects
  are not followed) or a connection error ends the round, and the file
  waits for the next run or `events send`. A file is the same bytes each
  time it is sent. The bearer token goes only over https or to a
  loopback address; to another host over plain http, requests go without
  it.
- **Status**: `status.json` is changed under a lock that is never waited
  for: a change that does not get it within 50 ms is skipped.

## Nix

The conventions flake exports it as `packages.<system>.tofu-sops` and
`apps.<system>.tofu-sops`; the flake module `tofu` adds it to a dev shell
together with OpenTofu, sops and age.
