use super::sample::kept;
use super::*;

#[test]
fn a_stored_head_reads_with_what_was_brought_as_written() {
    let kept = kept("d1");
    let stored = serde_json::json!({
        "digest": "d1",
        "kept": serde_json::to_string(&kept).unwrap(),
        "brought_by": ["c1", "c2"],
    })
    .to_string();
    let head = head_of("h", &stored).unwrap();
    assert_eq!(head.policy, kept.policy, "its numbers whole");
    assert_eq!(
        (head.digest.as_str(), head.body.as_str()),
        ("d1", kept.body.as_str())
    );
    assert_eq!(head.brought_by, ["c1", "c2"]);
}

#[test]
fn a_stored_head_that_is_no_head_is_the_error() {
    assert!(head_of("h", "no json").is_err());
    assert!(head_of("h", r#"{"kept": "{}", "brought_by": []}"#).is_err());
    assert!(head_of("h", r#"{"digest": "d1", "brought_by": []}"#).is_err());
}
