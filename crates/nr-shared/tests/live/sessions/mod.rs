//! The session pool against a real Valkey.

#![expect(
    clippy::disallowed_methods,
    reason = "a live test of the store clears and reads its keys in Valkey itself"
)]

use crate::model::Country;
use redis::AsyncCommands;
use tokio::sync::{Mutex, MutexGuard};
use tokio_util::sync::CancellationToken;

use std::sync::Arc;

use super::*;
use crate::held::Follow;
use crate::held::budget::SiteHoldings;
use crate::model::made_up_kinds::heavy_a;
use crate::model::{ExitPlace, ProxyKind, ProxyRef, SessionRef, SiteToken};
use crate::proxy_pool::choice::Exits;
use crate::stores::{self, BusError, Heard};
use crate::time::Clock;
use crate::valkey::sessions::PROVEN;
use crate::valkey::{Counts, Kv, ValkeySessionStore, keys};

/// What the holders built here are given.
const HELD: SiteHoldings = SiteHoldings::of(1 << 26);

static SCRATCH: Mutex<()> = Mutex::const_new(());

/// The pool on Valkey, as services run it.
fn on_valkey(kv: Kv, held: &SiteHoldings) -> HeldSessions {
    HeldSessions::new(Arc::new(ValkeySessionStore::new(kv)), Clock::Wall, held)
}

