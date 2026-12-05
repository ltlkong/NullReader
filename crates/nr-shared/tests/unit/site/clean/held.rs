//! The rules a process holds, kept by the kind's changes.

use crate::seed::{MemorySeedStore, NamedSet, SeedKind, SeedSets, SetDir, upload};
use crate::site::base_dir;

use super::*;

fn set(name: &str, providers: &str) -> NamedSet {
    NamedSet {
        name: name.into(),
        docs: [(
            UrlCleanSeed::DOCUMENTS[0].to_string(),
            format!(r#"{{"providers": {{{providers}}}}}"#),
        )]
        .into(),
    }
}

fn clean(rules: &impl UrlCleaner, address: &str) -> Result<String, Refused> {
    rules.clean(&Url::parse(address).unwrap()).map(String::from)
}

/// The rules a process holds.
#[tokio::test]
async fn a_process_holds_the_rules_stored_and_takes_each_new_set() {
    let store = MemorySeedStore::new();
    let error = HeldCleaner::hold(store.clone()).await.err().unwrap();
    assert!(
        error.to_string().contains("no url-clean seed set"),
        "{error}"
    );

    let dirs = vec![SetDir {
        name: "base".into(),
        dir: base_dir(),
    }];
    SeedSets::new(store.clone(), UrlCleanSeed::NAME, dirs)
        .start()
        .await
        .unwrap();
    let (cleaner, mut taker) = HeldCleaner::hold(store.clone()).await.unwrap();
    assert_eq!(taker.kinds(), [UrlCleanSeed::NAME]);
    let address = "https://example.com/a?utm_source=x&ref=1";
    assert_eq!(
        clean(&cleaner, address),
        Ok("https://example.com/a?ref=1".into())
    );

    // A set that does not compile is written, and refused by the holder: nothing changes.
    upload(
        &store,
        UrlCleanSeed::NAME,
        set("base", r#""p": {"urlPattern": "("}"#),
    )
    .await
    .unwrap();
    taker.take().await;
    assert_eq!(
        clean(&cleaner, address),
        Ok("https://example.com/a?ref=1".into())
    );
    upload(
        &store,
        UrlCleanSeed::NAME,
        set("base", r#""p": {"urlPattern": ".*", "rules": ["ref"]}"#),
    )
    .await
    .unwrap();
    assert_eq!(
        clean(&cleaner, address),
        Ok("https://example.com/a?ref=1".into()),
        "until the change is taken"
    );
    taker.take().await;
    assert_eq!(
        clean(&cleaner, address),
        Ok("https://example.com/a?utm_source=x".into())
    );
}
