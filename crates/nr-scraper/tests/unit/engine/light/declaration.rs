use super::*;
use crate::content::{CONTENT, Kind};

#[test]
fn declared() {
    let plain = declaration(None);
    assert_eq!(plain.class(), Some(EngineClass::Light));
    assert_eq!(
        plain.features(),
        [Feature::Proxy, Feature::Session, Feature::WarmPages]
    );
    assert_eq!(plain.outputs, vec![CONTENT]);
    assert_eq!(
        plain.kinds().len(),
        Kind::ALL.len(),
        "it fetches every kind"
    );
    assert!(plain.acts().is_empty());
    let rendering = declaration(Some(&Verb::ALL));
    assert!(rendering.features().contains(&Feature::Render));
    assert!(rendering.acts().contains(&Verb::Click));
    assert!(!rendering.acts().contains(&Verb::Reload));
    assert!(!rendering.acts().contains(&Verb::Visit));
}
