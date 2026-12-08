use std::collections::HashMap;

use nr_shared::learning::{Counter, Row};
use nr_shared::model::ProxyKind;
use nr_shared::proxy_pool::choice::Exits;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

use super::course::RouteId;
use super::*;
use crate::services::choice::sample::sessions::{kept_exit, pooled};
use crate::services::choice::sample::{
    exit_row, judged, kind, kind_row, ladder, refused_once, seed, warm, whole,
};

/// The route `input` chooses over `seeds`, its routes reckoned once, as a pick reckons them.
fn choose(input: &Input<'_>, seeds: &[ProxyCandidate]) -> Result<Chosen, NoRoute> {
    let all = routes::all(input.kinds, seeds, input.exits, input.learned);
    super::choose(input, &all)
}

fn input<'a>(
    kinds: &'a [Kind],
    seeds: &'a [ProxyCandidate],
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
        beside_late: None,
        cached: None,
    }
}

/// The route as (kind, state, exit).
fn named(chosen: &Chosen) -> (String, State, Option<String>) {
    let exit = chosen.exit.as_ref().map(|e| match e {
        Exit::Seed(seed) => seed.id().to_string(),
        Exit::Kept(kept) => kept.id.clone(),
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
fn on_a_site_never_seen_a_usable_session_goes_first_then_a_warm_state_then_a_new_visitor() {
    let isp = || kept_exit("isp", ProxyKind::Isp, Some("http://isp:1"));
    let seeds = [seed("local", ProxyKind::Local), seed("isp", ProxyKind::Isp)];
    let mut learned = Learned::default();
    // Elsewhere light's new visitor is the fastest by far: the site is never seen.
    learned
        .everywhere
        .insert(kind_row(light_a(), State::New), whole(9.0, 500.0));
    learned
        .everywhere
        .insert(kind_row(heavy_a(), State::Session), whole(1.0, 8_000.0));
    let course = Course::default();
    let mut kinds = three();
    kinds[1].session = Some(pooled(heavy_a(), isp()));
    kinds[2].warm = Some(warm(
        &kinds[2].scraper,
        kept_exit("local", ProxyKind::Local, None),
    ));
    let first =
        |kinds: &[Kind]| choose(&input(kinds, &seeds, &learned, &course, &[]), &seeds).unwrap();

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
        chosen.why.starts_with(
            "a site never seen, a session of it, kept states first: heavy-a (session)"
        ),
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
            .starts_with("a site never seen, warm on the origin, kept states first"),
        "{}",
        chosen.why
    );

    kinds[2].warm = None;
    let chosen = first(&kinds);
    assert_eq!(chosen.route, nr_shared::model::Route::New);
    assert_eq!(chosen.scraper, light_a(), "the ladder's foot");
}

/// Light-a with the browser's session got whole pages in 8.5 s, the browser with its own in 5.0 s,
/// neither failing.
#[test]
fn on_a_site_seen_light_goes_first_while_the_sites_learned_rows_count_no_failure_of_it() {
    let isp = || kept_exit("isp", ProxyKind::Isp, Some("http://isp:1"));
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

    let chosen = choose(&input(&kinds, &seeds, &learned, &course, &[]), &seeds).unwrap();
    assert_eq!(
        named(&chosen),
        ("light-a".into(), State::Session, Some("isp".into()))
    );
    assert!(
        chosen.why.starts_with(
            "light first, no failure of it in the site's learned rows (refused, or a page not \
             whole); then the least expected time, light-a (session) through isp (kept): usual \
             8500 ms"
        ),
        "{}",
        chosen.why
    );

    // The site refused light-a with the session and as a new visitor: the browser's session, the
    // least expected time.
    learned.site.insert(
        kind_row(light_a(), State::Session),
        refused_once(whole(4.0, 8_500.0)),
    );
    learned.site.insert(
        kind_row(light_a(), State::New),
        refused_once(whole(4.0, 8_500.0)),
    );
    let chosen = choose(&input(&kinds, &seeds, &learned, &course, &[]), &seeds).unwrap();
    assert_eq!(
        named(&chosen),
        ("heavy-b".into(), State::Session, Some("isp".into()))
    );
    assert!(
        chosen
            .why
            .starts_with("the least expected time, heavy-b (session)"),
        "{}",
        chosen.why
    );
}

/// The second visit of a site whose session was kept through a slow exit (2026-12-07: etsy's
/// session through an exit at 7.2 s usual, a new visitor through another at 3.7 s).
#[test]
fn on_a_site_seen_a_session_through_a_slow_exit_gives_way_to_a_new_visitor_expected_sooner() {
    let slow = || kept_exit("isp-slow", ProxyKind::Isp, Some("http://isp-slow:1"));
    let seeds = [
        seed("isp-slow", ProxyKind::Isp),
        seed("isp-fast", ProxyKind::Isp),
    ];
    let mut kinds = [kind(light_a(), EngineClass::Light)];
    kinds[0].session = Some(pooled(heavy_a(), slow()));
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::Session), whole(4.0, 7_200.0));
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(4.0, 3_700.0));
    // The door its new visitors were let in at.
    learned.site.insert(
        Row::Door {
            seed: "isp-fast".into(),
        },
        judged(4.0, 0.0),
    );
    let course = Course::default();
    let chosen = choose(&input(&kinds, &seeds, &learned, &course, &[]), &seeds).unwrap();
    assert_eq!(chosen.route, nr_shared::model::Route::New, "{}", chosen.why);

    // Its new visitor refused there: the session, light first.
    learned.site.insert(
        kind_row(light_a(), State::New),
        refused_once(whole(4.0, 3_700.0)),
    );
    let chosen = choose(&input(&kinds, &seeds, &learned, &course, &[]), &seeds).unwrap();
    assert_eq!(
        named(&chosen),
        ("light-a".into(), State::Session, Some("isp-slow".into())),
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
    let chosen = choose(&input(&kinds, &[], &learned, &course, &[]), &[]).unwrap();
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
    let chosen = choose(&input(&kinds, &[], &learned, &course, &[]), &[]).unwrap();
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
    seeds[1].pace = 2.0;
    let exit = |seeds: &[ProxyCandidate]| {
        let chosen = choose(&input(&kinds, seeds, &learned, &course, &[]), seeds).unwrap();
        named(&chosen).2.unwrap()
    };
    assert_eq!(exit(&seeds), "isp-1", "the faster, both under it");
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
    seeds[1].pace = 2.0;
    let exit = |seeds: &[ProxyCandidate]| {
        let chosen = choose(&input(&kinds, seeds, &learned, &course, &[]), seeds).unwrap();
        named(&chosen).2.unwrap()
    };
    assert_eq!(exit(&seeds), "isp-1", "the faster, neither marked");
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
        kept_exit("isp-1", ProxyKind::Isp, Some("http://isp:1")),
    ));
    let kinds = [heavy];
    let learned = Learned::default();
    let course = Course::default();
    let mut seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    seeds[0].usage.running = 8;
    let chosen = choose(&input(&kinds, &seeds, &learned, &course, &[]), &seeds).unwrap();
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
    let chosen = choose(&input(&kinds, &[], &learned, &course, &[]), &[]).unwrap();
    assert_eq!(named(&chosen), ("heavy-b".into(), State::New, None));
    assert_eq!(
        chosen.why,
        "the least expected time, heavy-b (new) directly: usual 8000 ms, chance 0.80"
    );
}

