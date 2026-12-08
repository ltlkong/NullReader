use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use futures::FutureExt;
use tokio::sync::Semaphore;

use super::*;
use crate::pool::{ItemState, MemoryPoolStore, PoolItem};
use crate::stores::{BusError, Hear};

/// What the picker's claims are made on: an in-memory pool's pool `p`.
trait Claims {
    fn claim_items(&self, prefer: &[String], max: usize, now_ms: u64) -> Vec<PoolItem>;
}

impl Claims for MemoryPoolStore {
    fn claim_items(&self, prefer: &[String], max: usize, now_ms: u64) -> Vec<PoolItem> {
        self.claim_now("p", prefer, max, now_ms)
    }
}

/// Claims from `pool`'s pool `p`, each item's work its id.
fn claim<P: Claims + Send + Sync + 'static>(pool: Arc<P>) -> Claim<String> {
    Arc::new(move |prefer, max, now_ms| {
        let pool = pool.clone();
        async move {
            let items = pool.claim_items(&prefer, max, now_ms);
            Ok(items
                .into_iter()
                .map(|item| Claimed {
                    work: if item.id.starts_with("bad") {
                        Work::Unread("does not decode".into())
                    } else {
                        (!item.id.starts_with("gone"))
                            .then(|| item.id.clone())
                            .into()
                    },
                    id: item.id,
                })
                .collect())
        }
        .boxed()
    })
}

/// The in-memory pool, counting claims.
#[derive(Default)]
struct Counted {
    pool: MemoryPoolStore,
    claims: AtomicUsize,
}

impl Claims for Counted {
    fn claim_items(&self, prefer: &[String], max: usize, now_ms: u64) -> Vec<PoolItem> {
        self.claims.fetch_add(1, Ordering::SeqCst);
        self.pool.claim_items(prefer, max, now_ms)
    }
}

#[async_trait]
impl PoolStore for Counted {
    async fn complete(&self, pool: &str, id: &str) -> Result<(), BusError> {
        self.pool.complete(pool, id).await
    }

    async fn states(&self, pool: &str, ids: &[String]) -> Result<Vec<ItemState>, BusError> {
        self.pool.states(pool, ids).await
    }

    async fn waiting(&self, pool: &str) -> Result<u64, BusError> {
        self.pool.waiting(pool).await
    }

    fn follow(&self, pool: &str, shutdown: CancellationToken, hear: Hear<()>) {
        self.pool.follow(pool, shutdown, hear);
    }
}

/// The picker's settings, `capacity` items at once.
fn config(capacity: usize) -> PickerConfig {
    PickerConfig {
        pool: "p".into(),
        capacity: crate::machine::places::places(capacity),
        clock: Clock::simulated(1_000_000),
    }
}

fn item(id: &str) -> PoolItem {
    PoolItem {
        id: id.into(),
        tag: None,
    }
}

