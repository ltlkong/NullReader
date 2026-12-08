use nr_shared::learning::{Counter, Counts, Learned, Row, State};
use nr_shared::model::{
    EngineClass, Failure, FailureReason, Means, ProxyKind, StepRecord, Verdict,
};
use nr_shared::proxy_pool::choice::Exits;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

use super::*;
use crate::services::choice::ranks::order;
use crate::services::choice::routes;
use crate::services::choice::sample::sessions::{kept_exit, pooled};
use crate::services::choice::sample::{
    count, exit_row, judged, kind, kind_row, not_whole_once, not_whole_step, refused_once, seed,
    warm, whole,
};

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
        kept_exit("isp", ProxyKind::Isp, Some("http://isp:1")),
    ));
    heavy.warm = Some(warm(
        &heavy.scraper,
        kept_exit("local", ProxyKind::Local, None),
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
        kept_exit("isp", ProxyKind::Isp, Some("http://isp:1")),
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
    // Why a kind has no route over `seeds` to a site of `exits`, its routes reckoned as a pick's.
    let unrouted = |kind: &Kind, seeds: &[ProxyCandidate], exits| {
        let kinds = std::slice::from_ref(kind);
        super::unrouted(kind, &all(kinds, seeds, exits, &learned), exits)
    };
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

/// 2026-12-08, logic fix: a route's chance is its door's times its exit's node, which is counted
/// from its kind's (its group's node, counted from its kind's, where the site judged the group); no
/// mean of the kind's and the exit's, and no cap. Each level counts its own steps alone, so each
/// step's count enters the route once.
#[test]
fn a_routes_chance_is_its_doors_times_its_exits_counted_from_its_kinds() {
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
    // The exit's 1 let in and 1 refused, from its kind's other steps, 2 let in.
    let others = 3.0 / 4.0;
    let exit_chance = (2.0 * others + 1.0) / 4.0;
    assert!(
        close(routes[0].chance, 0.5 * exit_chance),
        "no door seen on the site: at even odds"
    );
    // The seed's door, of every kind, from its group's, from the site's doors pooled (1 refused:
    // 1/3).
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
    let group_door = (2.0 / 3.0 + 2.0) / 4.0;
    let door_chance = (2.0 * group_door) / 3.0;
    assert!(close(routes[0].chance, door_chance * exit_chance));
    let direct = all(&kinds, &[], Exits::Direct, &learned);
    assert!(close(direct[0].chance, kind_chance), "the kind's alone");
}

/// The rows of a site where `seeds`' doors let in or turned away so many new visitors.
fn doors(learned: &mut Learned, seeds: &[(&str, f64, f64)]) {
    for (seed, passed, refused) in seeds {
        learned.site.insert(
            Row::Door {
                seed: (*seed).into(),
            },
            judged(*passed, *refused),
        );
    }
}

/// Each route's exit, in the order the ranks put them on a site seen.
fn ordered(mut routes: Vec<Route<'_>>) -> Vec<String> {
    routes.sort_by(|a, b| order(a, b, true));
    routes
        .iter()
        .map(|r| r.exit_id().unwrap_or("directly").to_string())
        .collect()
}

/// 2026-12-08, logic fix: etsy. A browser's new visitors through the five seeds of one ISP group
/// were turned away at the door 12 of 12, while through a datacenter seed and a seed of another
/// group they passed 2 of 2. A door is a gate: its chance multiplies the route's, so the group's
/// exits, the fastest by their check, go after the two that let it in. Averaged in a cube root,
/// a door at 0.01 counted as about 0.2, and every visit tried the group first. Each door's step
/// counted once, the two doors that let in stand alike, isp-h-5's no longer lifted by its own pass
/// counted again on its group's door, and the faster exit goes first.
#[test]
fn a_door_that_turned_a_groups_seeds_away_sends_routes_through_the_doors_that_let_in() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let through = |id: &str, group: Option<&str>, pace: f64| {
        let mut seed = seed(id, ProxyKind::Isp);
        seed.state.seed.group = group.map(Into::into);
        seed.pace = pace;
        seed
    };
    let mut seeds: Vec<ProxyCandidate> = (1..=5)
        .map(|n| through(&format!("isp-g-{n}"), Some("g"), 0.55))
        .collect();
    seeds.push(through("dc", None, 0.89));
    seeds.push(through("isp-h-5", Some("h"), 0.99));
    let mut learned = Learned::default();
    // Its passes, through dc and isp-h-5; its refusals at the door are the doors' alone.
    learned
        .site
        .insert(kind_row(heavy_a(), State::New), whole(2.0, 5_000.0));
    for seed in ["dc", "isp-h-5"] {
        learned
            .site
            .insert(exit_row(heavy_a(), false, seed), judged(1.0, 0.0));
    }
    doors(
        &mut learned,
        &[
            ("isp-g-1", 0.0, 3.0),
            ("isp-g-2", 0.0, 3.0),
            ("isp-g-3", 0.0, 2.0),
            ("isp-g-4", 0.0, 2.0),
            ("isp-g-5", 0.0, 2.0),
            ("dc", 1.0, 0.0),
            ("isp-h-5", 1.0, 0.0),
        ],
    );
    let group = |name| Row::GroupDoor {
        group: nr_shared::model::GroupKey::of("", Some(name)),
    };
    learned.site.insert(group("g"), judged(0.0, 12.0));
    learned.site.insert(group("h"), judged(1.0, 0.0));
    let exits = ordered(all(&kinds, &seeds, Exits::Any, &learned));
    assert_eq!(exits[..2], ["dc", "isp-h-5"], "{exits:?}");
    assert!(exits[2..].iter().all(|id| id.starts_with("isp-g-")));
    // Still so when what the door took to turn each address away is counted, 300 ms a time
    // (2026-12-08, logic fix: a failure at the door costs the door's time).
    for (row, counts) in &mut learned.site {
        if matches!(row, Row::Door { .. } | Row::GroupDoor { .. }) {
            counts.add(Counter::RefusedMs, counts.refused * 300.0);
        }
    }
    let exits = ordered(all(&kinds, &seeds, Exits::Any, &learned));
    assert_eq!(exits[..2], ["dc", "isp-h-5"], "{exits:?}");
    assert!(exits[2..].iter().all(|id| id.starts_with("isp-g-")));
}

/// 2026-12-08, logic fix: a door never seen on the site starts from what the site's doors say, so
/// it does not halve a route against a door seen let in on a site whose doors let every seed in;
/// on a site whose doors turn most away, it goes behind one seen let in.
#[test]
fn a_door_never_seen_ranks_as_the_sites_doors_say() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut seen = seed("seen", ProxyKind::Isp);
    seen.pace = 1.0;
    let mut unseen = seed("unseen", ProxyKind::Isp);
    unseen.pace = 0.6;
    let seeds = [seen, unseen];
    let site = |others: (f64, f64)| {
        let mut learned = Learned::default();
        learned
            .site
            .insert(kind_row(heavy_a(), State::New), whole(3.0, 2_000.0));
        doors(
            &mut learned,
            &[("seen", 1.0, 0.0), ("other", others.0, others.1)],
        );
        learned
    };
    // Doors that let every seed in: the unseen door near 0.92, the faster exit first.
    let open = site((9.0, 0.0));
    assert_eq!(
        ordered(all(&kinds, &seeds, Exits::Any, &open)),
        ["unseen", "seen"]
    );
    // Doors that turned most away: the unseen door near 0.13, the door seen let in first.
    let shut = site((0.0, 12.0));
    assert_eq!(
        ordered(all(&kinds, &seeds, Exits::Any, &shut)),
        ["seen", "unseen"]
    );
}

