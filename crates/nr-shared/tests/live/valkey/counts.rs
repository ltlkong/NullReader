//! Against a real Valkey: the counts by minute are set, the minutes no longer kept dropped
//! whenever they were written, and the whole kept from each write.

use redis::AsyncCommands;

use super::*;

async fn kv() -> Kv {
    let url = std::env::var("NR_COUNTS_SMOKE_VALKEY").expect("NR_COUNTS_SMOKE_VALKEY");
    Kv::connect(&url).await.unwrap()
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_COUNTS_SMOKE_VALKEY"]
async fn minutes_are_kept_for_their_time_and_then_dropped() {
    let kv = kv().await;
    let counts = ValkeyMinuteCountStore::new(kv.clone());
    let name = "smoke\tUS";
    let _: () = kv.conn().del(keys::minute_counts(name)).await.unwrap();
    let now = 29_700_000;

    counts.write(name, &[], now, 10).await.unwrap();
    assert!(
        counts.read(name).await.unwrap().is_empty(),
        "nothing to write"
    );

    counts
        .write(name, &[(now - 20, 4), (now - 9, 2), (now, 1)], now, 10)
        .await
        .unwrap();
    let mut held = counts.read(name).await.unwrap();
    held.sort_unstable();
    assert_eq!(held, [(now - 9, 2), (now, 1)], "ten minutes kept");
    let ttl: i64 = kv.conn().pttl(keys::minute_counts(name)).await.unwrap();
    assert!(0 < ttl && ttl <= 10 * MINUTE_MS as i64, "{ttl}");

    // Fifteen minutes on: the minute written last time and now too old goes,
    // and a count written again is set, not added.
    let later = now + 15;
    counts
        .write(name, &[(now, 3), (later, 5)], later, 10)
        .await
        .unwrap();
    let mut held = counts.read(name).await.unwrap();
    held.sort_unstable();
    assert_eq!(held, [(later, 5)]);
    let _: () = kv.conn().del(keys::minute_counts(name)).await.unwrap();
}
