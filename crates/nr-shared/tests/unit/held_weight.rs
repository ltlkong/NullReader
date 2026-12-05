//! What an entry of each holding weighs (`nr_shared::held::weigh`) against what holding it costs.

#![allow(clippy::unwrap_used, reason = "a test: a failed unwrap fails it")]

use std::any::Any;
use std::collections::HashMap;
use std::hash::Hash;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use nr_shared::held::Weigh;
use nr_shared::held::weigh::{ALLOCATION, cache, weight};
use nr_shared::learning::{Counter, Level, Of, Row as Learned, State};
use nr_shared::model::{ExitBinding, ExitPlace, ProxyKind, ProxyRef, ScraperKind, SessionRef};
use nr_shared::sessions::{KnownLifetime, PooledSession, SiteSessions};
use nr_shared::templates::{OriginTemplates, StoredTemplate};
use nr_testing::alloc::{Counting, resident};
use url_templates::Template;

#[global_allocator]
static ALLOC: Counting = Counting;

/// Entries put in each holding.
const N: usize = 20_000;

/// Bytes allocated and not freed, with what the allocator adds to each.
fn live() -> i64 {
    Counting::bytes() + Counting::allocations() * ALLOCATION as i64
}

/// Bytes per entry: weighed, measured (counted), resident.
type Row = (f64, f64, Option<f64>);

/// What each of `N` entries `make` makes costs held, against what it is weighed at.
fn measure<K, V>(kept: &mut Vec<Box<dyn Any>>, make: impl Fn(usize) -> (K, V)) -> Row
where
    K: Weigh + Hash + Eq + Send + Sync + 'static,
    V: Weigh + Clone + Send + Sync + 'static,
{
    let (k, v) = make(0);
    let full = u64::from(weight(&k, &v)) * N as u64;
    let held = cache::<K, V>(full + full / 4);
    let (before, rss_before) = (live(), resident());
    let mut weighed = 0u64;
    for i in 0..N {
        let (k, v) = make(i);
        weighed += u64::from(weight(&k, &v));
        held.insert(k, v);
    }
    held.run_pending_tasks();
    let measured = live() - before;
    let rss = resident()
        .zip(rss_before)
        .map(|(a, b)| (a - b) as f64 / N as f64);
    assert_eq!(held.entry_count(), N as u64, "everything held");
    kept.push(Box::new(held));
    (weighed as f64 / N as f64, measured as f64 / N as f64, rss)
}

fn proxy(i: usize) -> ProxyRef {
    ProxyRef {
        id: format!("isp-de-{}", i % 50),
        kind: ProxyKind::Isp,
        sticky_ms: None,
        url: Some(format!(
            "http://user-{i}:secret@isp-{}.invalid:8080",
            i % 50
        )),
        market: Some("de".to_string()),
        place: Some(ExitPlace {
            country: Some("DE".to_string()),
            timezone: Some("Europe/Berlin".to_string()),
            location: None,
        }),
        group: Some("isp-de".to_string()),
        exit_ip: Some(format!("192.0.2.{}", i % 250)),
    }
}

fn session(i: usize, n: usize) -> PooledSession {
    PooledSession::new(
        SessionRef {
            storage_key: format!("s/20261130/0193f1e27a5c7d3e9f1b2c4d{i:06}{n:02}.bundle"),
            scraper: ScraperKind::parse("heavy-a").unwrap(),
            created_at_ms: 1_764_417_600_000,
            expires_at_ms: 1_764_439_200_000,
            proven: false,
        },
        ExitBinding {
            proxy: proxy(i),
            bound_at_ms: 1_764_417_600_000,
        },
    )
}

fn origin(i: usize) -> String {
    format!("https://www.site-{i}.example")
}

#[expect(
    clippy::print_stdout,
    reason = "a measuring test prints what it measured"
)]
fn print(name: &str, (weighed, measured, rss): Row) -> (f64, f64) {
    let rss = rss.map_or("-".into(), |r| format!("{r:.0}"));
    println!(
        "{name:<16} weighed {weighed:>7.0} B  measured {measured:>7.0} B  resident {rss:>7} B"
    );
    (weighed, measured)
}

