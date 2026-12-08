//! Registration, heartbeat and snapshot against a real Valkey.

use std::sync::Arc;

use tokio::sync::{Mutex, MutexGuard};

use super::*;
use crate::model::made_up_formats::{DOC, PAGE, TEXT_A};
use crate::model::{EngineClass, Feature, ScraperKind, ScraperStatus, WarmKey};
use crate::producer::Declaration;
use crate::registry::{Always, Changes, Directory, spawn_heartbeat};
use crate::stores::Heard;

/// How long a heartbeat keeps a registration (`registry::heartbeat`).
const TTL_MS: i64 = 15_000;

fn store(kv: &Kv) -> Arc<dyn RegistryStore> {
    Arc::new(ValkeyRegistryStore::new(kv.clone()))
}

/// Where a registration is kept.
fn stored(registration: &Registration) -> String {
    keys::registration(&registration.key())
}

static SCRATCH: Mutex<()> = Mutex::const_new(());

async fn fresh_valkey() -> (Kv, MutexGuard<'static, ()>) {
    let guard = SCRATCH.lock().await;
    let url = std::env::var("NR_REGISTRY_SMOKE_VALKEY").expect("NR_REGISTRY_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    let mut conn = kv.conn();
    let stale: Vec<String> = redis::cmd("KEYS")
        .arg(format!("{}*", keys::REGISTRY_PREFIX))
        .query_async(&mut conn)
        .await
        .unwrap();
    for key in stale
        .iter()
        .map(String::as_str)
        .chain([keys::REGISTRY_INDEX])
    {
        let _: () = conn.del(key).await.unwrap();
    }
    (kv, guard)
}

/// A warm state on `origin`, out directly.
fn warm_key(origin: &str) -> WarmKey {
    WarmKey {
        origin: origin.into(),
        exit: None,
    }
}

fn light(instance: &str) -> Registration {
    Registration::Scraper {
        instance: instance.into(),
        scraper: ScraperKind::parse("light-a").unwrap(),
        declaration: Declaration::scraper(
            EngineClass::Light,
            vec![Feature::Proxy],
            vec![PAGE],
            vec![DOC],
        ),
        status: ScraperStatus {
            warm: vec![warm_key("https://a.example")],
            active: 1,
            capacity: 4,
        },
    }
}

fn parser(instance: &str, parser: &str) -> Registration {
    Registration::Parser {
        instance: instance.into(),
        parser: parser.into(),
        declaration: Declaration::parser([(PAGE, vec![TEXT_A])]),
    }
}

async fn indexed(kv: &Kv, key: &str) -> bool {
    kv.conn()
        .sismember(keys::REGISTRY_INDEX, key)
        .await
        .unwrap()
}

/// Yield until `done` holds: the heartbeat runs in a task of its own.
async fn until<F, Fut>(mut done: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..100_000 {
        if done().await {
            return;
        }
        tokio::task::yield_now().await;
    }
    panic!("the condition never held");
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_REGISTRY_SMOKE_VALKEY"]
async fn a_heartbeat_registers_with_an_expiry_and_withdraws_at_shutdown() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let registration = light("light-a-1");
    let key = stored(&registration);
    let shutdown = CancellationToken::new();
    let current = registration.clone();
    spawn_heartbeat(
        store(&kv),
        move || current.clone(),
        Always,
        Changes::default(),
        shutdown.clone(),
    );
    until(|| indexed(&kv, &key)).await;

    let ttl_ms: i64 = redis::cmd("PTTL")
        .arg(&key)
        .query_async(&mut kv.conn())
        .await
        .unwrap();
    assert!(
        0 < ttl_ms && ttl_ms <= TTL_MS,
        "dies by itself unless refreshed: {ttl_ms}"
    );
    let stored: String = kv.conn().get(&key).await.unwrap();
    let read: Registration = serde_json::from_str(&stored).unwrap();
    assert_eq!(read.key(), registration.key());

    let seen = Directory::start(store(&kv), CancellationToken::new())
        .await
        .snapshot();
    let kind = ScraperKind::parse("light-a").unwrap();
    assert_eq!(seen.class_of(&kind), Some(EngineClass::Light));
    let warm = seen.warm_on("https://a.example", &kind);
    assert_eq!((warm[0].instance.as_str(), warm[0].free), ("light-a-1", 3));

    shutdown.cancel();
    until(|| async { !indexed(&kv, &key).await }).await;
    let left: bool = kv.conn().exists(&key).await.unwrap();
    assert!(!left, "withdrawn: no registration, no index entry");
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_REGISTRY_SMOKE_VALKEY"]
async fn the_snapshot_lists_live_instances_and_drops_an_expired_one_from_the_index() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let regs = [
        light("light-a-1"),
        parser("pa-1", "parser-a"),
        parser("pb-1", "parser-b"),
    ];
    // What one beat of each instance wrote.
    for reg in &regs {
        let _: () = redis::pipe()
            .set_ex(stored(reg), serde_json::to_string(reg).unwrap(), 15)
            .ignore()
            .sadd(keys::REGISTRY_INDEX, stored(reg))
            .ignore()
            .query_async(&mut kv.conn())
            .await
            .unwrap();
    }

    let seen = Directory::start(store(&kv), CancellationToken::new())
        .await
        .snapshot();
    assert_eq!(seen.scrapers.len(), 1);
    let parsers: Vec<&String> = seen.parsers.keys().collect();
    assert_eq!(parsers, ["parser-a", "parser-b"]);

    // An instance died without withdrawing and its key expired (simulated by deleting it).
    let dead = stored(&regs[1]);
    let _: () = kv.conn().del(&dead).await.unwrap();
    assert!(indexed(&kv, &dead).await);
    let after = Directory::start(store(&kv), CancellationToken::new())
        .await
        .snapshot();
    let parsers: Vec<&String> = after.parsers.keys().collect();
    assert_eq!(parsers, ["parser-b"]);
    assert!(
        !indexed(&kv, &dead).await,
        "the load removed the dead entry from the index"
    );

    for reg in &regs {
        let _: () = kv.conn().del(stored(reg)).await.unwrap();
    }
    let _: () = kv.conn().del(keys::REGISTRY_INDEX).await.unwrap();
}

/// A registration that does not read fails the load with its key, and is not unindexed as if it
/// expired.
#[tokio::test]
#[ignore = "needs Valkey: set NR_REGISTRY_SMOKE_VALKEY"]
async fn a_registration_that_does_not_read_fails_the_load_and_stays_indexed() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let bad = keys::registration("light:bad-1");
    let _: () = redis::pipe()
        .set_ex(&bad, "not json", 15)
        .ignore()
        .sadd(keys::REGISTRY_INDEX, &bad)
        .ignore()
        .query_async(&mut kv.conn())
        .await
        .unwrap();

    match store(&kv).load().await {
        Err(BusError::Decode { key, .. }) => assert_eq!(key, bad),
        other => panic!("{other:?}"),
    }
    assert!(indexed(&kv, &bad).await, "still indexed");
    assert!(matches!(
        store(&kv).load_one("light:bad-1").await,
        Err(BusError::Decode { .. })
    ));

    let _: () = kv.conn().del(&bad).await.unwrap();
    let _: () = kv.conn().del(keys::REGISTRY_INDEX).await.unwrap();
}

