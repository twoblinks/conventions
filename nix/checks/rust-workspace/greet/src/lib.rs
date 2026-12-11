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
    option_env!("CRATE_PATH_IN_REPOSITORY")
}

/// The greeting for `name`, in capitals (the feature `shout`).
#[cfg(feature = "shout")]
#[must_use]
pub fn shout(name: &str) -> String {
    greeting(name).to_uppercase()
}
