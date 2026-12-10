fn main() {
    if std::env::args().nth(1).as_deref() == Some("--locations") {
        locations();
    } else {
        println!("{}", greet::greeting("world"));
    }
}

/// The crates' source paths and the variables of crate2nixWorkspace's
/// `repository`, as the build gave them.
fn locations() {
    let unset = "-";
    println!("hello {}", file!());
    println!("greet {}", greet::location());
    println!("fetched {}", fetched::location());
    println!("flat {}", flat::location());
    println!("flat::other {}", flat::other_location());
    println!(
        "repository {}",
        option_env!("CRATE_REPOSITORY_URL").unwrap_or(unset)
    );
    println!(
        "hello crate {}",
        option_env!("CRATE_PATH_IN_REPOSITORY").unwrap_or(unset)
    );
    println!("greet crate {}", greet::crate_path().unwrap_or(unset));
    println!("fetched crate {}", fetched::crate_path().unwrap_or(unset));
    println!("debug assertions {}", cfg!(debug_assertions));
}

#[cfg(test)]
mod tests {
    #[test]
    fn greets() {
        assert_eq!(greet::greeting("crate2nix"), "Hello, crate2nix!");
    }

    /// A fixture next to the tests, found through the manifest directory as
    /// cargo's tests find theirs.
    #[test]
    fn reads_a_fixture() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/name.txt");
        let name = std::fs::read_to_string(path).unwrap();
        assert_eq!(greet::greeting(name.trim()), "Hello, fixture!");
    }
}
