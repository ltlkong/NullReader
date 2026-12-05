use std::collections::HashMap;

use nr_shared::model::ProxyKind;
use nr_shared::proxy_pool::choice::Exits;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

use super::course::RouteId;
use super::*;
use crate::services::choice::sample::{
    judged, kind, kind_row, ladder, refused_once, seed, warm, whole,
};
use crate::services::choice::sessions::{binding, pooled};

fn input<'a>(
    kinds: &'a [Kind],
    seeds: &'a [ProxyCandidate],
    learned: &'a Learned,
    course: &'a Course,
    under_way: &'a [UnderWay],
) -> Input<'a> {
    Input {
        kinds,
        seeds,
        // No seed: a site to go to directly.
        exits: if seeds.is_empty() {
            Exits::Direct
        } else {
            Exits::Any
        },
        learned,
        country: "US",
        limit: 5,
        seed_limit: 8,
        course,
        under_way,
        refused: None,
        lifetime_ms: None,
        // Time enough for every route.
        left: TimeLeft {
            task_ms: u64::MAX,
            kept: None,
        },
    }
}

/// The route as (kind, state, exit).
fn named(chosen: &Chosen) -> (String, State, Option<String>) {
    let exit = chosen.exit.as_ref().map(|e| match e {
        Exit::Seed(seed) => seed.id().to_string(),
        Exit::Kept(binding) => binding.proxy.id.clone(),
    });
    (chosen.scraper.to_string(), chosen.route.state(), exit)
}

/// light-a, heavy-a and heavy-b, on the ladder in that order.
fn three() -> [Kind; 3] {
    ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
        kind(heavy_b(), EngineClass::Heavy),
    ])
}

#[test]
fn a_usable_session_goes_first_then_a_warm_state_then_a_new_visitor() {
    let isp = || binding("isp", ProxyKind::Isp, Some("http://isp:1"));
    let seeds = [seed("local", ProxyKind::Local), seed("isp", ProxyKind::Isp)];
    let mut learned = Learned::default();
    // The learned rows rank light's new visitor fastest by far.
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(9.0, 500.0));
    learned
        .site
        .insert(kind_row(heavy_a(), State::Session), whole(1.0, 8_000.0));
    let course = Course::default();
    let mut kinds = three();
    kinds[1].session = Some(pooled(heavy_a(), isp()));
    kinds[2].warm = Some(warm(
        &kinds[2].scraper,
        binding("local", ProxyKind::Local, None),
    ));
    let first = |kinds: &[Kind]| choose(&input(kinds, &seeds, &learned, &course, &[])).unwrap();

    let chosen = first(&kinds);
    assert_eq!(
        named(&chosen),
        ("heavy-a".into(), State::Session, Some("isp".into()))
    );
    assert!(matches!(&chosen.exit, Some(Exit::Kept(_))));
    assert_eq!(
        chosen.route.session().map(|s| s.storage_key.as_str()),
        Some("k")
    );
    assert!(
        chosen
            .why
            .starts_with("a session of the site, kept states first: heavy-a (session)"),
        "{}",
        chosen.why
    );

    kinds[1].session = None;
    let chosen = first(&kinds);
    assert_eq!(
        named(&chosen),
        ("heavy-b".into(), State::Warm, Some("local".into()))
    );
    assert!(
        chosen
            .why
            .starts_with("warm on the origin, kept states first"),
        "{}",
        chosen.why
    );

    kinds[2].warm = None;
    let chosen = first(&kinds);
    assert_eq!(chosen.route, nr_shared::model::Route::New);
    assert_eq!(chosen.scraper, light_a(), "the learned rows' best");
}

/// Light-a with the browser's session got whole pages in 8.5 s, the browser with its own in 5.0 s,
/// neither failing.
#[test]
fn within_a_tier_light_goes_first_while_the_sites_learned_rows_count_no_failure_of_it() {
    let isp = || binding("isp", ProxyKind::Isp, Some("http://isp:1"));
    let seeds = [seed("local", ProxyKind::Local), seed("isp", ProxyKind::Isp)];
    let mut kinds = three();
    kinds[0].session = Some(pooled(heavy_b(), isp()));
    kinds[2].session = Some(pooled(heavy_b(), isp()));
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::Session), whole(4.0, 8_500.0));
    learned
        .site
        .insert(kind_row(heavy_b(), State::Session), whole(4.0, 5_000.0));
    let course = Course::default();

    let chosen = choose(&input(&kinds, &seeds, &learned, &course, &[])).unwrap();
    assert_eq!(
        named(&chosen),
        ("light-a".into(), State::Session, Some("isp".into()))
    );
    assert!(
        chosen.why.starts_with(
            "a session of the site, kept states first; light first, no failure of it in the \
             site's learned rows (refused, or a page not whole): light-a (session) through isp \
             (kept): usual 8500 ms"
        ),
        "{}",
        chosen.why
    );

    learned.site.insert(
        kind_row(light_a(), State::Session),
        refused_once(whole(4.0, 8_500.0)),
    );
    let chosen = choose(&input(&kinds, &seeds, &learned, &course, &[])).unwrap();
    assert_eq!(
        named(&chosen),
        ("heavy-b".into(), State::Session, Some("isp".into()))
    );
    assert!(
        chosen
            .why
            .starts_with("a session of the site, kept states first: heavy-b (session)"),
        "{}",
        chosen.why
    );
}