/// A directory started before an instance registers hears it register, change its status and
/// withdraw, without loading the registry again.
#[tokio::test]
#[ignore = "needs Valkey: set NR_REGISTRY_SMOKE_VALKEY"]
async fn a_directory_follows_what_instances_say() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let stop = CancellationToken::new();
    let directory = Directory::start(store(&kv), stop.clone()).await;
    assert!(directory.snapshot().scrapers.is_empty());

    let warm = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let changes = Changes::default();
    let shutdown = CancellationToken::new();
    let origins = warm.clone();
    spawn_heartbeat(
        store(&kv),
        move || match light("light-a-1") {
            Registration::Scraper {
                instance,
                scraper: kind,
                declaration,
                mut status,
            } => {
                status.warm = origins
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|o| warm_key(o))
                    .collect();
                Registration::Scraper {
                    instance,
                    scraper: kind,
                    declaration,
                    status,
                }
            }
            other @ Registration::Parser { .. } => other,
        },
        Always,
        changes.clone(),
        shutdown.clone(),
    );
    let kind = ScraperKind::parse("light-a").unwrap();
    until(|| async { directory.snapshot().class_of(&kind).is_some() }).await;
    assert!(directory.snapshot().warm.is_empty());

    warm.lock().unwrap().push("https://b.example".into());
    changes.changed();
    until(|| async {
        !directory
            .snapshot()
            .warm_on("https://b.example", &kind)
            .is_empty()
    })
    .await;

    shutdown.cancel();
    until(|| async { directory.snapshot().scrapers.is_empty() }).await;
    stop.cancel();
    let _: () = kv.conn().del(keys::REGISTRY_INDEX).await.unwrap();
}

