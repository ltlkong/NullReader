use super::*;

const ENTRY: &str = "- https://cdn.example/app.js";
const DAY: Duration = Duration::from_hours(24);

fn kept(digest: &str) -> Kept {
    Kept {
        policy: serde_json::json!({}),
        every_visitor_alike: false,
        digest: digest.to_string(),
        body: format!("r/20261201/{digest}"),
    }
}

async fn brought_by(heads: &MemoryResourceHeadStore) -> Vec<String> {
    heads.head(ENTRY).await.unwrap().expect("a head").brought_by
}

#[tokio::test(start_paused = true)]
async fn the_same_digest_adds_its_context_up_to_the_most() {
    let heads = MemoryResourceHeadStore::default();
    assert!(heads.head(ENTRY).await.unwrap().is_none());
    for context in ["c1", "c1", "c2", "c3"] {
        heads
            .keep(ENTRY, &kept("d1"), context, 2, DAY, false)
            .await
            .unwrap();
    }
    assert_eq!(brought_by(&heads).await, ["c1", "c2"]);
}

#[tokio::test(start_paused = true)]
async fn another_digest_counts_from_its_context() {
    let heads = MemoryResourceHeadStore::default();
    for context in ["c1", "c2"] {
        heads
            .keep(ENTRY, &kept("d1"), context, 2, DAY, false)
            .await
            .unwrap();
    }
    heads
        .keep(ENTRY, &kept("d2"), "c2", 2, DAY, false)
        .await
        .unwrap();
    let head = heads.head(ENTRY).await.unwrap().unwrap();
    assert_eq!(
        (head.kept.digest.as_str(), head.brought_by),
        ("d2", vec!["c2".to_string()])
    );
}

#[tokio::test(start_paused = true)]
async fn a_head_expires_with_its_keeping_seven_days_at_most() {
    let heads = MemoryResourceHeadStore::default();
    heads
        .keep(ENTRY, &kept("d1"), "c1", 2, Duration::from_secs(60), false)
        .await
        .unwrap();
    tokio::time::advance(Duration::from_secs(59)).await;
    assert!(heads.head(ENTRY).await.unwrap().is_some());
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(heads.head(ENTRY).await.unwrap().is_none());

    heads
        .keep(ENTRY, &kept("d1"), "c1", 2, 365 * DAY, false)
        .await
        .unwrap();
    tokio::time::advance(7 * DAY).await;
    assert!(heads.head(ENTRY).await.unwrap().is_none(), "a week at most");

    // An expired head counts for nothing: its digest starts again.
    heads
        .keep(ENTRY, &kept("d1"), "c2", 2, DAY, false)
        .await
        .unwrap();
    assert_eq!(brought_by(&heads).await, ["c2"]);
}

#[tokio::test(start_paused = true)]
async fn a_marker_is_set_only_when_the_body_was_stored_and_lasts_a_week() {
    let heads = MemoryResourceHeadStore::default();
    heads
        .keep(ENTRY, &kept("d1"), "c1", 2, DAY, false)
        .await
        .unwrap();
    assert_eq!(heads.body_put("d1").await.unwrap(), None);
    heads
        .keep(ENTRY, &kept("d1"), "c2", 2, DAY, true)
        .await
        .unwrap();
    assert_eq!(
        heads.body_put("d1").await.unwrap().as_deref(),
        Some("r/20261201/d1")
    );
    tokio::time::advance(7 * DAY - Duration::from_millis(1)).await;
    assert!(heads.body_put("d1").await.unwrap().is_some());
    tokio::time::advance(Duration::from_millis(1)).await;
    assert_eq!(heads.body_put("d1").await.unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn a_forgotten_marker_is_gone() {
    let heads = MemoryResourceHeadStore::default();
    heads
        .keep(ENTRY, &kept("d1"), "c1", 2, DAY, true)
        .await
        .unwrap();
    heads.forget_body("d1").await.unwrap();
    assert_eq!(heads.body_put("d1").await.unwrap(), None);
    assert!(heads.head(ENTRY).await.unwrap().is_some(), "the head stays");
}
