use nr_shared::learning::{Counts, Learned, Row, State};
use nr_shared::model::{EngineClass, ProxyKind};
use nr_shared::proxy_pool::choice::Exits;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

use super::*;
use crate::services::choice::routes::all;
use crate::services::choice::sample::sessions::{kept_exit, pooled};
use crate::services::choice::sample::{
    count, judged, kind, kind_row, ladder, light_b, not_whole_once, not_whole_step, refused_once,
    rendered_not_whole_step, seed, warm, whole,
};

/// The routes in the order the ranks take them, each as (kind, state, exit), on a site `seen` or
/// never seen.
fn ranked(routes: &[Route<'_>], seen: bool) -> Vec<(String, State, Option<String>)> {
    let mut refs: Vec<&Route<'_>> = routes.iter().collect();
    refs.sort_by(|a, b| order(a, b, seen));
    refs.iter()
        .map(|r| {
            (
                r.kind.scraper.to_string(),
                r.state,
                r.exit_id().map(str::to_string),
            )
        })
        .collect()
}

#[test]
fn on_a_site_never_seen_every_kinds_kept_states_go_before_every_new_visitor() {
    let isp = || kept_exit("isp", ProxyKind::Isp, Some("http://isp:1"));
    let mut kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    kinds[0].warm = Some(warm(
        &kinds[0].scraper,
        kept_exit("local", ProxyKind::Local, None),
    ));
    kinds[1].session = Some(pooled(heavy_a(), isp()));
    let seeds = [seed("local", ProxyKind::Local), seed("isp", ProxyKind::Isp)];
    let mut learned = Learned::default();
    // Light's new visitor the fastest by far elsewhere.
    learned
        .everywhere
        .insert(kind_row(light_a(), State::New), whole(9.0, 500.0));
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let order = ranked(&routes, false);
    assert_eq!(
        order[..2],
        [
            ("heavy-a".into(), State::Session, Some("isp".into())),
            ("light-a".into(), State::Warm, Some("local".into())),
        ],
        "a session, then a warm state, then the new visitors"
    );
    assert!(order[2..].iter().all(|(_, state, _)| *state == State::New));
}

/// On a site seen the learned rows compare a kept state and a new visitor like any two routes; the
/// tier parts only two they leave level (2026-12-07).
#[test]
fn on_a_site_seen_kept_states_and_new_visitors_go_by_the_least_expected_time() {
    let isp = || kept_exit("isp", ProxyKind::Isp, Some("http://isp:1"));
    let mut kinds = [kind(light_a(), EngineClass::Light)];
    kinds[0].session = Some(pooled(heavy_a(), isp()));
    let seeds = [seed("isp", ProxyKind::Isp)];
    let ranked_with = |session_ms: f64, new_ms: f64| {
        let mut learned = Learned::default();
        learned
            .site
            .insert(kind_row(light_a(), State::Session), whole(4.0, session_ms));
        learned
            .site
            .insert(kind_row(light_a(), State::New), whole(4.0, new_ms));
        // The door its new visitors were let in at.
        learned
            .site
            .insert(Row::Door { seed: "isp".into() }, judged(4.0, 0.0));
        let routes = all(&kinds, &seeds, Exits::Any, &learned);
        let session = routes.iter().find(|r| r.state == State::Session).unwrap();
        let new = routes.iter().find(|r| r.state == State::New).unwrap();
        let session_sooner = session.expected < new.expected;
        (ranked(&routes, true)[0].1, session_sooner)
    };
    let (first, session_sooner) = ranked_with(7_200.0, 3_700.0);
    assert!(!session_sooner);
    assert_eq!(first, State::New, "the new visitor, expected sooner");
    let (first, session_sooner) = ranked_with(2_000.0, 3_700.0);
    assert!(session_sooner);
    assert_eq!(first, State::Session, "the session, expected sooner");
}

#[test]
fn on_a_site_never_seen_the_ladder_decides_whatever_was_learned_elsewhere() {
    let kinds = ladder([
        kind(heavy_b(), EngineClass::Heavy),
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    let mut learned = Learned::default();
    // Elsewhere heavy-a is the fastest and light-a the slowest.
    learned
        .everywhere
        .insert(kind_row(heavy_a(), State::New), whole(9.0, 1_000.0));
    learned
        .everywhere
        .insert(kind_row(light_a(), State::New), whole(9.0, 9_000.0));
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    let kinds_in_order: Vec<String> = ranked(&routes, false)
        .into_iter()
        .map(|(kind, _, _)| kind)
        .collect();
    assert_eq!(kinds_in_order, ["heavy-b", "light-a", "heavy-a"]);
}

#[test]
fn on_a_site_seen_the_learned_rows_go_before_the_ladder() {
    let kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
        kind(heavy_b(), EngineClass::Heavy),
    ]);
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(heavy_b(), State::New), whole(2.0, 2_000.0));
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    let kinds_in_order: Vec<String> = ranked(&routes, true)
        .into_iter()
        .map(|(kind, _, _)| kind)
        .collect();
    assert_eq!(
        kinds_in_order,
        ["light-a", "heavy-b", "heavy-a"],
        "light first, the site never having failed it; then a time known beats none; the rest \
         by the ladder"
    );
}

