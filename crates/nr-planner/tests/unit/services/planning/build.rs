use std::sync::Arc;

use nr_shared::model::{EngineClass, ExitBinding, ExitPlace, ProxyKind, Route};
use nr_shared::sessions::PooledSession;
use uuid::Uuid;

use super::*;
use crate::services::choice::sample::seed;
use crate::services::choice::sessions::{binding, pooled};
use nr_testing::kinds::{heavy_a, light_a};

const TASK: Uuid = Uuid::from_u128(0x00ab_cdef);

/// A route of `kind` going out through `exit`.
fn route(kind: ScraperKind, exit: Option<Exit>) -> Chosen {
    Chosen {
        scraper: kind,
        class: EngineClass::Light,
        route: Route::New,
        exit,
        capture_session: false,
        late_after_ms: Some(2_400),
        why: String::new(),
    }
}

/// A route of `kind` carrying `session` through the exit it was captured through.
fn carrying(kind: ScraperKind, session: Arc<PooledSession>) -> Chosen {
    Chosen {
        route: Route::Session(session.session.clone()),
        exit: Some(Exit::Kept(session.exit.clone())),
        ..route(kind, None)
    }
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the exit lookup the routes are built with"
)]
fn through(c: &ProxyCandidate) -> Option<Exit> {
    Some(Exit::Seed(c.clone()))
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "the exit lookup the routes are built with"
)]
fn kept(b: ExitBinding) -> Option<Exit> {
    Some(Exit::Kept(b))
}

fn inputs(seeds: &[ProxyCandidate]) -> Inputs<'_> {
    Inputs {
        task_id: TASK,
        seeds,
        work: &[],
        timeout_ms: 30_000,
        timed: true,
    }
}

#[test]
fn a_step_goes_through_its_routes_exit_with_the_time_the_task_has_left() {
    let local = seed("local", ProxyKind::Local);
    let isp = seed("isp", ProxyKind::Isp);
    let seeds = [local.clone(), isp.clone()];
    let inputs = inputs(&seeds);
    let steps = [
        step(&route(light_a(), through(&local)), 0, &inputs),
        step(&route(heavy_a(), through(&isp)), 1, &inputs),
        step(&route(light_a(), None), 2, &inputs),
    ];
    let laid: Vec<_> = steps
        .iter()
        .map(|s| {
            (
                s.id,
                s.scraper.clone(),
                s.proxy.as_ref().map(|x| x.id.clone()),
                s.timeout_ms,
            )
        })
        .collect();
    assert_eq!(
        laid,
        [
            (0, light_a(), Some("local".into()), 30_000),
            (1, heavy_a(), Some("isp".into()), 30_000),
            (2, light_a(), None, 30_000),
        ]
    );
    assert!(
        steps.iter().all(|s| s.late_after_ms == Some(2_400)),
        "late as chosen"
    );
    let direct = steps[0].proxy.as_ref().unwrap();
    assert_eq!(
        (direct.kind, direct.url.as_deref()),
        (ProxyKind::Local, None),
        "local = direct"
    );
    assert_eq!(steps[0].offered_at_ms, 0, "set by the planner's write");
}

#[test]
fn rotating_steps_get_their_own_tokens() {
    let rot = seed("rot", ProxyKind::Rotating);
    let inputs = inputs(std::slice::from_ref(&rot));
    let urls: Vec<_> = [
        step(&route(light_a(), through(&rot)), 0, &inputs),
        step(&route(heavy_a(), through(&rot)), 1, &inputs),
    ]
    .into_iter()
    .map(|s| s.proxy.unwrap().url.unwrap())
    .collect();
    assert_ne!(urls[0], urls[1], "same seed, different exits");
    assert!(urls[1].contains(&proxies::token(TASK, 1)));
}

#[test]
fn a_session_goes_out_through_the_exit_it_was_earned_through() {
    let captured = binding(
        "rot",
        ProxyKind::Rotating,
        Some("http://u-captured:p@rot:1"),
    );
    let seeds = [seed("rot", ProxyKind::Rotating)];
    let step = step(
        &carrying(light_a(), pooled(heavy_a(), captured)),
        0,
        &inputs(&seeds),
    );
    assert_eq!(
        step.route.session().map(|s| s.storage_key.as_str()),
        Some("k")
    );
    assert_eq!(
        step.proxy.as_ref().unwrap().url.as_deref(),
        Some("http://u-captured:p@rot:1")
    );
}

#[test]
fn a_kept_exit_goes_out_with_its_seeds_place_as_it_is_now() {
    // Bound before the seed's place was known.
    let captured = binding(
        "rot",
        ProxyKind::Rotating,
        Some("http://u-captured:p@rot:1"),
    );
    let mut rot = seed("rot", ProxyKind::Rotating);
    rot.state.seed.market = Some("CA".into());
    rot.state.exit_place = Some(ExitPlace {
        country: Some("CA".into()),
        timezone: Some("America/Vancouver".into()),
        location: None,
    });
    let step = step(
        &route(heavy_a(), kept(captured)),
        0,
        &inputs(std::slice::from_ref(&rot)),
    );
    let proxy = step.proxy.as_ref().unwrap();
    assert_eq!(proxy.url.as_deref(), Some("http://u-captured:p@rot:1"));
    assert_eq!(proxy.market.as_deref(), Some("CA"));
    assert_eq!(proxy.place, rot.state.exit_place);
}

#[test]
fn a_step_added_once_its_task_weighed_a_late_one_is_never_late() {
    let seeds = [seed("local", ProxyKind::Local)];
    let inputs = Inputs {
        timed: false,
        ..inputs(&seeds)
    };
    let step = step(&route(light_a(), through(&seeds[0])), 0, &inputs);
    assert_eq!(step.late_after_ms, None);
}
