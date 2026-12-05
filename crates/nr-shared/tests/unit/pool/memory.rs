use super::*;

fn item(id: &str, tag: Option<&str>) -> PoolItem {
    PoolItem {
        id: id.into(),
        tag: tag.map(str::to_string),
    }
}

fn ids(items: Vec<PoolItem>) -> Vec<String> {
    items.into_iter().map(|i| i.id).collect()
}

#[tokio::test]
async fn each_item_goes_to_one_claimer_oldest_first() {
    let pool = MemoryPoolStore::default();
    for id in ["a", "b", "c"] {
        assert!(pool.offer_now("p", item(id, None), 0));
    }
    assert!(
        !pool.offer_now("p", item("a", None), 1),
        "same id is not set twice"
    );

    let first = ids(pool.claim_now("p", &[], 2, 10));
    let second = ids(pool.claim_now("p", &[], 2, 10));
    assert_eq!(
        (first, second),
        (vec!["a".to_string(), "b".into()], vec!["c".to_string()])
    );
    assert!(pool.claim_now("p", &[], 2, 10).is_empty());
}

#[tokio::test]
async fn work_offered_behind_is_claimed_only_when_nothing_else_is_open() {
    let pool = MemoryPoolStore::default();
    // Background work set first, then users' steps.
    assert!(pool.offer_now("p", item("bg", None), crate::pool::behind(0)));
    for (id, at) in [("u1", 5), ("u2", 6)] {
        assert!(pool.offer_now("p", item(id, None), at));
    }
    let claim = |max| ids(pool.claim_now("p", &[], max, 10));
    assert_eq!(claim(1), ["u1"], "one free slot: a user's step");
    assert!(pool.offer_now("p", item("u3", None), 20));
    assert_eq!(claim(1), ["u2"]);
    assert_eq!(
        claim(2),
        ["u3", "bg"],
        "room left over: the background work"
    );
}

#[tokio::test]
async fn a_tagged_item_goes_to_the_picker_that_names_its_tag_alone() {
    let pool = MemoryPoolStore::default();
    pool.offer_now("p", item("any", None), 0);
    pool.offer_now("p", item("warm-a", Some("instance-a")), 1);
    pool.offer_now("p", item("warm-b", Some("instance-b")), 2);
    assert_eq!(
        ids(pool.claim_now("p", &[], 5, 5)),
        ["any"],
        "a picker that names no tag takes no tagged item"
    );
    pool.offer_now("p", item("later", None), 3);
    assert_eq!(
        ids(pool.claim_now("p", &["instance-b".to_string()], 5, 5)),
        ["warm-b", "later"],
        "its own first, then any picker's; never another's"
    );
    assert_eq!(
        ids(pool.claim_now("p", &["instance-a".to_string()], 5, 5)),
        ["warm-a"]
    );
}

#[tokio::test]
async fn a_claim_holds_until_the_item_leaves_the_pool() {
    let pool = MemoryPoolStore::default();
    pool.offer_now("p", item("held", None), 0);
    pool.claim_now("p", &[], 1, 0);
    assert!(
        pool.claim_now("p", &[], 1, u64::MAX).is_empty(),
        "no lease runs out"
    );
    assert!(
        !pool.offer_now("p", item("held", None), 1),
        "claimed: not set again"
    );
    pool.complete("p", "held").await.unwrap();
    assert_eq!(pool.state_of("p", "held"), ItemState::Absent);
    assert!(
        pool.offer_now("p", item("held", None), 2),
        "gone: set again"
    );
}

#[tokio::test]
async fn take_removes_either_state() {
    let pool = MemoryPoolStore::default();
    pool.offer_now("p", item("held", None), 0);
    pool.offer_now("p", item("open", None), 0);
    pool.claim_now("p", &[], 1, 0);
    assert_eq!(pool.take("p", "held"), ItemState::Claimed);
    assert_eq!(pool.take("p", "open"), ItemState::Open);
    assert_eq!(pool.take("p", "open"), ItemState::Absent);
}