async fn fresh_valkey() -> (Kv, MutexGuard<'static, ()>) {
    let guard = SCRATCH.lock().await;
    let url = std::env::var("NR_SESSIONS_SMOKE_VALKEY").expect("NR_SESSIONS_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    clean(&kv).await;
    (kv, guard)
}

/// Delete the keys these tests write.
async fn clean(kv: &Kv) {
    let mut conn = kv.conn();
    for pattern in [
        "nr:sessions:*",
        "nr:sessions-of-exit:*",
        "nr:session-lifetime:*",
    ] {
        let stale: Vec<String> = redis::cmd("KEYS")
            .arg(pattern)
            .query_async(&mut conn)
            .await
            .unwrap();
        if !stale.is_empty() {
            let _: () = conn.del(&stale).await.unwrap();
        }
    }
}

/// The site's origin: its sessions are kept under it.
const SITE: &str = "https://a.example";

/// Another site's origin.
const OTHER: &str = "https://b.example";

/// The exit of seed `id` of `kind`; a rotating one through a site token given now, its window
/// `sticky` ms.
fn exit(id: &str, kind: ProxyKind, sticky: Option<u64>) -> ProxyRef {
    ProxyRef {
        id: id.into(),
        kind,
        sticky_ms: sticky,
        url: (kind != ProxyKind::Local).then(|| format!("http://u-tok:p@{id}.invalid:1")),
        market: Some(Country::from_static("DE")),
        place: Some(ExitPlace {
            country: Some(Country::from_static("DE")),
            timezone: None,
            location: None,
        }),
        group: None,
        exit_ip: None,
        token: sticky.map(|_| SiteToken {
            token: "tok".into(),
            given_at_ms: Clock::Wall.now_ms(),
        }),
    }
}

/// A session `key` captured now through `exit`, its bundle kept `kept_ms`.
fn session(key: &str, exit: ProxyRef, kept_ms: u64) -> PooledSession {
    PooledSession::new(
        SessionRef {
            storage_key: key.into(),
            scraper: heavy_a(),
            created_at_ms: Clock::Wall.now_ms(),
            expires_at_ms: Clock::Wall.now_ms() + kept_ms,
            proven: false,
        },
        exit,
    )
}

fn isp(id: &str) -> ProxyRef {
    exit(id, ProxyKind::Isp, None)
}

/// The sessions stored under `origin`, by storage key.
async fn stored(kv: &Kv, origin: &str) -> Vec<(String, PooledSession)> {
    let raw: Vec<(String, String)> = kv.conn().hgetall(keys::sessions(origin)).await.unwrap();
    let mut read: Vec<(String, PooledSession)> = raw
        .into_iter()
        .filter(|(key, _)| !key.ends_with(PROVEN))
        .map(|(key, json)| (key, serde_json::from_str(&json).unwrap()))
        .collect();
    read.sort_by(|a, b| a.0.cmp(&b.0));
    read
}

async fn keys_under(kv: &Kv, origin: &str) -> Vec<String> {
    stored(kv, origin)
        .await
        .into_iter()
        .map(|(k, _)| k)
        .collect()
}

/// Seconds a session's field has left under `origin`.
async fn field_ttl(kv: &Kv, origin: &str, storage_key: &str) -> i64 {
    let left: Vec<i64> = redis::cmd("HTTL")
        .arg(keys::sessions(origin))
        .arg("FIELDS")
        .arg(1)
        .arg(storage_key)
        .query_async(&mut kv.conn())
        .await
        .unwrap();
    left[0]
}

/// Hear the pool's changes as its store tells them; subscribed when it returns.
async fn listen(kv: &Kv, shutdown: &CancellationToken) -> stores::Changes<Change> {
    let (hear, mut said) = stores::changes();
    ValkeySessionStore::new(kv.clone()).follow(shutdown.clone(), hear);
    assert!(matches!(said.recv().await, Some(Heard::Subscribed)));
    said
}

async fn next_change(said: &mut stores::Changes<Change>) -> Change {
    match said.recv().await.unwrap() {
        Heard::Change(change) => change,
        other => panic!("not a change: {other:?}"),
    }
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SESSIONS_SMOKE_VALKEY"]
async fn a_session_joins_the_pool_with_its_exit_in_one_write() {
    let (kv, _guard) = fresh_valkey().await;
    let shutdown = CancellationToken::new();
    let mut said = listen(&kv, &shutdown).await;
    let (counted, traffic) = kv.counted();
    let writes = ValkeySessionStore::new(counted);
    // (The script is on the server already, as on a running stack.)
    writes
        .add(OTHER, &session("s/0", isp("isp-0"), 600_000), None)
        .await
        .unwrap();
    next_change(&mut said).await;
    let captured = session("s/1", isp("isp-1"), 600_000);
    let before = traffic.counts();
    writes.add(SITE, &captured, None).await.unwrap();
    // The session and the exit it goes out through are one value, written under the site's origin
    // by one script.
    assert_eq!(
        traffic.counts() - before,
        Counts {
            commands: 1,
            requests: 1,
            rounds: 1
        }
    );
    let read = stored(&kv, SITE).await;
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].0, "s/1");
    assert_eq!(read[0].1, captured, "with its exit");
    assert_eq!(read[0].1.exit.id, "isp-1");
    assert_eq!(read[0].1.country(), Some(Country::from_static("DE")));
    // The write is said as written.
    assert_eq!(
        next_change(&mut said).await,
        Change::Added {
            origin: SITE.into(),
            session: Box::new(captured.clone()),
        }
    );
    // And it is listed under its seed, for when the seed goes.
    let under_seed: Vec<String> = kv
        .conn()
        .hkeys(keys::sessions_of_seed("isp-1"))
        .await
        .unwrap();
    assert_eq!(under_seed, ["https://a.example\ts/1"]);
    shutdown.cancel();
    clean(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SESSIONS_SMOKE_VALKEY"]
async fn several_sessions_of_a_site_coexist_and_one_can_take_anothers_place() {
    let (kv, _guard) = fresh_valkey().await;
    let writes = ValkeySessionStore::new(kv.clone());
    let pool = on_valkey(kv.clone(), &HELD);
    for (key, seed) in [("s/1", "isp-1"), ("s/2", "isp-2"), ("s/3", "isp-3")] {
        writes
            .add(SITE, &session(key, isp(seed), 600_000), None)
            .await
            .unwrap();
    }
    assert_eq!(keys_under(&kv, SITE).await, ["s/1", "s/2", "s/3"]);
    assert_eq!(pool.of(SITE).await.unwrap().len(), 3);
    // One takes another's place, in the same write.
    let shutdown = CancellationToken::new();
    let mut said = listen(&kv, &shutdown).await;
    writes
        .add(SITE, &session("s/4", isp("isp-1"), 600_000), Some("s/1"))
        .await
        .unwrap();
    assert_eq!(keys_under(&kv, SITE).await, ["s/2", "s/3", "s/4"]);
    assert_eq!(
        next_change(&mut said).await,
        Change::Removed {
            origin: SITE.into(),
            storage_key: "s/1".into(),
        }
    );
    assert!(matches!(
        next_change(&mut said).await,
        Change::Added { origin, session } if origin == SITE && session.storage_key() == "s/4"
    ));
    shutdown.cancel();
    clean(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SESSIONS_SMOKE_VALKEY"]
async fn a_session_leaves_by_itself_when_its_bundle_expires_or_its_exits_window_is_over() {
    let (kv, _guard) = fresh_valkey().await;
    let writes = ValkeySessionStore::new(kv.clone());
    // A fixed exit: until the bundle expires.
    writes
        .add(SITE, &session("s/fixed", isp("isp-1"), 600_000), None)
        .await
        .unwrap();
    // A rotating seed's site token, its window 60 s from its giving: until the window is over,
    // though the bundle is kept longer.
    let rotating = exit("rot", ProxyKind::Rotating, Some(60_000));
    writes
        .add(SITE, &session("s/rot", rotating, 600_000), None)
        .await
        .unwrap();
    let left = field_ttl(&kv, SITE, "s/fixed").await;
    assert!((590..=600).contains(&left), "{left}");
    let left = field_ttl(&kv, SITE, "s/rot").await;
    assert!((50..=60).contains(&left), "{left}");
    // One that has already ended is not kept at all.
    let mut ended = session("s/ended", isp("isp-1"), 600_000);
    ended.session.expires_at_ms = Clock::Wall.now_ms() - 1;
    writes.add(SITE, &ended, None).await.unwrap();
    assert_eq!(keys_under(&kv, SITE).await, ["s/fixed", "s/rot"]);
    clean(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SESSIONS_SMOKE_VALKEY"]
async fn a_session_that_got_a_page_is_marked_so_and_keeps_its_expiry() {
    let (kv, _guard) = fresh_valkey().await;
    let writes = ValkeySessionStore::new(kv.clone());
    let captured = session("s/1", isp("isp-1"), 600_000);
    writes.add(SITE, &captured, None).await.unwrap();
    writes
        .add(SITE, &session("s/2", isp("isp-2"), 600_000), None)
        .await
        .unwrap();
    let shutdown = CancellationToken::new();
    let mut said = listen(&kv, &shutdown).await;
    writes.prove(SITE, "s/1").await.unwrap();
    let read = stored(&kv, SITE).await;
    assert_eq!(
        read[0].1, captured,
        "the session as written is not written again"
    );
    let left = field_ttl(&kv, SITE, "s/1").await;
    assert!((590..=600).contains(&left), "{left}");
    let mark = format!("s/1{PROVEN}");
    let marked = field_ttl(&kv, SITE, &mark).await;
    assert!(
        (590..=600).contains(&marked),
        "its mark ends with it: {marked}"
    );
    assert!(
        field_ttl(&kv, SITE, &format!("s/2{PROVEN}")).await < 0,
        "no other is marked"
    );
    let held = ValkeySessionStore::new(kv.clone())
        .read(SITE)
        .await
        .unwrap();
    let proven: Vec<_> = held
        .sessions
        .iter()
        .map(|s| (s.storage_key().to_string(), s.session.proven))
        .collect();
    assert!(proven.contains(&("s/1".into(), true)), "{proven:?}");
    assert!(proven.contains(&("s/2".into(), false)), "{proven:?}");
    assert_eq!(
        next_change(&mut said).await,
        Change::Proven {
            origin: SITE.into(),
            storage_key: "s/1".into(),
        }
    );
    // Marked once: a second time writes nothing.
    writes.prove(SITE, "s/1").await.unwrap();
    writes.discard(SITE, "s/2").await.unwrap();
    assert!(matches!(
        next_change(&mut said).await,
        Change::Removed { .. }
    ));
    shutdown.cancel();
    clean(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SESSIONS_SMOKE_VALKEY"]
async fn a_refused_session_is_discarded_and_no_other() {
    let (kv, _guard) = fresh_valkey().await;
    let writes = ValkeySessionStore::new(kv.clone());
    let pool = on_valkey(kv.clone(), &HELD);
    writes
        .add(SITE, &session("s/1", isp("isp-1"), 600_000), None)
        .await
        .unwrap();
    writes
        .add(SITE, &session("s/2", isp("isp-1"), 600_000), None)
        .await
        .unwrap();
    writes.discard(SITE, "s/1").await.unwrap();
    assert_eq!(keys_under(&kv, SITE).await, ["s/2"]);
    // Not there: nothing happens.
    writes.discard(SITE, "s/1").await.unwrap();
    assert_eq!(pool.of(SITE).await.unwrap().len(), 1);
    clean(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SESSIONS_SMOKE_VALKEY"]
async fn the_sessions_of_a_deleted_seed_leave_the_pool() {
    let (kv, _guard) = fresh_valkey().await;
    let writes = ValkeySessionStore::new(kv.clone());
    writes
        .add(SITE, &session("s/1", isp("isp-1"), 600_000), None)
        .await
        .unwrap();
    writes
        .add(OTHER, &session("s/2", isp("isp-1"), 600_000), None)
        .await
        .unwrap();
    writes
        .add(SITE, &session("s/3", isp("isp-2"), 600_000), None)
        .await
        .unwrap();
    // One of them was discarded meanwhile: its entry under the seed is stale, which is harmless.
    writes
        .add(OTHER, &session("s/4", isp("isp-1"), 600_000), None)
        .await
        .unwrap();
    writes.discard(OTHER, "s/4").await.unwrap();
    let shutdown = CancellationToken::new();
    let mut said = listen(&kv, &shutdown).await;
    // One of each site.
    assert_eq!(writes.exit_gone("isp-1").await.unwrap(), 2);
    assert_eq!(keys_under(&kv, SITE).await, ["s/3"]);
    assert!(keys_under(&kv, OTHER).await.is_empty());
    let mut removed = Vec::new();
    for _ in 0..2 {
        match next_change(&mut said).await {
            Change::Removed {
                origin,
                storage_key,
            } => removed.push((origin, storage_key)),
            other => panic!("{other:?}"),
        }
    }
    removed.sort();
    assert_eq!(
        removed,
        [
            (SITE.to_string(), "s/1".to_string()),
            (OTHER.to_string(), "s/2".to_string()),
        ]
    );
    let listed: bool = kv
        .conn()
        .exists(keys::sessions_of_seed("isp-1"))
        .await
        .unwrap();
    assert!(!listed, "nothing is listed under the seed any more");
    assert_eq!(
        writes.exit_gone("isp-1").await.unwrap(),
        0,
        "again: nothing"
    );
    shutdown.cancel();
    clean(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SESSIONS_SMOKE_VALKEY"]
async fn a_sites_measured_lifetime_is_kept_until_it_is_forgotten() {
    let (kv, _guard) = fresh_valkey().await;
    let writes = ValkeySessionStore::new(kv.clone());
    let pool = on_valkey(kv.clone(), &HELD);
    let shutdown = CancellationToken::new();
    let mut said = listen(&kv, &shutdown).await;
    let known = KnownLifetime {
        ms: 600_000,
        forgotten_at_ms: Clock::Wall.now_ms() + 3_600_000,
    };
    writes
        .set_lifetime(SITE, Country::from_static("US"), Some(known))
        .await
        .unwrap();
    assert_eq!(
        next_change(&mut said).await,
        Change::Lifetime {
            origin: SITE.into(),
            country: Country::from_static("US"),
            lifetime: Some(known),
        }
    );
    // The country's field expires when the lifetime is no longer known.
    let left: Vec<i64> = redis::cmd("HTTL")
        .arg(keys::session_lifetimes(SITE))
        .arg("FIELDS")
        .arg(1)
        .arg("US")
        .query_async(&mut kv.conn())
        .await
        .unwrap();
    assert!((3_590..=3_600).contains(&left[0]), "{left:?}");
    // A session as old as the site's sessions live is not lent.
    let mut old = session("s/old", isp("isp-1"), 600_000);
    old.session.created_at_ms = Clock::Wall.now_ms() - 600_000;
    writes.add(SITE, &old, None).await.unwrap();
    writes
        .add(SITE, &session("s/young", isp("isp-1"), 600_000), None)
        .await
        .unwrap();
    let seeds = [pick::sample::seed("isp-1", ProxyKind::Isp, None)];
    let ask = Ask {
        country: Country::from_static("US"),
        seeds: &seeds,
        exits: Exits::Any,
        now_ms: Clock::Wall.now_ms(),
    };
    let lent = |picked: Picked| -> Vec<String> {
        picked
            .usable()
            .iter()
            .map(|s| s.storage_key().to_string())
            .collect()
    };
    assert_eq!(lent(pool.site(SITE).await.unwrap().pick(&ask)), ["s/young"]);
    assert_eq!(pool.of(SITE).await.unwrap().len(), 2, "it stays");
    // (Each of the two was said.)
    for _ in 0..2 {
        assert!(matches!(next_change(&mut said).await, Change::Added { .. }));
    }
    // No longer known: lent again.
    writes
        .set_lifetime(SITE, Country::from_static("US"), None)
        .await
        .unwrap();
    assert_eq!(
        next_change(&mut said).await,
        Change::Lifetime {
            origin: SITE.into(),
            country: Country::from_static("US"),
            lifetime: None,
        }
    );
    assert_eq!(pool.site(SITE).await.unwrap().pick(&ask).usable().len(), 2);
    shutdown.cancel();
    clean(&kv).await;
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_SESSIONS_SMOKE_VALKEY"]
async fn a_follower_reads_a_site_once_and_is_kept_by_what_is_published() {
    let (kv, _guard) = fresh_valkey().await;
    let writer = ValkeySessionStore::new(kv.clone());
    writer
        .add(SITE, &session("s/1", isp("isp-1"), 600_000), None)
        .await
        .unwrap();
    let shutdown = CancellationToken::new();
    let mut said = listen(&kv, &shutdown).await;
    let (counted, traffic) = kv.counted();
    let holder = on_valkey(counted, &HELD);
    holder.read().await.unwrap();
    assert_eq!(holder.of(SITE).await.unwrap().len(), 1);
    assert_eq!(
        traffic.counts(),
        Counts {
            commands: 2,
            requests: 1,
            rounds: 1
        },
        "the origin's sessions and lifetime, at once"
    );
    // From now on what the writers publish keeps it: nothing is read.
    writer
        .add(SITE, &session("s/2", isp("isp-2"), 600_000), None)
        .await
        .unwrap();
    writer.prove(SITE, "s/1").await.unwrap();
    writer.discard(SITE, "s/2").await.unwrap();
    writer
        .add(SITE, &session("s/3", isp("isp-3"), 600_000), Some("s/1"))
        .await
        .unwrap();
    // Add, prove, discard, replace (2).
    for _ in 0..5 {
        holder.apply(next_change(&mut said).await);
    }
    let held = holder.of(SITE).await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].storage_key(), "s/3");
    assert_eq!(traffic.counts().requests, 1, "never read again");
    shutdown.cancel();
    clean(&kv).await;
}

/// A session or a lifetime that does not read fails the read with its key, and a change heard that
/// does not read is missed.
#[tokio::test]
#[ignore = "needs Valkey: set NR_SESSIONS_SMOKE_VALKEY"]
async fn what_does_not_read_is_the_error_naming_it_and_a_change_is_read_again() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let shutdown = CancellationToken::new();
    let mut said = listen(&kv, &shutdown).await;
    let store = ValkeySessionStore::new(kv.clone());
    let key = "https://a.example".to_string();
    let named = |read: Result<SiteSessions, BusError>, at: String| match read {
        Err(BusError::Decode { key, .. }) => assert_eq!(key, at),
        other => panic!("{other:?}"),
    };

    let _: () = kv
        .conn()
        .hset(keys::sessions(&key), "s/k", "not json")
        .await
        .unwrap();
    named(
        store.read(&key).await,
        format!("{} s/k", keys::sessions(&key)),
    );
    let _: () = kv.conn().del(keys::sessions(&key)).await.unwrap();
    let _: () = kv
        .conn()
        .hset(keys::session_lifetimes(&key), "US", "long\t9")
        .await
        .unwrap();
    named(
        store.read(&key).await,
        format!("{} US", keys::session_lifetimes(&key)),
    );

    let _: () = kv
        .conn()
        .publish(keys::CH_HELD_SESSIONS, "add\thttps://a.example\tnot json")
        .await
        .unwrap();
    assert!(matches!(said.recv().await, Some(Heard::Subscribed)));

    shutdown.cancel();
    clean(&kv).await;
}
