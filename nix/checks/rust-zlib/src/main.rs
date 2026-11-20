//! Links zlib dynamically, for the `rust-linker` check.

use std::ffi::{CStr, c_char};

#[link(name = "z")]
unsafe extern "C" {
    fn zlibVersion() -> *const c_char;
}

fn main() {
    // SAFETY: zlibVersion returns a static, NUL-terminated string.
    let version = unsafe { CStr::from_ptr(zlibVersion()) };
    println!("zlib {}", version.to_string_lossy());
}