/// realtor (owner, 2026-12-08): heavy-a refused seven times on the site, at about 16.5 s each,
/// heavy-b judged there. Its time borrowed from everywhere and its chance lifted by its exit's and
/// its door's passes, mostly heavy-b's, put heavy-a first; what its failures cost puts it behind.
/// economist: where its failures take 0.9 s, they cost little and heavy-a still goes first. Its
/// refusals came through other seeds: isp-1 never judged it, so its exit there is at its kind's
/// node (2026-12-08: logic fix), and only what its failures cost tells the two cases apart.
#[test]
fn a_kind_the_site_refuses_goes_behind_by_what_its_failures_cost() {
    let kinds = ladder([
        kind(heavy_a(), EngineClass::Heavy),
        kind(heavy_b(), EngineClass::Heavy),
    ]);
    let seeds = [seed("isp-1", ProxyKind::Isp)];
    let course = Course::default();
    let first = |refused_ms: f64| {
        let mut learned = Learned::default();
        let mut refused = judged(0.0, 7.0);
        refused.add(Counter::RefusedMs, 7.0 * refused_ms);
        learned
            .site
            .insert(kind_row(heavy_a(), State::New), refused);
        learned
            .site
            .insert(kind_row(heavy_b(), State::New), whole(3.0, 12_000.0));
        learned
            .site
            .insert(exit_row(heavy_b(), false, "isp-1"), judged(20.0, 0.0));
        learned.site.insert(
            Row::Door {
                seed: "isp-1".into(),
            },
            judged(20.0, 7.0),
        );
        learned
            .everywhere
            .insert(kind_row(heavy_a(), State::New), whole(50.0, 1_500.0));
        learned
            .everywhere
            .insert(kind_row(heavy_b(), State::New), whole(50.0, 6_000.0));
        choose(&input(&kinds, &seeds, &learned, &course, &[]), &seeds).unwrap()
    };

    // The door 0.74 (20 let in, 7 turned away, from the site's doors pooled). heavy-a: 3000 ms
    // (heavy-b's 12000 there, at heavy-a's quarter of its time everywhere), chance 0.74 × 1/9
    // (its exit at its kind's node), 3000 + 11.2 × 16500 ms expected; heavy-b: 12000 ms at 0.74 ×
    // 0.98 (its exit's 20 let in, from its kind's 0.80), 16500 ms expected.
    let chosen = first(16_500.0);
    assert_eq!(
        named(&chosen),
        ("heavy-b".into(), State::New, Some("isp-1".into()))
    );
    assert!(
        chosen.why.starts_with("the least expected time"),
        "{}",
        chosen.why
    );

    // heavy-a: 3000 + 11.2 × 900 ms expected.
    assert_eq!(
        named(&first(900.0)),
        ("heavy-a".into(), State::New, Some("isp-1".into()))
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
    let chosen = choose(&input(&kinds, &[], &learned, &course, &[]), &[]).unwrap();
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
        choose(&input, &[]).unwrap().capture_session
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
        choose(&input, &[]).unwrap()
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
    let chosen = choose(
        &input(&kinds, &seeds, &learned, &course, &under_way),
        &seeds,
    )
    .unwrap();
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
    let none = choose(&input(&kinds, &seeds, &learned, &course, &both), &seeds);
    assert_eq!(none.unwrap_err(), NoRoute::Left, "no route is left");
}

/// A refused visitor is its kind's and counts on no exit (owner, 2026-12-08): the climb keeps the
/// exits as they were, and only an exit avoided for its own reason (here an address denied through
/// isp-1) is passed over.
#[test]
fn after_a_refusal_the_next_route_climbs_and_passes_over_only_an_exit_avoided_for_its_own_reason() {
    let kinds = three();
    let seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    let learned = Learned::default();
    let refused = Refused {
        scraper: light_a(),
        state: State::New,
        rung: 0,
    };
    let climbing = |seeds: &[ProxyCandidate], course: &Course| {
        let input = Input {
            refused: Some(&refused),
            ..input(&kinds, seeds, &learned, course, &[])
        };
        named(&choose(&input, seeds).unwrap())
    };
    let visitor_refused = Course::default();
    assert_eq!(
        climbing(&seeds, &visitor_refused),
        ("heavy-b".into(), State::New, Some("isp-1".into())),
        "it climbs, and the exit the visitor was refused through is not passed over"
    );
    let address_denied = Course {
        avoided_exits: HashMap::from([(Some("isp-1".to_string()), 1)]),
        ..Course::default()
    };
    assert_eq!(
        climbing(&seeds, &address_denied),
        ("heavy-b".into(), State::New, Some("isp-2".into())),
        "an exit avoided for its own reason is passed over"
    );
    assert_eq!(
        climbing(&seeds[..1], &address_denied),
        ("heavy-b".into(), State::New, Some("isp-1".into())),
        "with one exit only, it goes through it: the preference is soft"
    );
}

/// The top of the ladder refused. Its refused visitors count on no exit (owner, 2026-12-08): the
/// task goes again through an exit none of its routes was refused through, read from its refusals.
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
        ..Course::default()
    };
    let after = |course: &Course| {
        let input = Input {
            refused: Some(&refused),
            ..input(&kinds, &seeds, &learned, course, &[])
        };
        choose(&input, &seeds)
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
            beside_late: None,
            ..input(kinds, &[], &learned, &course, &[])
        };
        choose(&input, &[])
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
            beside_late: None,
            ..input(kinds, &[], &learned, &course, &[])
        };
        choose(&input, &[])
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
            beside_late: None,
            ..input(&kinds, &[], &learned, course, &[])
        };
        choose(&input, &[])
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

