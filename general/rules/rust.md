---
paths:
  - "**/*.rs"
  - "**/Cargo.toml"
  - "**/Cargo.lock"
---
# Rust

Setting up a workspace: skill `rust-workspace`.

- Cargo workspace at the repo root, crates in a subdirectory (e.g.
  `crates/`), shared `[workspace.package]`, `[workspace.dependencies]` and
  `[workspace.lints]`; every crate sets `[lints] workspace = true`. Commit
  `Cargo.lock`.
- Latest stable Rust everywhere: `rust-toolchain.toml` pins it and matches
  the Nix dev shell (fenix stable). No `rust-version` unless the crate is
  published.
- Nix builds use the same rustc, never nixpkgs' own: `flakeModules.rust`
  does it for the crate2nix packages of the workspace; anywhere else (a
  NixOS module or package building a crate with the host's `pkgs`), apply
  the conventions flake's `overlays.rust`, whose `buildRustCrate` builds
  with it (`pkgs.rustToolchain`). Programs built with cargo use its
  `rustToolchainPlatform`; unpatched nixpkgs packages stay as they are.
  Build settings and why: skill `rust-build`.
- A Rust store path has the same bytes whether built in Nix's sandbox or
  without it: builds map the build directory to a fixed path
  (`rustToolchainPlatform` and `buildRustCrate` do; a cargo build with a
  toolchain of its own adds `pkgs.rustBuildDirHook`).
- `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`
  and `cargo deny check` pass before committing. `deny.toml` (from the
  skill's template) holds the license policy.
- Silence a lint with `#[expect(lint, reason = "...")]` on the smallest
  item, not `allow`.
- No `unsafe` unless it is needed: use a safe crate (`std`, `rustix`,
  a maintained wrapper) where one exists, even if it costs a dependency
  (this outweighs "few dependencies", below) or a little speed. `unsafe`
  only where nothing safe can do the job, or where measurements show the
  safe way is too slow. Reason: one unsound block can
  corrupt memory anywhere, and reviewers cannot check it as easily as
  safe code.
- Where `unsafe` is needed, put it behind a safe interface in a small
  crate of its own whose only job is that interface (such as a syscall,
  FFI or a hot loop). Only those crates opt in with
  `#![expect(unsafe_code, reason = "...")]`, the reason saying why nothing
  safe does; the workspace denies it. A single-file program built without
  dependencies keeps its `unsafe` in place and says so in the reason. Every
  `unsafe` block has a `// SAFETY:` comment.
- Errors: `thiserror` for error types in libraries, `anyhow` (with
  `.context(...)`) in binaries, tests and experiment drivers.
- Secrets in `secrecy::SecretString` or `SecretBox` (rule `secrets`):
  `Debug` redacts them, they are wiped on drop, and `expose_secret()` marks
  every place that reads one. Random values for security (tokens, nonces,
  PKCE verifiers) come from a generator that implements `CryptoRng`
  (`rand::rng()`, `OsRng`), never from a seeded or fast generator.
- What a program prints for people (colours, `NO_COLOR`, tables, links,
  progress bars) follows the skill `cli-output`.
- Services log by where their output goes: a terminal gets
  `tracing_subscriber::fmt`'s coloured text (its default, never
  `.with_ansi(true)`, which overrides `NO_COLOR`); systemd
  (`JOURNAL_STREAM` names the program's own stdout or stderr; a program a
  service runs inherits it for other streams, systemd.exec(5))
  `tracing_journald::layer()`, the journal's own protocol (a message with
  line breaks stays one entry, the level is `PRIORITY`, fields are
  `F_<NAME>`), text without colours if the journal cannot be reached;
  anything else (a container) JSON lines,
  `.json().flatten_event(true).with_current_span(false)`. A log collector
  reads the JSON's `level`, `target`, `message` and fields into a record's
  severity, scope, body and attributes; text with colour escapes it can
  only store as is.
- Long-running programs that allocate on several threads (servers and
  workers on tokio's multi-threaded runtime, rayon pools), also with CLI
  subcommands, use jemalloc: `tikv-jemallocator` as the binary crate's
  `#[global_allocator]`, next to `main`; under
  `cfg(not(target_env = "msvc"))` where the crate also builds for Windows.
  Reason: glibc's malloc keeps a burst's peak and fragments across its
  per-thread arenas; musl's (static builds) is slow under contention. Not
  in CLIs, hooks, one-shot jobs, GUI apps or programs on tokio's
  current-thread runtime: jemalloc costs build time and binary size, and
  a process that exits soon gives its memory back anyway.
- Unit tests next to the code (`#[cfg(test)] mod tests`). Prefer real files
  and processes in temp dirs over mocks.
- Few dependencies, especially for tools that run often (startup time,
  build time).
- Nix packages, where the repo ships binaries through its flake, use
  crate2nix: commit the generated `Cargo.nix` and regenerate it
  (`crate2nix generate`) whenever `Cargo.lock` changes or a member
  gains, renames or loses a `tests/*.rs` or `src/bin/*.rs` file (a test
  missing from `Cargo.nix` never runs); the check `cargo-nix` fails
  otherwise. Reason: one derivation per crate, so a
  change rebuilds only the crates it touches. `pkgs.crate2nixWorkspace`
  (`overlays.rust`), or `flakeModules.rust` with it, gives the packages,
  a test check and a clippy check per member (`crate-<m>`,
  `crate-<m>-test`, `crate-<m>-clippy`) and `cargo-nix` (skill
  `rust-build`). Doc tests do not run in CI unless the workspace keeps
  the cargo `rust-test` check (`workspace.cargoTest`): write tests as
  `#[test]`. `buildRustPackage` with the same toolchain is acceptable
  where crate2nix does not fit; say why in the flake.