#[test]
fn a_kind_with_no_free_place_goes_after_those_with_one() {
    let mut kinds = ladder([
        kind(heavy_a(), EngineClass::Heavy),
        kind(heavy_b(), EngineClass::Heavy),
    ]);
    kinds[0].full = true;
    let routes = all(&kinds, &[], Exits::Direct, &Learned::default());
    let first = |seen| ranked(&routes, seen)[0].0.clone();
    assert_eq!(first(false), "heavy-b");
    assert_eq!(first(true), "heavy-b");

    // On a site seen light first goes before the ladder.
    let mut kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    kinds[0].full = true;
    let routes = all(&kinds, &[], Exits::Direct, &Learned::default());
    let first = |seen| ranked(&routes, seen)[0].0.clone();
    assert_eq!(first(false), "heavy-a");
    assert_eq!(first(true), "light-a");
}

/// Within a tier on a seen site, a light kind with no failures goes before a heavy kind however
/// slower.
#[test]
fn a_light_kind_that_failed_on_the_site_is_ranked_by_time_as_before() {
    let kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    let first = |light: Counts| {
        let mut learned = Learned::default();
        learned.site.insert(kind_row(light_a(), State::New), light);
        learned
            .site
            .insert(kind_row(heavy_a(), State::New), whole(4.0, 4_000.0));
        let routes = all(&kinds, &[], Exits::Direct, &learned);
        assert!(
            routes[1].expected < routes[0].expected,
            "heavy-a the faster by the learned rows"
        );
        ranked(&routes, true)[0].0.clone()
    };
    assert_eq!(first(whole(4.0, 9_000.0)), "light-a", "never failed there");
    assert_eq!(
        first(refused_once(whole(4.0, 9_000.0))),
        "heavy-a",
        "refused there once"
    );
    assert_eq!(
        first(not_whole_once(whole(4.0, 9_000.0))),
        "heavy-a",
        "a page not whole there"
    );
}

/// A light kind's step whose page came not whole.
#[test]
fn a_light_step_whose_page_came_not_whole_ends_light_first_for_its_kind() {
    let kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    let first = |learned: &Learned| {
        let routes = all(&kinds, &[], Exits::Direct, learned);
        ranked(&routes, true)[0].0.clone()
    };
    for step in [
        not_whole_step(light_a()),
        rendered_not_whole_step(light_a()),
    ] {
        let mut learned = Learned::default();
        learned
            .site
            .insert(kind_row(light_a(), State::New), whole(4.0, 9_000.0));
        learned
            .site
            .insert(kind_row(heavy_a(), State::New), whole(4.0, 4_000.0));
        assert_eq!(first(&learned), "light-a", "never failed there");
        count(&mut learned, &step);
        let message = &step.failure.as_ref().unwrap().message;
        assert_eq!(
            first(&learned),
            "heavy-a",
            "a page not whole there: {message}"
        );
    }
}

