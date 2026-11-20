# conventions

Preferences and context for coding agents (Claude Code, Codex, Gemini CLI,
Cursor, Copilot, ...).

## Layout

```
general/rules/         rules anyone can use; optional paths: scoping
general/skills/<name>/ Agent Skills anyone can use
twoblinks/rules/       rules for people who work with twoblinks (an account
                       there, no access to its private repositories)
Cargo.toml, tools/     the `conventions` tool (Rust workspace)
tools/tofu-sops/       `tofu-sops`: OpenTofu with an encrypted state, passphrase in sops (Python)
nix/gitjj/             `gitjj`: git and jj behind one interface, for tofu-sops and flake-update (Python)
nix/                   dev shell, reusable flake-parts modules, templates,
                       the shell prompt (docs/prompt.md), jj aliases (docs/jj.md),
                       Neovim (docs/neovim.md), dev containers (docs/devcontainer.md)
.claude-plugin/        Claude Code marketplace with the skills of `general`
```

## Use it in a project

From the project root:

```sh
nix run 'git+https://github.com/twoblinks/conventions?dir=nix#conventions' \
  -- init general   # or: general twoblinks
```

Commit the changed `AGENTS.md` and `.claude/settings.json`. In a
repository that holds the conventions (a monorepo), `--source <dir>`
links them from the checkout instead; repeat it to add layers of your own
from another directory. Details and alternatives:
[docs/including.md](docs/including.md).

Nix dev shell for a project: see the `nix-devshell` skill.

## Content rules

Write everything so that a friend could read it.

1. **No secrets.** No credentials, keys, tokens, internal hostnames, VPN
   names, IPs. Describe the kind of resource, name where it is managed.
2. **No personal data** about anyone.
3. **No unrealized ideas.** At most a neutral one-line pointer.
4. **twoblinks specifics go in `twoblinks/`**, and only what helps people
   with a twoblinks account but without access to its private repositories.
   Internal ones stay in the private repository's own layer. `general/`
   must make sense without knowing twoblinks and without access to private
   repos.
5. **Pointers to private material** sit next to the rule they support, say
   that access is needed, and contain no content from the target.
6. **Implemented vs. planned.** Describe what exists. Mark plans as plans.

Test before committing: would I be fine if this file were forwarded?

## Agents and memory

When an agent learns a durable preference, it should propose a change here
(skill `extend-conventions`) instead of saving an agent memory. Memory is
per agent and per user; this repo works for other people and other agents.

## Contributing and licence

This repository is published from a private monorepo, where its history
continues. Issues and pull requests are welcome here; a pull request is
not merged on GitHub but applied in the monorepo with its author, and it
then appears here with the next publish.

Licensed under the [Apache License 2.0](LICENSE).
