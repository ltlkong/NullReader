use super::*;

#[test]
fn a_message_names_its_kind() {
    assert_eq!(changed_kind("judge\t0190"), Some("judge"));
    assert_eq!(changed_kind("nothing"), None);
}
