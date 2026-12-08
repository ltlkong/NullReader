//! Listing from memory, and uploads written as given, on the in-memory store.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use async_trait::async_trait;
use nr_shared::seed::{SeedSets, SetDir, Stored, Swap};
use nr_shared::stores::Hear;
use nr_testing::seed::MemorySeedStore;
use tokio_util::sync::CancellationToken;

use super::*;

/// The in-memory store, counting how often a kind's sets are read.
#[derive(Default)]
struct Counted {
    store: MemorySeedStore,
    reads: AtomicUsize,
    down: Mutex<bool>,
}

#[async_trait]
impl SeedStore for Counted {
    async fn read(&self, kind: &str) -> Result<Stored, BusError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        if *self.down.lock().unwrap() {
            return Err(BusError::Unreached("valkey down".into()));
        }
        self.store.read(kind).await
    }

    async fn names(&self, kind: &str) -> Result<(Option<String>, Vec<String>), BusError> {
        self.store.names(kind).await
    }

    async fn swap(&self, kind: &str, swap: &Swap<'_>) -> Result<bool, BusError> {
        self.store.swap(kind, swap).await
    }

    fn follow(&self, shutdown: CancellationToken, hear: Hear<String>) {
        self.store.follow(shutdown, hear);
    }
}

fn world() -> (Arc<Counted>, SeedService) {
    let store = Arc::new(Counted::default());
    (store.clone(), SeedService::new(store, 1 << 20))
}

/// Store `kind`'s one set `base` as holding `a.yaml` with `text`, under a new stamp.
async fn put(store: &Counted, kind: &str, text: &str) {
    let read_at = store.store.stored(kind).version;
    let version = nr_shared::seed::new_version();
    let order = ["base".to_string()];
    let docs: nr_shared::seed::Docs = [("a.yaml".to_string(), text.to_string())].into();
    let write = [("base".to_string(), serde_json::to_string(&docs).unwrap())];
    let swap = Swap {
        read_at: read_at.as_deref(),
        order: Some(&order),
        write: &write,
        drop: &[],
        version: &version,
    };
    assert!(store.store.swap(kind, &swap).await.unwrap());
}

/// What `kind` is listed as: the text of its set's `a.yaml`.
async fn listed(seeds: &SeedService, kind: &str) -> String {
    let page = seeds.list(kind, None, 100).await.unwrap();
    page.items[0].files["a.yaml"].clone()
}

/// The listings taken afresh, as at a kind's change heard or the subscription made.
async fn take(seeds: &SeedService) {
    seeds.clone().take().await;
}

#[tokio::test]
async fn a_kind_is_read_once_then_listed_from_memory_until_a_change_is_heard() {
    let (store, seeds) = world();
    put(&store, "rules", "a").await;
    put(&store, "programs", "1").await;
    let reads = || store.reads.load(Ordering::SeqCst);
    take(&seeds).await;
    assert_eq!(listed(&seeds, "rules").await, "a");
    for _ in 0..3 {
        listed(&seeds, "rules").await;
    }
    assert_eq!(reads(), 1, "listed from memory");
    assert_eq!(listed(&seeds, "programs").await, "1");
    assert_eq!(reads(), 2);

    // The set changes; nothing is read until its stamp is heard, and then each kind once, when
    // next asked.
    put(&store, "rules", "c").await;
    assert_eq!(listed(&seeds, "rules").await, "a");
    assert!(seeds.takes("rules"));
    take(&seeds).await;
    assert_eq!(reads(), 2, "hearing reads nothing");
    assert_eq!(listed(&seeds, "rules").await, "c");
    listed(&seeds, "rules").await;
    listed(&seeds, "programs").await;
    assert_eq!(reads(), 4);
}