/// Two light kinds, the site having refused one.
#[test]
fn of_two_light_kinds_the_one_never_failed_goes_first_and_the_other_ranks_with_the_browsers() {
    let kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(light_b(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    let mut learned = Learned::default();
    // light-a refused once; light-b never failed, the slowest by the learned rows.
    learned.site.insert(
        kind_row(light_a(), State::New),
        refused_once(whole(4.0, 6_000.0)),
    );
    learned
        .site
        .insert(kind_row(light_b(), State::New), whole(4.0, 9_000.0));
    learned
        .site
        .insert(kind_row(heavy_a(), State::New), whole(4.0, 4_000.0));
    let routes = all(&kinds, &[], Exits::Direct, &learned);
    let kinds_in_order: Vec<String> = ranked(&routes, true)
        .into_iter()
        .map(|(kind, _, _)| kind)
        .collect();
    assert_eq!(kinds_in_order, ["light-b", "heavy-a", "light-a"]);
}

/// On a site seen light first goes before the tier.
#[test]
fn a_light_new_visitor_that_never_failed_goes_before_a_browsers_session() {
    let mut kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    kinds[1].session = Some(pooled(
        heavy_a(),
        kept_exit("isp", ProxyKind::Isp, Some("http://isp:1")),
    ));
    let seeds = [seed("isp", ProxyKind::Isp)];
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(9.0, 500.0));
    learned
        .site
        .insert(kind_row(heavy_a(), State::Session), whole(1.0, 8_000.0));
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let order: Vec<(String, State)> = ranked(&routes, true)
        .into_iter()
        .map(|(kind, state, _)| (kind, state))
        .collect();
    assert_eq!(order[0], ("light-a".into(), State::New));
}

#[test]
fn among_exits_alike_the_cheaper_then_the_one_rested_longest_goes_first() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut seeds = [
        seed("isp-1", ProxyKind::Isp),
        seed("isp-2", ProxyKind::Isp),
        seed("local", ProxyKind::Local),
    ];
    seeds[0].usage.last_used_at_ms = Some(50);
    seeds[1].usage.last_used_at_ms = Some(10);
    let routes = all(&kinds, &seeds, Exits::Any, &Learned::default());
    let exits: Vec<Option<String>> = ranked(&routes, true)
        .into_iter()
        .map(|(_, _, exit)| exit)
        .collect();
    assert_eq!(
        exits,
        [
            Some("local".into()),
            Some("isp-2".into()),
            Some("isp-1".into())
        ]
    );
}

/// Where no row separates exits, the faster exit goes first, before cost and the rest: its pace,
/// by the upkeep check's one measure of its speed (owner, 2026-12-08: the check's rank merged
/// into the pace's).
#[test]
fn among_exits_alike_the_faster_goes_before_the_cheaper_and_the_rested() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut seeds = [
        seed("local", ProxyKind::Local),
        seed("isp-1", ProxyKind::Isp),
        seed("isp-2", ProxyKind::Isp),
    ];
    seeds[0].pace = 3.0;
    seeds[1].pace = 0.5;
    seeds[1].usage.last_used_at_ms = Some(50);
    seeds[2].pace = 1.0;
    seeds[2].usage.last_used_at_ms = Some(10);
    // Their small replies, read by no rank.
    seeds[1].state.speed_ms = Some(900);
    let routes = all(&kinds, &seeds, Exits::Any, &Learned::default());
    let exits: Vec<Option<String>> = ranked(&routes, true)
        .into_iter()
        .map(|(_, _, exit)| exit)
        .collect();
    assert_eq!(
        exits,
        [
            Some("isp-1".into()),
            Some("isp-2".into()),
            Some("local".into())
        ]
    );
}

#[test]
fn a_site_is_seen_once_a_kind_of_the_choice_was_judged_on_it() {
    let kinds = [
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ];
    let mut learned = Learned::default();
    learned
        .everywhere
        .insert(kind_row(light_a(), State::New), whole(5.0, 4_000.0));
    learned
        .site
        .insert(kind_row(heavy_b(), State::New), judged(1.0, 0.0));
    assert!(
        !site_seen(&learned, &kinds),
        "judged elsewhere, or a kind not of the choice"
    );
    learned
        .template
        .insert(kind_row(heavy_a(), State::Session), judged(0.0, 1.0));
    assert!(site_seen(&learned, &kinds), "turned away on its template");
    let mut learned = Learned::default();
    learned
        .site
        .insert(kind_row(light_a(), State::New), judged(1.0, 0.0));
    assert!(site_seen(&learned, &kinds), "let in on the site");
}
