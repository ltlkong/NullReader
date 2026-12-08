use nr_shared::learning::Learned;
use nr_shared::model::Country;
use nr_shared::model::{ExitPlace, GroupKey, ProxyKind, ScraperKind};
use nr_shared::proxy_pool::choice::Exits;
use nr_testing::kinds::{heavy_a, light_a};

use super::*;
use crate::services::choice::course::{Course, UnderWay};
use crate::services::choice::routes::all;
use crate::services::choice::routes::unrouted;
use crate::services::choice::sample::sessions::{kept_exit, pooled};
use crate::services::choice::sample::{kind, seed, warm};
use crate::services::choice::time::{Kept, TimeLeft};
use crate::services::choice::{Input, Kind};

/// The exits of the routes of `kinds` over `seeds` to a site of `exits` that no route may go out
/// through by their marks on `course`.
fn marked_exits(
    kinds: &[Kind],
    seeds: &[nr_shared::proxy_pool::choice::ProxyCandidate],
    exits: Exits,
    course: &Course,
) -> Vec<(String, String)> {
    let routes = all(kinds, seeds, exits, &Learned::default());
    exits_where(&routes, |route| {
        route.exit.and_then(|exit| marked(exit, course))
    })
}

/// The exits of the routes of `kinds` over `seeds` to a site of `exits` that no heavy route may go
/// out through.
fn unplaced_exits(
    kinds: &[Kind],
    seeds: &[nr_shared::proxy_pool::choice::ProxyCandidate],
    exits: Exits,
) -> Vec<(String, String)> {
    let routes = all(kinds, seeds, exits, &Learned::default());
    exits_where(&routes, |route| unplaced(route.class(), route.exit, exits))
}

/// Why `kind` of `kinds` has no route over `seeds` to a site of `exits`.
fn unrouted_over(
    kinds: &[Kind],
    kind: &Kind,
    seeds: &[nr_shared::proxy_pool::choice::ProxyCandidate],
    exits: Exits,
) -> Option<String> {
    unrouted(kind, &all(kinds, seeds, exits, &Learned::default()), exits)
}

fn input<'a>(
    kinds: &'a [Kind],
    seeds: &'a [nr_shared::proxy_pool::choice::ProxyCandidate],
    learned: &'a Learned,
    course: &'a Course,
    under_way: &'a [UnderWay],
) -> Input<'a> {
    Input {
        kinds,
        // No seed: a site to go to directly.
        exits: if seeds.is_empty() {
            Exits::Direct
        } else {
            Exits::Any
        },
        learned,
        country: Country::from_static("US"),
        limit: 2,
        seed_limit: 2,
        course,
        under_way,
        refused: None,
        lifetime_ms: None,
        // Time enough for every route.
        left: TimeLeft {
            task_ms: u64::MAX,
            kept: None,
        },
        beside_late: None,
        cached: None,
    }
}

#[test]
fn a_kind_left_out_and_a_kind_under_way_through_an_exit_are_never_chosen() {
    let light_b = ScraperKind::parse("light-b").unwrap();
    let kinds = [
        kind(light_a(), EngineClass::Light),
        kind(light_b, EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ];
    let seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    let learned = Learned::default();
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let left_out = Course {
        kinds_left_out: vec![light_a()],
        ..Course::default()
    };
    let under_way = [UnderWay {
        scraper: heavy_a(),
        exit: Some("isp-1".into()),
    }];
    let input = input(&kinds, &seeds, &learned, &left_out, &under_way);
    let left: Vec<(String, Option<&str>)> = routes
        .iter()
        .filter(|r| !excluded(r, &input))
        .map(|r| (r.kind.scraper.to_string(), r.exit_id()))
        .collect();
    assert_eq!(
        left,
        [
            ("light-b".to_string(), Some("isp-1")),
            ("light-b".to_string(), Some("isp-2")),
            ("heavy-a".to_string(), Some("isp-2")),
        ],
        "the other light kind stays"
    );
}

#[test]
fn an_exit_takes_routes_to_its_allowance_alone_and_with_its_group() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut seeds = [
        seed("isp-1", ProxyKind::Isp),
        seed("isp-2", ProxyKind::Isp),
        seed("rot", ProxyKind::Rotating),
    ];
    seeds[0].usage.used = 2;
    seeds[1].state.seed.group = Some("dc".into());
    seeds[1].usage.group_used = 2;
    seeds[2].usage.used = 1;
    let learned = Learned::default();
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let [one, two, rotating] = [&routes[0], &routes[1], &routes[2]];
    assert!(!under_allowance(one, 2), "its uses reach 2");
    assert!(under_allowance(one, 3));
    assert!(!under_allowance(two, 2), "its group's uses reach 2");
    assert!(under_allowance(rotating, 2));
}

