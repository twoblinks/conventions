# Dependencies

Use established libraries for parsing and other well-known problems (URLs,
CLI arguments, JSON, YAML, ...) instead of writing your own. That includes
taking apart and building URLs, query strings and paths: use the
language's library for them (Python `urllib.parse` and `pathlib`, Rust
`url` and `std::path`), not `split`, slicing or concatenation, which break
on percent-encoding, empty parts and parameter order. Use string functions
only for a reason, and write the reason in a comment.

Allowed licenses: permissive (BSD, Apache, MIT, ISC, Zlib and similar) and
weak copyleft (LGPL, MPL). No GPL or AGPL. Rust projects enforce this with
cargo-deny (`deny.toml`).

This covers code we link or embed, and software we give to others. A GPL
(not AGPL) program we only run, unmodified, as its own service or tool, and
use over its API, the network or the command line is fine (e.g. Forgejo),
also in images that only our own hosts pull: the GPL applies when the
program is given to others. Ask before modifying one, or giving it or
images of it to others.
