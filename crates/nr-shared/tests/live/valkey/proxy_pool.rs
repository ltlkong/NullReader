//! Marks and usage against a real Valkey.

use std::sync::Arc;

use tokio::sync::{Mutex, MutexGuard};

use super::*;
use crate::model::{GroupKey, ProxyKind};
use crate::proxy_pool::held::{HeldMarks, HeldSeeds};
use crate::proxy_pool::{HeldExits, Probe, SiteMarks};
use crate::time::Clock;

const SITE: &str = "https://a.example";

/// The tests share the scratch database's keys: one at a time.
static SCRATCH: Mutex<()> = Mutex::const_new(());

async fn fresh_valkey() -> (Kv, MutexGuard<'static, ()>) {
    let guard = SCRATCH.lock().await;
    let url = std::env::var("NR_PROXY_SMOKE_VALKEY").expect("NR_PROXY_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    let mut conn = kv.conn();
    let stale: Vec<String> = redis::cmd("KEYS")
        .arg("nr:proxy:*")
        .query_async(&mut conn)
        .await
        .unwrap();
    if !stale.is_empty() {
        let _: () = redis::cmd("DEL")
            .arg(&stale)
            .query_async(&mut conn)
            .await
            .unwrap();
    }
    (kv, guard)
}

fn on_valkey(kv: &Kv) -> Arc<dyn ProxyStore> {
    Arc::new(ValkeyProxyStore::new(kv.clone()))
}

/// A group key as its writers write it (`g:<group>`, `s:<seed>`).
fn g(key: &str) -> GroupKey {
    GroupKey::from_written(key.into())
}

/// Every mark on a seed now.
async fn of_seed(
    store: &dyn ProxyStore,
    id: &str,
    group_key: &str,
    now_ms: u64,
) -> Result<SeedMarks, BusError> {
    Ok(store
        .marks_of_seeds(&[(id, &g(group_key))], now_ms)
        .await?
        .pop()
        .unwrap_or_default())
}

/// Field expiry in ms (-2: no such field, -1: none).
async fn pttl(kv: &Kv, hash: &str, field: &str) -> i64 {
    let ttl: Vec<i64> = redis::cmd("HPTTL")
        .arg(hash)
        .arg("FIELDS")
        .arg(1)
        .arg(field)
        .query_async(&mut kv.conn())
        .await
        .unwrap();
    ttl[0]
}

/// Whether `hash` holds `field`.
async fn holds(kv: &Kv, hash: &str, field: &str) -> bool {
    redis::cmd("HEXISTS")
        .arg(hash)
        .arg(field)
        .query_async(&mut kv.conn())
        .await
        .unwrap()
}

/// The marks the chooser ranks the seeds by on a site, read (not held).
async fn on_origin(
    kv: &Kv,
    seeds: &[(&str, &str)],
    origin: &str,
    now: u64,
) -> Result<Vec<SiteMarks>, BusError> {
    let groups: Vec<GroupKey> = seeds.iter().map(|(_, key)| g(key)).collect();
    let seeds: Vec<(&str, &GroupKey)> = seeds
        .iter()
        .zip(&groups)
        .map(|((id, _), key)| (*id, key))
        .collect();
    HeldMarks::new(on_valkey(kv), Clock::Wall, 1 << 24)
        .on_origin(&seeds, origin, now)
        .await
}

/// The slowing ran out (its wait is still remembered).
async fn slowing_ends(kv: &Kv, id: &str) {
    mark_ends(kv, &keys::proxy_origin_slowed(SITE), id).await;
}

/// The mark in `hash` on `id` ran out (its length is still remembered).
async fn mark_ends(kv: &Kv, hash: &str, id: &str) {
    let _: () = redis::cmd("HDEL")
        .arg(hash)
        .arg(id)
        .query_async(&mut kv.conn())
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PROXY_SMOKE_VALKEY"]
async fn slowing_doubles_caps_takes_the_sites_word_and_resets_on_success() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let marks = on_valkey(&kv);
    let now = 1_000_000;
    assert_eq!(marks.slow("isp", SITE, None, now).await.unwrap(), 1_000);
    assert_eq!(
        marks.slow("isp", SITE, None, now).await.unwrap(),
        0,
        "limited again while slowed: nothing changes"
    );
    let ttl = pttl(&kv, &keys::proxy_origin_slowed(SITE), "isp").await;
    assert!(0 < ttl && ttl <= 1_000, "ends by itself: {ttl}");
    let mut waits = Vec::new();
    for _ in 0..7 {
        slowing_ends(&kv, "isp").await;
        waits.push(marks.slow("isp", SITE, None, now).await.unwrap());
    }
    assert_eq!(
        waits,
        [2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000],
        "doubled, capped"
    );
    assert_eq!(
        on_origin(&kv, &[("isp", "s:isp")], SITE, now)
            .await
            .unwrap()[0],
        SiteMarks {
            slowed: true,
            ..SiteMarks::default()
        }
    );

    // A success that started before the slowing says nothing of it.
    assert!(!marks.passed("isp", SITE, now - 1).await.unwrap());
    assert!(marks.passed("isp", SITE, now).await.unwrap());
    assert_eq!(
        on_origin(&kv, &[("isp", "s:isp")], SITE, now)
            .await
            .unwrap()[0],
        SiteMarks::default()
    );
    assert_eq!(
        marks.slow("isp", SITE, None, now).await.unwrap(),
        1_000,
        "reset by the success"
    );

    // The site's Retry-After, at most the longest slowing.
    marks.passed("isp", SITE, now + 10).await.unwrap();
    assert_eq!(
        marks.slow("isp", SITE, Some(5_000), now).await.unwrap(),
        5_000
    );
    slowing_ends(&kv, "isp").await;
    assert_eq!(
        marks.slow("isp", SITE, None, now).await.unwrap(),
        10_000,
        "doubles the site's word"
    );
    slowing_ends(&kv, "isp").await;
    assert_eq!(
        marks.slow("isp", SITE, Some(3_600_000), now).await.unwrap(),
        MOST_SLOW_MS
    );
    let wait_ttl = pttl(&kv, &keys::proxy_origin_slow_wait(SITE), "isp").await;
    assert!(
        MOST_SLOW_MS as i64 <= wait_ttl && wait_ttl <= (MOST_SLOW_MS + SLOW_REMEMBERED_MS) as i64,
        "the wait is remembered past the slowing, then forgotten: {wait_ttl}"
    );
    assert_eq!(
        of_seed(&*marks, "isp", "s:isp", now).await.unwrap().slowed,
        vec![SiteMark {
            origin: SITE.into(),
            ends_at_ms: now + MOST_SLOW_MS
        }]
    );
}

/// A refusal blamed on the exit marks the seed on the site for a minute, doubled on each one after
/// the last mark ended, up to a day.
#[tokio::test]
#[ignore = "needs Valkey: set NR_PROXY_SMOKE_VALKEY"]
async fn a_refusal_mark_doubles_from_a_minute_to_a_day_and_a_success_forgets_it() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let marks = on_valkey(&kv);
    let refused = keys::proxy_origin_refused(SITE);
    let now = 1_000_000;
    assert_eq!(marks.refuse("isp", SITE, now).await.unwrap(), 60_000);
    assert_eq!(
        marks.refuse("isp", SITE, now).await.unwrap(),
        0,
        "refused again while marked: nothing changes"
    );
    let ttl = pttl(&kv, &refused, "isp").await;
    assert!(0 < ttl && ttl <= 60_000, "ends by itself: {ttl}");
    let mut lengths = Vec::new();
    for _ in 0..12 {
        mark_ends(&kv, &refused, "isp").await;
        lengths.push(marks.refuse("isp", SITE, now).await.unwrap());
    }
    let minute = 60_000;
    assert_eq!(
        lengths,
        [
            2 * minute,
            4 * minute,
            8 * minute,
            16 * minute,
            32 * minute,
            64 * minute,
            128 * minute,
            256 * minute,
            512 * minute,
            1_024 * minute,
            MOST_REFUSED_MS,
            MOST_REFUSED_MS,
        ],
        "doubled, a day at most"
    );
    assert_eq!(MOST_REFUSED_MS, 1_440 * minute);
    let last_ttl = pttl(&kv, &keys::proxy_origin_refused_wait(SITE), "isp").await;
    assert!(
        MOST_REFUSED_MS as i64 <= last_ttl
            && last_ttl <= (MOST_REFUSED_MS + REFUSED_REMEMBERED_MS) as i64,
        "the length is remembered a day past the mark, then forgotten: {last_ttl}"
    );
    assert_eq!(
        on_origin(&kv, &[("isp", "s:isp")], SITE, now)
            .await
            .unwrap()[0],
        SiteMarks {
            refused: true,
            ..SiteMarks::default()
        },
        "the seed alone, on that site"
    );
    assert_eq!(
        on_origin(&kv, &[("isp", "s:isp")], "https://b.example", now)
            .await
            .unwrap()[0],
        SiteMarks::default()
    );
    assert_eq!(
        of_seed(&*marks, "isp", "s:isp", now).await.unwrap().refused,
        vec![SiteMark {
            origin: SITE.into(),
            ends_at_ms: now + MOST_REFUSED_MS
        }],
        "the proxy API shows it"
    );

    // A slowing on the site is its own mark: set, and forgotten, beside it.
    assert_eq!(marks.slow("isp", SITE, None, now).await.unwrap(), 1_000);
    assert_eq!(
        on_origin(&kv, &[("isp", "s:isp")], SITE, now)
            .await
            .unwrap()[0],
        SiteMarks {
            slowed: true,
            refused: true,
            ..SiteMarks::default()
        }
    );

    // A success that started before the marks were set forgets neither.
    assert!(!marks.passed("isp", SITE, now - 1).await.unwrap());
    assert!(
        on_origin(&kv, &[("isp", "s:isp")], SITE, now)
            .await
            .unwrap()[0]
            .refused
    );
    // One that started at or after it forgets both, with their doubling.
    assert!(marks.passed("isp", SITE, now).await.unwrap());
    assert_eq!(
        on_origin(&kv, &[("isp", "s:isp")], SITE, now)
            .await
            .unwrap()[0],
        SiteMarks::default()
    );
    assert!(
        !holds(&kv, &keys::proxy_origin_refused_wait(SITE), "isp").await,
        "its doubling forgotten"
    );
    assert_eq!(
        marks.refuse("isp", SITE, now).await.unwrap(),
        FIRST_REFUSED_MS,
        "a minute again"
    );
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PROXY_SMOKE_VALKEY"]
async fn a_rotating_seed_is_never_marked_refused_and_is_slowed_as_any() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let store = on_valkey(&kv);
    let rotating = ProxySeed {
        id: "rot".into(),
        kind: ProxyKind::Rotating,
        url: Some("http://rot:1".into()),
        market: None,
        sticky_ms: Some(600_000),
        group: None,
    };
    store.put(&ProxyState::new(rotating)).await.unwrap();
    let now = 1_000_000;
    // A new exit each time: a refusal says nothing of the next.
    assert_eq!(store.refuse("rot", SITE, now).await.unwrap(), 0);
    assert!(!holds(&kv, &keys::proxy_origin_refused(SITE), "rot").await);
    assert!(
        !holds(&kv, &keys::proxy_origin_refused_wait(SITE), "rot").await,
        "no length kept to double"
    );
    // A rate limit slows it as any seed.
    assert_eq!(
        store.slow("rot", SITE, None, now).await.unwrap(),
        FIRST_SLOW_MS
    );
    assert_eq!(
        on_origin(&kv, &[("rot", "s:rot")], SITE, now)
            .await
            .unwrap()[0],
        SiteMarks {
            slowed: true,
            ..SiteMarks::default()
        }
    );
    // A seed of another kind is marked.
    assert_eq!(
        store.refuse("isp", SITE, now).await.unwrap(),
        FIRST_REFUSED_MS
    );
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PROXY_SMOKE_VALKEY"]
async fn down_and_left_out_hold_for_their_time_and_their_scope() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let marks = on_valkey(&kv);
    let now = 5_000;
    marks.down("rot", now).await.unwrap();
    marks.leave_out(&g("g:prov"), SITE, now).await.unwrap();
    let ttl = pttl(&kv, keys::PROXY_DOWN, "rot").await;
    assert!(0 < ttl && ttl <= DOWN_MS as i64, "{ttl}");
    let ttl = pttl(&kv, &keys::proxy_origin_left_out(SITE), "g:prov").await;
    assert!(DOWN_MS as i64 <= ttl && ttl <= LEFT_OUT_MS as i64, "{ttl}");

    let seeds = [
        ("a", "g:prov"),
        ("b", "g:prov"),
        ("rot", "s:rot"),
        ("c", "s:c"),
    ];
    let on_a = on_origin(&kv, &seeds, SITE, now).await.unwrap();
    let left_out = SiteMarks {
        left_out: true,
        ..SiteMarks::default()
    };
    let down = SiteMarks {
        down: true,
        ..SiteMarks::default()
    };
    assert_eq!(on_a, vec![left_out, left_out, down, SiteMarks::default()]);
    let elsewhere = on_origin(&kv, &seeds, "https://b.example", now)
        .await
        .unwrap();
    assert_eq!(
        elsewhere,
        vec![
            SiteMarks::default(),
            SiteMarks::default(),
            down,
            SiteMarks::default()
        ],
        "left out on that site only; down everywhere"
    );
    assert_eq!(
        of_seed(&*marks, "a", "g:prov", now).await.unwrap(),
        SeedMarks {
            down_ends_at_ms: None,
            slowed: vec![],
            refused: vec![],
            left_out: vec![SiteMark {
                origin: SITE.into(),
                ends_at_ms: now + LEFT_OUT_MS
            }],
        }
    );
    assert_eq!(
        of_seed(&*marks, "rot", "s:rot", now)
            .await
            .unwrap()
            .down_ends_at_ms,
        Some(now + DOWN_MS)
    );
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PROXY_SMOKE_VALKEY"]
async fn uses_count_per_seed_and_group_and_deleting_forgets_the_seed() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let marks = on_valkey(&kv);
    let store = marks.clone();
    let seed = |id: &str, group: Option<&str>| ProxySeed {
        id: id.into(),
        kind: ProxyKind::Isp,
        url: Some(format!("http://{id}:1")),
        market: None,
        sticky_ms: None,
        group: group.map(str::to_string),
    };
    let (a, b, solo) = (
        seed("a", Some("prov")),
        seed("b", Some("prov")),
        seed("solo", None),
    );
    for s in [&a, &b, &solo] {
        store.put(&ProxyState::new(s.clone())).await.unwrap();
    }
    let now = 120_000;
    store
        .record_use("a", &GroupKey::of("a", Some("prov")), "tpl", now)
        .await
        .unwrap();
    store
        .record_use("a", &GroupKey::of("a", Some("prov")), "tpl", now + 1)
        .await
        .unwrap();
    store
        .record_use("b", &GroupKey::of("b", Some("prov")), "tpl", now + 2)
        .await
        .unwrap();
    store
        .record_use("solo", &GroupKey::of("solo", None), "other", now + 3)
        .await
        .unwrap();
    let usage = store.usage(&[&a, &b, &solo], "tpl", now).await.unwrap();
    assert_eq!(
        usage,
        vec![
            SeedUsage {
                used: 2,
                group_used: 3,
                last_used_at_ms: Some(now + 1),
                running: 0,
            },
            SeedUsage {
                used: 1,
                group_used: 3,
                last_used_at_ms: Some(now + 2),
                running: 0,
            },
            SeedUsage {
                used: 0,
                group_used: 0,
                last_used_at_ms: Some(now + 3),
                running: 0,
            },
        ]
    );
    assert_eq!(
        store.usage(&[&a], "tpl", now + 60_000).await.unwrap()[0].used,
        0,
        "next window"
    );

    marks.down("solo", now).await.unwrap();
    marks.slow("solo", SITE, None, now).await.unwrap();
    marks.refuse("solo", SITE, now).await.unwrap();
    marks.leave_out(&g("s:solo"), SITE, now).await.unwrap();
    marks.slow("a", SITE, None, now).await.unwrap();
    assert!(store.delete("solo").await.unwrap());
    assert_eq!(
        of_seed(&*marks, "solo", "s:solo", now).await.unwrap(),
        SeedMarks::default()
    );
    assert_eq!(
        on_origin(&kv, &[("solo", "s:solo")], SITE, now)
            .await
            .unwrap()[0],
        SiteMarks::default(),
        "its refusal too"
    );
    assert!(!holds(&kv, &keys::proxy_origin_refused_wait(SITE), "solo").await);
    assert_eq!(
        of_seed(&*marks, "a", "g:prov", now)
            .await
            .unwrap()
            .slowed
            .len(),
        1,
        "another seed's marks on the site stay"
    );
    assert_eq!(
        store.usage(&[&solo], "other", now).await.unwrap()[0].last_used_at_ms,
        None
    );
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_PROXY_SMOKE_VALKEY"]
async fn marks_are_kept_per_site_and_listed_per_seed() {
    let (kv, _one_at_a_time) = fresh_valkey().await;
    let marks = on_valkey(&kv);
    let other = "https://b.example";
    let now = 10_000_000;
    marks.slow("a", SITE, Some(5_000), now).await.unwrap();
    marks.slow("a", other, Some(2_000), now).await.unwrap();
    marks.slow("b", other, Some(3_000), now).await.unwrap();
    marks.leave_out(&g("g:prov"), other, now).await.unwrap();
    marks.down("c", now).await.unwrap();

    // One hash per site and kind of mark, fields per seed (or group).
    let fields = |key: String| {
        let kv = kv.clone();
        async move {
            let mut f: Vec<String> = redis::cmd("HKEYS")
                .arg(key)
                .query_async(&mut kv.conn())
                .await
                .unwrap();
            f.sort();
            f
        }
    };
    assert_eq!(fields(keys::proxy_origin_slowed(SITE)).await, ["a"]);
    assert_eq!(fields(keys::proxy_origin_slowed(other)).await, ["a", "b"]);
    assert_eq!(fields(keys::proxy_origin_left_out(other)).await, ["g:prov"]);
    let ttl = pttl(&kv, &keys::proxy_origin_slowed(other), "b").await;
    assert!(
        0 < ttl && ttl <= 3_000,
        "each field ends with its mark: {ttl}"
    );

    // Ranking reads four hashes, one round trip, however many seeds.
    let (counted, traffic) = kv.counted();
    let seeds: Vec<(String, String)> = (0..23)
        .map(|n| (format!("s{n}"), format!("s:s{n}")))
        .chain([("a".into(), "g:prov".into()), ("c".into(), "s:c".into())])
        .collect();
    let seeds: Vec<(&str, &str)> = seeds
        .iter()
        .map(|(i, g)| (i.as_str(), g.as_str()))
        .collect();
    let on_other = on_origin(&counted, &seeds, other, now).await.unwrap();
    let c = traffic.counts();
    assert_eq!((c.commands, c.rounds), (4, 1));
    assert_eq!(
        on_other[23],
        SiteMarks {
            left_out: true,
            slowed: true,
            down: false,
            refused: false,
        }
    );
    assert_eq!(
        on_other[24],
        SiteMarks {
            down: true,
            ..SiteMarks::default()
        }
    );
    assert!(on_other[..23].iter().all(|m| *m == SiteMarks::default()));

    // The per-seed view, for several seeds at once.
    let view = marks
        .marks_of_seeds(
            &[("a", &g("g:prov")), ("b", &g("g:prov")), ("c", &g("s:c"))],
            now,
        )
        .await
        .unwrap();
    let mark = |origin: &str, ends_at_ms| SiteMark {
        origin: origin.into(),
        ends_at_ms,
    };
    assert_eq!(
        view[0].slowed,
        vec![mark(SITE, now + 5_000), mark(other, now + 2_000)]
    );
    assert_eq!(view[0].left_out, vec![mark(other, now + LEFT_OUT_MS)]);
    assert_eq!(view[1].left_out, view[0].left_out, "the group's");
    assert_eq!(view[2].down_ends_at_ms, Some(now + DOWN_MS));

    // A site whose every mark has ended drops out of the list of marked sites.
    let later = now + LEFT_OUT_MS + 1;
    marks
        .marks_of_seeds(&[("a", &g("g:prov"))], later)
        .await
        .unwrap();
    let sites: Vec<String> = redis::cmd("ZRANGE")
        .arg(keys::PROXY_MARKED_ORIGINS)
        .arg(0)
        .arg(-1)
        .query_async(&mut kv.conn())
        .await
        .unwrap();
    assert!(sites.is_empty(), "{sites:?}");
}

/// Every write of a seed, a mark or an exit binding is published as written, and a holder that
/// hears it answers from memory.
#[tokio::test]
#[ignore = "needs Valkey: set NR_PROXY_SMOKE_VALKEY"]
async fn seeds_marks_and_bindings_are_published_as_written_and_held() {
    /// Subscribed when it returns.
    async fn listen<C: Send + 'static>(follow: impl FnOnce(bus::Hear<C>)) -> Changes<C> {
        let (hear, mut said) = bus::changes();
        follow(hear);
        assert!(matches!(said.recv().await, Some(Heard::Subscribed)));
        said
    }

    /// The next change heard.
    async fn next<C>(said: &mut Changes<C>) -> C {
        match said.recv().await {
            Some(Heard::Change(change)) => change,
            _ => panic!("not a change"),
        }
    }

    use crate::bus::{self, Changes, Heard};
    use crate::held::Follow;
    use crate::model::made_up_kinds::light_a;

    let (kv, _one_at_a_time) = fresh_valkey().await;
    let shutdown = tokio_util::sync::CancellationToken::new();
    let listener = ValkeyProxyStore::new(kv.clone());
    let mut seeds_said = listen(|hear| listener.follow_seeds(shutdown.clone(), hear)).await;
    let mut marks_said = listen(|hear| listener.follow_marks(shutdown.clone(), hear)).await;
    let mut exits_said = listen(|hear| listener.follow_exits(shutdown.clone(), hear)).await;
    let (counted, traffic) = kv.counted();
    let marks = on_valkey(&kv);
    let store = marks.clone();
    let checked = |id: &str, ms: Option<u64>| {
        let seed = ProxySeed {
            id: id.into(),
            kind: ProxyKind::Isp,
            url: Some(format!("http://{id}.invalid:1")),
            market: None,
            sticky_ms: None,
            group: None,
        };
        let probe = ms
            .map(|latency_ms| Probe {
                latency_ms,
                exit_ip: None,
                place: None,
            })
            .ok_or_else(|| "no answer".to_string());
        ProxyState::new(seed).checked(probe, 1)
    };
    let ids =
        |seeds: Vec<ProxyState>| -> Vec<String> { seeds.into_iter().map(|s| s.seed.id).collect() };

    // Seeds: read in full once, then kept by what is written.
    store.put(&checked("a", Some(20))).await.unwrap();
    next(&mut seeds_said).await;
    let seeds = HeldSeeds::new(on_valkey(&counted));
    seeds.read().await.unwrap();
    // Marks and bindings: each read once.
    let held_marks = HeldMarks::new(on_valkey(&counted), Clock::Wall, 1 << 24);
    held_marks.read().await.unwrap();
    let now = Clock::Wall.now_ms();
    let b = g("s:b");
    let on = [("b", &b)];
    assert_eq!(
        held_marks.on_origin(&on, SITE, now).await.unwrap(),
        [SiteMarks::default()]
    );
    let recent = HeldExits::new(on_valkey(&counted), Clock::Wall, 1 << 24);
    recent.read().await.unwrap();
    assert_eq!(recent.of(&light_a(), SITE).await.unwrap(), None);
    let read = traffic.counts();

    store.put(&checked("b", Some(10))).await.unwrap();
    seeds.apply(next(&mut seeds_said).await);
    assert_eq!(ids(seeds.fastest(5).await.unwrap()), ["b", "a"]);
    store.put(&checked("a", None)).await.unwrap();
    seeds.apply(next(&mut seeds_said).await);
    assert_eq!(
        ids(seeds.fastest(5).await.unwrap()),
        ["b"],
        "failed its check"
    );

    marks.slow("b", SITE, Some(5_000), now).await.unwrap();
    held_marks.apply(next(&mut marks_said).await);
    let slowed = held_marks.on_origin(&on, SITE, now).await.unwrap();
    assert!(slowed[0].slowed);
    marks.passed("b", SITE, now).await.unwrap();
    held_marks.apply(next(&mut marks_said).await);
    marks.down("b", now).await.unwrap();
    held_marks.apply(next(&mut marks_said).await);
    marks.leave_out(&g("s:b"), SITE, now).await.unwrap();
    held_marks.apply(next(&mut marks_said).await);
    assert_eq!(
        held_marks.on_origin(&on, SITE, now).await.unwrap(),
        [SiteMarks {
            left_out: true,
            down: true,
            slowed: false,
            refused: false,
        }]
    );

    let binding = ExitBinding {
        proxy: crate::model::ProxyRef {
            id: "b".into(),
            kind: ProxyKind::Isp,
            sticky_ms: None,
            url: None,
            market: None,
            place: None,
            group: None,
            exit_ip: None,
        },
        bound_at_ms: now,
    };
    HeldExits::new(on_valkey(&kv), Clock::Wall, 1 << 24)
        .keep(&light_a(), SITE, &binding, now)
        .await
        .unwrap();
    recent.apply(next(&mut exits_said).await);
    assert_eq!(
        recent
            .of(&light_a(), SITE)
            .await
            .unwrap()
            .map(|b| b.proxy.id),
        Some("b".to_string())
    );
    assert_eq!(
        traffic.counts() - read,
        crate::valkey::Counts::default(),
        "held"
    );

    // A deleted seed leaves, and its marks with it.
    store.delete("b").await.unwrap();
    seeds.apply(next(&mut seeds_said).await);
    assert!(seeds.fastest(5).await.unwrap().is_empty());
    // Down, then on the site: slowed, refused, its own group left out.
    for _ in 0..4 {
        held_marks.apply(next(&mut marks_said).await);
    }
    assert_eq!(
        held_marks.on_origin(&on, SITE, now).await.unwrap(),
        [SiteMarks::default()]
    );

    // Written while their words were lost: unseen while held, read once the subscription is made
    // again.
    let c = checked("c", Some(5));
    let _: () = redis::pipe()
        .hset(keys::PROXY_SEEDS, "c", serde_json::to_string(&c).unwrap())
        .ignore()
        .zadd(keys::PROXY_RANK, "c", 5)
        .ignore()
        .cmd("HSETEX")
        .arg(keys::PROXY_DOWN)
        .arg("PX")
        .arg(30_000)
        .arg("FIELDS")
        .arg(1)
        .arg("b")
        .arg(now + 30_000)
        .ignore()
        .set_ex(
            keys::exit_of_origin(&light_a(), SITE),
            serde_json::to_string(&ExitBinding {
                proxy: crate::model::ProxyRef {
                    id: "c".into(),
                    ..binding.proxy.clone()
                },
                ..binding.clone()
            })
            .unwrap(),
            600,
        )
        .ignore()
        .query_async(&mut kv.conn())
        .await
        .unwrap();
    assert!(seeds.fastest(5).await.unwrap().is_empty(), "held");
    assert!(
        !held_marks.on_origin(&on, SITE, now).await.unwrap()[0].down,
        "held"
    );
    let bound = recent.of(&light_a(), SITE).await.unwrap().unwrap();
    assert_eq!(bound.proxy.id, "b", "held");
    // (Lost, then subscribed again.)
    seeds.lost();
    held_marks.lost();
    recent.lost();
    seeds.read().await.unwrap();
    held_marks.read().await.unwrap();
    recent.read().await.unwrap();
    assert_eq!(ids(seeds.fastest(5).await.unwrap()), ["c"], "read afresh");
    assert!(
        held_marks.on_origin(&on, SITE, now).await.unwrap()[0].down,
        "read afresh"
    );
    let bound = recent.of(&light_a(), SITE).await.unwrap().unwrap();
    assert_eq!(bound.proxy.id, "c", "read afresh");
    shutdown.cancel();
}

