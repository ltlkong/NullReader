//! Against a real Valkey: the merge of the contexts and the expiries run in a script on the server.

use std::time::Duration;

use redis::AsyncCommands;

use super::sample::kept;
use super::*;

const DAY: Duration = Duration::from_hours(24);

/// Whether a TTL read now is a week, less what passed since it was set.
fn about_a_week(ttl_ms: i64) -> bool {
    let week = 7 * DAY.as_millis() as i64;
    week - 60_000 < ttl_ms && ttl_ms <= week
}

/// The heads and marker of this run, deleted.
async fn fresh(entry: &str, digests: &[&str]) -> (Kv, ValkeyResourceHeadStore) {
    let url = std::env::var("NR_RESOURCE_SMOKE_VALKEY").expect("NR_RESOURCE_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    let mut gone = vec![keys::resource_head(entry)];
    gone.extend(digests.iter().map(|d| keys::resource_body_put(d)));
    let _: () = kv.conn().del(&gone).await.unwrap();
    (kv.clone(), ValkeyResourceHeadStore::new(kv))
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_RESOURCE_SMOKE_VALKEY"]
async fn contexts_are_merged_on_the_server_and_the_head_expires_with_its_keeping() {
    let entry = format!(
        "- https://cdn.example/{}.js",
        crate::time::Clock::Wall.new_id()
    );
    let (d1, d2) = ("smoke-d1", "smoke-d2");
    let (kv, heads) = fresh(&entry, &[d1, d2]).await;

    assert!(heads.head(&entry).await.unwrap().is_none());
    // Two scrapers keeping at once: neither context is lost.
    let one = kept(d1);
    let (a, b) = tokio::join!(
        heads.keep(&entry, &one, "c1", 2, DAY, false),
        heads.keep(&entry, &one, "c2", 2, DAY, false),
    );
    a.unwrap();
    b.unwrap();
    heads
        .keep(&entry, &kept(d1), "c3", 2, DAY, false)
        .await
        .unwrap();
    heads
        .keep(&entry, &kept(d1), "c1", 2, DAY, false)
        .await
        .unwrap();
    let head = heads.head(&entry).await.unwrap().unwrap();
    let mut brought = head.brought_by.clone();
    brought.sort();
    assert_eq!(brought, ["c1", "c2"], "two at most, each once");
    assert_eq!(head.kept.policy, kept(d1).policy, "the policy as written");
    assert!(head.kept.every_visitor_alike);
    assert_eq!(head.kept.body, kept(d1).body);

    // Another digest counts from its context.
    heads
        .keep(&entry, &kept(d2), "c3", 2, Duration::from_secs(60), false)
        .await
        .unwrap();
    let head = heads.head(&entry).await.unwrap().unwrap();
    assert_eq!(
        (head.kept.digest.as_str(), head.brought_by),
        (d2, vec!["c3".to_string()])
    );
    let ttl: i64 = kv.conn().pttl(keys::resource_head(&entry)).await.unwrap();
    assert!(0 < ttl && ttl <= 60_000, "{ttl}");

    // Seven days at most, a millisecond at least.
    heads
        .keep(&entry, &kept(d2), "c3", 2, 365 * DAY, false)
        .await
        .unwrap();
    let ttl: i64 = kv.conn().pttl(keys::resource_head(&entry)).await.unwrap();
    assert!(about_a_week(ttl), "{ttl}");
    heads
        .keep(&entry, &kept(d2), "c3", 2, Duration::ZERO, false)
        .await
        .unwrap();
    let ttl: i64 = kv.conn().pttl(keys::resource_head(&entry)).await.unwrap();
    assert!(ttl <= 1, "{ttl}");

    fresh(&entry, &[d1, d2]).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_RESOURCE_SMOKE_VALKEY"]
async fn the_marker_is_set_with_a_stored_body_and_forgotten() {
    let entry = format!(
        "- https://cdn.example/{}.css",
        crate::time::Clock::Wall.new_id()
    );
    let digest = "smoke-d3";
    let (kv, heads) = fresh(&entry, &[digest]).await;

    heads
        .keep(&entry, &kept(digest), "c1", 2, DAY, false)
        .await
        .unwrap();
    assert_eq!(heads.body_put(digest).await.unwrap(), None, "not stored");
    heads
        .keep(&entry, &kept(digest), "c1", 2, DAY, true)
        .await
        .unwrap();
    assert_eq!(
        heads.body_put(digest).await.unwrap().as_deref(),
        Some(kept(digest).body.as_str())
    );
    let ttl: i64 = kv
        .conn()
        .pttl(keys::resource_body_put(digest))
        .await
        .unwrap();
    assert!(about_a_week(ttl), "{ttl}");
    heads.forget_body(digest).await.unwrap();
    assert_eq!(heads.body_put(digest).await.unwrap(), None);
    assert!(
        heads.head(&entry).await.unwrap().is_some(),
        "the head stays"
    );

    fresh(&entry, &[digest]).await;
}

/// A head that does not read fails the read with its key, never "none".
#[tokio::test]
#[ignore = "needs Valkey: set NR_RESOURCE_SMOKE_VALKEY"]
async fn a_head_that_does_not_read_is_the_error_naming_it() {
    let entry = format!(
        "- https://cdn.example/{}.js",
        crate::time::Clock::Wall.new_id()
    );
    let (kv, heads) = fresh(&entry, &[]).await;
    let _: () = kv
        .conn()
        .set(keys::resource_head(&entry), "not json")
        .await
        .unwrap();

    match heads.head(&entry).await {
        Err(BusError::Decode { key, .. }) => assert_eq!(key, keys::resource_head(&entry)),
        other => panic!("{other:?}"),
    }
    // Nor does the keep's script take it for none.
    let kept = heads
        .keep(&entry, &kept("smoke-d4"), "c1", 2, DAY, false)
        .await;
    assert!(matches!(kept, Err(BusError::Refused(_))), "{kept:?}");

    fresh(&entry, &[]).await;
}
