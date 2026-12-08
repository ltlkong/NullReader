//! The URL cleaning rules as seed data against a real Valkey.

use async_trait::async_trait;
use redis::AsyncCommands;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::seed::{self, Applied, NamedSet, SeedKind, SeedSets, SetDir, upload};
use crate::site::base_dir;
use crate::valkey::{Kv, ValkeySeedStore, keys};

const KIND: &str = UrlCleanSeed::NAME;

async fn wipe(kv: &Kv) {
    let _: () = kv
        .conn()
        .del(&[
            keys::seed_sets(KIND),
            keys::seed_order(KIND),
            keys::seed_version(KIND),
        ])
        .await
        .unwrap();
}

/// A taker that says when it took.
struct Told(Box<dyn Take>, mpsc::UnboundedSender<()>);

#[async_trait]
impl Take for Told {
    fn takes(&self, kind: &str) -> bool {
        self.0.takes(kind)
    }

    async fn take(&mut self) {
        self.0.take().await;
        let _ = self.1.send(());
    }
}

fn clean(cleaner: &HeldCleaner, address: &str) -> String {
    cleaner.clean(&Url::parse(address).unwrap()).unwrap().into()
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SEED_SMOKE_VALKEY"]
async fn the_rules_are_loaded_held_and_replaced_by_an_upload() {
    let url = std::env::var("NR_SEED_SMOKE_VALKEY").expect("NR_SEED_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    wipe(&kv).await;
    let store = ValkeySeedStore::new(kv.clone());
    assert!(
        HeldCleaner::hold(store.clone()).await.is_err(),
        "none stored"
    );

    let dirs = vec![SetDir {
        name: "base".into(),
        dir: base_dir(),
    }];
    let started = SeedSets::new(store.clone(), KIND, dirs)
        .start()
        .await
        .unwrap();
    assert!(matches!(started, Applied::Written { .. }), "{started:?}");
    let (cleaner, taker) = HeldCleaner::hold(store.clone()).await.unwrap();
    let address = "https://example.com/a?utm_source=x&ref=1";
    assert_eq!(clean(&cleaner, address), "https://example.com/a?ref=1");

    let stop = CancellationToken::new();
    let (told, mut took) = mpsc::unbounded_channel();
    seed::follow(&store, vec![Box::new(Told(taker, told))], stop.clone()).await;
    assert_eq!(
        took.recv().await,
        Some(()),
        "what is stored, as the subscription is made"
    );

    let rules = r#"{"providers": {"p": {"urlPattern": ".*", "rules": ["ref"]}}}"#;
    let set = NamedSet {
        name: "base".into(),
        files: [(UrlCleanSeed::DOCUMENTS[0].to_string(), rules.to_string())].into(),
    };
    upload(&store, KIND, set).await.unwrap();
    assert_eq!(took.recv().await, Some(()), "the change, heard");
    assert_eq!(
        clean(&cleaner, address),
        "https://example.com/a?utm_source=x"
    );
    stop.cancel();
    wipe(&kv).await;
}
