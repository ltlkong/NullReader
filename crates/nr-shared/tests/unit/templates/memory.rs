use super::*;
use nr_shared::templates::filed;
use url_templates::{AddressShape, Template};

/// A page's own template at `address`, of the fingerprint `[1]`.
fn page(address: &str) -> Template {
    let shape = AddressShape::of(&url::Url::parse(address).unwrap());
    Template {
        segments: shape.segments.into_iter().map(Some).collect(),
        names: shape.names,
        fingerprint: vec![1],
        pages: 1,
    }
}

#[tokio::test]
async fn a_filing_decided_on_an_older_version_writes_nothing() {
    let store = MemoryTemplateStore::default();
    let heard = std::sync::Arc::new(Mutex::new(Vec::new()));
    let said = heard.clone();
    store.follow(
        CancellationToken::new(),
        Box::new(move |h| said.lock().unwrap().push(h)),
    );
    let origin = "https://a.example";
    let first = filed(
        origin,
        &OriginTemplates::default(),
        &page("https://a.example/p/1"),
        10,
    );
    assert!(store.write(origin, 0, &first).await.unwrap());
    assert!(
        !store.write(origin, 0, &first).await.unwrap(),
        "filed since"
    );
    let held = store.read(origin).await.unwrap();
    let second = filed(origin, &held, &page("https://a.example/p/2"), 20);
    assert_eq!(second.id, first.id, "merged into it");
    assert!(store.write(origin, 1, &second).await.unwrap());
    let read = store.read(origin).await.unwrap();
    assert_eq!(
        (read.version, &read.templates[..]),
        (2, &[second.clone()][..])
    );
    assert_eq!(
        *heard.lock().unwrap(),
        [
            Heard::Subscribed,
            Heard::Change(TemplateChange {
                origin: origin.into(),
                version: 1,
                template: first,
            }),
            Heard::Change(TemplateChange {
                origin: origin.into(),
                version: 2,
                template: second,
            }),
        ]
    );
    store.forget(origin);
    assert_eq!(
        store.read(origin).await.unwrap(),
        OriginTemplates::default()
    );
}