#[test]
fn a_site_never_seen_starts_one_route_at_the_ladders_foot() {
    let kinds = ladder([
        kind(heavy_b(), EngineClass::Heavy),
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    let mut learned = Learned::default();
    // Elsewhere heavy-a is the fastest: the ladder decides here.
    learned
        .everywhere
        .insert(kind_row(heavy_a(), State::New), whole(9.0, 1_000.0));
    let course = Course::default();
    let chosen = choose(&input(&kinds, &[], &learned, &course, &[])).unwrap();
    assert_eq!(named(&chosen), ("heavy-b".into(), State::New, None));
    assert_eq!(
        chosen.why,
        "a site never seen, the ladder first: heavy-b (new) directly: usual unknown, chance 0.50"
    );
    assert!(
        chosen.capture_session,
        "a browser lent no session leaves one"
    );
}

#[test]
fn on_a_site_never_seen_a_kind_left_out_gives_way_to_the_next_one_up() {
    let kinds = three();
    let learned = Learned::default();
    let course = Course {
        kinds_left_out: vec![light_a()],
        ..Course::default()
    };
    let chosen = choose(&input(&kinds, &[], &learned, &course, &[])).unwrap();
    assert_eq!(named(&chosen), ("heavy-a".into(), State::New, None));
}

/// An exit with as many steps running through it as `proxies.seed_limit` goes behind one under it,
/// and is still taken when every exit is at it.
#[test]
fn an_exit_at_its_seed_limit_goes_behind_one_under_it_and_is_taken_when_none_is() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let learned = Learned::default();
    let course = Course::default();
    let mut seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    seeds[1].state.speed_ms = Some(200);
    let exit = |seeds: &[ProxyCandidate]| {
        let chosen = choose(&input(&kinds, seeds, &learned, &course, &[])).unwrap();
        named(&chosen).2.unwrap()
    };
    assert_eq!(exit(&seeds), "isp-1", "the faster check, both under it");
    seeds[0].usage.running = 8;
    assert_eq!(exit(&seeds), "isp-2", "isp-1 is at its limit");
    seeds[1].usage.running = 9;
    assert_eq!(exit(&seeds), "isp-1", "soft: every exit is at it");
}

/// An exit the site refused (blaming it) goes behind one it did not, like a slowed one, and is
/// still used when every exit is marked.
#[test]
fn an_exit_the_site_refused_goes_behind_one_it_did_not_and_is_taken_when_none_is_left() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let learned = Learned::default();
    let course = Course::default();
    let mut seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    seeds[1].state.speed_ms = Some(200);
    let exit = |seeds: &[ProxyCandidate]| {
        let chosen = choose(&input(&kinds, seeds, &learned, &course, &[])).unwrap();
        named(&chosen).2.unwrap()
    };
    assert_eq!(exit(&seeds), "isp-1", "the faster check, neither marked");
    seeds[0].marks.refused = true;
    assert_eq!(exit(&seeds), "isp-2", "the site refused isp-1");
    seeds[1].marks.slowed = true;
    assert_eq!(
        exit(&seeds),
        "isp-1",
        "soft: every exit is refused or slowed there"
    );
    seeds[1].marks.slowed = false;
    seeds[1].marks.refused = true;
    assert_eq!(exit(&seeds), "isp-1", "soft: every exit is refused there");
}

/// A session goes first even when its exit is at its seed limit and another exit is under it.
#[test]
fn a_session_goes_first_though_its_exit_is_at_its_seed_limit() {
    let mut heavy = kind(heavy_a(), EngineClass::Heavy);
    heavy.session = Some(pooled(
        heavy_a(),
        binding("isp-1", ProxyKind::Isp, Some("http://isp:1")),
    ));
    let kinds = [heavy];
    let learned = Learned::default();
    let course = Course::default();
    let mut seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    seeds[0].usage.running = 8;
    let chosen = choose(&input(&kinds, &seeds, &learned, &course, &[])).unwrap();
    assert_eq!(
        named(&chosen),
        ("heavy-a".into(), State::Session, Some("isp-1".into()))
    );
}

