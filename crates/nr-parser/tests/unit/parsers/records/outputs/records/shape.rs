use super::*;

#[test]
fn serializes_reference_shape() {
    let doc = RecordsDoc {
        lists: vec![List {
            path: "html>body>ul>".into(),
            kind: ListKind::Items,
            fields: vec![Field {
                name: "link".into(),
                kind: FieldKind::Link,
                named_by: NamedBy::Markup,
                present: 1.0,
            }],
            records: vec![Record(vec![
                (
                    "link".into(),
                    Some(Value::Link {
                        text: "A".into(),
                        url: "https://x/".into(),
                    }),
                ),
                (
                    "image".into(),
                    Some(Value::Image {
                        url: "https://x/i.png".into(),
                        alt: None,
                    }),
                ),
                ("field_3".into(), None),
            ])],
        }],
    };
    let json = serde_json::to_string(&doc).unwrap();
    assert_eq!(
        json,
        r#"{"lists":[{"path":"html>body>ul>","kind":"items","fields":[{"name":"link","kind":"link","named_by":"markup","present":1.0}],"records":[{"link":{"text":"A","url":"https://x/"},"image":{"url":"https://x/i.png"},"field_3":null}]}]}"#
    );
}
