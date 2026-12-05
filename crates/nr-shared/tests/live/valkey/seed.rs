//! Seed data against a real Valkey.

use redis::AsyncCommands;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::bus::{self, Changes, Heard};
use crate::valkey::signals;

const KIND: &str = "seed-smoke";

/// What is published on `channel` as it is heard, until `shutdown`.
fn subscribe(kv: &Kv, channel: &str, shutdown: CancellationToken) -> Changes<String> {
    let (hear, heard) = bus::changes();
    signals::hear(
        kv,
        channel,
        shutdown,
        |message| Ok(vec![message.to_string()]),
        hear,
    );
    heard
}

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

fn pair(name: &str, set: &str) -> (String, String) {
    (name.to_string(), set.to_string())
}

/// A swap that leaves the order as it is.
fn at<'a>(
    read_at: Option<&'a str>,
    write: &'a [(String, String)],
    drop: &'a [String],
    version: &'a str,
) -> Swap<'a> {
    Swap {
        read_at,
        order: None,
        write,
        drop,
        version,
    }
}

/// The next message of the smoke's kind (other kinds' are skipped).
async fn next(heard: &mut crate::bus::Changes<String>) -> String {
    loop {
        if let Some(Heard::Change(m)) = heard.recv().await
            && changed_kind(&m) == Some(KIND)
        {
            return m;
        }
    }
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SEED_SMOKE_VALKEY"]
async fn a_swap_is_taken_only_on_what_was_read_and_is_heard() {
    let url = std::env::var("NR_SEED_SMOKE_VALKEY").expect("NR_SEED_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    wipe(&kv).await;
    let stop = CancellationToken::new();
    let mut heard = subscribe(&kv, keys::CH_SEED, stop.clone());
    assert!(matches!(heard.recv().await, Some(Heard::Subscribed)));
    let store = ValkeySeedStore::new(kv.clone());
    assert_eq!(store.read(KIND).await.unwrap(), Stored::default());
    assert_eq!(store.names(KIND).await.unwrap(), (None, vec![]));

    // Nothing stored: the first swap is taken, and heard.
    let first = [pair("one", "{\"a\":\"1\"}"), pair("two", "{}")];
    let order = ["two", "one"].map(String::from);
    let ordered = Swap {
        order: Some(&order),
        ..at(None, &first, &[], "v1")
    };
    assert!(store.swap(KIND, &ordered).await.unwrap());
    assert_eq!(next(&mut heard).await, format!("{KIND}\tv1"));
    let stored = store.read(KIND).await.unwrap();
    assert_eq!(stored.version.as_deref(), Some("v1"));
    assert_eq!(stored.order, order);
    assert_eq!(stored.sets.into_iter().collect::<Vec<_>>(), first);

    // Planned on what was there before: not taken, nothing written.
    let late = [pair("one", "late")];
    assert!(!store.swap(KIND, &at(None, &late, &[], "v")).await.unwrap());
    assert!(
        !store
            .swap(KIND, &at(Some("v0"), &late, &[], "v"))
            .await
            .unwrap()
    );
    let mut names = store.names(KIND).await.unwrap();
    names.1.sort();
    assert_eq!(names, (Some("v1".into()), vec!["one".into(), "two".into()]));

    // One set replaced, one dropped: the stamp moves and is heard next.
    let second = [pair("one", "{\"a\":\"2\"}")];
    let drop = ["two".to_string()];
    assert!(
        store
            .swap(KIND, &at(Some("v1"), &second, &drop, "v2"))
            .await
            .unwrap()
    );
    assert_eq!(next(&mut heard).await, format!("{KIND}\tv2"));
    assert_eq!(store.read(KIND).await.unwrap().order, order, "kept");
    assert_eq!(
        store.names(KIND).await.unwrap(),
        (Some("v2".into()), vec!["one".into()])
    );
    let names = ["one", "two"].map(String::from);
    assert_eq!(
        store.sets(KIND, &names).await.unwrap(),
        (Some("v2".into()), vec![Some("{\"a\":\"2\"}".into()), None])
    );
    assert_eq!(
        store.sets(KIND, &[]).await.unwrap(),
        (Some("v2".into()), vec![])
    );

    // Of writers swapping together on the same read, exactly one is taken.
    let swaps = futures::future::join_all((0..8).map(|n| {
        let store = store.clone();
        async move {
            let sets = [pair("one", &n.to_string())];
            let version = format!("v3-{n}");
            store
                .swap(KIND, &at(Some("v2"), &sets, &[], &version))
                .await
                .unwrap()
        }
    }))
    .await;
    assert_eq!(swaps.iter().filter(|taken| **taken).count(), 1);
    stop.cancel();
    wipe(&kv).await;
}