/// A seed's state or a site's binding that does not read fails the read with its key.
#[tokio::test]
#[ignore = "needs Valkey: set NR_PROXY_SMOKE_VALKEY"]
async fn a_seed_or_binding_that_does_not_read_is_the_error_naming_it() {
    use crate::model::made_up_kinds::light_a;

    let (kv, _one_at_a_time) = fresh_valkey().await;
    let store = on_valkey(&kv);
    let exit = keys::exit_of_origin(&light_a(), SITE);
    let _: () = redis::pipe()
        .hset(keys::PROXY_SEEDS, "bad", "not json")
        .ignore()
        .set_ex(&exit, "not json", 600)
        .ignore()
        .query_async(&mut kv.conn())
        .await
        .unwrap();

    let named = |read: Result<(), BusError>, at: &str, of: &str| match read {
        Err(BusError::Decode { key, what, .. }) => {
            assert_eq!(key, at);
            assert!(what.starts_with(of), "{what}");
        }
        other => panic!("{other:?}"),
    };
    named(store.get("bad").await.map(drop), keys::PROXY_SEEDS, "bad: ");
    named(store.list().await.map(drop), keys::PROXY_SEEDS, "bad: ");
    named(
        store.origin_exit(&light_a(), SITE).await.map(drop),
        &exit,
        "",
    );

    let _: () = redis::pipe()
        .hdel(keys::PROXY_SEEDS, "bad")
        .ignore()
        .del(&exit)
        .ignore()
        .query_async(&mut kv.conn())
        .await
        .unwrap();
}