/// The registry's store, with what a follower hears handed by the test.
struct Told {
    store: Arc<dyn RegistryStore>,
    hear: std::sync::Mutex<Option<Hear<Said>>>,
}

impl Told {
    fn tell(&self, heard: Heard<Said>) {
        let mut hear = self.hear.lock().unwrap();
        (hear.as_mut().expect("followed"))(heard);
    }
}

#[async_trait]
impl RegistryStore for Told {
    async fn beat(
        &self,
        registration: &Registration,
        life: Duration,
        said: &Said,
    ) -> Result<(), BusError> {
        self.store.beat(registration, life, said).await
    }

    async fn withdraw(&self, key: &str) -> Result<(), BusError> {
        self.store.withdraw(key).await
    }

    async fn load(&self) -> Result<Vec<(String, Loaded)>, BusError> {
        self.store.load().await
    }

    async fn load_one(&self, key: &str) -> Result<Option<Loaded>, BusError> {
        self.store.load_one(key).await
    }

    fn follow(&self, _: CancellationToken, hear: Hear<Said>) {
        *self.hear.lock().unwrap() = Some(hear);
    }
}

/// What was written while nothing was heard is in the view once the subscription is made again.
#[tokio::test]
#[ignore = "needs Valkey: set NR_REGISTRY_SMOKE_VALKEY"]
async fn a_directory_subscribed_again_reads_what_it_missed() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let told = Arc::new(Told {
        store: store(&kv),
        hear: std::sync::Mutex::new(None),
    });
    let stop = CancellationToken::new();
    let started = tokio::spawn(Directory::start(told.clone(), stop.clone()));
    until(|| async { told.hear.lock().unwrap().is_some() }).await;
    told.tell(Heard::Subscribed);
    let directory = started.await.unwrap();

    // Written with no word said: as if the message was lost.
    let missed = light("light-a-1");
    let _: () = redis::pipe()
        .set_ex(stored(&missed), serde_json::to_string(&missed).unwrap(), 15)
        .ignore()
        .sadd(keys::REGISTRY_INDEX, stored(&missed))
        .ignore()
        .query_async(&mut kv.conn())
        .await
        .unwrap();
    let kind = ScraperKind::parse("light-a").unwrap();
    told.tell(Heard::Lost);
    assert!(directory.snapshot().class_of(&kind).is_none());
    told.tell(Heard::Subscribed);
    until(|| async { directory.snapshot().class_of(&kind).is_some() }).await;
    stop.cancel();
    let _: () = kv.conn().del(stored(&missed)).await.unwrap();
    let _: () = kv.conn().del(keys::REGISTRY_INDEX).await.unwrap();
}
