use super::*;
use crate::stores::Heard;

const POOL: &str = "smoke-test";

async fn clean(kv: &Kv) {
    let k = PoolKeys::of(POOL);
    let keys = [k.open, k.claimed, keys::pool(POOL, "tags")];
    let _: () = redis::cmd("DEL")
        .arg(&keys)
        .query_async(&mut kv.conn())
        .await
        .unwrap();
}

/// Set item `id` at `at_ms` as task management's scripts do (`offer_item`, [`lua::POOL_ITEMS`]).
async fn offer(kv: &Kv, id: &str, at_ms: u64) -> bool {
    static OFFER: LazyLock<Script> = LazyLock::new(|| {
        lua::script(&[
            lua::POOL_ITEMS,
            "local cfg = cjson.decode(ARGV[1]) return offer_item(cfg.pool, cfg.id, '', cfg.at)",
        ])
    });
    let cfg = json!({"pool": POOL, "id": id, "at": at_ms.to_string()});
    let set: i64 = lua::call(&OFFER, &[], &cfg)
        .invoke_async(&mut kv.conn())
        .await
        .unwrap();
    set == 1
}

/// A claim of up to `max` items at `now_ms`, made as task management's are ([`claim_call`],
/// [`lua::POOL_CLAIM`]), each item read as its id.
async fn claim(kv: &Kv, max: usize, now_ms: u64) -> usize {
    static CLAIM: LazyLock<Script> = LazyLock::new(|| {
        lua::script(&[
            lua::POOL_ITEMS,
            "local function read(id) return id end",
            lua::POOL_CLAIM,
        ])
    });
    let claimed: Vec<String> = claim_call(&CLAIM, POOL, &[], max, now_ms)
        .invoke_async(&mut kv.conn())
        .await
        .unwrap();
    claimed.len()
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_POOL_SMOKE_VALKEY"]
async fn setting_an_item_is_announced_from_the_same_script_and_a_claim_holds() {
    let url = std::env::var("NR_POOL_SMOKE_VALKEY").expect("NR_POOL_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    clean(&kv).await;
    let shutdown = CancellationToken::new();
    let pool = ValkeyPoolStore::new(kv.clone());
    let (hear, mut heard) = crate::stores::changes();
    pool.follow(POOL, shutdown.clone(), hear);

    assert_eq!(heard.recv().await, Some(Heard::Subscribed));
    // The scripts are loaded on the server once (EVALSHA, NOSCRIPT, load, EVALSHA); counted after
    // that.
    assert!(offer(&kv, "w", 1_000).await);
    assert_eq!(heard.recv().await, Some(Heard::Change(())));
    assert_eq!(claim(&kv, 1, 1_000).await, 1);
    pool.complete(POOL, "w").await.unwrap();
    let (counted, traffic) = kv.counted();
    assert!(offer(&counted, "a", 1_000).await);
    assert_eq!(traffic.counts().commands, 1, "one script, no PUBLISH after");
    assert_eq!(heard.recv().await, Some(Heard::Change(())));
    assert!(
        !offer(&counted, "a", 2_000).await,
        "the same id is not set twice"
    );

    // A claim holds until the item leaves the pool: no lease runs out.
    assert_eq!(claim(&counted, 5, 1_000).await, 1);
    assert_eq!(claim(&counted, 5, u64::MAX >> 12).await, 0);
    assert_eq!(
        pool.states(POOL, &["a".into()]).await.unwrap(),
        [ItemState::Claimed]
    );
    assert!(!offer(&counted, "a", 3_000).await, "claimed: not set again");
    pool.complete(POOL, "a").await.unwrap();
    assert_eq!(
        pool.states(POOL, &["a".into()]).await.unwrap(),
        [ItemState::Absent]
    );

    shutdown.cancel();
    clean(&kv).await;
}