#[tokio::test]
async fn a_fetched_kind_is_neither_listed_nor_followed() {
    let (store, seeds) = world();
    for kind in nr_shared::seed::fetched::KINDS {
        assert!(!seeds.takes(kind));
        assert!(matches!(
            seeds.list(kind, None, 100).await,
            Err(ListError::Fetched)
        ));
        let refused = seeds.replace(kind, "base", files("a.yaml", "x")).await;
        assert!(refused.is_err());
    }
    assert_eq!(store.reads.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn nothing_is_held_before_changes_are_heard_and_all_is_read_afresh_once_subscribed_again() {
    let (store, seeds) = world();
    put(&store, "rules", "a").await;
    let reads = || store.reads.load(Ordering::SeqCst);
    // No subscription yet: every listing reads.
    listed(&seeds, "rules").await;
    listed(&seeds, "rules").await;
    assert_eq!(reads(), 2);
    take(&seeds).await;
    listed(&seeds, "rules").await;
    listed(&seeds, "rules").await;
    assert_eq!(reads(), 3, "held from the subscription on");
    // The subscription made again: what is held is read afresh.
    take(&seeds).await;
    listed(&seeds, "rules").await;
    assert_eq!(reads(), 4);
}

#[tokio::test]
async fn a_kind_not_stored_or_a_failed_read_is_not_held() {
    let (store, seeds) = world();
    take(&seeds).await;
    assert!(matches!(
        seeds.list("nothing", None, 100).await,
        Err(ListError::NotStored)
    ));
    *store.down.lock().unwrap() = true;
    assert!(matches!(
        seeds.list("rules", None, 100).await,
        Err(ListError::Store(_))
    ));
    *store.down.lock().unwrap() = false;
    put(&store, "rules", "a").await;
    assert_eq!(listed(&seeds, "rules").await, "a");
}

/// A kind's sets as a worker starts with them: `base` holding `a.yaml`, then `mine` holding
/// `b.yaml`.
async fn started() -> (MemorySeedStore, SeedService) {
    let store = MemorySeedStore::new();
    let dir = |name: &str, file: &str| {
        let dir =
            std::env::temp_dir().join(format!("nr-seed-{}", nr_shared::time::Clock::Wall.new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), "x").unwrap();
        SetDir {
            name: name.into(),
            dir,
        }
    };
    SeedSets::new(
        store.clone(),
        "rules",
        vec![dir("base", "a.yaml"), dir("mine", "b.yaml")],
    )
    .start()
    .await
    .unwrap();
    let seeds = SeedService::new(Arc::new(store.clone()), 1 << 20);
    (store, seeds)
}

fn files(name: &str, text: &str) -> SetUpload {
    SetUpload {
        files: [(name.to_string(), text.to_string())].into(),
    }
}

#[tokio::test]
async fn an_upload_takes_the_place_of_its_set_as_given() {
    let (store, seeds) = started().await;
    // Whatever it holds: the services that take the kind check it.
    let applied = seeds
        .replace("rules", "mine", files("c.yaml", "- id: ["))
        .await
        .unwrap();
    assert_eq!(
        (applied.kind.as_str(), applied.set.as_str()),
        ("rules", "mine")
    );
    let stored = store.stored("rules");
    assert_eq!(Some(&applied.version), stored.version.as_ref());
    assert_eq!(stored.sets["mine"], r#"{"c.yaml":"- id: ["}"#);
    assert_eq!(stored.sets["base"], r#"{"a.yaml":"x"}"#, "untouched");
    assert_eq!(stored.order, ["base", "mine"], "in its place");
}

#[tokio::test]
async fn an_upload_with_no_place_is_refused_and_changes_nothing() {
    let (store, seeds) = started().await;
    let before = store.stored("rules");
    let err = seeds
        .replace("rules", "other", files("a.yaml", "x"))
        .await
        .unwrap_err();
    assert_eq!(err.code, "not_found", "{err:?}");
    let err = seeds
        .replace("Rules", "mine", files("a.yaml", "x"))
        .await
        .unwrap_err();
    assert_eq!(err.code, "invalid_seed_set_name", "{err:?}");
    assert_eq!(store.stored("rules"), before);
}