#[test]
fn an_exit_takes_steps_to_its_seed_limit_and_a_direct_route_has_none() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    seeds[0].usage.running = 2;
    seeds[1].usage.running = 1;
    let learned = Learned::default();
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    assert!(!under_seed_limit(&routes[0], 2), "2 steps run through it");
    assert!(under_seed_limit(&routes[0], 3));
    assert!(under_seed_limit(&routes[1], 2));
    let direct = all(&kinds, &[], Exits::Direct, &learned);
    assert!(under_seed_limit(&direct[0], 0));
}

/// A route carrying a session is never held to its exit's seed limit.
#[test]
fn a_session_route_is_never_held_to_its_exits_seed_limit() {
    let mut heavy = kind(heavy_a(), EngineClass::Heavy);
    heavy.session = Some(pooled(
        heavy_a(),
        kept_exit("isp", ProxyKind::Isp, Some("http://isp:1")),
    ));
    let kinds = [heavy];
    let mut seeds = [seed("isp", ProxyKind::Isp)];
    seeds[0].usage.running = 8;
    let learned = Learned::default();
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let [new, session] = [&routes[0], &routes[1]];
    assert_eq!((new.state, session.state), (State::New, State::Session));
    assert!(!under_seed_limit(new, 8), "8 steps run through it");
    assert!(
        under_seed_limit(session, 8),
        "a session goes out through it"
    );
}

#[test]
fn an_exit_slowed_on_the_site_or_by_the_task_is_not_working() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    seeds[0].marks.slowed = true;
    let learned = Learned::default();
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let course = Course::default();
    let fresh = input(&kinds, &seeds, &learned, &course, &[]);
    assert!(!working(&routes[0], &fresh));
    assert!(
        !excluded(&routes[0], &fresh),
        "a slowing only ranks it behind"
    );
    assert!(working(&routes[1], &fresh));
    let slowed = Course {
        slowed: vec!["isp-2".into()],
        ..Course::default()
    };
    assert!(!working(
        &routes[1],
        &input(&kinds, &seeds, &learned, &slowed, &[])
    ));
}

/// A seed the site refused, blaming the exit, is not working there, as a slowed one.
#[test]
fn an_exit_refused_on_the_site_is_not_working_and_still_takes_routes() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    seeds[0].marks.refused = true;
    let learned = Learned::default();
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let course = Course::default();
    let input = input(&kinds, &seeds, &learned, &course, &[]);
    assert!(!working(&routes[0], &input));
    assert!(
        !excluded(&routes[0], &input),
        "a refusal only ranks it behind"
    );
    assert!(marked(routes[0].exit.unwrap(), &course).is_none());
    assert!(working(&routes[1], &input));
}

/// A seed down, or of a group left out on the site, by its marks or by what the task's own routes
/// marked, takes no route, and says why.
#[test]
fn an_exit_down_or_left_out_takes_no_route_and_says_why() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut seeds = [
        seed("isp-1", ProxyKind::Isp),
        seed("isp-2", ProxyKind::Isp),
        seed("isp-3", ProxyKind::Isp),
        seed("isp-4", ProxyKind::Isp),
    ];
    seeds[0].marks.down = true;
    seeds[1].marks.left_out = true;
    seeds[2].state.seed.group = Some("dc".into());
    let learned = Learned::default();
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let course = Course {
        left_out: vec![GroupKey::of("isp-3", Some("dc"))],
        ..Course::default()
    };
    let input = input(&kinds, &seeds, &learned, &course, &[]);
    let left: Vec<Option<&str>> = routes
        .iter()
        .filter(|r| !excluded(r, &input))
        .map(super::super::routes::Route::exit_id)
        .collect();
    assert_eq!(left, [Some("isp-4")]);
    let marked = marked_exits(&kinds, &seeds, Exits::Any, &course);
    let ids: Vec<&str> = marked.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["isp-1", "isp-2", "isp-3"]);
    assert!(marked[0].1.starts_with("it is down"), "{marked:?}");
    assert!(
        marked[2].1.contains("is left out on the site"),
        "{marked:?}"
    );
    let down = Course {
        down: vec!["isp-4".into()],
        ..Course::default()
    };
    assert_eq!(
        marked_exits(&kinds, &seeds[3..], Exits::Any, &down).len(),
        1
    );
}

