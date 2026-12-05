use nr_shared::storage_key;
use uuid::Uuid;

use super::*;
use crate::services::storage::memory::{artifact, fixture, holds};

#[tokio::test]
async fn expired_bundles_are_deleted_from_their_stores_and_nothing_else() {
    let fx = fixture(&["l1", "l2"], false);
    let now = 1_796_126_400_000;
    let expired = [storage_key::session(now), storage_key::session(now)];
    let live = storage_key::session(now);
    let task_artifact = artifact(Uuid::now_v7(), 1);
    let mut all = Vec::new();
    for key in expired.iter().chain([&live, &task_artifact]) {
        let store = fx.put(key, "x").await;
        all.push((key.clone(), store));
    }
    let stored = |key: &str| Stored {
        storage_key: key.into(),
    };
    for (key, _) in &all[..2] {
        delete(&fx.storage, &stored(key)).await.unwrap();
    }
    // One already gone is deleted.
    delete(&fx.storage, &stored("s/20250101/gone.json.zst"))
        .await
        .unwrap();
    for (key, store) in &all[..2] {
        assert!(!holds(fx.local(store), key).await, "{key} expired");
    }
    for (key, store) in &all[2..] {
        assert!(holds(fx.local(store), key).await, "{key} is still wanted");
    }
}
