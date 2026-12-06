//! Tells the program whether the build script itself was compiled with
//! overflow checks: then adding past `u8::MAX` panics.

use std::hint::black_box;
use std::panic;

fn main() {
    panic::set_hook(Box::new(|_| {}));
    let checked = panic::catch_unwind(|| black_box(black_box(u8::MAX) + black_box(1))).is_err();
    println!("cargo:rustc-env=APP_BUILD_OVERFLOW_CHECKS={checked}");
}
