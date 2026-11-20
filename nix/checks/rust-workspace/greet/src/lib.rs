//! The greeting of the `hello` binary.

/// The greeting for `name`.
#[must_use]
pub fn greeting(name: &str) -> String {
    format!("Hello, {name}!")
}

/// `file!()` of this library.
#[must_use]
pub fn location() -> &'static str {
    file!()
}

/// This crate's directory in the repository (crate2nixWorkspace's
/// `repository`).
#[must_use]
pub fn crate_path() -> Option<&'static str> {
    option_env!("TWOBLINKS_CRATE_PATH")
}
