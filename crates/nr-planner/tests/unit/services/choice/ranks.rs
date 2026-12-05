use nr_shared::learning::{Counts, Learned, State};
use nr_shared::model::{EngineClass, ProxyKind};
use nr_shared::proxy_pool::choice::Exits;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

use super::*;
use crate::services::choice::routes::all;
use crate::services::choice::sample::{
    count, kind, kind_row, ladder, light_b, not_whole_once, not_whole_step, refused_once,
    rendered_not_whole_step, seed, warm, whole,
};
use crate::services::choice::sessions::{binding, pooled};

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
fn every_kinds_kept_states_go_before_every_new_visitor() {
    let isp = || binding("isp", ProxyKind::Isp, Some("http://isp:1"));
    let mut kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    kinds[0].warm = Some(warm(
        &kinds[0].scraper,
        binding("local", ProxyKind::Local, None),
    ));
    kinds[1].session = Some(pooled(heavy_a(), isp()));
    let seeds = [seed("local", ProxyKind::Local), seed("isp", ProxyKind::Isp)];
    let mut learned = Learned::default();
    // Light's new visitor the fastest by far by the learned rows.
    learned
        .site
        .insert(kind_row(light_a(), State::New), whole(9.0, 500.0));
    let routes = all(&kinds, &seeds, Exits::Any, &learned);
    let order = ranked(&routes, true);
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
            expected(&routes[1]) < expected(&routes[0]),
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
        count(&mut learned, &step, EngineClass::Light);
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

/// The tier goes before light first.
#[test]
fn a_browsers_session_goes_before_a_light_new_visitor_that_never_failed() {
    let mut kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
    ]);
    kinds[1].session = Some(pooled(
        heavy_a(),
        binding("isp", ProxyKind::Isp, Some("http://isp:1")),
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
    assert_eq!(
        order,
        [
            ("heavy-a".into(), State::Session),
            ("light-a".into(), State::New),
            ("heavy-a".into(), State::New),
        ]
    );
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

/// Where no row separates exits, the faster health check goes first, before cost and the rest.
#[test]
fn among_exits_alike_the_faster_check_goes_before_the_cheaper_and_the_rested() {
    let kinds = [kind(heavy_a(), EngineClass::Heavy)];
    let mut seeds = [
        seed("local", ProxyKind::Local),
        seed("isp-1", ProxyKind::Isp),
        seed("isp-2", ProxyKind::Isp),
    ];
    seeds[0].state.speed_ms = Some(300);
    seeds[1].state.speed_ms = Some(100);
    seeds[1].usage.last_used_at_ms = Some(50);
    seeds[2].state.speed_ms = Some(200);
    seeds[2].usage.last_used_at_ms = Some(10);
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
