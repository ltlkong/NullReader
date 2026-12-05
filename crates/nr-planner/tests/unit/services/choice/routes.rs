use nr_shared::learning::Counter;
use nr_shared::proxy_pool::choice::Exits;
use nr_testing::kinds::{heavy_a, light_a};

use super::*;
use crate::services::choice::ranks::expected;
use crate::services::choice::sample::{
    count, exit_row, judged, kind, kind_row, not_whole_once, not_whole_step, refused_once, seed,
    warm, whole,
};
use crate::services::choice::sessions::{binding, pooled};

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// Each route as (kind, state, exit).
fn laid_out(routes: &[Route<'_>]) -> Vec<(String, State, Option<String>)> {
    routes
        .iter()
        .map(|r| {
            (
                r.kind.scraper.to_string(),
                r.state,
                r.exit.map(|e| e.id().to_string()),
            )
        })
        .collect()
}

#[test]
fn a_kind_goes_as_a_new_visitor_through_each_seed_and_as_what_it_holds_through_its_exit() {
    let mut light = kind(light_a(), EngineClass::Light);
    light.accepts_proxy = false;
    let mut heavy = kind(heavy_a(), EngineClass::Heavy);
    heavy.session = Some(pooled(
        heavy_a(),
        binding("isp", ProxyKind::Isp, Some("http://isp:1")),
    ));
    heavy.warm = Some(warm(
        &heavy.scraper,
        binding("local", ProxyKind::Local, None),
    ));
    let kinds = [light, heavy];
    let seeds = [seed("local", ProxyKind::Local), seed("isp", ProxyKind::Isp)];
    let routes = all(&kinds, &seeds, Exits::Any, &Learned::default());
    let at = |id: &str| Some(id.to_string());
    assert_eq!(
        laid_out(&routes),
        [
            ("light-a".into(), State::New, at("local")),
            ("heavy-a".into(), State::New, at("local")),
            ("heavy-a".into(), State::New, at("isp")),
            ("heavy-a".into(), State::Session, at("isp")),
            ("heavy-a".into(), State::Warm, at("local")),
        ],
        "a kind that takes no proxy goes out through local alone"
    );
}

#[test]
fn with_no_seed_a_new_visitor_goes_out_directly_only_to_a_site_to_go_to_directly() {
    let mut light = kind(light_a(), EngineClass::Light);
    light.accepts_proxy = false;
    let mut heavy = kind(heavy_a(), EngineClass::Heavy);
    heavy.session = Some(pooled(
        heavy_a(),
        binding("isp", ProxyKind::Isp, Some("http://isp:1")),
    ));
    let kinds = [light, heavy];
    let learned = Learned::default();
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    assert_eq!(
        laid_out(&routes),
        [
            ("light-a".into(), State::New, None),
            ("heavy-a".into(), State::New, None),
            ("heavy-a".into(), State::Session, Some("isp".into())),
        ],
        "a private host: directly"
    );
    for exits in [Exits::Any, Exits::Proxies] {
        let routes = all(&kinds, &[], exits, &learned);
        assert_eq!(
            laid_out(&routes),
            [("heavy-a".into(), State::Session, Some("isp".into()))],
            "{exits:?}: only what a kind holds, through its own exit"
        );
    }
    assert_eq!(unrouted(&kinds[1], &[], Exits::Any), None, "its session");
    assert_eq!(
        unrouted(&kinds[0], &[], Exits::Any).as_deref(),
        Some("it takes no proxy, and the local seed is not usable")
    );
    let isp = [seed("isp", ProxyKind::Isp)];
    assert!(
        unrouted(&kinds[0], &isp, Exits::Any).is_some(),
        "a proxy seed does not carry a kind that takes none"
    );
    let plain = kind(heavy_a(), EngineClass::Heavy);
    assert_eq!(
        unrouted(&plain, &[], Exits::Any).as_deref(),
        Some("no seed is usable, not even local")
    );
    assert!(
        unrouted(&plain, &[], Exits::Proxies)
            .is_some_and(|why| why.contains("proxies.use_local is false"))
    );
    assert_eq!(unrouted(&plain, &isp, Exits::Proxies), None);
    assert_eq!(unrouted(&plain, &[], Exits::Direct), None, "directly");
}

#[test]
fn a_routes_chance_is_its_kinds_its_exits_and_its_doors_together() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut grouped = seed("isp", ProxyKind::Isp);
    grouped.state.seed.group = Some("dc".into());
    let seeds = [grouped];
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(heavy_a(), State::New), judged(3.0, 1.0));
    learned
        .site
        .insert(exit_row(heavy_a(), false, "isp"), judged(1.0, 1.0));
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let kind_chance = 4.0 / 6.0;
    assert!(
        close(routes[0].chance, (kind_chance * 0.5 * 0.5f64).cbrt()),
        "a door never seen at even odds"
    );
    // The seed's door, of every kind, from its group's.
    learned.site.insert(
        Row::GroupDoor {
            group: nr_shared::model::GroupKey::of("isp", Some("dc")),
        },
        judged(2.0, 0.0),
    );
    learned
        .site
        .insert(Row::Door { seed: "isp".into() }, judged(0.0, 1.0));
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let door_chance = (2.0 * 0.75) / 3.0;
    assert!(close(
        routes[0].chance,
        (kind_chance * 0.5 * door_chance).cbrt()
    ));
    let direct = all(&kinds, &[], Exits::Direct, &learned);
    assert!(close(direct[0].chance, kind_chance), "the kind's alone");
}

