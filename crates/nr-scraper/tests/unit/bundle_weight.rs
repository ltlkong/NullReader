//! What a loaded session bundle weighs as held against what holding it costs.

#![allow(clippy::unwrap_used, reason = "a test: a failed unwrap fails it")]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use nr_scraper::interfaces::bundle::BrowserIdentity;
use nr_scraper::interfaces::bundle::{
    AskedByOrigin, Cookie, Hint, SameSite, SessionBundle, SessionCapture, SessionState,
};
use nr_shared::held::weigh::{ALLOCATION, cache, weight};
use nr_testing::alloc::{Counting, resident};

/// The light engine's built-in identity, as this crate's fixtures keep a copy of it.
fn built_in_identity() -> BrowserIdentity {
    serde_json::from_str(include_str!(
        "../fixtures/interfaces/identity/chrome-158-linux.json"
    ))
    .expect("chrome-158-linux.json")
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// Bytes allocated and not freed, with what the allocator adds to each.
fn live() -> i64 {
    Counting::bytes() + Counting::allocations() * ALLOCATION as i64
}

/// A bundle as a heavy browser leaves one.
fn packed(i: usize, cookies: usize) -> Vec<u8> {
    let origin = format!("https://www.site-{i}.example");
    let state = SessionState {
        cookies: (0..cookies)
            .map(|n| Cookie {
                name: format!("cookie_{n}"),
                value: format!("{:0>64}", n * 7919 + i),
                domain: format!("site-{i}.example"),
                host_only: false,
                path: "/".into(),
                expires: Some(2_000_000_000.0),
                secure: true,
                http_only: n % 2 == 0,
                same_site: Some(SameSite::Lax),
            })
            .collect(),
        local_storage: BTreeMap::from([(
            origin.clone(),
            (0..8)
                .map(|n| (format!("key_{n}"), format!("{:0>120}", n + i)))
                .collect(),
        )]),
    };
    let capture = SessionCapture {
        identity: built_in_identity(),
        asked_hints: AskedByOrigin::from([(
            origin.clone(),
            BTreeSet::from([Hint::Arch, Hint::Model]),
        )]),
        state,
    };
    SessionBundle::new(&origin, 1_764_417_600_000, capture)
        .pack()
        .unwrap()
}

/// Bytes per bundle: weighed, measured, resident.
fn measure(n: usize, make: impl Fn(usize) -> Vec<u8>) -> (f64, f64, Option<f64>) {
    let packs: Vec<Vec<u8>> = (0..n).map(&make).collect();
    let held = cache::<String, Arc<SessionBundle>>(u64::MAX >> 1);
    let (before, rss_before) = (live(), resident());
    let mut weighed = 0u64;
    for (i, pack) in packs.iter().enumerate() {
        let key = format!("s/20261130/0193f1e27a5c7d3e9f1b2c4d{i:06}.json.zst");
        let bundle = Arc::new(SessionBundle::unpack(pack, 1 << 30).unwrap());
        weighed += u64::from(weight(&key, &bundle));
        held.insert(key, bundle);
    }
    held.run_pending_tasks();
    let measured = live() - before;
    let rss = resident()
        .zip(rss_before)
        .map(|(a, b)| (a - b) as f64 / n as f64);
    assert_eq!(held.entry_count(), n as u64);
    std::mem::forget(held);
    (weighed as f64 / n as f64, measured as f64 / n as f64, rss)
}

#[test]
fn a_bundle_weighs_what_it_holds() {
    let rows = [
        ("30 cookies", measure(2_000, |i| packed(i, 30))),
        ("3 cookies", measure(2_000, |i| packed(i, 3))),
        ("150 cookies", measure(1_000, |i| packed(i, 150))),
    ];
    for (name, (weighed, measured, rss)) in rows {
        let rss = rss.map_or("-".into(), |r| format!("{r:.0}"));
        println!(
            "{name:<14} weighed {weighed:>8.0} B  measured {measured:>8.0} B  resident {rss:>8} B"
        );
        let off = weighed / measured;
        assert!(
            (0.98..1.25).contains(&off),
            "{weighed} weighed, {measured} measured"
        );
    }
}
