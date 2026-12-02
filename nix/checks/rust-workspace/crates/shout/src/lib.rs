//! A second member: it enables `greet`'s feature `shout`.

/// The greeting for `name`, in capitals.
#[must_use]
pub fn shout(name: &str) -> String {
    greet::shout(name)
}