/// A step of `heavy_a` through `seed` the site refused before its page opened, the judge's `means`
/// on its page, its reason `reason`, after `ms`.
fn refused_step(seed: &str, means: Means, reason: FailureReason, ms: u64) -> StepRecord {
    let mut o = StepRecord {
        proxy_id: Some(seed.into()),
        http_status: Some(403),
        verdict: Some(Verdict {
            means: Some(means),
            rule: Some("a-rule".into()),
            vendor: None,
            check: None,
        }),
        page_opened: false,
        failure: Some(Failure::new(reason, "refused")),
        ..not_whole_step(heavy_a())
    };
    o.timings.total_ms = ms;
    o
}

/// 2026-12-08, logic fix: whom a refusal turned away is the ends table's alone. The site denied
/// the seed's address (etsy's and yelp's `DataDome` address denial, the judge's `address-denied`,
/// `Refusal::Address`): the door's rows alone count it, with what it took, so it leaves its
/// kind's chance, from which every route of the kind starts, as it was; the route through that
/// door goes behind by its door. The visitor refused before its page opened
/// (`Refusal::Visitor`) is its kind's, and says nothing of the door.
#[test]
fn an_address_denied_leaves_its_kinds_chance_alone_and_a_visitor_refused_is_its_kinds() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(heavy_a(), State::New), whole(3.0, 2_000.0));
    // The site's doors let another seed in. Each door's step counts once on a route: a door never
    // seen starts from the others', isp-1's own refusals count on its own door alone.
    doors(&mut learned, &[("isp-3", 2.0, 0.0)]);
    let before = all(&kinds, &[], Exits::Direct, &learned)[0].chance;
    let denied = refused_step(
        "isp-1",
        Means::AddressDenied,
        FailureReason::ExitRefused,
        400,
    );
    for _ in 0..3 {
        count(&mut learned, &denied);
    }
    assert_eq!(
        learned.site.get(&kind_row(heavy_a(), State::New)),
        Some(&whole(3.0, 2_000.0)),
        "nothing on its kind's row"
    );
    assert!(close(
        all(&kinds, &[], Exits::Direct, &learned)[0].chance,
        before
    ));
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    assert_eq!(
        routes[0].door.and_then(|door| door.failed_ms),
        Some(400.0),
        "what its door took to turn the address away"
    );
    assert!(routes[0].chance < routes[1].chance, "isp-1 behind its door");
    assert_eq!(ordered(routes), ["isp-2", "isp-1"]);

    let blocked = refused_step("isp-2", Means::Blocked, FailureReason::Blocked, 9_000);
    count(&mut learned, &blocked);
    let mut kinds_row = refused_once(whole(3.0, 2_000.0));
    kinds_row.add(Counter::RefusedMs, 9_000.0);
    assert_eq!(
        learned.site.get(&kind_row(heavy_a(), State::New)),
        Some(&kinds_row),
        "the visitor refused: its kind's, with what it cost"
    );
    assert!(all(&kinds, &[], Exits::Direct, &learned)[0].chance < before);
    assert_eq!(
        learned.site.get(&Row::Door {
            seed: "isp-2".into()
        }),
        None,
        "nothing of the door"
    );
}

