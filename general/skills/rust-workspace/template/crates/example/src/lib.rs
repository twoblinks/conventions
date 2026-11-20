//! Example crate: rename it, replace the code.

/// Adds two numbers.
///
/// ```
/// assert_eq!(example::add(1, 2), 3);
/// ```
#[must_use]
pub fn add(a: u64, b: u64) -> u64 {
    a + b
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds() {
        assert_eq!(super::add(2, 2), 4);
    }
}
