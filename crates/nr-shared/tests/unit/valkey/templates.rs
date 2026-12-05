use super::*;
use crate::templates::sample::template;

#[test]
fn what_is_said_reads_back_as_published() {
    let t = template("tpl_1", &[Some("p"), None], 90);
    let json = serde_json::to_string(&t).unwrap();
    assert_eq!(
        change(&format!("filed\thttps://a.example\t3\t{json}")),
        Ok(TemplateChange {
            origin: "https://a.example".into(),
            version: 3,
            template: t,
        })
    );
}

/// A change that does not read is the error, saying why, never a change skipped.
#[test]
fn a_change_that_does_not_read_is_the_error() {
    let json = serde_json::to_string(&template("tpl_1", &[None], 90)).unwrap();
    for message in [
        "filed\thttps://a.example\t3\tnot json".to_owned(),
        format!("filed\thttps://a.example\tthree\t{json}"),
        format!("filed\thttps://a.example\t3\t90\t{json}"),
        "filed\thttps://a.example".to_owned(),
        format!("put\thttps://a.example\t3\t{json}"),
        "else".to_owned(),
    ] {
        let what = change(&message).expect_err(&message);
        assert!(!what.is_empty(), "{message}");
    }
}