#[test]
fn a_routes_time_is_its_own_else_its_kinds_nearest_and_never_shorter_than_it_ran() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut learned = Learned::default();
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    assert_eq!(routes[0].taken_ms, None, "never whole anywhere");
    assert_eq!(routes[0].expected, f64::INFINITY);

    learned
        .everywhere
        .insert(kind_row(heavy_a(), State::New), whole(1.0, 9_000.0));
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    assert_eq!(routes[0].taken_ms, Some(9_000.0), "the market's");
    assert_eq!(routes[0].usual_ms, None, "none of its own");
    assert!(close(routes[0].expected, 18_000.0), "over even odds");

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

/// 2026-12-08: a route's time through an exit is its kind's made longer or shorter by the
/// exit's pace, the upkeep check's speed over the healthy seeds' median, whether or not anything
/// of the site came through the exit. Each in its own state (2026-12-08: logic fix).
#[test]
fn a_routes_time_is_its_kinds_at_its_exits_pace() {
    let mut heavy = kind(heavy_a(), EngineClass::Heavy);
    heavy.session = Some(pooled(
        heavy_a(),
        kept_exit("gone", ProxyKind::Isp, Some("http://gone:1")),
    ));
    let kinds = [heavy];
    let mut slow = seed("slow", ProxyKind::Isp);
    slow.pace = 2.0;
    let mut fast = seed("fast", ProxyKind::Isp);
    fast.pace = 0.5;
    let seeds = [slow, fast];
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(heavy_a(), State::New), whole(2.0, 2_000.0));
    learned
        .site
        .insert(kind_row(heavy_a(), State::Session), whole(2.0, 1_200.0));
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let times: Vec<(Option<String>, Option<f64>)> = routes
        .iter()
        .map(|r| (r.exit_id().map(str::to_string), r.taken_ms))
        .collect();
    assert_eq!(
        times,
        [
            (Some("slow".into()), Some(4_000.0)),
            (Some("fast".into()), Some(1_000.0)),
            (Some("gone".into()), Some(1_200.0)),
        ],
        "a kept exit whose seed is no candidate now goes at the median"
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
    assert!(close(routes[0].expected, 3_000.0 / 0.75));
    assert!(close(routes[1].expected, 3_000.0 / 0.75));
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

    count(&mut learned, &not_whole_step(light_a()));
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    let usual = routes[0].usual_ms.unwrap();
    assert!(close(usual, 2_000.0 * 5.0 / 4.0), "{usual}");
    assert_eq!(routes[0].taken_ms, Some(usual));
    assert!(close(routes[0].chance, 5.0 / 6.0), "let in");
    assert!(routes[0].failed_here());
    assert!(!routes[0].light_first());

    count(&mut learned, &not_whole_step(light_a()));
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

/// Owner, 2026-12-08: a kind never whole on a site takes another kind's time there, made its own
/// by the ratio between the two everywhere, never its time everywhere as it is; its failures cost
/// its own time to a failed end there.
#[test]
fn a_kind_never_whole_on_a_seen_site_takes_another_kinds_time_there_scaled() {
    let kinds = [
        kind(heavy_a(), EngineClass::Heavy),
        kind(heavy_b(), EngineClass::Heavy),
    ];
    let mut learned = Learned::default();
    learned
        .everywhere
        .insert(kind_row(heavy_a(), State::New), whole(9.0, 1_500.0));
    learned
        .everywhere
        .insert(kind_row(heavy_b(), State::New), whole(9.0, 6_000.0));
    let mut refused = judged(0.0, 7.0);
    refused.add(Counter::RefusedMs, 7.0 * 16_500.0);
    learned
        .site
        .insert(kind_row(heavy_a(), State::New), refused);
    learned
        .site
        .insert(kind_row(heavy_b(), State::New), whole(3.0, 12_000.0));
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    let a = &routes[0];
    assert_eq!(a.usual_ms, None, "never whole on the site");
    assert_eq!(a.taken_ms, Some(3_000.0), "heavy-b's 12 s at a quarter");
    assert_eq!(a.failed_ms, Some(16_500.0));
    assert!(close(a.chance, 1.0 / 9.0), "its kind's alone");
    assert!(close(a.expected, 3_000.0 + 8.0 * 16_500.0));
    let b = &routes[1];
    assert_eq!((b.usual_ms, b.taken_ms), (Some(12_000.0), Some(12_000.0)));
    assert_eq!(b.failed_ms, None, "no failure known");
    assert!(close(b.expected, 12_000.0 / 0.8));
}

/// When light-a's new visitor through each of `seeds` (its id and pace) is late, by what `learned`
/// holds.
fn late_after(learned: &Learned, seeds: &[(&str, f64)]) -> Vec<Option<u64>> {
    let kinds = [kind(light_a(), EngineClass::Light)];
    let seeds: Vec<_> = seeds
        .iter()
        .map(|(id, pace)| {
            let mut seed = seed(id, ProxyKind::Isp);
            seed.pace = *pace;
            seed
        })
        .collect();
    routes::all(&kinds, &seeds, Exits::Any, learned)
        .iter()
        .map(late_after_ms)
        .collect()
}

#[test]
fn a_route_is_late_three_times_its_documents_time_at_its_exits_pace_and_never_under_two_seconds() {
    let mut learned = Learned::default();
    // The kind's usual document 800 ms, and a page whole, which tells a time too: the document's
    // comes first.
    let mut kinds_row = whole(1.0, 9_000.0);
    kinds_row.add(Counter::Documents, 4.0);
    kinds_row.add(Counter::DocumentMs, 3_200.0);
    learned
        .site
        .insert(kind_row(light_a(), State::New), kinds_row);
    assert_eq!(
        late_after(&learned, &[("slow", 1.5), ("fast", 0.5), ("median", 1.0)]),
        [Some(3_600), Some(2_000), Some(2_400)],
        "the kind's time to its document at each exit's pace"
    );
}

/// 2026-12-08, logic fix: a route nothing tells a time to its document of has no document bound;
/// its time to a page ready, a later stage, is none.
#[test]
fn before_any_document_a_route_is_never_late() {
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(1.0, 4_000.0));
    assert_eq!(late_after(&learned, &[("isp", 1.0)]), [None]);
}

