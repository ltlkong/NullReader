use super::*;

#[test]
fn a_country_is_read_once_in_any_case_and_written_upper_case() {
    assert_eq!(Country::parse(" gb ").unwrap(), Country::from_static("GB"));
    assert_eq!(Country::parse("Gb").unwrap().as_str(), "GB");
    assert_eq!(Country::from_static("de").key(), "de");
    for refused in ["", "G", "GBR", "1A", "é1"] {
        assert!(Country::parse(refused).is_err(), "{refused:?}");
    }
}

#[test]
fn a_country_is_written_as_its_code() {
    let us = Country::from_static("US");
    assert_eq!(serde_json::to_string(&us).unwrap(), "\"US\"");
    assert_eq!(serde_json::from_str::<Country>("\"us\"").unwrap(), us);
    assert!(serde_json::from_str::<Country>("\"usa\"").is_err());
}
