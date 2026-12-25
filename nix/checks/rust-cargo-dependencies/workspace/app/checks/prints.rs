#[test]
fn prints_twice() {
    assert_eq!(app::twice(21), "2121");
}

#[cfg(feature = "ours")]
#[test]
fn the_path_crate_is_the_real_one() {
    assert_eq!(ours::answer(), 42);
}