#[test]
fn a_routes_time_is_its_own_else_its_kinds_nearest_and_never_shorter_than_it_ran() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut learned = Learned::default();
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    assert_eq!(routes[0].taken_ms, None, "never whole anywhere");
    assert_eq!(expected(&routes[0]), f64::INFINITY);

    learned
        .everywhere
        .insert(kind_row(heavy_a(), State::New), whole(1.0, 9_000.0));
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    assert_eq!(routes[0].taken_ms, Some(9_000.0), "the market's");
    assert_eq!(routes[0].usual_ms, None, "none of its own");
    assert!(close(expected(&routes[0]), 18_000.0), "over even odds");

    let mut stopped = Counts::default();
    stopped.add(Counter::Stopped, 1.0);
    stopped.add(Counter::StoppedMs, 20_000.0);
    learned
        .site
        .insert(kind_row(heavy_a(), State::New), stopped);
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    assert_eq!(
        routes[0].taken_ms,
        Some(20_000.0),
        "its stopped step ran so long"
    );
}

/// No time bias toward light.
#[test]
fn light_that_got_pages_whole_on_the_site_is_compared_by_its_times_alone() {
    let kinds = [
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ];
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(2.0, 3_000.0));
    learned
        .site
        .insert(kind_row(heavy_a(), State::New), whole(2.0, 3_000.0));
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    assert!(close(expected(&routes[0]), 3_000.0 / 0.75));
    assert!(close(expected(&routes[1]), 3_000.0 / 0.75));
}

/// A step whose page was not whole.
#[test]
fn a_page_not_whole_counted_makes_its_kinds_usual_time_longer_and_counts_a_failure() {
    let kinds = [kind(light_a(), EngineClass::Light)];
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(3.0, 2_000.0));
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    assert_eq!(routes[0].usual_ms, Some(2_000.0));
    assert!(close(routes[0].chance, 4.0 / 5.0));
    assert!(!routes[0].failed_here());

    count(&mut learned, &not_whole_step(light_a()), EngineClass::Light);
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    let usual = routes[0].usual_ms.unwrap();
    assert!(close(usual, 2_000.0 * 5.0 / 4.0), "{usual}");
    assert_eq!(routes[0].taken_ms, Some(usual));
    assert!(close(routes[0].chance, 5.0 / 6.0), "let in");
    assert!(routes[0].failed_here());
    assert!(!routes[0].light_first());

    count(&mut learned, &not_whole_step(light_a()), EngineClass::Light);
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    let usual = routes[0].usual_ms.unwrap();
    assert!(close(usual, 2_000.0 * 6.0 / 4.0), "{usual}");
}

/// What the site's learned rows count as a route's failure there.
#[test]
fn a_route_failed_on_the_site_when_its_row_there_counts_a_refusal_or_a_page_not_whole() {
    let kinds = [kind(light_a(), EngineClass::Light)];
    let row = || kind_row(light_a(), State::New);
    let failed = |learned: &Learned| all(&kinds, &[], Exits::Direct, learned)[0].failed_here();
    let mut learned = Learned::default();
    assert!(!failed(&learned), "nothing known");
    learned
        .vendor
        .insert(row(), refused_once(Counts::default()));
    assert!(!failed(&learned), "refused on the vendor's other sites");
    let mut stopped = whole(3.0, 2_000.0);
    stopped.add(Counter::Stopped, 1.0);
    stopped.add(Counter::StoppedMs, 30_000.0);
    learned.site.insert(row(), stopped);
    assert!(!failed(&learned), "let in, and a step stopped");
    learned
        .site
        .insert(row(), refused_once(whole(3.0, 2_000.0)));
    assert!(failed(&learned), "refused on the site");
    learned
        .template
        .insert(row(), not_whole_once(whole(3.0, 2_000.0)));
    assert!(failed(&learned), "a page not whole on its template");
    learned.template.insert(row(), whole(3.0, 2_000.0));
    assert!(!failed(&learned), "its template's row, read first");
}
