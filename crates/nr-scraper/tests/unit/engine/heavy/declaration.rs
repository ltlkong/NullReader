use super::*;
use crate::content::CONTENT;
use nr_shared::model::ContentKind;
use nr_testing::formats::PICTURE;

#[test]
fn declared() {
    let decl = declaration(true, vec![PICTURE]);
    assert_eq!(decl.class(), Some(EngineClass::Heavy));
    for feature in [
        Feature::Proxy,
        Feature::Session,
        Feature::Render,
        Feature::WarmPages,
    ] {
        assert!(decl.features().contains(&feature));
    }
    assert_eq!(decl.outputs, vec![CONTENT, PICTURE]);
    // The kinds a browser takes.
    let kinds: Vec<&str> = decl.kinds().iter().map(ContentKind::as_str).collect();
    assert_eq!(kinds, ["html", "text", "json", "xml", "image"]);
    let bare = declaration(false, Vec::new());
    assert!(!bare.features().contains(&Feature::WarmPages));
    assert_eq!(bare.outputs, vec![CONTENT]);
}