/// A browser's page shows its exit's place.
#[test]
fn a_heavy_route_never_goes_through_an_exit_whose_place_is_not_known() {
    let kinds = [
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ];
    let mut seeds = [
        seed("isp-known", ProxyKind::Isp),
        seed("isp-no-zone", ProxyKind::Isp),
        seed("isp-unchecked", ProxyKind::Isp),
        seed("rot-elsewhere", ProxyKind::Rotating),
        seed("rot-market", ProxyKind::Rotating),
    ];
    seeds[1].state.exit_place.as_mut().unwrap().timezone = None;
    seeds[2].state.exit_place = None;
    // Checked in Canada, sold as Germany's, and only its country known: it shows no place.
    seeds[3].state.seed.market = Some(Country::from_static("DE"));
    seeds[3].state.exit_place = Some(ExitPlace {
        country: Some(Country::from_static("CA")),
        timezone: None,
        location: None,
    });
    // Its country is its market: it shows its place, and its position is not known.
    seeds[4].state.seed.market = Some(Country::from_static("CA"));
    seeds[4].state.exit_place.as_mut().unwrap().location = None;
    let learned = Learned::default();
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let course = Course::default();
    let asked = input(&kinds, &seeds, &learned, &course, &[]);
    let left: Vec<(String, Option<&str>)> = routes
        .iter()
        .filter(|r| !excluded(r, &asked))
        .map(|r| (r.kind.scraper.to_string(), r.exit_id()))
        .collect();
    let light = |id| ("light-a".to_string(), Some(id));
    let heavy = |id| ("heavy-a".to_string(), Some(id));
    assert_eq!(
        left,
        [
            light("isp-known"),
            light("isp-no-zone"),
            light("isp-unchecked"),
            light("rot-elsewhere"),
            light("rot-market"),
            heavy("isp-known"),
            heavy("rot-elsewhere"),
        ]
    );
    assert_eq!(
        unplaced_exits(&kinds, &seeds, Exits::Any),
        [
            (
                "isp-no-zone".into(),
                "the place of exit seed isp-no-zone is not known: no time zone".into()
            ),
            (
                "isp-unchecked".into(),
                "the place of exit seed isp-unchecked is not known: no country, no time zone, no position".into()
            ),
            (
                "rot-market".into(),
                "the place of exit seed rot-market is not known: no position".into()
            ),
        ]
    );

    // None known: the browser has no route; light still has.
    let unknown = [seeds[1].clone(), seeds[2].clone()];
    assert_eq!(unrouted_over(&kinds, &kinds[0], &unknown, Exits::Any), None);
    assert_eq!(
        unrouted_over(&kinds, &kinds[1], &unknown, Exits::Any).as_deref(),
        Some("no exit it may use has a known place")
    );

    // A site gone to directly only is not concerned.
    assert_eq!(
        unrouted_over(&kinds, &kinds[1], &unknown, Exits::Direct),
        None
    );
    assert!(unplaced_exits(&kinds, &unknown, Exits::Direct).is_empty());
    let mut local = seed("local", ProxyKind::Local);
    local.state.exit_place = None;
    let direct = [local];
    let routes = all(&kinds, &direct, Exits::Direct, &learned);
    let asked = Input {
        exits: Exits::Direct,
        ..input(&kinds, &direct, &learned, &course, &[])
    };
    assert!(routes.iter().all(|r| !excluded(r, &asked)));
}

/// A route expected to take longer than the task has left cannot be done.
#[test]
fn a_route_expected_to_take_longer_than_the_task_has_left_is_too_long() {
    use crate::services::choice::sample::{kind_row, whole};
    use nr_shared::learning::State;

    let kinds = [
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ];
    let seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(heavy_a(), State::New), whole(1.0, 9_000.0));
    let course = Course::default();
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let heavy = routes.iter().find(|r| r.kind.scraper == heavy_a()).unwrap();
    assert_eq!(heavy.taken_ms, Some(9_000.0));
    assert_eq!(too_long(heavy, 8_999), Some(9_000.0));
    assert_eq!(too_long(heavy, 9_000), None, "it can be done in that");
    let light = routes.iter().find(|r| r.kind.scraper == light_a()).unwrap();
    assert_eq!(light.taken_ms, None);
    assert_eq!(too_long(light, 0), None, "nothing says it cannot be done");

    let asked = |left_ms| Input {
        left: TimeLeft {
            task_ms: left_ms,
            kept: None,
        },
        beside_late: None,
        ..input(&kinds, &seeds, &learned, &course, &[])
    };
    let note = "2 routes of heavy-a left out: expected to take 9000 ms at the least, more than \
                the 5000 ms the task has left";
    assert_eq!(out_of_time(&asked(5_000), &routes), [note]);
    assert!(out_of_time(&asked(9_000), &routes).is_empty());

    // What the task keeps back for its parse is not a route's.
    let kept = Kept {
        format: nr_shared::model::Format::from_static("text-a"),
        ms: 2_000,
    };
    let keeping = Input {
        left: TimeLeft {
            task_ms: 10_000,
            kept: Some(&kept),
        },
        beside_late: None,
        ..input(&kinds, &seeds, &learned, &course, &[])
    };
    let note = "2 routes of heavy-a left out: expected to take 9000 ms at the least, more than \
                the 8000 ms a route is given (the task's 10000 ms left less 2000 ms kept for \
                its parse, text-a's usual)";
    assert_eq!(out_of_time(&keeping, &routes), [note]);
}

