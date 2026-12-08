//! What is learned against a real Valkey.

use crate::learning::Learned;
use std::sync::Arc;

use redis::AsyncCommands;

use super::*;
use crate::held::Follow;
use crate::learning::{Counter, Counts, HeldLearning, Row, State};
use crate::model::SiteKeys;
use crate::model::made_up_kinds::light_a;
use crate::stores::{self, Heard};
use crate::time::Clock;

async fn fresh_valkey() -> Kv {
    let url = std::env::var("NR_LEARNING_SMOKE_VALKEY").expect("NR_LEARNING_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    let mut conn = kv.conn();
    let stale: Vec<String> = redis::cmd("KEYS")
        .arg("nr:learn:*")
        .query_async(&mut conn)
        .await
        .unwrap();
    if !stale.is_empty() {
        let _: () = conn.del(&stale).await.unwrap();
    }
    kv
}

/// What a count writes is published in one message, kept a week, and a holder that hears it answers
/// from memory.
#[tokio::test]
#[ignore = "needs Valkey: set NR_LEARNING_SMOKE_VALKEY"]
async fn a_count_is_published_as_written() {
    let kv = fresh_valkey().await;
    let shutdown = tokio_util::sync::CancellationToken::new();
    let (hear, mut said) = stores::changes();
    ValkeyLearningStore::new(kv.clone()).follow(shutdown.clone(), hear);
    assert!(matches!(said.recv().await, Some(Heard::Subscribed)));
    let (counted, traffic) = kv.counted();
    let view = HeldLearning::new(
        Arc::new(ValkeyLearningStore::new(counted)),
        Clock::Wall,
        1 << 20,
    );
    view.read().await.unwrap();
    let site = SiteKeys {
        origin: "https://a.example".into(),
        template: Some("tpl_1".into()),
    };
    assert_eq!(view.learned(None, &site).await.unwrap(), Learned::default());
    let read = traffic.counts();

    let row = Row::Kind {
        scraper: light_a(),
        state: State::New,
    };
    let mut passed = Counts::default();
    passed.add(Counter::Passed, 1.0);
    passed.add(Counter::WholeMs, 1_200.0);
    let count = crate::learning::Counted {
        country: None,
        site: site.clone(),
        vendor: Some("vendor-a".into()),
        rows: vec![(row.clone(), passed)],
    };
    let _: i64 = count_call(&count, Clock::Wall.now_ms())
        .invoke_async(&mut kv.conn())
        .await
        .unwrap();
    // One message: the vendor, and two counters on each of the four levels.
    for _ in 0..9 {
        let Some(Heard::Change(changed)) = said.recv().await else {
            panic!("no count heard");
        };
        view.apply(changed);
    }
    let learned = view.learned(None, &site).await.unwrap();
    assert_eq!(learned.template[&row].passed, 1.0);
    assert_eq!(learned.site[&row].whole_ms, 1_200.0);
    assert_eq!(learned.everywhere[&row].passed, 1.0);
    assert!(
        traffic.counts().rounds - read.rounds <= 1,
        "held, but for the vendor's level, read once"
    );

    let key = keys::learning(&crate::learning::Of::Site {
        country: String::new(),
        key: site.origin.clone(),
    });
    let fields: Vec<String> = kv.conn().hkeys(&key).await.unwrap();
    let ttl: Vec<i64> = redis::cmd("HTTL")
        .arg(&key)
        .arg("FIELDS")
        .arg(1)
        .arg(&fields[0])
        .query_async(&mut kv.conn())
        .await
        .unwrap();
    assert!(
        ttl[0] > 6 * 86_400 && ttl[0] <= 7 * 86_400,
        "kept a week from its day: {ttl:?}"
    );

    // A step on the site whose page names no vendor is counted at the one its origin last had.
    assert_eq!(learned.vendor[&row].passed, 1.0);
    let unnamed = crate::learning::Counted {
        vendor: None,
        ..count
    };
    let _: i64 = count_call(&unnamed, Clock::Wall.now_ms())
        .invoke_async(&mut kv.conn())
        .await
        .unwrap();
    // Two counters on each of the four levels, the vendor's among them; the vendor itself unsaid.
    for _ in 0..8 {
        let Some(Heard::Change(changed)) = said.recv().await else {
            panic!("no count heard");
        };
        view.apply(changed);
    }
    let learned = view.learned(None, &site).await.unwrap();
    assert_eq!(learned.vendor[&row].passed, 2.0);
    assert_eq!(learned.site[&row].passed, 2.0);
    shutdown.cancel();
}
