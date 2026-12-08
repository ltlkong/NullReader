use super::*;

#[test]
fn a_kind_is_its_name_on_the_wire_and_only_a_valid_one_is_read() {
    let kind = ScraperKind::parse("light-a").unwrap();
    assert_eq!(serde_json::to_string(&kind).unwrap(), "\"light-a\"");
    assert_eq!(
        serde_json::from_str::<ScraperKind>("\"light-a\"").unwrap(),
        kind
    );
    assert!(serde_json::from_str::<ScraperKind>("\"Light A\"").is_err());
    assert_eq!(kind.to_string(), "light-a");
    assert_eq!(
        serde_json::to_string(&EngineClass::Heavy).unwrap(),
        "\"heavy\""
    );
    assert_eq!(serde_json::to_string(&EngineClass::Http).unwrap(), "\"http\"");
}