/// The stored page step 0 of task 70 fetched with heavy-a, which serves the task.
fn stored_page() -> Cached {
    let record: nr_shared::model::StepRecord = serde_json::from_value(serde_json::json!({
        "task_id": uuid::Uuid::from_u128(70), "step_id": 0, "kind": "heavy-a",
        "url": "https://a.example/", "site": {"origin": "https://a.example", "template": null},
        "proxy_id": "isp", "state": "new", "http_status": 200, "failure": null,
        "timings": {"ttfb_ms": null, "fetch_ms": null, "total_ms": 1}, "bytes": 1,
        "session_captured": null,
    }))
    .unwrap();
    let from = nr_shared::model::ServedFrom {
        task_id: uuid::Uuid::from_u128(70),
        step_id: 0,
        fetched_at_ms: 1_000,
    };
    Cached {
        scraper: heavy_a(),
        class: EngineClass::Heavy,
        page: nr_shared::tasks::cache::StoredPage {
            from,
            holds: nr_shared::tasks::cache::Holds::default(),
            record,
        },
    }
}

#[test]
fn a_stored_page_goes_before_a_session_through_no_exit_with_no_time() {
    let isp = || kept_exit("isp", ProxyKind::Isp, Some("http://isp:1"));
    let seeds = [seed("local", ProxyKind::Local), seed("isp", ProxyKind::Isp)];
    let learned = Learned::default();
    let course = Course::default();
    let mut kinds = three();
    kinds[1].session = Some(pooled(heavy_a(), isp()));
    let cached = stored_page();
    // Not a moment left for a route: the cached route is given none.
    let input = Input {
        cached: Some(&cached),
        left: TimeLeft {
            task_ms: 0,
            kept: None,
        },
        ..input(&kinds, &seeds, &learned, &course, &[])
    };
    let chosen = choose(&input, &seeds).unwrap();
    assert_eq!(
        chosen.route,
        nr_shared::model::Route::Cached {
            step: cached.page.from
        }
    );
    assert_eq!(named(&chosen), ("heavy-a".into(), State::Cached, None));
    assert!(!chosen.capture_session, "it goes to no site");
    assert_eq!(chosen.late_after_ms, None);
    assert_eq!(chosen.exit_late_after_ms, None);
    assert!(
        chosen.why.starts_with("a page an earlier task stored"),
        "{}",
        chosen.why
    );

    // Under way through the same kind directly, or with proxies alone to go out through, it is
    // still the first.
    let under_way = [UnderWay {
        scraper: heavy_a(),
        exit: None,
    }];
    let proxies_only = Input {
        exits: Exits::Proxies,
        under_way: &under_way,
        ..input
    };
    let chosen = choose(&proxies_only, &seeds).unwrap();
    assert_eq!(chosen.route.state(), State::Cached);
}

#[test]
fn a_stored_page_found_gone_is_left_out() {
    let seeds = [seed("local", ProxyKind::Local)];
    let learned = Learned::default();
    let course = Course {
        cached_gone: true,
        ..Course::default()
    };
    let kinds = three();
    let cached = stored_page();
    let input = Input {
        cached: Some(&cached),
        ..input(&kinds, &seeds, &learned, &course, &[])
    };
    let chosen = choose(&input, &seeds).unwrap();
    assert_eq!(chosen.route, nr_shared::model::Route::New);
}
