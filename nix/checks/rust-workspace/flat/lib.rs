//! A library at the top of its crate, with a module next to it: the check
//! `rust-crate2nix-repository` builds it as if fetched.

mod other;

pub use other::location as other_location;

/// `file!()` of this library.
#[must_use]
pub fn location() -> &'static str {
    file!()
}