/// 2026-12-08, logic fix: a route's time to its document is its kind's in its own state: a warm
/// page's, a short stay on a connection kept, is no new visitor's.
#[test]
fn a_routes_document_bound_is_its_kinds_in_its_own_state() {
    let mut learned = Learned::default();
    let mut warm = whole(1.0, 900.0);
    warm.add(Counter::Documents, 2.0);
    warm.add(Counter::DocumentMs, 400.0);
    learned
        .site
        .insert(kind_row(light_a(), State::Warm), warm);
    assert_eq!(late_after(&learned, &[("isp", 1.0)]), [None]);
}

#[test]
fn a_route_nothing_tells_a_time_of_is_never_late() {
    assert_eq!(late_after(&Learned::default(), &[("isp", 1.0)]), [None]);
}

/// Owner, 2026-12-08: a route is late at its exit when its way is not open three times its exit's
/// usual time to open one (the upkeep's small reply through it), 2 s at least; never directly,
/// through the local seed, nor through a seed whose time is not measured. Nothing learned of the
/// site counts.
#[test]
fn a_route_is_late_at_its_exit_three_times_its_exits_time_to_open_a_way() {
    let kinds = [kind(light_a(), EngineClass::Light)];
    let through = |id: &str, kind: ProxyKind, speed_ms: Option<u64>| {
        let mut seed = seed(id, kind);
        seed.state.speed_ms = speed_ms;
        seed
    };
    let seeds = [
        through("slow", ProxyKind::Isp, Some(1_200)),
        through("fast", ProxyKind::Rotating, Some(150)),
        through("unmeasured", ProxyKind::Isp, None),
        through("local", ProxyKind::Local, Some(1_200)),
    ];
    let bounds: Vec<_> = routes::all(&kinds, &seeds, Exits::Any, &Learned::default())
        .iter()
        .map(|route| (route.exit_id(), exit_late_after_ms(route)))
        .collect();
    for (exit, bound) in [
        ("slow", Some(3_600)),
        ("fast", Some(2_000)),
        ("unmeasured", None),
        ("local", None),
    ] {
        assert!(bounds.contains(&(Some(exit), bound)), "{exit}: {bounds:?}");
    }
    let direct = routes::all(&kinds, &[], Exits::Direct, &Learned::default());
    assert_eq!(exit_late_after_ms(&direct[0]), None, "directly");
}