#[test]
fn an_entry_weighs_what_it_holds() {
    let mut kept = Vec::new();
    let kept = &mut kept;
    let rows = [
        print("bare entry", measure(kept, |i| (i as u64, i as u64))),
        // Sessions: per site key, a few sessions, or none (the other key).
        print(
            "sessions (3)",
            measure(kept, |i| {
                let sessions = (0..3).map(|n| Arc::new(session(i, n))).collect();
                let site = SiteSessions {
                    sessions,
                    lifetimes: std::collections::BTreeMap::from([(
                        "DE".to_string(),
                        KnownLifetime {
                            ms: 540_000,
                            forgotten_at_ms: 1_764_439_200_000,
                        },
                    )]),
                };
                (origin(i), Arc::new(site))
            }),
        ),
        print(
            "sessions (none)",
            measure(kept, |i| {
                (
                    format!("tpl_0193f1e27a5c7d3e{i:06}"),
                    Arc::new(SiteSessions::default()),
                )
            }),
        ),
        print(
            "turn",
            measure(kept, |i| (origin(i), Arc::new(AtomicU64::new(0)))),
        ),
        // A site key's records: two kinds in two states and five seeds, each row counted on three
        // days.
        print(
            "learned",
            measure(kept, |i| {
                let kinds = ["light-a", "heavy-a"].into_iter().flat_map(|kind| {
                    let kind = ScraperKind::parse(kind).unwrap();
                    [State::New, State::Session].map(|state| Learned::Kind {
                        scraper: kind.clone(),
                        state,
                    })
                });
                let seeds = (0..5).map(|n| Learned::Exit {
                    scraper: ScraperKind::parse("light-a").unwrap(),
                    kept: false,
                    seed: format!("isp-de-{n}"),
                });
                let mut fields = HashMap::new();
                for row in kinds.chain(seeds) {
                    for day in 20_420..20_423 {
                        for counter in [Counter::Passed, Counter::WholeMs] {
                            let field = format!("{} {day} {}", row.stored(), counter.as_str());
                            fields.insert(field, "1".to_string());
                        }
                    }
                }
                let at = Of::Site {
                    country: "de".to_string(),
                    key: origin(i),
                };
                (at, Arc::new(Level::read(fields).unwrap()))
            }),
        ),
        print(
            "marks",
            measure(kept, |i| {
                let marks: HashMap<String, u64> =
                    [("isp-de-1".to_string(), 1_764_417_600_000)].into();
                (
                    format!("nr:proxy:site-slowed:{}", origin(i)),
                    Arc::new(marks),
                )
            }),
        ),
        print(
            "exit",
            measure(kept, |i| {
                let binding = ExitBinding {
                    proxy: proxy(i),
                    bound_at_ms: 1_764_417_600_000,
                };
                (
                    format!("nr:proxy:exit:site:heavy-a:{}", origin(i)),
                    Some(Arc::new((binding, 1_764_419_400_000u64))),
                )
            }),
        ),
        print(
            "templates (5)",
            measure(kept, |i| {
                let templates = (0..5)
                    .map(|n| StoredTemplate {
                        id: format!("tpl_{i:06}{n:06}"),
                        template: Template {
                            segments: vec![
                                Some("products".into()),
                                None,
                                Some("reviews".into()),
                                Some(n.to_string()),
                            ],
                            names: Vec::new(),
                            fingerprint: (0..100).map(|p| p * 7 + n).collect(),
                            pages: 3,
                        },
                        forgotten_at_ms: 1_764_419_400_000,
                    })
                    .collect();
                (
                    origin(i),
                    Arc::new(OriginTemplates {
                        version: 5,
                        templates,
                    }),
                )
            }),
        ),
    ];
    // High rather than low, and not by much.
    for (weighed, measured) in rows {
        let off = weighed / measured;
        assert!(
            (0.98..1.2).contains(&off),
            "{weighed} weighed, {measured} measured"
        );
    }
}
