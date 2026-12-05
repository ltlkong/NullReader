use super::*;
use crate::model::made_up_formats::{DOC, PAGE, PICTURE, SHEET, TEXT_A, TEXT_B};

#[test]
fn one_form_for_both_kinds_on_the_wire() {
    let scraper = Declaration::scraper(
        EngineClass::Light,
        vec![Feature::Proxy],
        vec![PAGE, SHEET],
        vec![DOC, PICTURE],
    );
    assert_eq!(
        serde_json::to_value(&scraper).unwrap(),
        serde_json::json!({"accepts": {"input": "step", "class": "light", "features": ["proxy"], "acts": [],
            "kinds": ["page-a", "sheet-a"]},
        "outputs": [
            {"format": "doc-a", "extension": "html", "content_type": "text/html; charset=utf-8", "text": true},
            {"format": "picture-a", "extension": "png", "content_type": "image/png", "text": false}
        ]})
    );
    let parser = Declaration::parser([(PAGE, vec![TEXT_A]), (SHEET, vec![TEXT_A])]);
    assert_eq!(
        serde_json::to_value(&parser).unwrap()["accepts"],
        serde_json::json!({"input": "content", "kinds": [
            {"kind": "page-a", "makes": ["text-a"]},
            {"kind": "sheet-a", "makes": ["text-a"]}
        ]})
    );
    assert_eq!(
        parser.outputs,
        vec![TEXT_A],
        "a format declared twice is one output"
    );
    let back: Declaration = serde_json::from_value(serde_json::to_value(&parser).unwrap()).unwrap();
    assert_eq!(back, parser);
    assert_eq!(
        (parser.accepted().len(), parser.kinds(), parser.features()),
        (2, &[][..], &[][..])
    );
    assert!(parser.makes(&SHEET, &TEXT_A.format));
    assert!(!parser.makes(&PAGE, &TEXT_B.format));
    assert_eq!(
        (scraper.accepted(), scraper.kinds(), scraper.features()),
        (&[][..], &[PAGE, SHEET][..], &[Feature::Proxy][..])
    );
    assert_eq!(
        (scraper.class(), parser.class()),
        (Some(EngineClass::Light), None)
    );
    assert_eq!(scraper.output(&PICTURE.format), Some(&PICTURE));
    assert!(!scraper.outputs(&TEXT_A.format));
    assert_eq!(scraper.output_names(), vec![DOC.format, PICTURE.format]);
}

#[test]
fn a_kind_named_twice_accepts_what_both_make_of_it() {
    let parser = Declaration::parser([(PAGE, vec![TEXT_A]), (PAGE, vec![TEXT_B, TEXT_A])]);
    assert_eq!(
        parser.accepted(),
        &[AcceptedKind {
            content: PAGE,
            makes: vec![TEXT_A.format, TEXT_B.format],
        }]
    );
    assert_eq!(parser.outputs, vec![TEXT_A, TEXT_B]);
}
