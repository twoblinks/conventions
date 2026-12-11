//! A dependency that the check `rust-crate2nix-repository` builds as if
//! fetched (crates.io, git): with a derivation as its source.

/// `file!()` of this library.
#[must_use]
pub fn location() -> &'static str {
    file!()
}

/// This crate's directory in the repository, which local crates alone have.
#[must_use]
pub fn crate_path() -> Option<&'static str> {
    option_env!("CRATE_PATH_IN_REPOSITORY")
}