#[test]
fn a_site_seen_starts_by_what_was_learned() {
    let kinds = three();
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), judged(0.0, 4.0));
    learned
        .site
        .insert(kind_row(heavy_b(), State::New), whole(3.0, 8_000.0));
    let course = Course::default();
    let chosen = choose(&input(&kinds, &[], &learned, &course, &[])).unwrap();
    assert_eq!(named(&chosen), ("heavy-b".into(), State::New, None));
    assert_eq!(
        chosen.why,
        "the least expected time, heavy-b (new) directly: usual 8000 ms, chance 0.80"
    );
}

/// A site seen where only light was judged, and only let in.
#[test]
fn a_site_seen_with_kinds_never_judged_on_it_still_starts_one_route() {
    let kinds = three();
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), judged(1.0, 0.0));
    let course = Course::default();
    let chosen = choose(&input(&kinds, &[], &learned, &course, &[])).unwrap();
    assert_eq!(named(&chosen), ("light-a".into(), State::New, None));
    assert!(!chosen.capture_session, "light never captures");
}

/// Where a site's sessions were measured not reusable, no route captures one.
#[test]
fn where_sessions_are_not_reusable_no_route_captures_one() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let learned = Learned::default();
    let course = Course::default();
    let captures = |lifetime_ms| {
        let input = Input {
            lifetime_ms,
            ..input(&kinds, &[], &learned, &course, &[])
        };
        choose(&input).unwrap().capture_session
    };
    assert!(captures(None), "not measured");
    assert!(captures(Some(600_000)), "ten minutes");
    assert!(!captures(Some(0)), "not reusable");
}

#[test]
fn a_refused_new_visitor_climbs_to_the_highest_kind_above_it_with_a_free_place() {
    let mut kinds = three();
    let learned = Learned::default();
    let course = Course::default();
    let refused = Refused {
        scraper: light_a(),
        state: State::New,
        rung: 0,
    };
    let climbing = |kinds: &[Kind]| {
        let input = Input {
            refused: Some(&refused),
            ..input(kinds, &[], &learned, &course, &[])
        };
        choose(&input).unwrap()
    };
    let chosen = climbing(&kinds);
    assert_eq!(chosen.scraper, heavy_b());
    assert!(
        chosen.why.starts_with(
            "the site refused light-a (new): the highest kind above it on the ladder with a free place, heavy-b (new)"
        ),
        "{}",
        chosen.why
    );
    kinds[2].full = true;
    assert_eq!(climbing(&kinds).scraper, heavy_a(), "the next one down");
}

#[test]
fn a_route_added_while_others_run_is_one_and_no_kind_goes_twice_through_an_exit() {
    let kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    let seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    let learned = Learned::default();
    let course = Course {
        kinds_left_out: vec![light_a()],
        ..Course::default()
    };
    let under_way = [UnderWay {
        scraper: heavy_a(),
        exit: Some("isp-1".into()),
    }];
    let chosen = choose(&input(&kinds, &seeds, &learned, &course, &under_way)).unwrap();
    assert_eq!(
        named(&chosen),
        ("heavy-a".into(), State::New, Some("isp-2".into()))
    );

    let both = [
        under_way[0].clone(),
        UnderWay {
            scraper: heavy_a(),
            exit: Some("isp-2".into()),
        },
    ];
    let none = choose(&input(&kinds, &seeds, &learned, &course, &both));
    assert_eq!(none.unwrap_err(), NoRoute::Left, "no route is left");
}

#[test]
fn after_a_refusal_the_next_route_climbs_and_goes_through_another_exit_when_there_is_one() {
    let kinds = three();
    let seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    let learned = Learned::default();
    let refused = Refused {
        scraper: light_a(),
        state: State::New,
        rung: 0,
    };
    let course = Course {
        avoided_exits: HashMap::from([(Some("isp-1".to_string()), 1)]),
        ..Course::default()
    };
    let climbing = |seeds: &[ProxyCandidate]| {
        let input = Input {
            refused: Some(&refused),
            ..input(&kinds, seeds, &learned, &course, &[])
        };
        named(&choose(&input).unwrap())
    };
    assert_eq!(
        climbing(&seeds),
        ("heavy-b".into(), State::New, Some("isp-2".into())),
        "it climbs and changes the exit"
    );
    assert_eq!(
        climbing(&seeds[..1]),
        ("heavy-b".into(), State::New, Some("isp-1".into())),
        "with one exit only, it goes through it: the preference is soft"
    );
}

