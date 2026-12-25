/// `n` in digits, twice.
#[must_use]
pub fn twice(n: u32) -> String {
    outside::double(itoa::Buffer::new().format(n))
}
