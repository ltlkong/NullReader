//! Against a real Valkey: the lease's `SET NX PX` and holder-checked scripts run on the server.

use std::time::Duration;

use redis::AsyncCommands;

use super::*;

const LIFE: Duration = Duration::from_secs(10);

async fn kv() -> Kv {
    let url = std::env::var("NR_LEASE_SMOKE_VALKEY").expect("NR_LEASE_SMOKE_VALKEY");
    Kv::connect(&url).await.unwrap()
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_LEASE_SMOKE_VALKEY"]
async fn a_lease_is_its_holders_alone_and_expires() {
    let kv = kv().await;
    let leases = ValkeyLeaseStore::new(kv.clone());
    let name = "smoke/7";
    let _: () = kv.conn().del(keys::lease(name)).await.unwrap();

    assert!(leases.take(name, "a", LIFE).await.unwrap());
    assert!(!leases.take(name, "b", LIFE).await.unwrap(), "held");
    let ttl: i64 = kv.conn().pttl(keys::lease(name)).await.unwrap();
    assert!(0 < ttl && ttl <= LIFE.as_millis() as i64, "{ttl}");

    assert!(leases.renew(name, "a", LIFE * 3).await.unwrap());
    let ttl: i64 = kv.conn().pttl(keys::lease(name)).await.unwrap();
    assert!(ttl > LIFE.as_millis() as i64, "extended: {ttl}");
    assert!(!leases.renew(name, "b", LIFE).await.unwrap(), "not b's");

    leases.give_back(name, "b").await.unwrap();
    assert!(
        !leases.take(name, "b", LIFE).await.unwrap(),
        "b gave back nothing"
    );
    leases.give_back(name, "a").await.unwrap();
    assert!(leases.take(name, "b", LIFE).await.unwrap(), "given back");
    assert!(!leases.renew(name, "a", LIFE).await.unwrap(), "a lost it");

    assert!(
        leases
            .taken("smoke/")
            .await
            .unwrap()
            .contains(&name.to_string())
    );
    leases.give_back(name, "b").await.unwrap();
    let _: () = kv.conn().srem(keys::LEASES, name).await.unwrap();
}
