use super::*;

#[test]
fn splits_names() {
    assert_eq!(segments("mainNav-item"), ["main", "nav", "item"]);
    assert_eq!(segments("product_pod"), ["product", "pod"]);
    assert_eq!(segments("HNuser"), ["hnuser"]);
}
