use super::*;

#[test]
fn stems_drop_counters_and_hashes() {
    assert_eq!(class_stem(Some("item-3 active")), "item");
    assert_eq!(class_stem(Some("Card_title__a1B2c")), "card-title");
    assert_eq!(class_stem(Some("product_pod")), "product-pod");
    assert_eq!(class_stem(Some("col-md-4")), "col-md");
    assert_eq!(class_stem(Some("x1")), "");
    assert_eq!(class_stem(None), "");
}

#[test]
fn interns_stably() {
    let mut labels = Labels::default();
    let a = labels.intern("li", "item");
    assert_eq!(labels.intern("li", "item"), a);
    assert_ne!(labels.intern("li", ""), a);
}