#[tokio::test(start_paused = true)]
async fn a_finished_handler_claims_only_when_work_may_be_waiting() {
    let pool = Arc::new(Counted::default());
    let shutdown = CancellationToken::new();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = seen.clone();
    let picker = tokio::spawn(pick(
        pool.clone(),
        config(1),
        claim(pool.clone()),
        Vec::new,
        shutdown.clone(),
        move |picked: Picked<String>| {
            let sink = sink.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                sink.lock().unwrap().push(picked.work);
                Handled::Done
            }
        },
    ));
    let claims = || pool.claims.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert_eq!(claims(), 1, "the first look, at the subscription");

    // One item, claimed on its announcement.
    pool.pool.offer_now("p", item("a"), 0);
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(claims(), 2);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(*seen.lock().unwrap(), ["a"]);
    assert_eq!(claims(), 3, "it filled its only slot: one look after");
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert_eq!(claims(), 3, "nothing waiting, no empty claims, ever");

    // Announced while busy: picked as soon as the slot frees.
    pool.pool.offer_now("p", item("b"), 0);
    tokio::time::sleep(Duration::from_millis(10)).await;
    pool.pool.offer_now("p", item("c"), 0);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(*seen.lock().unwrap(), ["a", "b", "c"]);
    let settled = claims();
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert_eq!(claims(), settled);

    shutdown.cancel();
    picker.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn with_room_left_a_finished_handler_does_not_claim() {
    let pool = Arc::new(Counted::default());
    let shutdown = CancellationToken::new();
    let picker = tokio::spawn(pick(
        pool.clone(),
        config(4),
        claim(pool.clone()),
        Vec::new,
        shutdown.clone(),
        |_: Picked<String>| async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            Handled::Done
        },
    ));
    tokio::time::sleep(Duration::from_millis(1)).await;
    pool.pool.offer_now("p", item("a"), 0);
    tokio::time::sleep(Duration::from_millis(10)).await;
    let after_claim = pool.claims.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        pool.claims.load(Ordering::SeqCst),
        after_claim,
        "one of four slots used: nothing was left waiting"
    );
    shutdown.cancel();
    picker.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn work_a_failed_claim_left_is_looked_at_again_without_an_announcement() {
    let pool = Arc::new(MemoryPoolStore::default());
    let shutdown = CancellationToken::new();
    let fail_next = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let claims = claim(pool.clone());
    let failing: Claim<String> = {
        let fail_next = fail_next.clone();
        Arc::new(move |prefer, max, now_ms| {
            if fail_next.swap(false, Ordering::SeqCst) {
                async { Err(BusError::Unreached("connection lost".into())) }.boxed()
            } else {
                claims(prefer, max, now_ms)
            }
        })
    };
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = seen.clone();
    let picker = tokio::spawn(pick(
        pool.clone(),
        config(2),
        failing,
        Vec::new,
        shutdown.clone(),
        move |picked: Picked<String>| {
            let sink = sink.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(50)).await;
                sink.lock().unwrap().push(picked.work);
                Handled::Done
            }
        },
    ));
    tokio::time::sleep(Duration::from_millis(1)).await;
    pool.offer_now("p", item("a"), 0);
    tokio::time::sleep(Duration::from_millis(10)).await;
    // One of two places taken; the claim on the next announcement fails.
    fail_next.store(true, Ordering::SeqCst);
    pool.offer_now("p", item("b"), 0);
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(
        !fail_next.load(Ordering::SeqCst),
        "the failed claim was made"
    );
    // Nothing else is announced: "a" finishing looks again, and "b" is picked.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(*seen.lock().unwrap(), ["a", "b"]);
    shutdown.cancel();
    picker.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn picks_announced_work_within_capacity_and_completes_it() {
    let pool = Arc::new(MemoryPoolStore::default());
    let shutdown = CancellationToken::new();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let gate = Arc::new(Semaphore::new(0));

    let (sink, hold) = (seen.clone(), gate.clone());
    let picker = tokio::spawn(pick(
        pool.clone(),
        config(2),
        claim(pool.clone()),
        Vec::new,
        shutdown.clone(),
        move |picked: Picked<String>| {
            let (sink, hold) = (sink.clone(), hold.clone());
            async move {
                sink.lock().unwrap().push(picked.work);
                hold.acquire().await.unwrap().forget();
                Handled::Done
            }
        },
    ));

    for id in ["a", "b", "c"] {
        pool.offer_now("p", item(id), 0);
    }
    tokio::time::sleep(Duration::from_millis(10)).await;
    // Capacity 2: the third item stays open until a slot frees.
    assert_eq!(seen.lock().unwrap().len(), 2);
    assert_eq!(pool.open_len("p"), 1);

    gate.add_permits(3);
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(seen.lock().unwrap().len(), 3);
    assert_eq!((pool.open_len("p"), pool.claimed_len("p")), (0, 0));

    shutdown.cancel();
    picker.await.unwrap();
}

/// An item its handler leaves stays claimed.
#[tokio::test(start_paused = true)]
async fn a_left_item_stays_claimed_and_one_without_work_is_taken_out() {
    let pool = Arc::new(Counted::default());
    let shutdown = CancellationToken::new();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = seen.clone();
    let picker = tokio::spawn(pick(
        pool.clone(),
        config(2),
        claim(pool.clone()),
        Vec::new,
        shutdown.clone(),
        move |picked: Picked<String>| {
            let sink = sink.clone();
            async move {
                sink.lock().unwrap().push(picked.work);
                Handled::Left
            }
        },
    ));
    tokio::time::sleep(Duration::from_millis(1)).await;
    pool.pool.offer_now("p", item("left"), 0);
    pool.pool.offer_now("p", item("gone"), 0);
    pool.pool.offer_now("p", item("bad"), 0);
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(*seen.lock().unwrap(), ["left"]);
    assert_eq!(pool.pool.state_of("p", "left"), ItemState::Claimed);
    assert_eq!(pool.pool.state_of("p", "gone"), ItemState::Absent);
    assert_eq!(
        pool.pool.state_of("p", "bad"),
        ItemState::Absent,
        "said, and taken out"
    );

    let settled = pool.claims.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_secs(3_600)).await;
    assert_eq!(
        *seen.lock().unwrap(),
        ["left"],
        "never picked again by itself"
    );
    assert_eq!(
        pool.claims.load(Ordering::SeqCst),
        settled,
        "and no look on an interval"
    );
    shutdown.cancel();
    picker.await.unwrap();
}
