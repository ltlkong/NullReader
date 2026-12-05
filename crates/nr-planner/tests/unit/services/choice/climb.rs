use nr_shared::learning::Learned;
use nr_shared::model::{EngineClass, Failure, FailureReason, ProxyKind, SessionRef};
use nr_shared::proxy_pool::choice::Exits;
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

use super::*;
use crate::services::choice::course::{RouteId, ended};
use crate::services::choice::routes::all;
use crate::services::choice::sample::{failure, kind, ladder, read, seed, step};
use nr_shared::tasks::TaskSnapshot;

fn on_ladder() -> Ladder {
    Ladder(vec![light_a(), heavy_a(), heavy_b()])
}

/// What the ended routes of `task` showed.
fn course_of(task: &TaskSnapshot) -> Course {
    Course::of(&ended(task), 2)
}

#[test]
fn the_highest_new_visitor_or_warm_route_the_site_refused_on_the_task_is_climbed_from() {
    let mut carrying = step(3, heavy_b(), Some("isp-1"));
    carrying.route = nr_shared::model::Route::Session(SessionRef {
        storage_key: "s/1".into(),
        scraper: heavy_b(),
        created_at_ms: 0,
        expires_at_ms: 1,
        proven: false,
    });
    let task = read(
        vec![
            step(0, light_a(), Some("isp-1")),
            step(1, heavy_a(), Some("isp-1")),
            step(2, heavy_a(), Some("isp-2")),
            carrying,
        ],
        &[
            (0, failure(FailureReason::Captcha)),
            (1, failure(FailureReason::Blocked)),
            (2, Failure::new(FailureReason::Timeout, "slow")),
            (3, failure(FailureReason::Blocked)),
        ],
    );
    let course = course_of(&task);
    assert_eq!(
        refused(&course, &on_ladder()),
        Some(Refused {
            scraper: heavy_a(),
            state: State::New,
            rung: 1,
        }),
        "the highest on the task, whatever ended last; the session's refusal is the session's"
    );
    assert_eq!(
        refused(&course, &Ladder(vec![light_a()])),
        Some(Refused {
            scraper: light_a(),
            state: State::New,
            rung: 0,
        }),
        "a kind the ladder does not list climbs nothing"
    );
    let faults = read(
        vec![step(0, light_a(), None), step(1, light_a(), None)],
        &[
            (0, failure(FailureReason::RateLimited)),
            (1, Failure::new(FailureReason::Timeout, "slow")),
        ],
    );
    assert_eq!(
        refused(&course_of(&faults), &on_ladder()),
        None,
        "a slowed exit and no answer are no refusal"
    );
}

#[test]
fn a_refusal_climbs_to_the_highest_with_a_free_place_else_the_next_down_else_waits() {
    let mut kinds = ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
        kind(heavy_b(), EngineClass::Heavy),
    ]);
    let from = |rung| Refused {
        scraper: kinds_name(rung),
        state: State::New,
        rung,
    };
    let climbed_to = |kinds: &[Kind], refused: &Refused| {
        let routes = all(kinds, &[], Exits::Direct, &Learned::default());
        let refs: Vec<&Route<'_>> = routes.iter().collect();
        up(&refs, refused, &Course::default()).map(|c| {
            let words = c.because(refused, "...");
            (c.to.scraper.to_string(), words)
        })
    };
    let (to, why) = climbed_to(&kinds, &from(0)).unwrap();
    assert_eq!(to, "heavy-b");
    assert_eq!(
        why,
        "the site refused light-a (new): the highest kind above it on the ladder with a free place, ..."
    );
    kinds[2].full = true;
    let (to, why) = climbed_to(&kinds, &from(0)).unwrap();
    assert_eq!(to, "heavy-a", "the highest has no free place");
    assert!(why.contains("heavy-b, the highest kind above it"), "{why}");
    kinds[1].full = true;
    let (to, why) = climbed_to(&kinds, &from(0)).unwrap();
    assert_eq!(to, "heavy-b", "none above has one: the highest waits");
    assert!(why.contains("which waits for its place"), "{why}");
}

fn kinds_name(rung: usize) -> ScraperKind {
    on_ladder().0[rung].clone()
}

/// light-a, heavy-a and heavy-b on the ladder, with a free place each.
fn three() -> [Kind; 3] {
    ladder([
        kind(light_a(), EngineClass::Light),
        kind(heavy_a(), EngineClass::Heavy),
        kind(heavy_b(), EngineClass::Heavy),
    ])
}

/// A course where the site refused `kind` (new) through each of `exits`.
fn refused_through(kind: &ScraperKind, exits: &[&str]) -> Course {
    let refusals = exits.iter().map(|exit| RouteId {
        scraper: kind.clone(),
        state: State::New,
        exit: Some((*exit).into()),
        session: None,
    });
    Course {
        refusals: refusals.collect(),
        ..Course::default()
    }
}

/// The routes the climb from `refused` takes over two seeds, by what `course` showed.
fn taken(refused: &Refused, course: &Course) -> Option<(Vec<(String, String)>, String)> {
    let kinds = three();
    let seeds = [seed("isp-1", ProxyKind::Isp), seed("isp-2", ProxyKind::Isp)];
    let routes = all(&kinds, &seeds, Exits::Any, &Learned::default());
    let refs: Vec<&Route<'_>> = routes.iter().collect();
    let climbed = up(&refs, refused, course)?;
    let taken = refs
        .iter()
        .filter(|r| climbed.takes(r, course))
        .map(|r| {
            (
                r.kind.scraper.to_string(),
                r.exit_id().unwrap_or("").to_string(),
            )
        })
        .collect();
    Some((taken, climbed.because(refused, "...")))
}

fn new_visitor(kind: ScraperKind, rung: usize) -> Refused {
    Refused {
        scraper: kind,
        state: State::New,
        rung,
    }
}

#[test]
fn the_top_refused_through_one_exit_goes_again_through_another() {
    let top = new_visitor(heavy_b(), 2);
    let (taken, why) = taken(&top, &refused_through(&heavy_b(), &["isp-1"])).unwrap();
    assert_eq!(taken, [("heavy-b".to_string(), "isp-2".to_string())]);
    assert_eq!(
        why,
        "the site refused heavy-b (new): no kind above it on the ladder is left; the same kind, \
         through an exit none of its routes was refused through, ..."
    );
}

#[test]
fn the_top_refused_through_every_exit_has_no_route() {
    let top = new_visitor(heavy_b(), 2);
    let everywhere = refused_through(&heavy_b(), &["isp-1", "isp-2"]);
    assert!(taken(&top, &everywhere).is_none(), "nothing above it");
    let mut warm = refused_through(&heavy_b(), &["isp-1"]);
    let warm_route = RouteId {
        scraper: heavy_b(),
        state: State::Warm,
        exit: Some("isp-2".into()),
        session: None,
    };
    warm.refusals.push(warm_route);
    assert!(
        taken(&top, &warm).is_none(),
        "a warm route refused through an exit counts it in every state"
    );
}

#[test]
fn a_kind_above_still_left_climbs_as_before() {
    let below = new_visitor(heavy_a(), 1);
    let everywhere = refused_through(&heavy_a(), &["isp-1", "isp-2"]);
    let (taken, why) = taken(&below, &everywhere).unwrap();
    assert_eq!(
        taken,
        [
            ("heavy-b".to_string(), "isp-1".to_string()),
            ("heavy-b".to_string(), "isp-2".to_string())
        ],
        "the kind above, through every exit"
    );
    assert_eq!(
        why,
        "the site refused heavy-a (new): the highest kind above it on the ladder with a free \
         place, ..."
    );
}
