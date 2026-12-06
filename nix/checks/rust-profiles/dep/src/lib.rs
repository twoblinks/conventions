//! A dependency outside the workspace.

/// The greeting.
#[must_use]
pub fn greeting() -> &'static str {
    "hello"
}