/// A warm route whose warm state a route of the task found gone is never taken again on the task.
#[test]
fn a_warm_route_whose_page_was_gone_is_never_chosen_again() {
    let mut heavy = kind(heavy_a(), EngineClass::Heavy);
    heavy.warm = Some(warm(
        &heavy.scraper,
        kept_exit("isp-1", ProxyKind::Isp, None),
    ));
    let kinds = [heavy];
    let seeds = [seed("isp-1", ProxyKind::Isp)];
    let learned = Learned::default();
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let gone = Course {
        warm_gone: vec![(heavy_a(), Some("isp-1".into()))],
        ..Course::default()
    };
    let left = |course: &Course| -> Vec<State> {
        let input = input(&kinds, &seeds, &learned, course, &[]);
        routes
            .iter()
            .filter(|r| !excluded(r, &input))
            .map(|r| r.state)
            .collect()
    };
    assert_eq!(left(&Course::default()), [State::New, State::Warm]);
    assert_eq!(left(&gone), [State::New], "the new visitor stays");
}

/// The route added beside a late route prefers an exit outside the late route's exit group, passes
/// it over when no other serves, and counts a route through no exit as outside it.
#[test]
fn the_route_beside_a_late_one_prefers_an_exit_outside_its_group() {
    let kinds = [kind(light_a(), EngineClass::Light)];
    let learned = Learned::default();
    let course = Course::default();
    let group_a = GroupKey::of("isp-a1", Some("a"));
    let exits_of = |seeds: &[nr_shared::proxy_pool::choice::ProxyCandidate]| {
        let routes = all(&kinds, seeds, Exits::Any, &learned);
        let asked = Input {
            beside_late: Some(&group_a),
            ..input(&kinds, seeds, &learned, &course, &[])
        };
        narrowed(routes.iter().collect(), &asked)
            .iter()
            .map(|r| r.exit_id().map(str::to_string))
            .collect::<Vec<_>>()
    };
    let mut a1 = seed("isp-a1", ProxyKind::Isp);
    a1.state.seed.group = Some("a".into());
    let mut a2 = seed("isp-a2", ProxyKind::Isp);
    a2.state.seed.group = Some("a".into());
    let mut b1 = seed("isp-b1", ProxyKind::Isp);
    b1.state.seed.group = Some("b".into());

    assert_eq!(
        exits_of(&[a1.clone(), a2.clone(), b1]),
        [Some("isp-b1".to_string())]
    );
    assert_eq!(
        exits_of(&[a1, a2]),
        [Some("isp-a1".to_string()), Some("isp-a2".to_string())],
        "passed over when no other group serves"
    );

    let routes = all(&kinds, &[], Exits::Direct, &learned);
    let asked = Input {
        exits: Exits::Direct,
        beside_late: Some(&group_a),
        ..input(&kinds, &[], &learned, &course, &[])
    };
    assert!(!routes.is_empty() && routes.iter().all(|r| r.exit.is_none()));
    assert!(routes.iter().all(|r| outside_late_group(r, &asked)));
}

/// After a refusal, the exit groups the task was refused through the fewest times go first, after
/// the exits it was refused through the fewest times (2026-12-07: a site refused eight ISP
/// seeds of one group in turn), and are passed over when no other group serves.
#[test]
fn after_a_refusal_the_groups_refused_through_least_go_first() {
    let kinds = [kind(light_a(), EngineClass::Light)];
    let learned = Learned::default();
    let mut refused = Course::default();
    refused.avoided_exits.insert(Some("isp-a1".to_string()), 1);
    refused
        .refused_groups
        .insert(GroupKey::of("isp-a1", Some("a")), 1);
    let exits_of = |seeds: &[nr_shared::proxy_pool::choice::ProxyCandidate]| {
        let routes = all(&kinds, seeds, Exits::Any, &learned);
        narrowed(
            routes.iter().collect(),
            &input(&kinds, seeds, &learned, &refused, &[]),
        )
        .iter()
        .map(|r| r.exit_id().map(str::to_string))
        .collect::<Vec<_>>()
    };
    let mut a1 = seed("isp-a1", ProxyKind::Isp);
    a1.state.seed.group = Some("a".into());
    let mut a2 = seed("isp-a2", ProxyKind::Isp);
    a2.state.seed.group = Some("a".into());
    let mut b1 = seed("isp-b1", ProxyKind::Isp);
    b1.state.seed.group = Some("b".into());

    assert_eq!(
        exits_of(&[a1.clone(), a2.clone(), b1]),
        [Some("isp-b1".to_string())]
    );
    assert_eq!(
        exits_of(&[a1, a2]),
        [Some("isp-a2".to_string())],
        "another seed of the group when no other group serves"
    );
}
