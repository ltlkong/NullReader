use super::*;
use crate::model::made_up_formats;

#[test]
fn a_spec_is_checked_where_it_is_read() {
    let spec = made_up_formats::DOC;
    let wire = serde_json::to_value(&spec).unwrap();
    assert_eq!(
        wire,
        serde_json::json!({"format": "doc-a", "extension": "html",
                           "content_type": "text/html; charset=utf-8", "text": true})
    );
    assert_eq!(serde_json::from_value::<FormatSpec>(wire).unwrap(), spec);
    let bad = |ext: &str, ct: &str| {
        serde_json::from_value::<FormatSpec>(serde_json::json!({
            "format": "x", "extension": ext, "content_type": ct, "text": true
        }))
        .unwrap_err()
        .to_string()
    };
    assert!(bad("t/x", "text/plain").contains("extension"));
    assert!(bad("txt", "text/plain\n").contains("content type"));
    assert!(
        serde_json::from_value::<FormatSpec>(serde_json::json!({
            "format": "Bad Name", "extension": "txt", "content_type": "text/plain", "text": true
        }))
        .is_err()
    );
    assert_eq!(
        Format::parse_list(" a, b ,,").unwrap(),
        vec![Format::from_static("a"), Format::from_static("b")]
    );
    assert_eq!(Format::join(&Format::parse_list("a,b").unwrap()), "a,b");
}
