use super::*;

#[test]
fn slugs() {
    assert_eq!(
        slug_name("Unit Price (€)").as_deref(),
        Some("unit_price_eur")
    );
    assert_eq!(slug_name("Größe").as_deref(), Some("grosse"));
    assert_eq!(slug_name(" -- "), None);
}
