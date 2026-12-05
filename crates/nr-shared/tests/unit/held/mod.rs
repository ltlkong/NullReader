use super::*;

#[tokio::test]
async fn a_key_is_read_once_then_held_and_kept_by_changes() {
    let held: Held<&str, Option<u32>> = Held::new(1 << 20);
    held.read_afresh();
    let reads = std::sync::atomic::AtomicUsize::new(0);
    let read = || async {
        reads.fetch_add(1, Ordering::SeqCst);
        Ok::<_, ()>(None)
    };
    assert_eq!(held.get_or_read(&"a", read()).await, Ok(None));
    assert_eq!(
        held.get_or_read(&"a", read()).await,
        Ok(None),
        "held: not there"
    );
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    held.set(&"a", Some(3));
    assert_eq!(held.get(&"a"), Some(Some(3)), "the change heard");
    held.change(&"a", |v| *v = v.map(|n| n + 1));
    assert_eq!(held.get(&"a"), Some(Some(4)));
    held.change(&"b", |_| unreachable!("nothing held for it"));
    held.set(&"b", Some(1));
    assert_eq!(held.get(&"b"), None, "nobody asked for it");
}

#[tokio::test]
async fn a_read_a_change_overtook_is_not_kept() {
    let held: Held<&str, u32> = Held::new(1 << 20);
    held.read_afresh();
    let value = held
        .get_or_read(&"a", async {
            held.change(&"a", |v| *v = 9);
            Ok::<_, ()>(1)
        })
        .await;
    assert_eq!(value, Ok(1));
    assert_eq!(held.get(&"a"), None, "read again when next asked");
}

#[tokio::test]
async fn the_keys_not_held_are_read_at_once_in_order() {
    let held: Held<&str, u32> = Held::new(1 << 20);
    held.read_afresh();
    held.get_or_read(&"b", async { Ok::<_, ()>(2) })
        .await
        .unwrap();
    let asked = std::sync::Mutex::new(Vec::new());
    let values = held
        .get_or_read_all(&["a", "b", "c"], |keys| async {
            asked.lock().unwrap().extend(keys);
            Ok::<_, ()>(vec![1, 3])
        })
        .await;
    assert_eq!(values, Ok(vec![1, 2, 3]));
    assert_eq!(*asked.lock().unwrap(), ["a", "c"]);
    assert_eq!((held.get(&"a"), held.get(&"c")), (Some(1), Some(3)));
}

#[tokio::test]
async fn before_it_is_followed_nothing_is_held() {
    let held: Held<&str, u32> = Held::new(1 << 20);
    assert_eq!(
        held.get_or_read(&"a", async { Ok::<_, ()>(1) }).await,
        Ok(1)
    );
    assert_eq!(held.get(&"a"), None, "not followed yet");
    held.read_afresh();
    assert_eq!(
        held.get_or_read(&"a", async { Ok::<_, ()>(1) }).await,
        Ok(1)
    );
    assert_eq!(held.get(&"a"), Some(1));
    assert!(held.is_kept());
}

#[tokio::test]
async fn subscribed_again_everything_is_read_afresh() {
    let held: Held<&str, u32> = Held::new(1 << 20);
    held.read_afresh();
    held.get_or_read(&"a", async { Ok::<_, ()>(1) })
        .await
        .unwrap();
    // Its change was not heard: the value held is stale until the subscription is made again, and
    // then read afresh.
    held.read_afresh();
    assert_eq!(held.get(&"a"), None);
    assert_eq!(
        held.get_or_read(&"a", async { Ok::<_, ()>(2) }).await,
        Ok(2)
    );
    assert_eq!(held.get(&"a"), Some(2));
}

#[tokio::test]
async fn what_is_held_stays_within_its_bytes_and_what_left_is_read_again() {
    let bytes = 64 * 1024;
    let held: Held<String, String> = Held::new(bytes);
    held.read_afresh();
    let store: HashMap<String, String> = (0..5_000)
        .map(|i| (format!("key-{i}"), format!("{i:>100}")))
        .collect();
    let reads = std::sync::atomic::AtomicUsize::new(0);
    let read = |key: &str| {
        reads.fetch_add(1, Ordering::SeqCst);
        let value = store[key].clone();
        async move { Ok::<_, ()>(value) }
    };
    for i in 0..5_000 {
        let key = format!("key-{i}");
        held.get_or_read(&key, read(&key)).await.unwrap();
        assert!(held.held.weighted_size() <= bytes, "at {i}");
    }
    held.held.run_pending_tasks();
    assert!(held.held.weighted_size() <= bytes);
    let entries = held.held.entry_count();
    assert!(entries > 50 && entries < 5_000, "{entries} held");
    // A key that was not kept, or went to make room, is not taken for one that is not there.
    let gone = (0..5_000)
        .map(|i| format!("key-{i}"))
        .find(|key| held.get(key).is_none())
        .expect("not everything fits");
    let before = reads.load(Ordering::SeqCst);
    let value = held.get_or_read(&gone, read(&gone)).await.unwrap();
    assert_eq!(value, store[&gone]);
    assert_eq!(reads.load(Ordering::SeqCst), before + 1);
}