/// The top of the ladder refused.
#[test]
fn the_top_refused_goes_again_through_another_exit_and_through_none_ends() {
    let kinds = three();
    let seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    let learned = Learned::default();
    let refused = Refused {
        scraper: heavy_b(),
        state: State::New,
        rung: 2,
    };
    let refused_through = |exits: &[&str]| Course {
        refusals: exits
            .iter()
            .map(|exit| RouteId {
                scraper: heavy_b(),
                state: State::New,
                exit: Some((*exit).into()),
                session: None,
            })
            .collect(),
        avoided_exits: exits.iter().map(|exit| (Some((*exit).into()), 1)).collect(),
        ..Course::default()
    };
    let after = |course: &Course| {
        let input = Input {
            refused: Some(&refused),
            ..input(&kinds, &seeds, &learned, course, &[])
        };
        choose(&input)
    };
    let chosen = after(&refused_through(&["isp-2"])).unwrap();
    assert_eq!(
        named(&chosen),
        ("heavy-b".into(), State::New, Some("isp-1".into()))
    );
    assert!(
        chosen.why.starts_with(
            "the site refused heavy-b (new): no kind above it on the ladder is left; the same \
             kind, through an exit none of its routes was refused through, heavy-b (new) \
             through isp-1"
        ),
        "{}",
        chosen.why
    );
    assert_eq!(
        after(&refused_through(&["isp-1", "isp-2"])).unwrap_err(),
        NoRoute::Refused(heavy_b()),
        "refused through every exit: it does not go down the ladder"
    );
}

/// A route expected to take longer than the task has left cannot be done and is never chosen, a
/// hard condition.
#[test]
fn a_route_expected_to_take_longer_than_the_task_has_left_is_never_chosen() {
    let kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(1.0, 9_000.0));
    let course = Course::default();
    let with = |kinds: &[Kind], left_ms| {
        let input = Input {
            left: TimeLeft {
                task_ms: left_ms,
                kept: None,
            },
            ..input(kinds, &[], &learned, &course, &[])
        };
        choose(&input)
    };
    assert_eq!(
        with(&kinds, 10_000).unwrap().scraper,
        light_a(),
        "time enough"
    );
    assert_eq!(
        with(&kinds, 5_000).unwrap().scraper,
        heavy_a(),
        "light cannot be done in it; nothing tells heavy-a's time"
    );
    assert_eq!(with(&kinds[..1], 5_000).unwrap_err(), NoRoute::OutOfTime);
}

/// What the task keeps back for its parse is not a route's.
#[test]
fn a_route_is_given_what_the_task_has_left_less_what_it_keeps_for_its_parse() {
    let kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(1.0, 9_000.0));
    let course = Course::default();
    let kept = time::Kept {
        format: nr_shared::model::Format::from_static("text-a"),
        ms: 2_000,
    };
    let with = |kinds: &[Kind], task_ms| {
        let input = Input {
            left: TimeLeft {
                task_ms,
                kept: Some(&kept),
            },
            ..input(kinds, &[], &learned, &course, &[])
        };
        choose(&input)
    };
    assert_eq!(
        with(&kinds, 11_000).unwrap().scraper,
        light_a(),
        "9 s given"
    );
    assert_eq!(
        with(&kinds, 10_000).unwrap().scraper,
        heavy_a(),
        "8 s given: light cannot be done in it; nothing tells heavy-a's time"
    );
    assert_eq!(with(&kinds[..1], 10_000).unwrap_err(), NoRoute::OutOfTime);
    assert_eq!(
        with(&kinds, 2_000).unwrap_err(),
        NoRoute::OutOfTime,
        "what it keeps back leaves no time"
    );
}

/// The climb is made among the routes that can be done in the time left.
#[test]
fn a_climb_goes_to_the_highest_kind_that_can_be_done_in_the_time_left() {
    let kinds = three();
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(heavy_b(), State::New), whole(1.0, 9_000.0));
    learned
        .site
        .insert(kind_row(heavy_a(), State::New), whole(1.0, 7_000.0));
    // The site refused `kind` (new), gone to directly.
    let refused = |kind: ScraperKind, rung| {
        let course = Course {
            refusals: vec![RouteId {
                scraper: kind.clone(),
                state: State::New,
                exit: None,
                session: None,
            }],
            ..Course::default()
        };
        let refused = Refused {
            scraper: kind,
            state: State::New,
            rung,
        };
        (refused, course)
    };
    let climbing = |(refused, course): &(Refused, Course), left_ms| {
        let input = Input {
            refused: Some(refused),
            left: TimeLeft {
                task_ms: left_ms,
                kept: None,
            },
            ..input(&kinds, &[], &learned, course, &[])
        };
        choose(&input)
    };
    let light = refused(light_a(), 0);
    assert_eq!(climbing(&light, 10_000).unwrap().scraper, heavy_b());
    assert_eq!(climbing(&light, 8_000).unwrap().scraper, heavy_a());
    assert_eq!(
        climbing(&light, 5_000).unwrap_err(),
        NoRoute::OutOfTime,
        "light-a, refused through its only exit, is not taken again"
    );
    assert_eq!(
        climbing(&refused(heavy_b(), 2), 5_000).unwrap_err(),
        NoRoute::Refused(heavy_b())
    );
}
