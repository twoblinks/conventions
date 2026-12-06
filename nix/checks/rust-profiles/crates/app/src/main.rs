//! Prints what the check `rust-crate2nix-profiles` compares; `overflow`
//! adds past `u8::MAX`, which panics with overflow checks on.

use std::hint::black_box;

fn main() {
    println!("{} {}", dep::greeting(), answer::answer!());
    println!(
        "build script overflow checks {}",
        env!("APP_BUILD_OVERFLOW_CHECKS")
    );
    if std::env::args().nth(1).as_deref() == Some("overflow") {
        let max: u8 = black_box(u8::MAX);
        println!("{}", max + black_box(1));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn answer() {
        assert_eq!(answer::answer!(), 42);
    }
}
